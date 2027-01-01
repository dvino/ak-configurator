//! Guarded restore or factory defaults on the HID owner. No retries or rollback.
use super::*;
use crate::ak820_backup_capture::CapturedBackup;
use crate::ak820_restore_plan::{ReadExpectation, RestorePlan, RestoreStep};
use std::sync::atomic::AtomicU32;

fn number(a: &serde_json::Value, i: usize) -> Result<u16> {
    a[i].as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .context("Invalid restore operand")
}
fn byte(a: &serde_json::Value, i: usize) -> Result<u8> {
    u8::try_from(number(a, i)?).context("Restore byte exceeds range")
}
fn data(a: &serde_json::Value) -> Result<Vec<u8>> {
    a.as_array()
        .context("Missing restore bytes")?
        .iter()
        .map(|v| {
            v.as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .context("Invalid restore byte")
        })
        .collect()
}
/// Compile the whole immutable plan before any unlock or setter. No arbitrary
/// requests are accepted, and the existing image whitelist checks every packet.
fn compile(step: &RestoreStep, image: ImageContract) -> Result<[u8; MSG_LEN]> {
    let a = step.arguments();
    let mut p = [0; MSG_LEN];
    let request = match step.command() {
        // Only a sealed factory operation may issue either reset. In
        // particular neither opcode is in the ordinary editor allowlist.
        op @ ("reset_keymap" | "reset_macros") => {
            ensure!(
                image == ImageContract::CurrentMain && a.as_array().is_some_and(Vec::is_empty),
                "Invalid factory command"
            );
            p[0] = if op == "reset_keymap" { 0x06 } else { 0x10 };
            return Ok(p);
        }
        "set_key" => {
            let value = number(a, 3)?.to_be_bytes();
            vec![5, byte(a, 0)?, byte(a, 1)?, byte(a, 2)?, value[0], value[1]]
        }
        "set_encoder" => {
            let value = number(a, 2)?.to_be_bytes();
            vec![0xfe, 4, byte(a, 0)?, 0, byte(a, 1)?, value[0], value[1]]
        }
        "set_layout_options" => vec![3, 2, 0, 0, 0, byte(a, 0)?],
        "upload_macro_chunk" => {
            let offset = number(a, 0)?.to_be_bytes();
            let bytes = data(&a[1])?;
            ensure!(
                (1..=28).contains(&bytes.len()),
                "Invalid macro restore chunk"
            );
            let mut r = vec![15, offset[0], offset[1], bytes.len() as u8];
            r.extend(bytes);
            r
        }
        "set_rgb_mode" => {
            let mut r = vec![7, 0x41];
            r.extend(data(a)?);
            ensure!(r.len() == 8, "Invalid RGB restore mode");
            r
        }
        "save_rgb" => vec![9],
        "set_combo" | "set_extension" => {
            let (op, index, bytes) = if step.command() == "set_combo" {
                (4, byte(a, 0)?, data(&a[1])?)
            } else {
                let op = match a[0].as_str() {
                    Some("tap_dance") => 2,
                    Some("key_overrides") => 6,
                    Some("alt_repeat_keys") => 8,
                    _ => bail!("Unknown extension restore"),
                };
                (op, byte(a, 1)?, data(&a[2])?)
            };
            ensure!(
                bytes.len() == if op == 8 { 6 } else { 10 },
                "Invalid restore record width"
            );
            let mut r = vec![0xfe, 13, op, index];
            r.extend(bytes);
            r
        }
        "set_setting" => image
            .setting_set(number(a, 0)?, number(a, 1)?)
            .context("Invalid AK820 setting")?
            .to_vec(),
        _ => bail!("Restore command has no reviewed executor"),
    };
    ensure!(request.len() <= MSG_LEN, "Restore packet too long");
    p[..request.len()].copy_from_slice(&request);
    ensure!(allowed_request(&p, Some(image))?, "Restore is not a setter");
    Ok(p)
}
fn unlocked(reply: &[u8; MSG_LEN]) -> Result<()> {
    validate_unlock_reply(5, reply)?;
    ensure!(
        reply[0] == 1 && reply[1] == 0,
        "Fresh AK820 physical unlock is not ready"
    );
    Ok(())
}

fn read_nvm(send: &impl Fn(&[u8]) -> Result<[u8; MSG_LEN]>) -> Result<Vec<u8>> {
    read_range(
        send,
        crate::ak820_storage::START,
        crate::ak820_storage::SIZE,
    )
}
fn read_chunk(
    send: &impl Fn(&[u8]) -> Result<[u8; MSG_LEN]>,
    at: usize,
    count: usize,
) -> Result<[u8; MSG_LEN]> {
    ensure!(
        count <= 27 && at.checked_add(count).is_some_and(|end| end <= 65536),
        "Invalid restore range"
    );
    let request = [0xfd, 0, (at >> 8) as u8, at as u8, count as u8];
    let reply = send(&request)?;
    ensure!(reply[..5] == request, "Restore ROM address differs");
    Ok(reply)
}

fn verify_nvm(
    send: &impl Fn(&[u8]) -> Result<[u8; MSG_LEN]>,
    expected: &[u8],
    message: &'static str,
) -> Result<()> {
    ensure!(
        expected.len() == crate::ak820_storage::SIZE,
        "Invalid NVM length"
    );
    for (index, chunk) in expected.chunks(27).enumerate() {
        let reply = read_chunk(send, crate::ak820_storage::START + index * 27, chunk.len())?;
        ensure!(&reply[5..5 + chunk.len()] == chunk, message);
    }
    Ok(())
}

fn read_range(
    send: &impl Fn(&[u8]) -> Result<[u8; MSG_LEN]>,
    start: usize,
    length: usize,
) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(length);
    while bytes.len() < length {
        let at = start + bytes.len();
        let count = (length - bytes.len()).min(27);
        let reply = read_chunk(send, at, count)?;
        bytes.extend_from_slice(&reply[5..5 + count]);
    }
    Ok(bytes)
}
fn macro_getter(expected: &[u8], send: &impl Fn(&[u8]) -> Result<[u8; MSG_LEN]>) -> Result<()> {
    ensure!(
        expected.len() == crate::ak820_storage::MACRO_BYTES,
        "Invalid planned macro getter length"
    );
    for offset in (0..crate::ak820_storage::MACRO_BYTES).step_by(28) {
        let count = (crate::ak820_storage::MACRO_BYTES - offset).min(28);
        let request = [0x0e, (offset >> 8) as u8, offset as u8, count as u8];
        let reply = send(&request)?;
        ensure!(
            reply[..4] == request && reply[4..4 + count] == expected[offset..offset + count],
            "Published macro getter differs; restore stopped"
        );
    }
    Ok(())
}
// Each boundary is fallible. A caller must never replay a failed invocation.
fn checked_step(
    packet: &[u8; MSG_LEN],
    expected: &[u8],
    send: &impl Fn(&[u8]) -> Result<[u8; MSG_LEN]>,
    verify: impl FnOnce(&[u8; MSG_LEN]) -> Result<()>,
) -> Result<()> {
    unlocked(&send(&[0xfe, 5])?)?;
    let check_storage = || -> Result<()> {
        let reply = send(&[0xfd, 1])?;
        storage_ready(&reply)?;
        ensure!(reply[17] == 1, "The keyboard is locked");
        Ok(())
    };
    check_storage()?;
    let reply = send(packet)?;
    verify(&reply)?;
    check_storage()?;
    verify_nvm(
        send,
        expected,
        "Restore full NVM readback differs; stopped without retry or rollback",
    )
}

/// An interrupted upload cannot be represented as a settings archive.
/// The raw copy must be verified and saved before the single macro reset.
enum Before<'a> {
    Validated(&'a CapturedBackup),
    Interrupted,
}

fn interrupted_snapshot(
    plan: &RestorePlan,
    send: &impl Fn(&[u8]) -> Result<[u8; MSG_LEN]>,
) -> Result<Vec<u8>> {
    let initial = send(&[0xfd, 1])?;
    storage_ready(&initial)?;
    let rom = read_range(send, 0, 65536)?;
    let image = ImageContract::CurrentMain;
    crate::ak820_settings_model::validate_rom_envelope(
        &rom,
        plan.before_nvm(),
        plan.target(),
        image,
    )
    .map_err(anyhow::Error::msg)?;
    let verified = crate::ak820_restore_plan::plan_interrupted_macros(
        plan.target(),
        &rom[crate::ak820_storage::RANGE],
    )
    .map_err(anyhow::Error::msg)?;
    ensure!(
        verified.steps() == plan.steps()
            && verified.expected_nvm() == plan.expected_nvm()
            && plan.steps().len() == 1
            && plan.steps()[0].command() == "reset_macros",
        "Interrupted macro state changed",
    );
    // No macros are published after an interrupted upload. All other
    // exposed values must still agree with the original storage bytes.
    macro_getter(&[0; crate::ak820_storage::MACRO_BYTES], send)?;
    capture_reconcile_getters(
        crate::app::ak820_profile::ProfileId::Main,
        image,
        plan.expected_nvm(),
        plan.final_getters(),
        &mut |p| send(p),
    )?;
    let status = send(&[0xfd, 1])?;
    storage_ready(&status)?;
    ensure!(
        status == initial,
        "Storage changed during interrupted upload capture"
    );
    Ok(rom)
}

impl HidDevice {
    /// Probe after exact identification and a clean storage status. The
    /// interrupted state has no editor or normal settings-write permission.
    pub(crate) fn ak820_probe_interrupted_macros(&self) -> Result<bool> {
        if !self
            .ak820_update_source()
            .as_ref()
            .is_some_and(crate::ak820_current::desktop_vial)
        {
            return Ok(false);
        }
        let meta = self.ak820_read_rom(crate::ak820_storage::START + 0x7f0, 3)?;
        if meta[0] == 0 {
            return Ok(false);
        }
        ensure!(meta[0] == 1, "Unknown macro status");
        self.ak820_storage_check()?;
        let nvm = self.ak820_read_rom(crate::ak820_storage::START, crate::ak820_storage::SIZE)?;
        ensure!(
            nvm[0x7f0..0x7f3] == meta,
            "Macro status changed while reading"
        );
        let plan = crate::ak820_restore_plan::plan_interrupted_macros(
            &capture_identity(ImageContract::CurrentMain)?,
            &nvm,
        )
        .map_err(anyhow::Error::msg)?;
        self.ak820_storage_check()?;
        let mut state = self
            .ak820
            .as_ref()
            .context("Not an AK820 session")?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ensure!(
            !state.loaded
                && state.failure.is_none()
                && state.permits_settings()
                && state.rgb_released()
                && state.interrupted_macros.is_none(),
            "Invalid owner for interrupted upload"
        );
        state.interrupted_macros = Some(std::sync::Arc::new(plan));
        Ok(true)
    }

    pub(crate) fn ak820_interrupted_macros(&self) -> Option<std::sync::Arc<RestorePlan>> {
        let state = self
            .ak820
            .as_ref()?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.loaded || state.failure.is_some() || !state.permits_settings() {
            return None;
        }
        state.interrupted_macros.clone()
    }

    pub(crate) fn ak820_clear_interrupted_macros(
        &self,
        plan: &RestorePlan,
        cancel: &AtomicBool,
        progress: &AtomicU32,
        hold: &crate::ak820_update::HoldProgress,
        save_snapshot: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<CapturedBackup> {
        self.execute_maintenance(
            plan,
            Before::Interrupted,
            cancel,
            progress,
            hold,
            || Ok(()),
            save_snapshot,
        )
    }

    /// The callbacks run on the operation worker. Source revalidation must reopen
    /// the pinned archive and compare its digest, identity and bytes. Safety save
    /// must publish, sync and reread the complete supplied capture before success.
    /// Neither callback may issue HID traffic. Progress: 0 capture, 10 safety save,
    /// 20 fresh Esc + left Ctrl hold, 30..90 setters, 95 final verification, 100 done.
    /// The caller cancels on UI/session generation changes. A failed operation
    /// leaves already acknowledged changes in place and poisons editing.
    pub(crate) fn ak820_restore_backup(
        &self,
        plan: &RestorePlan,
        cancel: &AtomicBool,
        progress: &AtomicU32,
        hold: &crate::ak820_update::HoldProgress,
        revalidate_source: impl FnOnce() -> Result<()>,
        save_safety: impl FnOnce(&CapturedBackup) -> Result<()>,
    ) -> Result<CapturedBackup> {
        ensure!(
            self.read_only.is_none(),
            "Settings restore is unavailable in a read-only HID session"
        );
        progress.store(0, Ordering::Release);
        capture_check_cancel(cancel)?;
        ensure!(
            self.ak820_saved_writes_allowed()
                && self
                    .ak820_image()
                    .is_some_and(ImageContract::backup_authorized),
            "No approved restore for this image"
        );
        let scratch_progress = AtomicU32::new(0);
        let captured = self.ak820_capture_backup(cancel, &scratch_progress)?;
        ensure!(
            captured.identity() == plan.target()
                && captured.nvm() == plan.before_nvm()
                && (captured.rgb_matches_saved() || plan.applies_rgb()),
            "Target changed since restore preview; compare again"
        );
        self.execute_maintenance(
            plan,
            Before::Validated(&captured),
            cancel,
            progress,
            hold,
            revalidate_source,
            |_| save_safety(&captured),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_maintenance(
        &self,
        plan: &RestorePlan,
        before: Before<'_>,
        cancel: &AtomicBool,
        progress: &AtomicU32,
        hold: &crate::ak820_update::HoldProgress,
        revalidate_source: impl FnOnce() -> Result<()>,
        save_safety: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<CapturedBackup> {
        ensure!(self.read_only.is_none(), "Read-only HID owner");
        capture_check_cancel(cancel)?;
        let mut state = self
            .ak820
            .as_ref()
            .context("Not AK820")?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let owner_matches = match before {
            Before::Validated(_) => state.loaded && state.interrupted_macros.is_none(),
            Before::Interrupted => {
                !state.loaded
                    && state
                        .interrupted_macros
                        .as_deref()
                        .is_some_and(|p| std::ptr::eq(p, plan))
            }
        };
        ensure!(
            owner_matches
                && state.failure.is_none()
                && state.permits_settings()
                && state.rgb_released(),
            "AK820 session stopped"
        );
        let image = state.image.context("AK820 image is not verified")?;
        let profile = image.profile().context("Restore profile changed")?;
        ensure!(
            image.backup_authorized()
                && matches!(profile, crate::app::ak820_profile::ProfileId::Main)
                && capture_identity(image)? == *plan.target(),
            "Restore identity changed"
        );
        let packets: Vec<_> = plan
            .steps()
            .iter()
            .map(|s| compile(s, image))
            .collect::<Result<_>>()?;
        let mut callback_failed = false;
        let mut mutation_started = false;
        let mut confirmed = false;
        let close_hold = || verify_lock_exchange(|p| self.usb_send_traced(p));
        // wait_for_hold owns its own closing window. Once it returned a
        // confirmation, admit only this single lock exchange on a local stop.
        #[cfg(feature = "mcp")]
        let finish_hold = || crate::mcp::boundary::end_hold(close_hold);
        #[cfg(not(feature = "mcp"))]
        let finish_hold = close_hold;
        let result = (|| {
            let send = |r: &[u8]| -> Result<[u8; MSG_LEN]> {
                capture_check_cancel(cancel)?;
                let reply = self.usb_send_traced(r)?;
                ensure!(
                    super::super::response_matches_command(r, &reply),
                    "Restore reply differs"
                );
                Ok(reply)
            };
            let raw;
            let rom: &[u8] = match before {
                Before::Validated(captured) => &captured.files()["before-full-rom.bin"],
                Before::Interrupted => {
                    raw = interrupted_snapshot(plan, &send)?;
                    &raw
                }
            };
            verify_nvm(&send, plan.before_nvm(), "Target changed after capture")?;
            for offset in (0xef80..0xefc0).step_by(27) {
                let count = (0xefc0 - offset).min(27);
                let r = [0xfd, 0, (offset >> 8) as u8, offset as u8, count as u8];
                let reply = send(&r)?;
                ensure!(
                    reply[..5] == r && reply[5..5 + count] == rom[offset..offset + count],
                    "Restore image changed"
                );
            }
            storage_ready(&send(&[0xfd, 1])?)?;
            if packets.is_empty() {
                if let Err(error) = revalidate_source() {
                    callback_failed = true;
                    return Err(error);
                }
                capture_check_cancel(cancel)?;
                progress.store(100, Ordering::Release);
                return match before {
                    Before::Validated(captured) => Ok(captured.clone()),
                    Before::Interrupted => bail!("Missing macro reset"),
                };
            }
            progress.store(10, Ordering::Release);
            if let Err(error) = save_safety(rom) {
                callback_failed = true;
                return Err(error);
            }
            capture_check_cancel(cancel)?;
            // A preexisting unlock never authorizes restore. Explicit LOCK then
            // START creates a new firmware-timed physical hold, even if unlocked.
            use crate::ak820_update::{wait_for_hold, HoldExit};
            verify_lock_exchange(&send)?;
            progress.store(20, Ordering::Release);
            let started = std::time::Instant::now();
            let mut observed_wait = false;
            validate_unlock_reply(6, &send(&[0xfe, 6])?)?;
            match wait_for_hold(
                cancel,
                || {
                    let poll = self.usb_send_traced(&[0xfe, 7])?;
                    hold.record(&poll).map_err(anyhow::Error::msg)?;
                    if poll[0] == 0 {
                        observed_wait = true;
                        return Ok(false);
                    }
                    unlocked(&self.usb_send_traced(&[0xfe, 5])?)?;
                    Ok(true)
                },
                close_hold,
            )? {
                HoldExit::Confirmed => {
                    confirmed = true;
                    if !observed_wait || started.elapsed() < std::time::Duration::from_secs(3) {
                        confirmed = false;
                        finish_hold()?;
                        bail!("Physical confirmation arrived too early");
                    }
                }
                HoldExit::Cancelled => return Err(CaptureCancelled.into()),
                HoldExit::Expired => bail!("Fresh physical hold timed out"),
            }
            progress.store(25, Ordering::Release);
            verify_nvm(
                &send,
                plan.before_nvm(),
                "Target changed during confirmation",
            )?;
            if let Err(error) = revalidate_source() {
                callback_failed = true;
                return Err(error);
            }
            let mut expected = plan.before_nvm().to_vec();
            for (index, (step, packet)) in plan.steps().iter().zip(&packets).enumerate() {
                for expectation in step.expectations() {
                    if let ReadExpectation::FullNvm(bytes) = expectation {
                        expected.clone_from(bytes);
                    }
                }
                capture_check_cancel(cancel)?;
                mutation_started = true;
                progress.store(30 + (index * 60 / packets.len()) as u32, Ordering::Release);
                checked_step(packet, &expected, &send, |reply| {
                    if matches!(step.command(), "reset_keymap" | "reset_macros") {
                        ensure!(reply == packet, "Factory reset acknowledgement differs");
                    } else {
                        self.ak820_verify_write(packet, reply, image)?;
                    }
                    for expectation in step.expectations() {
                        if let ReadExpectation::Getter {
                            command: "macros",
                            expected,
                            ..
                        } = expectation
                        {
                            macro_getter(&data(expected)?, &send)?;
                        }
                    }
                    Ok(())
                })?;
                progress.store(
                    30 + ((index + 1) * 60 / packets.len()) as u32,
                    Ordering::Release,
                );
            }
            // All setters have been checked. Final reads do not need an
            // unlocked keyboard, even when the archive is large.
            confirmed = false;
            finish_hold()?;
            progress.store(95, Ordering::Release);
            verify_nvm(&send, plan.expected_nvm(), "Final restore NVM differs")?;
            let restored_rom = read_range(&send, 0, 65536)?;
            ensure!(
                restored_rom[crate::ak820_storage::RANGE] == *plan.expected_nvm(),
                "NVM changed during final full capture"
            );
            ensure!(
                restored_rom[0xef80..0xefc0] == rom[0xef80..0xefc0],
                "Image manifest changed during restore"
            );
            storage_ready(&send(&[0xfd, 1])?)?;
            let mut reconcile = |r: &[u8]| send(r);
            let rgb_matches_saved = capture_reconcile_getters(
                profile,
                image,
                plan.expected_nvm(),
                plan.final_getters(),
                &mut reconcile,
            )?;
            if plan.applies_rgb() {
                ensure!(rgb_matches_saved, "Final restored RGB getter differs");
            }
            let repeated_nvm = read_nvm(&send)?;
            let repeated_manifest = read_range(&send, 0xef80, 64)?;
            crate::ak820_backup_capture::check_stability(
                &restored_rom,
                &repeated_nvm,
                &repeated_manifest,
            )
            .map_err(anyhow::Error::msg)?;
            storage_ready(&send(&[0xfd, 1])?)?;
            let restored = CapturedBackup::from_rom(profile, restored_rom, rgb_matches_saved)
                .map_err(anyhow::Error::msg)?;
            capture_check_cancel(cancel)?;
            progress.store(100, Ordering::Release);
            Ok(restored)
        })();
        if result.is_ok() && matches!(before, Before::Interrupted) {
            // Require a normal full settings read before exposing any editor.
            state.interrupted_macros = None;
        }
        if let Err(error) = &result {
            let local_stop = error.is::<CaptureCancelled>();
            #[cfg(feature = "mcp")]
            let local_stop = local_stop || error.is::<crate::mcp::boundary::RequestStopped>();
            if confirmed && (callback_failed || local_stop) {
                if let Err(failure) = finish_hold() {
                    state.failure = Some(format!("Could not lock keyboard: {failure:#}"));
                    return Err(failure);
                }
            }
            if !callback_failed && (mutation_started || !local_stop) {
                state.failure = Some(format!("Restore stopped: {error:#}"));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn replay_linked_factory_reset_and_restore_with_complete_storage() {
        use crate::ak820_restore_plan::{plan_factory_reset, plan_restore, test_current_archive};
        use crate::ak820_settings_backup::sha256;
        use crate::app::ak820_profile::ProfileId;

        #[derive(serde::Deserialize)]
        struct Step {
            request: String,
            reply: String,
            getters: Vec<(String, String)>,
            nvm_sha256: String,
        }

        #[derive(serde::Deserialize)]
        struct Interrupted {
            partial: Step,
            disabled: (String, String),
            clear: Step,
        }

        #[derive(serde::Deserialize)]
        struct Trace {
            interrupted: Interrupted,
            defaults_sha256: String,
            before_sha256: String,
            patches: Vec<(usize, Vec<u8>)>,
            reset: Vec<Step>,
            restore: Vec<Step>,
        }

        fn packet(hex: &str) -> [u8; MSG_LEN] {
            assert_eq!(hex.len(), 2 * MSG_LEN);
            std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
        }

        fn replay(plan: &RestorePlan, records: &[Step]) {
            let image = ImageContract::CurrentMain;
            let (hid, log) = HidDevice::test_loaded_ak820_image(image);
            assert_eq!(records.len(), plan.steps().len());
            let mut nvm = plan.before_nvm();
            for (step, record) in plan.steps().iter().zip(records) {
                let request = compile(step, image).unwrap();
                assert_eq!(request, packet(&record.request), "{}", step.command());
                let reply = packet(&record.reply);
                let before = log.requests().len();
                log.respond_with(record.getters.iter().map(|(_, response)| packet(response)));
                if matches!(step.command(), "reset_keymap" | "reset_macros") {
                    assert_eq!(reply, request);
                } else {
                    hid.ak820_verify_write(&request, &reply, image).unwrap();
                }
                let expected: Vec<_> = record.getters.iter().map(|(q, _)| packet(q)).collect();
                assert_eq!(log.requests()[before..], expected);
                for expectation in step.expectations() {
                    if let ReadExpectation::FullNvm(snapshot) = expectation {
                        nvm = snapshot;
                    }
                }
                assert_eq!(sha256(nvm), record.nvm_sha256, "{}", step.command());
            }
            assert_eq!(nvm, plan.expected_nvm());
        }

        let trace: Trace = serde_json::from_str(include_str!(
            "../tests/fixtures/ak820-beta0701-maintenance.json"
        ))
        .unwrap();
        let mut data = crate::ak820_update::current_defaults().unwrap().to_vec();
        assert_eq!(sha256(&data), trace.defaults_sha256);
        for (at, patch) in trace.patches {
            data[at..at + patch.len()].copy_from_slice(&patch);
        }
        assert_eq!(sha256(&data), trace.before_sha256);
        let source = test_current_archive(&data);
        let reset = plan_factory_reset(ProfileId::Main, &source.source, &data).unwrap();
        replay(&reset, &trace.reset);
        let restore = plan_restore(
            &source,
            &data,
            ProfileId::Main,
            &source.source,
            reset.expected_nvm(),
        )
        .unwrap();
        replay(&restore, &trace.restore);
        assert!(restore.expected_nvm() == data);

        let interrupted = trace.interrupted;
        let request = packet(&interrupted.partial.request);
        assert_eq!(request[..4], [15, 0, 0, 28]);
        assert_eq!(packet(&interrupted.partial.reply), request);
        data[0x7f0] = 1;
        data[0x800..0x81c].copy_from_slice(&request[4..]);
        assert_eq!(sha256(&data), interrupted.partial.nvm_sha256);
        let mut disabled = [0; MSG_LEN];
        disabled[..4].copy_from_slice(&[14, 0, 0, 28]);
        assert_eq!(packet(&interrupted.disabled.0), disabled);
        assert_eq!(packet(&interrupted.disabled.1), disabled);
        assert!(plan_factory_reset(ProfileId::Main, &source.source, &data).is_err());
        let plan =
            crate::ak820_restore_plan::plan_interrupted_macros(&source.source, &data).unwrap();
        replay(&plan, &[interrupted.clear]);
    }

    fn modeled_reply(request: &[u8]) -> [u8; MSG_LEN] {
        let mut reply = [0; MSG_LEN];
        match request {
            [0xfe, 5] => {
                reply.fill(0xff);
                reply[..6].copy_from_slice(&[1, 0, 0, 0, 0, 5]);
            }
            [0xfd, 1] => {
                reply[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
                reply[17] = 1;
            }
            [0xfd, 0, ..] => reply[..5].copy_from_slice(request),
            _ => reply[..request.len()].copy_from_slice(request),
        }
        reply
    }
    #[test]
    fn every_transport_failure_stops_before_a_second_setter_without_replay() {
        let packets = [[5, 0, 0, 0, 0, 4], [5, 0, 0, 1, 0, 5]];
        // status, storage, setter, post-storage, all full NVM read packets.
        let boundary_count = 4 + crate::ak820_storage::SIZE.div_ceil(27);
        for fail_at in 0..boundary_count {
            let requests = RefCell::new(Vec::<Vec<u8>>::new());
            let send = |r: &[u8]| -> Result<[u8; MSG_LEN]> {
                let mut requests = requests.borrow_mut();
                requests.push(r.to_vec());
                ensure!(requests.len() - 1 != fail_at, "injected timeout");
                Ok(modeled_reply(r))
            };
            let run = || -> Result<()> {
                for packet in packets {
                    checked_step(
                        &padded_request(&packet),
                        &vec![0; crate::ak820_storage::SIZE],
                        &send,
                        |_| Ok(()),
                    )?;
                }
                Ok(())
            };
            assert!(run().is_err(), "boundary {fail_at}");
            let requests = requests.borrow();
            assert_eq!(requests.len(), fail_at + 1, "no requests after failure");
            assert!(requests.iter().filter(|r| r[0] == 5).count() <= 1);
            assert!(!requests.iter().any(|r| r.as_slice() == packets[1]));
        }
    }
    #[test]
    fn locked_storage_fault_rejected_ack_and_adjacent_nvm_mismatch_stop() {
        for failure in 0..4 {
            let writes = Cell::new(0);
            let reads = Cell::new(0);
            let send = |r: &[u8]| -> Result<[u8; MSG_LEN]> {
                let mut reply = modeled_reply(r);
                if r[0] == 5 {
                    writes.set(writes.get() + 1);
                }
                if r == [0xfe, 5] && failure == 0 {
                    reply[0] = 0;
                }
                if r == [0xfd, 1] && failure == 1 {
                    reply[4] = 1;
                }
                if r.starts_with(&[0xfd, 0]) {
                    reads.set(reads.get() + 1);
                    if failure == 3 {
                        reply[5] = 1;
                    }
                }
                Ok(reply)
            };
            let result = checked_step(
                &padded_request(&[5, 0, 0, 0, 0, 4]),
                &vec![0; crate::ak820_storage::SIZE],
                &send,
                |_| {
                    ensure!(failure != 2, "rejected ACK");
                    Ok(())
                },
            );
            assert!(result.is_err());
            assert_eq!(writes.get(), if failure < 2 { 0 } else { 1 });
            assert_eq!(
                reads.get(),
                usize::from(failure == 3),
                "stop on the first failure"
            );
        }
    }
    #[test]
    fn successful_checked_steps_order_unlock_storage_ack_and_complete_readback() {
        let requests = RefCell::new(Vec::new());
        let send = |r: &[u8]| -> Result<[u8; MSG_LEN]> {
            requests.borrow_mut().push(r.to_vec());
            Ok(modeled_reply(r))
        };
        let verified = Cell::new(false);
        checked_step(
            &padded_request(&[5, 0, 0, 0, 0, 4]),
            &vec![0; crate::ak820_storage::SIZE],
            &send,
            |_| {
                assert_eq!(requests.borrow().len(), 3);
                verified.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(verified.get());
        let requests = requests.borrow();
        assert_eq!(requests[0], [0xfe, 5]);
        assert_eq!(requests[1], [0xfd, 1]);
        assert_eq!(requests[3], [0xfd, 1]);
        assert_eq!(requests[4], [0xfd, 0, 0xd7, 0, 27]);
        let last = requests.last().unwrap();
        let at = u16::from_be_bytes([last[2], last[3]]) as usize;
        assert_eq!(
            at + last[4] as usize,
            0xef00,
            "complete NVM including neighbors"
        );
    }
    #[test]
    fn published_macro_getter_mismatch_blocks_every_later_setter() {
        let writes = Cell::new(0);
        let macro_reads = Cell::new(0);
        let send = |r: &[u8]| -> Result<[u8; MSG_LEN]> {
            let mut reply = modeled_reply(r);
            if r[0] == 15 || r[0] == 5 {
                writes.set(writes.get() + 1);
            }
            if r[0] == 14 {
                macro_reads.set(macro_reads.get() + 1);
                reply[..4].copy_from_slice(r);
                reply[4] = 1;
            }
            Ok(reply)
        };
        let run = || -> Result<()> {
            checked_step(
                &padded_request(&[15, 0, 0, 16]),
                &vec![0; crate::ak820_storage::SIZE],
                &send,
                |_| macro_getter(&vec![0; crate::ak820_storage::MACRO_BYTES], &send),
            )?;
            checked_step(
                &padded_request(&[5, 0, 0, 0, 0, 4]),
                &vec![0; crate::ak820_storage::SIZE],
                &send,
                |_| Ok(()),
            )
        };
        assert!(run()
            .unwrap_err()
            .to_string()
            .contains("Published macro getter differs"));
        assert_eq!(writes.get(), 1);
        assert_eq!(macro_reads.get(), 1);
    }
    #[test]
    fn unapproved_restore_neither_reads_nor_unlocks_a_loaded_keyboard() {
        let plan = RestorePlan::untrusted_ui_fixture();
        for image in [
            ImageContract::CurrentMain,
            ImageContract::Beta5(crate::app::ak820_profile::ProfileId::Main),
        ] {
            let (hid, recorder) = HidDevice::test_loaded_ak820_image(image);
            if image == ImageContract::CurrentMain {
                let mut other = crate::ak820_update::Source::current();
                other.code = "ee".repeat(32);
                hid.test_set_update_source(other);
            }
            let progress = AtomicU32::new(99);
            assert!(hid
                .ak820_restore_backup(
                    &plan,
                    &AtomicBool::new(false),
                    &progress,
                    &Default::default(),
                    || panic!("source callback"),
                    |_| panic!("backup callback")
                )
                .is_err());
            assert_eq!(progress.load(Ordering::Acquire), 0);
            assert!(recorder.requests().is_empty());
        }
    }
}
