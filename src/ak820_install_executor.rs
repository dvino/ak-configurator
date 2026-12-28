// SPDX-License-Identifier: GPL-3.0-or-later
//! One attempt on the loaded keyboard, always with a fresh physical hold.
//! No target path, raw image or settings policy can be supplied by a client.
use crate::ak820_installer::PreparedImageBytes;
use crate::ak820_loader::{self as loader, Command, PayloadReports};
use crate::ak820_settings_backup::{sha256, BackupResult};
use crate::ak820_update::{HoldExit, Inputs, Offer, Source};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Retained for validating personal archive manifests. Never an install input.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoveryProvenance {
    format: String,
    recovery_sha256: String,
    owner_binding: String,
}

pub(crate) struct PreparedInstallation {
    images: PreparedImageBytes,
    confirmation: String,
}

fn confirmation(images: &PreparedImageBytes, release: &Offer) -> String {
    sha256(
        format!(
            "ak820-update-3|{}|{}|{}|{}|fresh-hold",
            release.id(),
            sha256(images.source()),
            sha256(images.payload()),
            sha256(images.expected())
        )
        .as_bytes(),
    )
}

impl PreparedInstallation {
    pub(crate) fn prepare(source: Vec<u8>, inputs: &Inputs, release: &Offer) -> BackupResult<Self> {
        let images = release.prepare_bytes(source, inputs)?;
        release.validate_images(&images)?;
        PayloadReports::new(images.payload())?;
        Ok(Self {
            confirmation: confirmation(&images, release),
            images,
        })
    }
    pub(crate) fn validate(&self, source: &Source, release: &Offer) -> BackupResult<()> {
        if source != &release.source || self.confirmation != confirmation(&self.images, release) {
            return Err("Update inputs or release changed".into());
        }
        release.validate_images(&self.images)
    }
    pub(crate) fn confirmation(&self) -> &str {
        &self.confirmation
    }
    pub(crate) fn payload(&self) -> &[u8] {
        self.images.payload()
    }
    pub(crate) fn verify_readback(&self, bytes: &[u8]) -> BackupResult<()> {
        self.images.verify_full_readback(bytes)
    }
    pub(crate) fn source_matches(&self, source: &[u8]) -> bool {
        self.images.source() == source
    }
}

/// A cancellation and handoff to the loader must never both succeed. Reserve
/// the handoff with a compare-and-swap before sending any transition packet.
const CANCELLED: u32 = u32::MAX;
pub(crate) const HANDOFF: u32 = 20;
pub(crate) fn request_cancel(progress: &AtomicU32, cancel: &AtomicBool) -> bool {
    if progress
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |p| {
            (p < HANDOFF).then_some(CANCELLED)
        })
        .is_err()
    {
        return false;
    }
    cancel.store(true, Ordering::Release);
    true
}
pub(crate) fn cancelling(progress: u32) -> bool {
    progress == CANCELLED
}

/// IO is deliberately unavailable to simulation events and generic HID requests.
pub(super) trait InstallTransport {
    /// None means the owner stopped between successful reads, before handoff.
    /// A transport error never permits an extra command, even when cancelled.
    fn read_rom(&mut self) -> BackupResult<Option<Vec<u8>>>;
    fn end_confirmation(&mut self) -> BackupResult<()>;
    fn bind(&mut self, plan: &PreparedInstallation) -> BackupResult<()>;
    fn fresh_hold(&mut self, cancel: &AtomicBool) -> BackupResult<HoldExit>;
    fn transition(&mut self) -> BackupResult<()>;
    fn loader_command(&mut self, command: Command, checksum: u32) -> BackupResult<()>;
    fn loader_block(&mut self, report: &[u8; 65]) -> BackupResult<()>;
    fn reconnect(&mut self) -> BackupResult<()>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InstallFirmwareOutcome {
    NotAttempted,
    Unknown,
    Verified,
}
#[derive(Clone, Debug)]
pub(crate) struct InstallationResult {
    pub(crate) firmware: InstallFirmwareOutcome,
    pub(crate) hold_failed: bool,
    pub(crate) cancelled: bool,
    pub(crate) expired: bool,
    pub(crate) error: Option<String>,
}

pub(super) fn execute(
    io: &mut impl InstallTransport,
    plan: &PreparedInstallation,
    source: &Source,
    release: &Offer,
    cancel: &AtomicBool,
    progress: &AtomicU32,
    save_safety: impl FnOnce(&[u8]) -> BackupResult<()>,
) -> InstallationResult {
    if let Err(error) = plan.validate(source, release) {
        return InstallationResult {
            firmware: InstallFirmwareOutcome::NotAttempted,
            hold_failed: false,
            cancelled: false,
            expired: false,
            error: Some(error),
        };
    }
    transfer(io, plan, cancel, progress, save_safety)
}

pub(super) fn expired() -> bool {
    #[cfg(feature = "mcp")]
    return crate::mcp::boundary::request_expired();
    #[cfg(not(feature = "mcp"))]
    false
}

enum Stop {
    Cancelled,
    Expired,
    Failed(String),
}
impl From<String> for Stop {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

fn transfer(
    io: &mut impl InstallTransport,
    plan: &PreparedInstallation,
    cancel: &AtomicBool,
    progress: &AtomicU32,
    save_safety: impl FnOnce(&[u8]) -> BackupResult<()>,
) -> InstallationResult {
    let mut outcome = InstallFirmwareOutcome::NotAttempted;
    let mut hold_failed = false;
    let mut confirmed = false;
    let stage = |from, to| -> Result<(), Stop> {
        if expired() {
            return Err(Stop::Expired);
        }
        if cancel.load(Ordering::Acquire)
            || progress
                .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err(Stop::Cancelled);
        }
        Ok(())
    };
    let mut result = (|| -> Result<(), Stop> {
        stage(0, 1)?;
        // A cooperative stop is distinct from any failed exchange.
        if io.read_rom()?.ok_or_else(|| {
            if expired() {
                Stop::Expired
            } else {
                Stop::Cancelled
            }
        })? != plan.images.source()
        {
            return Err(Stop::Failed(
                "The keyboard changed before confirmation".into(),
            ));
        }
        io.bind(plan)?;
        stage(1, 5)?;
        save_safety(plan.images.source())?;
        stage(5, 10)?;
        match io.fresh_hold(cancel) {
            Ok(HoldExit::Confirmed) => confirmed = true,
            Ok(HoldExit::Cancelled) => return Err(Stop::Cancelled),
            Ok(HoldExit::Expired) => return Err(Stop::Expired),
            Err(error) => {
                hold_failed = true;
                return Err(Stop::Failed(error));
            }
        }
        stage(10, 15)?;
        if io.read_rom()?.ok_or_else(|| {
            if expired() {
                Stop::Expired
            } else {
                Stop::Cancelled
            }
        })? != plan.images.source()
        {
            return Err(Stop::Failed(
                "The keyboard changed during confirmation".into(),
            ));
        }
        stage(15, HANDOFF)?;
        confirmed = false;
        io.transition()?;
        io.loader_command(Command::Identity, 0)?;
        outcome = InstallFirmwareOutcome::Unknown;
        io.loader_command(Command::Erase, 0)?;
        io.loader_command(Command::Begin, 0)?;
        for (index, block) in PayloadReports::new(plan.images.payload())?.enumerate() {
            io.loader_block(&block)?;
            progress.store(
                25 + ((index + 1) * 60 / loader::BLOCK_COUNT) as u32,
                Ordering::Release,
            );
        }
        io.loader_command(Command::Checksum, loader::checksum(plan.images.payload()))?;
        io.loader_command(Command::Restart, 0)?;
        io.reconnect()?;
        progress.store(90, Ordering::Release);
        let readback = io
            .read_rom()?
            .ok_or_else(|| Stop::Failed("Missing final readback".into()))?;
        plan.verify_readback(&readback)?;
        outcome = InstallFirmwareOutcome::Verified;
        progress.store(100, Ordering::Release);
        Ok(())
    })();

    if confirmed && matches!(result, Err(Stop::Cancelled | Stop::Expired)) {
        if let Err(error) = io.end_confirmation() {
            hold_failed = true;
            result = Err(Stop::Failed(error));
        }
    }
    InstallationResult {
        firmware: outcome,
        hold_failed,
        cancelled: matches!(result, Err(Stop::Cancelled)),
        expired: matches!(result, Err(Stop::Expired)),
        error: result.err().map(|reason| match reason {
            Stop::Cancelled => "Update cancelled before the loader transition".into(),
            Stop::Expired => "Update timed out before the loader transition".into(),
            Stop::Failed(error) => error,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820_image_pack::{APP_END, APP_START};
    struct Fake {
        calls: Vec<String>,
        fail: Option<usize>,
        cancel_in_hold: bool,
        cancel_after_hold: bool,
        cancel_in_read: bool,
        rom: Vec<u8>,
        after: Vec<u8>,
    }
    impl Fake {
        fn hit(&mut self, name: &str) -> BackupResult<()> {
            self.calls.push(name.into());
            if self.fail == Some(self.calls.len()) {
                Err("injected transport fault".into())
            } else {
                Ok(())
            }
        }
    }
    impl InstallTransport for Fake {
        fn bind(&mut self, _: &PreparedInstallation) -> BackupResult<()> {
            Ok(())
        }
        fn end_confirmation(&mut self) -> BackupResult<()> {
            self.hit("end-hold")
        }
        fn read_rom(&mut self) -> BackupResult<Option<Vec<u8>>> {
            self.hit("read-rom")?;
            if self.cancel_in_read && self.calls.len() == 3 {
                return Ok(None);
            }
            Ok(Some(if self.calls.iter().any(|s| s == "reconnect") {
                self.after.clone()
            } else {
                self.rom.clone()
            }))
        }
        fn fresh_hold(&mut self, cancel: &AtomicBool) -> BackupResult<HoldExit> {
            self.hit("fresh-hold")?;
            if self.cancel_in_hold {
                cancel.store(true, Ordering::Release);
                return crate::ak820_update::wait_for_hold(
                    cancel,
                    || panic!("polled after cancellation"),
                    || self.hit("end-hold"),
                );
            }
            if self.cancel_after_hold {
                cancel.store(true, Ordering::Release);
            }
            Ok(HoldExit::Confirmed)
        }
        fn transition(&mut self) -> BackupResult<()> {
            self.hit("transition")
        }
        fn loader_command(&mut self, c: Command, _: u32) -> BackupResult<()> {
            self.hit(&format!("{c:?}"))
        }
        fn loader_block(&mut self, _: &[u8; 65]) -> BackupResult<()> {
            self.hit("block")
        }
        fn reconnect(&mut self) -> BackupResult<()> {
            self.hit("reconnect")
        }
    }
    fn fixture() -> PreparedInstallation {
        // Private engine-only fixture: cannot create a real native transport.
        let source = vec![0; 65536];
        let payload = vec![1; APP_END - APP_START];
        let mut expected = source.clone();
        expected[APP_START..APP_END].copy_from_slice(&payload);
        PreparedInstallation {
            images: PreparedImageBytes::Raw {
                source,
                payload,
                expected,
            },
            confirmation: "synthetic".into(),
        }
    }
    fn fake(p: &PreparedInstallation) -> Fake {
        Fake {
            calls: vec![],
            fail: None,
            cancel_in_hold: false,
            cancel_after_hold: false,
            cancel_in_read: false,
            rom: p.images.source().to_vec(),
            after: p.images.expected().to_vec(),
        }
    }
    #[test]
    fn unbound_inputs_cannot_reach_the_transport() {
        let p = fixture();
        let mut io = fake(&p);
        let source =
            Source::pinned("cd11665942abb5dc01b3bdce0c73b1520c6e106a9cb8d754b891b12171e4f784")
                .unwrap();
        let offer = crate::ak820_update::test_bundled(&source);
        for from in [&source, &Source::current()] {
            let result = execute(
                &mut io,
                &p,
                from,
                &offer,
                &AtomicBool::new(false),
                &AtomicU32::new(0),
                |_| panic!("safety"),
            );
            assert_eq!(result.firmware, InstallFirmwareOutcome::NotAttempted);
            assert!(io.calls.is_empty());
        }
    }
    #[test]
    fn fresh_hold_is_mandatory_even_after_a_successful_safety_copy() {
        let p = fixture();
        let mut io = fake(&p);
        io.fail = Some(2);
        let mut saved = false;
        let result = transfer(
            &mut io,
            &p,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
            |rom| {
                assert_eq!(rom, p.images.source());
                saved = true;
                Ok(())
            },
        );
        assert!(saved);
        assert_eq!(result.firmware, InstallFirmwareOutcome::NotAttempted);
        assert_eq!(io.calls, ["read-rom", "fresh-hold"]);
    }

    #[test]
    fn cancelled_hold_cannot_transition_or_hide_a_failed_lock() {
        let p = fixture();
        for failed in [false, true] {
            let mut io = fake(&p);
            io.cancel_in_hold = true;
            io.fail = failed.then_some(3);
            let cancel = AtomicBool::new(false);
            let result = transfer(&mut io, &p, &cancel, &AtomicU32::new(0), |_| Ok(()));
            assert!(cancel.load(Ordering::Acquire));
            assert_eq!(result.hold_failed, failed);
            assert_eq!(result.firmware, InstallFirmwareOutcome::NotAttempted);
            assert_eq!(io.calls, ["read-rom", "fresh-hold", "end-hold"]);
        }
    }

    #[test]
    fn cancel_after_confirmation_ends_the_hold_once_but_a_fault_is_terminal() {
        let p = fixture();
        for in_read in [false, true] {
            for fail_lock in [false, true] {
                let mut io = fake(&p);
                io.cancel_after_hold = !in_read;
                io.cancel_in_read = in_read;
                io.fail = fail_lock.then_some(if in_read { 4 } else { 3 });
                let result = transfer(
                    &mut io,
                    &p,
                    &AtomicBool::new(false),
                    &AtomicU32::new(0),
                    |_| Ok(()),
                );
                assert_eq!(result.hold_failed, fail_lock);
                assert_eq!(result.cancelled, !fail_lock);
                assert_eq!(result.firmware, InstallFirmwareOutcome::NotAttempted);
                assert_eq!(io.calls.last().unwrap(), "end-hold");
                assert_eq!(io.calls.len(), if in_read { 4 } else { 3 });
            }
        }
        let mut io = fake(&p);
        io.fail = Some(3);
        io.cancel_in_read = true;
        let result = transfer(
            &mut io,
            &p,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
            |_| Ok(()),
        );
        assert!(!result.cancelled);
        assert!(result.error.is_some());
        assert_eq!(io.calls, ["read-rom", "fresh-hold", "read-rom"]);
    }

    #[test]
    fn cancellation_and_handoff_are_mutually_exclusive() {
        for p in [0, 1, 5, 10, 15, HANDOFF, 24, 90, 100] {
            let progress = AtomicU32::new(p);
            let cancel = AtomicBool::new(false);
            assert_eq!(request_cancel(&progress, &cancel), p < HANDOFF);
            assert_eq!(cancel.load(Ordering::Acquire), p < HANDOFF);
            assert!(!request_cancel(&progress, &cancel));
            assert_eq!(
                progress.load(Ordering::Acquire),
                if p < HANDOFF { CANCELLED } else { p }
            );
        }
        let p = fixture();
        let mut io = fake(&p);
        let progress = AtomicU32::new(0);
        let cancel = AtomicBool::new(false);
        let result = transfer(&mut io, &p, &cancel, &progress, |_| {
            assert!(request_cancel(&progress, &cancel));
            Ok(())
        });
        assert_eq!(result.firmware, InstallFirmwareOutcome::NotAttempted);
        assert_eq!(io.calls, ["read-rom"]);
    }

    #[test]
    fn successful_order_and_every_fault_stop_without_replay() {
        let p = fixture();
        let mut io = fake(&p);
        let progress = AtomicU32::new(0);
        let cancel = AtomicBool::new(false);
        let result = transfer(&mut io, &p, &cancel, &progress, |rom| {
            assert_eq!(rom, p.images.source());
            Ok(())
        });
        assert_eq!(result.firmware, InstallFirmwareOutcome::Verified);
        assert!(result.error.is_none());
        assert_eq!(
            &io.calls[..7],
            &[
                "read-rom",
                "fresh-hold",
                "read-rom",
                "transition",
                "Identity",
                "Erase",
                "Begin"
            ]
        );
        assert_eq!(
            io.calls.iter().filter(|s| s.as_str() == "block").count(),
            799
        );
        assert_eq!(
            &io.calls[806..],
            &["Checksum", "Restart", "reconnect", "read-rom"]
        );
        for fault in 1..=io.calls.len() {
            let mut bad = fake(&p);
            bad.fail = Some(fault);
            let result = transfer(&mut bad, &p, &cancel, &AtomicU32::new(0), |_| Ok(()));
            assert!(result.error.is_some(), "fault {fault}");
            assert_ne!(result.firmware, InstallFirmwareOutcome::Verified);
            assert_eq!(
                bad.calls.len(),
                fault,
                "no continuation or retry at fault {fault}"
            );
        }
    }
    #[test]
    fn safety_failure_confirmation_cancel_and_changed_source_precede_transition() {
        let p = fixture();
        for case in 1..4 {
            let mut io = fake(&p);
            if case == 3 {
                io.rom[0] ^= 1;
            }
            let result = transfer(
                &mut io,
                &p,
                &AtomicBool::new(case == 1),
                &AtomicU32::new(0),
                |_| {
                    if case == 2 {
                        Err("save failed".into())
                    } else {
                        Ok(())
                    }
                },
            );
            assert!(result.error.is_some());
            assert_eq!(result.firmware, InstallFirmwareOutcome::NotAttempted);
            assert!(!io.calls.iter().any(|s| s == "transition"));
        }
    }
    #[test]
    fn complete_readback_checks_protected_bytes_and_short_read() {
        let p = fixture();
        for offset in [
            0, 0x27c0, APP_START, 0xc700, 0xd6ff, 0xd700, APP_END, 65535, 65536,
        ] {
            let mut io = fake(&p);
            if offset == 65536 {
                io.after.pop();
            } else {
                io.after[offset] ^= 1;
            }
            let result = transfer(
                &mut io,
                &p,
                &AtomicBool::new(false),
                &AtomicU32::new(0),
                |_| Ok(()),
            );
            assert_eq!(result.firmware, InstallFirmwareOutcome::Unknown);
            assert!(result.error.is_some());
            assert_eq!(io.calls.last().unwrap(), "read-rom");
        }
    }
}
