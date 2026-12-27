// SPDX-License-Identifier: GPL-3.0-or-later
//! One attempt on the loaded keyboard, always with a fresh physical hold.
//! The application supplies no manual target, raw image, defaults or rollback.
use crate::ak820::ImageContract;
use crate::ak820_backup_capture::CapturedBackup;
use crate::ak820_installer::{CheckedLocalPackage, PreparedImageBytes, SnapshotKind};
use crate::ak820_loader::{self as loader, Command, PayloadReports};
use crate::ak820_release::ReleaseAdmission;
use crate::ak820_settings_backup::{sha256, BackupResult};
use crate::ak820_update::HoldExit;
use crate::app::ak820_profile::ProfileId;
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

fn confirmation(images: &PreparedImageBytes, release: &ReleaseAdmission) -> String {
    sha256(
        format!(
            "ak820-update-2|{}|{}|{}|{}|{}|preserve|fresh-hold",
            release.version(),
            release.metadata_sha256(),
            sha256(images.source()),
            sha256(images.payload()),
            sha256(images.expected())
        )
        .as_bytes(),
    )
}

impl PreparedInstallation {
    /// This path supports only a reviewed, byte-preserving update from the
    /// active build. Any migration or fallback would need a separate policy.
    pub(crate) fn prepare(
        capture: &CapturedBackup,
        release: &ReleaseAdmission,
    ) -> BackupResult<Self> {
        if !crate::ak820_release::transition_allowed(capture.image(), release.image())
            || capture.profile() != ProfileId::Main
        {
            return Err("No approved transition from the captured image".into());
        }
        let source = capture
            .files()
            .get("before-full-rom.bin")
            .ok_or("Missing source snapshot")?;
        if crate::ak820_installer::classify_snapshot(source)?
            != SnapshotKind::Project(capture.image())
        {
            return Err("Captured image differs from the verified source".into());
        }
        crate::ak820_backup_files::validate_captured(capture)?;
        let nvm = capture.nvm();
        if source.get(0xc700..0xef00) != Some(nvm) {
            return Err("Captured settings differ from the source snapshot".into());
        }
        crate::ak820_current::decode_settings(&nvm[0x6a8..0x6c0])?;
        let payload =
            crate::ak820_release::bundled_payload_from_project(release, source, Some(nvm))?;
        let package = CheckedLocalPackage::prepare_with_optional_recovery(
            ProfileId::Main,
            &payload,
            source,
            None,
            release.image(),
        )?;
        let images = PreparedImageBytes::Firmware(Box::new(package));
        let target = CapturedBackup::from_rom(ProfileId::Main, images.expected().to_vec(), false)?;
        if target.image() != release.image() || target.nvm() != nvm {
            return Err("The prepared image does not preserve the checked settings".into());
        }
        Ok(Self {
            confirmation: confirmation(&images, release),
            images,
        })
    }
    pub(crate) fn validate(
        &self,
        source: ImageContract,
        release: &ReleaseAdmission,
    ) -> BackupResult<()> {
        if !crate::ak820_release::transition_allowed(source, release.image())
            || crate::ak820_installer::classify_snapshot(self.images.source())?
                != SnapshotKind::Project(source)
            || self.confirmation != confirmation(&self.images, release)
        {
            return Err("Update inputs or release changed".into());
        }
        release.validate_payload(ProfileId::Main, self.images.payload())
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
    fn read_rom(&mut self) -> BackupResult<Vec<u8>>;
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
    pub(crate) error: Option<String>,
}

pub(super) fn execute(
    io: &mut impl InstallTransport,
    plan: &PreparedInstallation,
    source: ImageContract,
    release: &ReleaseAdmission,
    cancel: &AtomicBool,
    progress: &AtomicU32,
    save_safety: impl FnOnce(&[u8]) -> BackupResult<()>,
) -> InstallationResult {
    if let Err(error) = plan.validate(source, release) {
        return InstallationResult {
            firmware: InstallFirmwareOutcome::NotAttempted,
            hold_failed: false,
            error: Some(error),
        };
    }
    transfer(io, plan, cancel, progress, save_safety)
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
    let stage = |from, to| -> BackupResult<()> {
        if cancel.load(Ordering::Acquire)
            || progress
                .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return Err("Update cancelled before the loader transition".into());
        }
        Ok(())
    };
    let result = (|| -> BackupResult<()> {
        stage(0, 1)?;
        if io.read_rom()? != plan.images.source() {
            return Err("The keyboard changed before confirmation".into());
        }
        stage(1, 5)?;
        save_safety(plan.images.source())?;
        stage(5, 10)?;
        match io.fresh_hold(cancel) {
            Ok(HoldExit::Confirmed) => {}
            Ok(HoldExit::Cancelled) => {
                return Err("Installation cancelled during confirmation".into())
            }
            Ok(HoldExit::Expired) => return Err("Fresh physical hold timed out".into()),
            Err(error) => {
                hold_failed = true;
                return Err(error);
            }
        }
        stage(10, 15)?;
        if io.read_rom()? != plan.images.source() {
            return Err("The keyboard changed during confirmation".into());
        }
        stage(15, HANDOFF)?;
        io.transition()?;
        io.loader_command(Command::Identity, 0)?;
        outcome = InstallFirmwareOutcome::Unknown;
        io.loader_command(Command::Erase, 0)?;
        io.loader_command(Command::Begin, 0)?;
        for (index, block) in PayloadReports::new(plan.images.payload())?.enumerate() {
            io.loader_block(&block)?;
            progress.store(25 + ((index + 1) * 60 / 799) as u32, Ordering::Release);
        }
        io.loader_command(Command::Checksum, loader::checksum(plan.images.payload()))?;
        io.loader_command(Command::Restart, 0)?;
        io.reconnect()?;
        progress.store(90, Ordering::Release);
        plan.images.verify_full_readback(&io.read_rom()?)?;
        outcome = InstallFirmwareOutcome::Verified;
        progress.store(100, Ordering::Release);
        Ok(())
    })();

    InstallationResult {
        firmware: outcome,
        hold_failed,
        error: result.err(),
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
        fn read_rom(&mut self) -> BackupResult<Vec<u8>> {
            self.hit("read-rom")?;
            Ok(if self.calls.iter().any(|s| s == "reconnect") {
                self.after.clone()
            } else {
                self.rom.clone()
            })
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
            rom: p.images.source().to_vec(),
            after: p.images.expected().to_vec(),
        }
    }
    #[test]
    fn only_a_reviewed_transition_can_prepare_an_update() {
        use ImageContract::*;
        for source in crate::app::ak820_profile::profiles() {
            let from = source.profile;
            for source in [
                Alpha3,
                Beta2(from),
                Beta3(from),
                Beta4(from),
                Beta5(from),
                Beta6,
            ] {
                assert!(ReleaseAdmission::update(source).is_err());
                for target in crate::app::ak820_profile::profiles() {
                    let to = target.profile;
                    for target in [Alpha3, Beta2(to), Beta3(to), Beta4(to), Beta5(to), Beta6] {
                        assert!(!crate::ak820_release::transition_allowed(source, target));
                    }
                }
            }
        }
        let historic = ReleaseAdmission::beta4_1(ProfileId::Main, true).unwrap();
        assert!(
            PreparedInstallation::prepare(&CapturedBackup::untrusted_ui_fixture(), &historic)
                .is_err()
        );
        let plan = fixture();
        let mut io = fake(&plan);
        let result = execute(
            &mut io,
            &plan,
            Beta6,
            &historic,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
            |_| panic!("safety"),
        );
        assert_eq!(result.firmware, InstallFirmwareOutcome::NotAttempted);
        assert!(io.calls.is_empty());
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
        for offset in [0, 0x27c0, APP_START, 0xc700, APP_END, 65535, 65536] {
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
