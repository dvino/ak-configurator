// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared native and MCP entry point. Discovery is read-only. Installation
//! requires the same measured source, exact offer and a new physical hold.
mod cache;
mod catalog;
mod discovery;
#[cfg(test)]
#[path = "ak820_update/tests.rs"]
mod discovery_tests;
mod github;
mod history;
mod package;
mod protocol;
use crate::ak820_install_executor::{
    self as executor, InstallFirmwareOutcome, PreparedInstallation,
};
use crate::ak820_release::ReleaseObservation;
use crate::hid::HidDevice;
pub(crate) use catalog::Source;
pub(crate) use discovery::{check, resolve_source, Issue, Offer, SettingsEffect};
#[cfg(test)]
pub(crate) use discovery_tests::{test_successor, test_successor_with_protocol};
pub(crate) use package::Inputs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

/// Construct release notes locally. No URL from downloaded text or an MCP
/// caller is forwarded to the browser.
pub(crate) fn release_notes_url(tag: &str) -> Option<String> {
    catalog::version(tag)?;
    Some(format!("https://github.com/dvino/ak820/releases/tag/{tag}"))
}

/// Exercise the embedded package without any host setting, network, or HID.
/// This reports public assets only. A matching source, its protected bytes
/// and a physical hold still have to be checked at installation time.
pub(crate) fn bundled_identity() -> Result<(&'static str, &'static str), String> {
    current_defaults()?;
    Ok((catalog::BASE_CATALOG, catalog::BASE_BUNDLE))
}

/// The same pinned data drives self-check, installation and Vial factory
/// defaults. No network request, previous profile, project or user file.
pub(crate) fn current_defaults() -> Result<&'static [u8], String> {
    use std::sync::OnceLock;
    static CHECKED: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    CHECKED
        .get_or_init(|| {
            let source = catalog::first_previous();
            let offer = discovery::bundled(&source, true).map_err(|_| "Invalid update metadata")?;
            let inputs = Inputs::read(
                &offer,
                include_bytes!("../assets/ak820/beta7-firmware-bundle.zip"),
            )
            .map_err(|_| "Invalid bundled release")?;
            let symbols = crate::ak820_image_pack::read_symbols(&inputs.map)?;
            let nvm = inputs.defaults(&offer.release.image, &symbols)?;
            verify_editor_defaults(&nvm)?;
            Ok(nvm)
        })
        .as_deref()
        .map_err(Clone::clone)
}

fn verify_editor_defaults(nvm: &[u8]) -> Result<(), String> {
    use crate::{ak820_current as current, ak820_storage as storage};
    let settings = storage::KeyboardSettings::factory()?;
    if nvm.len() != storage::SIZE
        || nvm[storage::QS] != settings.record.encode()
        || storage::KeyboardSettings::from_nvm(nvm)? != settings
    {
        return Err("Bundled factory settings do not match the editor".into());
    }
    for (layer, keys) in current::default_layers().iter().enumerate() {
        let start = 0x40 + layer * 256;
        if !nvm[start..start + 256]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes)
            .eq(keys.iter().copied())
        {
            return Err("Bundled keymap does not match the editor".into());
        }
        let start = 0x640 + layer * 4;
        // The stored order is CW, CCW. Vial exposes the reverse order.
        if !nvm[start..start + 4]
            .as_chunks::<2>()
            .0
            .iter()
            .rev()
            .copied()
            .map(u16::from_be_bytes)
            .eq(current::default_encoders()[layer])
        {
            return Err("Bundled encoder does not match the editor".into());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_bundled(source: &Source) -> Offer {
    discovery::bundled(source, false).unwrap()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Release(Issue),
    Unavailable,
    Connection,
    Folder,
    Capture,
    Preparation,
    Safety,
    Hold,
    Stopped,
    Handoff,
    Unverified,
    Timeout,
    Cancelled,
}

impl Failure {
    pub(crate) fn message(self, ru: bool) -> &'static str {
        let (en, russian) = match self {
            Self::Release(issue) => return issue.message(ru),
            Self::Unavailable => (
                "No approved update for this keyboard.",
                "Для этой клавиатуры нет доступного обновления.",
            ),
            Self::Connection => (
                "Check the USB connection and read the keyboard again.",
                "Проверьте подключение по USB и перечитайте клавиатуру.",
            ),
            Self::Folder => (
                "Could not open the backup folder. Check access and disk space.",
                "Проверьте доступ к папке для резервных копий и место на диске.",
            ),
            Self::Capture => (
                "Could not verify the current settings. The update stopped.",
                "Не удалось проверить настройки. Обновление остановлено.",
            ),
            Self::Preparation => (
                "Could not prepare and verify the update. Nothing was written.",
                "Не удалось проверить обновление. В память клавиатуры ничего не записано.",
            ),
            Self::Safety => (
                "Could not save and verify the backup. Check disk space.",
                "Не удалось сохранить и проверить копию. Проверьте место на диске.",
            ),
            Self::Hold => (
                "Confirmation was not received. Release both keys.",
                "Подтверждение не получено. Отпустите обе клавиши.",
            ),
            Self::Stopped => (
                "The update stopped before writing. Check the keyboard connection.",
                "Обновление остановлено до записи. Проверьте подключение клавиатуры.",
            ),
            Self::Handoff => (
                "Bootloader connection failed before writing. Keep the backup and check the keyboard.",
                "Связь с загрузчиком не установлена. Запись не началась. Сохраните копию и проверьте клавиатуру.",
            ),
            Self::Unverified => (
                "Could not verify the update. Keep the backup and check the keyboard.",
                "Обновление не подтверждено. Сохраните копию и проверьте клавиатуру.",
            ),
            Self::Timeout => (
                "Time ran out before installation. Release both keys.",
                "Время ожидания истекло. Отпустите обе клавиши. Установка не началась.",
            ),
            Self::Cancelled => (
                "Update cancelled before writing.",
                "Обновление отменено до записи.",
            ),
        };
        if ru {
            russian
        } else {
            en
        }
    }
}

/// The helper owns the physical device. Rebuild the proposed bytes from its
/// own snapshot before accepting any hold. The parent cannot upload a custom
/// payload, choose an old tag or reuse an unlocked handle.
#[cfg(not(test))]
pub(crate) fn bind_helper(
    rom: &[u8],
    id: &str,
    confirmation: &str,
) -> Result<(Offer, PreparedInstallation), String> {
    let cancel = AtomicBool::new(false);
    let fetch = github::Client::new(&cancel);
    let history = history::History::local().map_err(|_| "Cannot read release history")?;
    let observation = crate::app::read_release_observation()?.unwrap_or_default();
    let (offer, plan) = bind_snapshot(rom, id, confirmation, &fetch, &history, &observation)?;
    offer.recheck().map_err(|_| "Update withdrawn")?;
    Ok((offer, plan))
}

fn bind_snapshot(
    rom: &[u8],
    id: &str,
    confirmation: &str,
    fetch: &impl github::Fetch,
    history: &history::History,
    observation: &ReleaseObservation,
) -> Result<(Offer, PreparedInstallation), String> {
    if rom.len() != 65536 || !catalog::digest(id) || !catalog::digest(confirmation) {
        return Err("Missing exact installation inputs".into());
    }
    let parsed = crate::ak820::parse_manifest(&rom[0xef80..0xefc0])
        .map_err(|_| "Invalid application manifest")?;
    let end = crate::ak820_storage::nvm_start(parsed.schema).ok_or("Unknown storage layout")?;
    let code = crate::ak820_settings_backup::sha256(&rom[0x2800..end]);
    crate::ak820_image_pack::verify_update_source(rom, &code)?;
    let source = match Source::pinned(&code) {
        Some(known) => known,
        None => github::resolve(fetch, history, &code)
            .map_err(|_| "Unrecognized installation source")?,
    };
    let offer = discovery::discover(&source, observation, fetch, history)
        .map_err(|_| "Cannot verify published update")?;
    if offer.id() != id {
        return Err("Published update changed".into());
    }
    let inputs = offer.inputs(fetch).map_err(|_| "Invalid update files")?;
    offer
        .check(observation, history)
        .map_err(|_| "Update withdrawn")?;
    let plan = PreparedInstallation::prepare(rom.to_vec(), &inputs, &offer)?;
    if plan.confirmation() != confirmation {
        return Err("Confirmation differs".into());
    }
    Ok(((*offer).clone(), plan))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HoldExit {
    Confirmed,
    Cancelled,
    Expired,
}

/// Run only after a validated start acknowledgement on the same handle.
/// beta.7 suppresses ordinary input while waiting. A voluntary stop or
/// expiry of our prompt must end the wait, even if the last poll just
/// confirmed it. A USB failure is terminal and never calls `stop`.
pub(crate) fn wait_for_hold<E>(
    cancel: &AtomicBool,
    poll: impl FnMut() -> Result<bool, E>,
    stop: impl FnOnce() -> Result<(), E>,
) -> Result<HoldExit, E> {
    use std::time::{Duration, Instant};
    let started = Instant::now();
    let expired = || started.elapsed() >= Duration::from_secs(60);
    #[cfg(feature = "mcp")]
    let (expired, poll, stop) = {
        use crate::mcp::boundary;
        let mut poll = poll;
        (
            move || expired() || boundary::request_expired(),
            move || boundary::hold_status(&mut poll),
            move || boundary::end_hold(stop),
        )
    };
    wait_with_clock(cancel, expired, poll, stop, || {
        std::thread::sleep(Duration::from_millis(50))
    })
}

fn wait_with_clock<E>(
    cancel: &AtomicBool,
    mut expired: impl FnMut() -> bool,
    mut poll: impl FnMut() -> Result<bool, E>,
    stop: impl FnOnce() -> Result<(), E>,
    mut pause: impl FnMut(),
) -> Result<HoldExit, E> {
    let mut confirmed = false;
    loop {
        if cancel.load(Ordering::Acquire) {
            stop()?;
            return Ok(HoldExit::Cancelled);
        }
        if expired() {
            stop()?;
            return Ok(HoldExit::Expired);
        }
        if confirmed {
            return Ok(HoldExit::Confirmed);
        }
        confirmed = poll()?;
        if !confirmed {
            pause();
        }
    }
}

/// A sample comes from FE07 on the same handle. It can go backwards when
/// either key is released. It is never a host clock or a grant to proceed.
pub(crate) struct HoldProgress(AtomicU8);

const NO_SAMPLE: u8 = u8::MAX;
pub(crate) const HOLD_TICKS: u8 = 30;

impl Default for HoldProgress {
    fn default() -> Self {
        Self(AtomicU8::new(NO_SAMPLE))
    }
}

impl HoldProgress {
    #[cfg(feature = "mcp")]
    pub(crate) fn reset(&self) {
        self.0.store(NO_SAMPLE, Ordering::Release);
    }

    pub(crate) fn remaining_ms(&self) -> Option<u16> {
        let ticks = self.0.load(Ordering::Acquire);
        (ticks <= HOLD_TICKS).then(|| u16::from(ticks) * 100)
    }

    pub(crate) fn record(&self, reply: &[u8; 32]) -> Result<(), &'static str> {
        let ticks = hold_ticks(reply)?;
        self.0.store(ticks, Ordering::Release);
        Ok(())
    }
}

/// A new hold always starts after FE08 plus a locked FE05 read. beta.7
/// advances its counter during matrix scans, independently of polling.
pub(crate) fn hold_ticks(reply: &[u8; 32]) -> Result<u8, &'static str> {
    match reply[..3] {
        [0, 1, n @ 1..=HOLD_TICKS] if reply[3..].iter().all(|&b| b == 0) => Ok(n),
        [1, 0, 0] if reply[3..].iter().all(|&b| b == 0) => Ok(0),
        _ => Err("Invalid physical confirmation status"),
    }
}

#[cfg(test)]
#[test]
fn countdown_only_reports_confirmed_device_samples_including_early_release() {
    let count = HoldProgress::default();
    assert_eq!(count.remaining_ms(), None);
    let mut reply = [0; 32];
    for ticks in [30u8, 23, 11, 30, 29, 1, 0] {
        reply[..3].copy_from_slice(&[u8::from(ticks == 0), u8::from(ticks != 0), ticks]);
        count.record(&reply).unwrap();
        assert_eq!(count.remaining_ms(), Some(u16::from(ticks) * 100));
    }
    for bad in [
        [0, 0, 0],
        [0, 1, 0],
        [1, 1, 0],
        [1, 1, 12],
        [0, 1, 31],
        [1, 0, 1],
        [2, 0, 0],
    ] {
        reply[..3].copy_from_slice(&bad);
        assert!(count.record(&reply).is_err());
    }
    reply[..3].copy_from_slice(&[1, 0, 0]);
    reply[3] = 0xff;
    assert!(count.record(&reply).is_err());
    #[cfg(feature = "mcp")]
    {
        count.reset();
        assert_eq!(count.remaining_ms(), None);
    }
}

pub(crate) fn run(
    hid: &HidDevice,
    offer: &Offer,
    folder: &Path,
    observation: &ReleaseObservation,
    cancel: &AtomicBool,
    progress: &AtomicU32,
    hold: &HoldProgress,
) -> Result<(), Failure> {
    let cancelled =
        || cancel.load(Ordering::Acquire) || executor::cancelling(progress.load(Ordering::Acquire));
    let check = || {
        if cancelled() {
            Err(Failure::Cancelled)
        } else if executor::expired() {
            Err(Failure::Timeout)
        } else {
            Ok(())
        }
    };
    check()?;
    if crate::isolated_runtime()
        || !hid.ak820_update_control()
        || progress.load(Ordering::Acquire) != 0
    {
        return Err(Failure::Unavailable);
    }
    if hid.ak820_update_source().as_ref() != Some(&offer.source) {
        return Err(Failure::Connection);
    }
    crate::app::ensure_ak820_backup_folder(folder).map_err(|_| Failure::Folder)?;
    let inputs = offer.preflight(cancel, observation).map_err(|issue| {
        if cancelled() {
            Failure::Cancelled
        } else {
            Failure::Release(issue)
        }
    })?;
    check()?;
    let source = hid.ak820_install_snapshot(cancel).map_err(|error| {
        if HidDevice::ak820_cancelled(&error) {
            Failure::Cancelled
        } else {
            Failure::Capture
        }
    })?;
    check()?;
    let plan =
        PreparedInstallation::prepare(source, &inputs, offer).map_err(|_| Failure::Preparation)?;
    offer.recheck().map_err(Failure::Release)?;
    check()?;
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
    let snapshot = folder.join(format!("ak820-install-before-{stamp}"));
    let result = hid
        .ak820_execute_install(&plan, offer, cancel, progress, hold, |rom| {
            crate::ak820_backup_files::publish_install_snapshot(&snapshot, rom, None)?;
            Ok(())
        })
        .map_err(|error| {
            if HidDevice::ak820_cancelled(&error) {
                Failure::Cancelled
            } else {
                Failure::Connection
            }
        })?;
    match result.firmware {
        InstallFirmwareOutcome::Verified if result.error.is_none() => {
            discovery::remember_verified(offer);
            Ok(())
        }
        InstallFirmwareOutcome::NotAttempted if result.hold_failed => Err(Failure::Hold),
        InstallFirmwareOutcome::NotAttempted if result.cancelled => Err(Failure::Cancelled),
        InstallFirmwareOutcome::NotAttempted if result.expired => Err(Failure::Timeout),
        InstallFirmwareOutcome::NotAttempted => Err(match progress.load(Ordering::Acquire) {
            5 => Failure::Safety,
            10 => Failure::Hold,
            executor::HANDOFF => Failure::Handoff,
            _ => Failure::Stopped,
        }),
        _ => Err(Failure::Unverified),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_waits_for_a_valid_reply_and_beats_a_simultaneous_confirmation() {
        for confirmed in [false, true] {
            for was_cancelled in [false, true] {
                for close_fails in [false, true] {
                    let cancel = AtomicBool::new(was_cancelled);
                    let mut polls = 0;
                    let mut locks = 0;
                    let result = wait_with_clock(
                        &cancel,
                        || false,
                        || {
                            polls += 1;
                            cancel.store(true, Ordering::Release);
                            Ok(confirmed)
                        },
                        || {
                            locks += 1;
                            if close_fails {
                                Err("lock")
                            } else {
                                Ok(())
                            }
                        },
                        || {},
                    );
                    assert_eq!(polls, usize::from(!was_cancelled));
                    assert_eq!(locks, 1);
                    assert_eq!(
                        result,
                        if close_fails {
                            Err("lock")
                        } else {
                            Ok(HoldExit::Cancelled)
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn an_expired_prompt_locks_once_but_an_io_error_always_stops_without_another_command() {
        use std::cell::Cell;
        for reply in [Err("USB timeout"), Err("malformed"), Ok(false), Ok(true)] {
            let due = Cell::new(false);
            let mut locks = 0;
            let cancel = AtomicBool::new(false);
            let result = wait_with_clock(
                &cancel,
                || due.get(),
                || {
                    assert!(!due.replace(true));
                    cancel.store(reply.is_err(), Ordering::Release);
                    reply
                },
                || {
                    locks += 1;
                    Ok(())
                },
                || {},
            );
            assert_eq!(result, reply.map(|_| HoldExit::Expired));
            assert_eq!(locks, usize::from(reply.is_ok()));
        }
    }

    #[test]
    fn an_on_time_confirmation_is_the_only_successful_exit() {
        let mut replies = [false, false, true].into_iter();
        let mut pauses = 0;
        let result = wait_with_clock(
            &AtomicBool::new(false),
            || false,
            || Ok::<_, ()>(replies.next().unwrap()),
            || panic!("unexpected lock"),
            || pauses += 1,
        );
        assert_eq!(result, Ok(HoldExit::Confirmed));
        assert_eq!(pauses, 2);
        assert!(replies.next().is_none());
    }

    #[test]
    fn an_offline_offer_alone_never_starts_or_grants_an_editor_session() {
        let observation = ReleaseObservation::default();
        let source =
            Source::pinned("cd11665942abb5dc01b3bdce0c73b1520c6e106a9cb8d754b891b12171e4f784")
                .unwrap();
        let offer = test_bundled(&source);
        let (hid, log) = HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::Beta7);
        for cancelled in [true, false] {
            let progress = AtomicU32::new(0);
            assert_eq!(
                run(
                    &hid,
                    &offer,
                    Path::new("not-created"),
                    &observation,
                    &AtomicBool::new(cancelled),
                    &progress,
                    &HoldProgress::default()
                ),
                Err(if cancelled {
                    Failure::Cancelled
                } else {
                    Failure::Unavailable
                })
            );
            assert_eq!(progress.load(Ordering::Acquire), 0);
            assert!(hid.ak820_editing_ready());
            assert!(log.requests().is_empty());
        }
    }
}
