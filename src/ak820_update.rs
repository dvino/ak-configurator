// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared native and MCP entry point. Querying availability is pure and offline.
use crate::ak820::ImageContract;
use crate::ak820_install_executor::{
    self as executor, InstallFirmwareOutcome, PreparedInstallation,
};
use crate::ak820_release::{ReleaseAdmission, ReleaseObservation};
use crate::hid::HidDevice;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Availability {
    Connect,
    Unsupported,
    NoUpdate,
    Withdrawn,
    Available(&'static str),
}

pub(crate) fn availability(
    image: Option<ImageContract>,
    observation: &ReleaseObservation,
) -> Availability {
    match image {
        None => Availability::Connect,
        Some(ImageContract::Beta6) => {
            let Ok(release) = ReleaseAdmission::update(ImageContract::Beta6) else {
                return Availability::NoUpdate;
            };
            match release.with_observation(observation) {
                Ok(release) => Availability::Available(release.version()),
                Err(_) => Availability::Withdrawn,
            }
        }
        #[cfg(test)]
        Some(_) => Availability::Unsupported,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unavailable,
    Connection,
    Folder,
    Capture,
    Preparation,
    Safety,
    Hold,
    Stopped,
    Unverified,
    Cancelled,
}

impl Failure {
    pub(crate) fn message(self, ru: bool) -> &'static str {
        let (en, russian) = match self {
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
                "Could not preserve all settings. The update stopped.",
                "Не удалось сохранить все настройки. Обновление остановлено.",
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
            Self::Unverified => (
                "Could not verify the update. Keep the backup and check the keyboard.",
                "Обновление не подтверждено. Сохраните копию и проверьте клавиатуру.",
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

fn admitted(
    image: ImageContract,
    observation: &ReleaseObservation,
) -> Result<ReleaseAdmission, Failure> {
    let release = ReleaseAdmission::update(image)
        .and_then(|r| r.with_observation(observation))
        .map_err(|_| Failure::Unavailable)?;
    let persisted = crate::app::read_release_observation()
        .map_err(|_| Failure::Unavailable)?
        .unwrap_or_default();
    release
        .with_observation(&persisted)
        .map_err(|_| Failure::Unavailable)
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

/// A new hold always starts after FE08 plus a locked FE05 read. beta.6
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
        } else {
            Ok(())
        }
    };
    check()?;
    let image = hid
        .ak820_image()
        .filter(|_| hid.ak820_editing_ready())
        .ok_or(Failure::Connection)?;
    let release = admitted(image, observation)?;
    if crate::isolated_runtime()
        || !hid.ak820_control_session()
        || progress.load(Ordering::Acquire) != 0
    {
        return Err(Failure::Unavailable);
    }
    crate::app::ensure_ak820_backup_folder(folder).map_err(|_| Failure::Folder)?;
    check()?;
    let capture = hid
        .ak820_capture_backup(cancel, &AtomicU32::new(0))
        .map_err(|_| {
            if cancelled() {
                Failure::Cancelled
            } else {
                Failure::Capture
            }
        })?;
    if capture.image() != image {
        return Err(Failure::Connection);
    }
    check()?;
    let plan =
        PreparedInstallation::prepare(&capture, &release).map_err(|_| Failure::Preparation)?;
    let release = admitted(image, observation)?;
    check()?;
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
    let archive = folder.join(format!("ak820-settings-before-install-{stamp}"));
    let snapshot = folder.join(format!("ak820-install-before-{stamp}"));
    let result = hid
        .ak820_execute_install(&plan, &release, cancel, progress, hold, |rom| {
            if capture
                .files()
                .get("before-full-rom.bin")
                .map(Vec::as_slice)
                != Some(rom)
            {
                return Err("Settings snapshot changed".into());
            }
            crate::ak820_backup_files::publish_validated_archive(
                &archive,
                capture.profile(),
                capture.files(),
            )?;
            crate::ak820_backup_files::publish_install_snapshot(&snapshot, rom, None)?;
            Ok(())
        })
        .map_err(|_| {
            if cancelled() {
                Failure::Cancelled
            } else {
                Failure::Connection
            }
        })?;
    match result.firmware {
        InstallFirmwareOutcome::Verified if result.error.is_none() => Ok(()),
        InstallFirmwareOutcome::NotAttempted if cancelled() => Err(Failure::Cancelled),
        InstallFirmwareOutcome::NotAttempted => Err(match progress.load(Ordering::Acquire) {
            5 => Failure::Safety,
            10 => Failure::Hold,
            _ => Failure::Stopped,
        }),
        _ => Err(Failure::Unverified),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ak820_profile::ProfileId;

    #[test]
    fn only_a_current_exact_image_can_be_queried_and_a_candidate_never_starts() {
        let observation = ReleaseObservation::default();
        assert_eq!(availability(None, &observation), Availability::Connect);
        for image in [
            ImageContract::Beta6,
            ImageContract::Beta5(ProfileId::Main),
            ImageContract::Alpha3,
        ] {
            let (hid, log) = HidDevice::test_loaded_ak820_image(image);
            assert_eq!(
                availability(Some(image), &observation),
                if image == ImageContract::Beta6 {
                    Availability::NoUpdate
                } else {
                    Availability::Unsupported
                }
            );
            for cancelled in [true, false] {
                let progress = AtomicU32::new(0);
                assert_eq!(
                    run(
                        &hid,
                        Path::new("not-created"),
                        &observation,
                        &AtomicBool::new(cancelled),
                        &progress,
                        &HoldProgress::default(),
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
}
