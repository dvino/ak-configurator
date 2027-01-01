// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end desktop maintenance against a temporary model of the tagged
//! Vial handlers. No USB and no user data are supplied by the test runner.
use super::*;
use crate::ak820_backup_files as files;
use crate::ak820_restore_plan::{plan_factory_reset, plan_restore};
use crate::app::ak820_restore_request::PreparedRestore;
use std::sync::{atomic::AtomicU32, Arc, Mutex};
use std::time::{Duration, Instant};

const IMAGE: ImageContract = ImageContract::CurrentMain;
const NVM: std::ops::Range<usize> = 0xd700..0xef00;

/// Every field differs from the factory record. This forces a restore through
/// both command families, including selectors with the same numeric ID.
pub(crate) fn personal_settings() -> crate::ak820_storage::KeyboardSettings {
    use crate::ak820_storage as storage;
    let mut settings = storage::KeyboardSettings::factory().unwrap();
    for &id in storage::SETTING_IDS {
        let before = settings.get(id).unwrap();
        let value = match id {
            1 => 7,
            11 => 265,
            21 => 1023,
            storage::LEADER_TIMEOUT => 950,
            storage::DEFAULT_LAYER_MASK => 32,
            _ => {
                let (min, max) = storage::KeyboardSettings::bounds(id).unwrap();
                if before == max {
                    min
                } else {
                    before + 1
                }
            }
        };
        assert_ne!(before, value, "unchanged field {id}");
        settings.set(id, value).unwrap();
    }
    settings
}

pub(crate) fn assert_restored_fields(packets: &[[u8; 32]]) {
    let settings = personal_settings();
    let writes: Vec<_> = packets
        .iter()
        .filter(|packet| matches!(packet[..2], [0xfe | 0xfd, 11]))
        .collect();
    assert_eq!(writes.len(), 30);
    for &id in crate::ak820_storage::SETTING_IDS {
        let packet = IMAGE.setting_set(id, settings.get(id).unwrap()).unwrap();
        assert_eq!(
            writes.iter().filter(|p| p[..6] == packet).count(),
            1,
            "field {id}"
        );
    }
}

#[derive(Default)]
struct Board {
    rom: Vec<u8>,
    defaults: Vec<u8>,
    definition: Vec<u8>,
    rgb: [u8; 6],
    unlocked: bool,
    waiting: Option<Instant>,
    shortcuts: bool,
    setters: Vec<u8>,
}

impl Board {
    fn new() -> Self {
        let path = std::env::var_os("AK820_BETA7_MODEL_ROM").expect("isolated model required");
        let mut rom = std::fs::read(path).unwrap();
        let data = &mut rom[NVM];
        let defaults = data.to_owned();
        let factory = crate::ak820_update::current_defaults().unwrap();
        assert!(
            defaults[0x40..0x658] == factory[0x40..0x658],
            "factory keys"
        );
        assert!(
            defaults[0x780..0x7b4] == factory[0x780..0x7b4],
            "factory settings"
        );
        data[0x40..0x42].copy_from_slice(&4u16.to_be_bytes());
        data[0x640..0x644].copy_from_slice(&[0, 5, 0, 6]);
        let settings = personal_settings();
        data[crate::ak820_storage::QS].copy_from_slice(&settings.record.encode());
        for id in crate::ak820_storage::HEADER_IDS {
            settings.apply_to(id, data).unwrap();
        }
        data[40] = 1;
        data[0x658..0x662].copy_from_slice(&[4, 0, 5, 0, 7, 0, 8, 0, 6, 0]);
        data[0x700..0x70a].copy_from_slice(&[4, 0, 5, 0, 0, 0, 0, 0, 150, 0]);
        data[0x7ea..0x7f0].copy_from_slice(&[4, 0, 5, 0, 2, 10]);
        data[0x754..0x75e].copy_from_slice(&[4, 0, 5, 0, 1, 0, 1, 0, 0, 7]);
        data[0x7f1..0x7f3].copy_from_slice(&58_u16.to_le_bytes());
        data[0x800..0x82a].fill(b'x');
        data[0x82a..0x83a].fill(0);
        data[0x865] = 0x7e;
        data[24..29].copy_from_slice(&[25, 42, 38, 92, 27]);
        let rgb = [31, 0, 27, 42, 38, 92];
        let mut definition = Vec::new();
        lzma_rs::xz_compress(
            &mut &include_bytes!("../assets/ak820/layout.json")[..],
            &mut definition,
        )
        .unwrap();
        Self {
            rom,
            defaults,
            definition,
            rgb,
            unlocked: true,
            ..Default::default()
        }
    }

    fn reply(&mut self, p: &[u8; 32]) -> [u8; 32] {
        let mut r = *p;
        let mut n = 0;
        match (p[0], p[1]) {
            (1, 0) => r[2] = 9,
            (0xfe, 0) => {
                r[..4].copy_from_slice(&6u32.to_le_bytes());
                r[4..12].copy_from_slice(&crate::ak820::VIAL_UID.to_le_bytes());
            }
            (0xfe, 1) => r[..4].copy_from_slice(&(self.definition.len() as u32).to_le_bytes()),
            (0xfe, 2) => {
                let at = u32::from_le_bytes(p[2..6].try_into().unwrap()) as usize * 32;
                let len = (self.definition.len() - at).min(32);
                r.fill(0);
                r[..len].copy_from_slice(&self.definition[at..at + len]);
            }
            (0x11, _) => r[1] = 6,
            (0x12, _) => {
                let at = 0x40 + usize::from(u16::from_be_bytes([p[1], p[2]]));
                let count = usize::from(p[3]);
                r[4..4 + count].copy_from_slice(&self.rom[NVM][at..at + count]);
            }
            (8, 0x40) => r[2..5].copy_from_slice(&[1, 0, 160]),
            (8, 0x42) => {
                r[2..].fill(0xff);
                for (i, effect) in [1u16, 2, 6, 13, 14, 31].iter().enumerate() {
                    r[2 + i * 2..4 + i * 2].copy_from_slice(&effect.to_le_bytes());
                }
            }
            (8, 0x43) => r[2] = 82,
            (8, 0x44) => {
                let slot = crate::ak820_rgb::SLOT_MAP[p[2] as usize];
                r[4..7].copy_from_slice(&[4, slot >> 3, slot & 7]);
            }
            (0xfd, 0) => {
                let at = usize::from(u16::from_be_bytes([p[2], p[3]]));
                let count = usize::from(p[4]);
                r[5..5 + count].copy_from_slice(&self.rom[at..at + count]);
            }
            (0xfd, 1) => {
                r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
                r[17] = self.unlocked.into();
                r[18] = self.waiting.is_some().into();
            }
            (0xfe, 8) => {
                self.unlocked = false;
                self.waiting = None;
            }
            (0xfe, 5) => {
                r.fill(0xff);
                r[..6].copy_from_slice(&[
                    self.unlocked.into(),
                    self.waiting.is_some().into(),
                    0,
                    0,
                    0,
                    5,
                ]);
            }
            (0xfe, 6) => {
                assert!(!self.unlocked && self.waiting.is_none());
                self.waiting = Some(Instant::now());
            }
            (0xfe, 7) => {
                let elapsed = self.waiting.unwrap().elapsed();
                if self.shortcuts || elapsed >= Duration::from_secs(3) {
                    self.waiting = None;
                    self.unlocked = true;
                    r[..3].copy_from_slice(&[1, 0, 0]);
                } else {
                    r[..3].copy_from_slice(&[0, 1, 30 - (elapsed.as_millis() / 100) as u8]);
                }
            }
            (8, 0x41) => r[2..8].copy_from_slice(&self.rgb),
            (0x0e, _) if self.rom[0xdef0] != 0 => r[4..].fill(0),
            (0x0e, _) => {
                let at = usize::from(u16::from_be_bytes([p[1], p[2]]));
                let data = &self.rom[NVM];
                let end = usize::from(u16::from_le_bytes([data[0x7f1], data[0x7f2]]));
                let count = end.saturating_sub(at).min(p[3] as usize);
                r[4..4 + count].copy_from_slice(&data[0x800 + at..0x800 + at + count]);
            }
            (0xfe, 13) if p[2] == 3 => {
                let at = 0x658 + p[3] as usize * 10;
                r.fill(0);
                r[1..11].copy_from_slice(&self.rom[NVM][at..at + 10]);
            }
            (0xfe, 13) if p[2] == 0 => {
                r.fill(0);
                r[..4].copy_from_slice(&[8, 8, 8, 8]);
                r[31] = 3;
            }
            (0xfe, 9) => {
                r.fill(0xff);
                let from = u16::from_le_bytes([p[2], p[3]]);
                for (pair, id) in r
                    .chunks_exact_mut(2)
                    .zip((1u16..=27).filter(|id| *id != 8 && *id > from))
                {
                    pair.copy_from_slice(&id.to_le_bytes());
                }
            }
            (4, _) | (0xfe, 3 | 10) | (0xfd, 10) => n = 4,
            (0xfe, 13) if matches!(p[2], 1 | 5 | 7) => n = 4,
            (2, 2) => n = 2,
            (12 | 13, _) => n = 1,
            _ => {
                // VialRGB previews are volatile and allowed while locked.
                assert!(self.waiting.is_none() && (self.unlocked || p[..2] == [7, 0x41]));
                self.setters.push(p[0]);
                let data = &mut self.rom[NVM];
                match (p[0], p[1]) {
                    (0x06, 0) => {
                        data[3] = 1;
                        data[5] |= 4;
                        data[0x40..0x658].copy_from_slice(&self.defaults[0x40..0x658]);
                        data[0x780..0x7b4].copy_from_slice(&self.defaults[0x780..0x7b4]);
                        for i in 0..8 {
                            let at = 0x658 + i * 10;
                            data[at..at + 10].fill(0);
                            data[0x7c0 + i * 6..0x7c6 + i * 6].fill(0);
                            let at = 0x6c4 + i * 10;
                            data[at..at + 10].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 200, 0]);
                            let at = 0x718 + i * 10;
                            data[at..at + 10].fill(0);
                        }
                    }
                    (0x10, 0) => {
                        data[0x7f0..0x7f3].copy_from_slice(&[0, 16, 0]);
                        data[0x800..0x810].fill(0);
                    }
                    (3, 2) => data[40] = p[5],
                    (7, 0x41) => self.rgb.copy_from_slice(&p[2..8]),
                    (9, 0) => {
                        let mode = match self.rgb[0] {
                            2 => 1,
                            31 => 6,
                            _ => panic!("unexpected mode"),
                        };
                        let [_, _, speed, h, s, v] = self.rgb;
                        data[24..29].copy_from_slice(&[mode * 4 + 1, h, s, v, speed]);
                    }
                    (5, _) => {
                        let at = 0x40
                            + usize::from(p[1]) * 256
                            + usize::from(p[2]) * 16
                            + usize::from(p[3]) * 2;
                        data[at..at + 2].copy_from_slice(&p[4..6]);
                    }
                    (0xfe, 4) => {
                        let at = 0x640 + usize::from(p[2]) * 4 + usize::from(1 - p[4]) * 2;
                        data[at..at + 2].copy_from_slice(&p[5..7]);
                    }
                    (0x0f, _) => {
                        let at = usize::from(u16::from_be_bytes([p[1], p[2]]));
                        let end = at + usize::from(p[3]);
                        data[0x800 + at..0x800 + end].copy_from_slice(&p[4..4 + usize::from(p[3])]);
                        data[0x7f0] = 1;
                        if data[0x800..0x800 + end].iter().filter(|v| **v == 0).count() == 16 {
                            data[0x7f0] = 0;
                            data[0x7f1..0x7f3].copy_from_slice(&(end as u16).to_le_bytes());
                        }
                    }
                    (0xfe, 13) => {
                        let i = usize::from(p[3]);
                        let at = match p[2] {
                            2 => 0x6c4 + i * 10,
                            4 => 0x658 + i * 10,
                            6 => 0x718 + i * 10,
                            8 => 0x7c0 + i * 6,
                            _ => unreachable!(),
                        };
                        let size = if p[2] == 8 { 6 } else { 10 };
                        data[at..at + size].copy_from_slice(&p[4..4 + size]);
                        r[0] = 0;
                    }
                    (0xfe | 0xfd, 11) => {
                        let mut record =
                            crate::ak820_storage::KeyboardSettings::from_nvm(data).unwrap();
                        let id = u16::from_le_bytes([p[2], p[3]]);
                        let id = crate::ak820_storage::setting_key(p[0], id).unwrap();
                        record.set(id, u16::from_le_bytes([p[4], p[5]])).unwrap();
                        record.apply_to(id, data).unwrap();
                        r[0] = 0;
                    }
                    _ => panic!("unexpected opcode {:02x} {:02x}", p[0], p[1]),
                }
            }
        }
        if n > 0 {
            return super::backup_tests::modeled_getter_for_image(&p[..n], &self.rom[NVM], IMAGE);
        }
        r
    }
}

type TestSession = (HidDevice, crate::hid::TestHidRecorder);

pub(crate) fn modeled_sessions(interrupted: bool) -> impl Fn() -> TestSession {
    let mut board = Board::new();
    board.unlocked = false;
    if interrupted {
        board.rom[0xdef0] = 1;
        board.rom[0xdf00..0xdf1c].fill(b'y');
    }
    let board = Arc::new(Mutex::new(board));
    move || {
        let board = board.clone();
        let (hid, log) = HidDevice::test_ak820_device(false);
        log.respond_by(move |p| Some(Ok(board.lock().unwrap().reply(p))));
        (hid, log)
    }
}

pub(crate) fn interrupted_keyboard() -> TestSession {
    modeled_sessions(true)()
}

pub(crate) fn modeled_keyboard() -> TestSession {
    modeled_sessions(false)()
}

#[test]
#[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
fn private_current_reset_restore_cycle() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let board = Arc::new(Mutex::new(Board::new()));
    let (hid, log) = HidDevice::test_loaded_ak820_image(IMAGE);
    let model = board.clone();
    log.respond_by(move |p| Some(Ok(model.lock().unwrap().reply(p))));
    let cancel = AtomicBool::new(false);
    let progress = AtomicU32::new(0);
    let before = hid.ak820_capture_backup(&cancel, &progress).unwrap();
    let make_reset = || {
        let plan = plan_factory_reset(before.profile(), before.identity(), before.nvm()).unwrap();
        PreparedRestore::factory_defaults(Arc::new(plan), before.profile(), &root).unwrap()
    };
    let reset = make_reset();
    reset
        .run(&hid, &cancel, &progress, &Default::default())
        .unwrap();
    assert_eq!(progress.load(Ordering::Acquire), 100);
    {
        let b = board.lock().unwrap();
        assert_eq!(b.setters, [6, 16, 3, 7, 9]);
        assert!(!b.unlocked && b.waiting.is_none());
        assert_eq!(b.rom[NVM][0x865], 0x7e);
    }
    let id = reset.safety_id().unwrap();
    let history = files::scan_backup_history(&root).unwrap();
    let entry = history
        .entries
        .into_iter()
        .find(|e| e.settings_id.as_ref() == Some(&id))
        .unwrap();
    let saved = files::read_backup_auto(&entry.path, Some(&id)).unwrap();
    assert!(saved.nvm() == before.nvm());
    let now = hid.ak820_capture_backup(&cancel, &progress).unwrap();
    let repeat = plan_factory_reset(now.profile(), now.identity(), now.nvm()).unwrap();
    assert_eq!(repeat.steps().len(), 1);
    assert_eq!(repeat.steps()[0].command(), "reset_keymap");
    assert!(repeat.before_nvm() == repeat.expected_nvm());
    let plan = plan_restore(
        saved.archive(),
        saved.nvm(),
        now.profile(),
        now.identity(),
        now.nvm(),
    )
    .unwrap();
    let restore = PreparedRestore::new(Arc::new(plan), saved, entry.path, &root).unwrap();
    restore
        .run(&hid, &cancel, &progress, &Default::default())
        .unwrap();
    let restored = hid.ak820_capture_backup(&cancel, &progress).unwrap();
    assert!(restored.files()["settings.json"] == before.files()["settings.json"]);
    assert!(restored.nvm()[0x7f0..] == before.nvm()[0x7f0..]);
    assert!(restore.safety_id().is_some_and(|other| other != id));
    {
        let mut b = board.lock().unwrap();
        assert!(!b.unlocked && b.waiting.is_none());
        assert_eq!(b.setters.iter().filter(|&&op| op == 0x0f).count(), 3);
        b.shortcuts = true;
        b.setters.clear();
    }
    let plan = plan_factory_reset(restored.profile(), restored.identity(), restored.nvm()).unwrap();
    let denied =
        PreparedRestore::factory_defaults(Arc::new(plan), restored.profile(), &root).unwrap();
    let failed = denied.run(&hid, &cancel, &progress, &Default::default());
    assert!(failed.err().unwrap().to_string().contains("too early"));
    let b = board.lock().unwrap();
    assert!(!b.unlocked && b.waiting.is_none() && b.setters.is_empty());
    let requests = log.requests();
    assert_eq!(requests.iter().filter(|p| p[0] == 6).count(), 1);
    assert_eq!(requests.iter().filter(|p| p[0] == 16).count(), 1);
    assert_eq!(requests.iter().filter(|p| p[..2] == [0xfe, 6]).count(), 3);
    assert_restored_fields(&requests);
    assert!(requests.iter().all(|p| p[0] != 10 && p[..2] != [0xfe, 12]));
}

#[test]
#[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
fn private_current_macro_repair_faults() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Fault {
        StaleOwner,
        ChangedData,
        WrongCode,
        UnexpectedMacro,
        Storage,
        SaveFailed,
        BadReset,
    }
    for fault in [
        Fault::StaleOwner, Fault::ChangedData, Fault::WrongCode, Fault::UnexpectedMacro,
        Fault::Storage, Fault::SaveFailed, Fault::BadReset,
    ] {
        let (hid, log) = HidDevice::test_ak820_device(false);
        let mut b = Board::new();
        b.rom[0xdef0] = 1;
        b.rom[0xdf00..0xdf1c].fill(b'y');
        let board = Arc::new(Mutex::new(b));
        let model = board.clone();
        let armed = Arc::new(AtomicBool::new(false));
        let inject = armed.clone();
        log.respond_by(move |p| {
            let mut board = model.lock().unwrap();
            let mut reply = board.reply(p);
            if inject.load(Ordering::Acquire) {
                match (fault, p[0], p[1]) {
                    (Fault::UnexpectedMacro, 14, _) => reply[4] = b'x',
                    (Fault::Storage, 0xfd, 1) => reply[4] = 1,
                    (Fault::BadReset, 16, _) => board.rom[0xd740] ^= 1,
                    _ => {}
                }
            }
            Some(Ok(reply))
        });
        hid.ak820_set_source(crate::ak820_update::Source::current());
        assert!(hid.ak820_probe_interrupted_macros().unwrap());
        assert!(!hid.ak820_saved_writes_allowed() && hid.ak820_enable_settings().is_err());
        let plan = hid.ak820_interrupted_macros().unwrap();
        armed.store(true, Ordering::Release);
        match fault {
            Fault::StaleOwner => hid.ak820_set_source(crate::ak820_update::Source::current()),
            Fault::ChangedData => board.lock().unwrap().rom[0xd740] ^= 1,
            Fault::WrongCode => board.lock().unwrap().rom[0x2810] ^= 1,
            _ => {}
        }
        let cancel = AtomicBool::new(false);
        let progress = AtomicU32::new(0);
        let mut saved = false;
        let result = hid.ak820_clear_interrupted_macros(
            &plan, &cancel, &progress, &Default::default(), |rom| {
                assert!(rom == board.lock().unwrap().rom && rom[0xdef0] == 1);
                ensure!(fault != Fault::SaveFailed, "No space for snapshot");
                saved = true;
                Ok(())
            });
        assert!(result.is_err(), "{fault:?}");
        let board = board.lock().unwrap();
        if fault == Fault::BadReset {
            assert!(saved && hid.ak820_failure().is_some());
            assert_eq!(board.setters, [16]);
        } else {
            assert!(!saved && board.setters.is_empty(), "{fault:?}");
            assert!(log.requests().iter().all(|p| p[0] != 16 && p[..2] != [0xfe, 6]));
        }
    }
}

#[test]
#[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
fn private_current_reset_faults() {
    use std::os::unix::fs::PermissionsExt;
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Fault {
        CancelHold,
        CancelAfterWrite,
        Timeout,
        BadAck,
        Storage,
        Readback,
    }
    for fault in [
        Fault::CancelHold,
        Fault::CancelAfterWrite,
        Fault::Timeout,
        Fault::BadAck,
        Fault::Storage,
        Fault::Readback,
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (hid, log) = HidDevice::test_loaded_ak820_image(IMAGE);
        let board = Arc::new(Mutex::new(Board::new()));
        let model = board.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let progress = AtomicU32::new(0);
        let mut fault_injected = false;
        log.respond_by(move |p| {
            let mut board = model.lock().unwrap();
            let mut reply = board.reply(p);
            if fault_injected {
                assert!(
                    matches!(fault, Fault::CancelHold | Fault::CancelAfterWrite),
                    "unexpected traffic after {fault:?}"
                );
                assert!(matches!(p[..2], [0xfe, 8] | [0xfe, 5]));
                return Some(Ok(reply));
            }
            match (fault, p[0], p[1]) {
                (Fault::CancelHold, 0xfe, 6) | (Fault::CancelAfterWrite, 6, _) => {
                    stop.store(true, Ordering::Release);
                }
                (Fault::Timeout, 6, _) => {
                    fault_injected = true;
                    return Some(Err("Device did not respond".into()));
                }
                (Fault::BadAck, 6, _) => reply[31] ^= 1,
                (Fault::Storage, 0xfd, 1) if !board.setters.is_empty() => reply[4] = 1,
                (Fault::Readback, 0xfd, 0) if !board.setters.is_empty() => reply[5] ^= 1,
                _ => return Some(Ok(reply)),
            }
            fault_injected = true;
            Some(Ok(reply))
        });
        let capture = hid.ak820_capture_backup(&cancel, &progress).unwrap();
        let plan =
            plan_factory_reset(capture.profile(), capture.identity(), capture.nvm()).unwrap();
        let request =
            PreparedRestore::factory_defaults(Arc::new(plan), capture.profile(), &root).unwrap();
        let err = request
            .run(&hid, &cancel, &progress, &Default::default())
            .err()
            .expect("fault ignored");
        assert!(request.safety_id().is_some());
        assert_eq!(files::scan_backup_history(&root).unwrap().entries.len(), 1);
        let b = board.lock().unwrap();
        let packets = log.requests();
        let cancelled = matches!(fault, Fault::CancelHold | Fault::CancelAfterWrite);
        assert_eq!(HidDevice::ak820_cancelled(&err), cancelled);
        if cancelled {
            assert!(!b.unlocked && b.waiting.is_none());
            assert_eq!(packets[packets.len() - 2][..2], [0xfe, 8]);
            assert_eq!(packets.last().unwrap()[..2], [0xfe, 5]);
        }
        if fault == Fault::CancelHold {
            assert!(b.setters.is_empty() && hid.ak820_failure().is_none());
            assert!(progress.load(Ordering::Acquire) < 30);
        } else {
            assert_eq!(b.setters, [6]);
            assert!(hid.ak820_failure().is_some(), "unretired after {fault:?}");
            assert!(progress.load(Ordering::Acquire) >= 30);
        }
    }
}
