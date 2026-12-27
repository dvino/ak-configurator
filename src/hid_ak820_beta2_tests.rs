//! In-memory settings transactions for beta.6 and historical rejection tests.
//! No physical device or persistence across power loss is exercised.
use super::*;

fn status() -> [u8; 32] {
    let mut r = [0; 32];
    r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]);
    r
}

pub(crate) fn qsid_transaction(
    initial: Vec<u8>,
    fault: impl Fn(&[u8; 32], &mut [u8; 32]) -> Result<(), String> + Send + 'static,
) -> (HidDevice, super::super::TestHidRecorder) {
    let (hid, log) = HidDevice::test_scripted_settings_transport();
    let mut nvm = initial;
    log.respond_by(move |p| {
        let mut r = [0; 32];
        match (p[0], p[1]) {
            (0xFD, 1) => r = status(),
            (0xFE, 5) => {
                r.fill(0xff);
                r[..6].copy_from_slice(&[1, 0, 0, 0, 0, 5]);
            }
            (0xFD, 0) => {
                let at = u16::from_be_bytes([p[2], p[3]]) as usize;
                let n = p[4] as usize;
                if at < 0xC700 || at + n > 0xEF00 {
                    return Some(Err("NVM bounds".into()));
                }
                r[..5].copy_from_slice(&p[..5]);
                r[5..5 + n].copy_from_slice(&nvm[at - 0xC700..at - 0xC700 + n]);
            }
            (0xFD | 0xFE, 11) => {
                assert_eq!(p[0], if matches!(p[2], 22 | 23) { 0xFD } else { 0xFE });
                r = *p;
                r[0] = 0;
                let id = u16::from_le_bytes([p[2], p[3]]);
                let value = u16::from_le_bytes([p[4], p[5]]);
                let rec = &mut nvm[0x6A8..0x6C0];
                if rec.iter().all(|b| *b == 0) {
                    rec[..5].copy_from_slice(b"QS\x03\x11\xff");
                    rec[16] = 0;
                    rec[17] = 1;
                    rec[20..22].copy_from_slice(&300u16.to_le_bytes());
                    rec[6..8].copy_from_slice(&40u16.to_le_bytes());
                    rec[14..16].copy_from_slice(&175u16.to_le_bytes());
                    rec[8..10].copy_from_slice(&200u16.to_le_bytes());
                    rec[10..12].copy_from_slice(&0u16.to_le_bytes());
                    rec[12..14].copy_from_slice(&80u16.to_le_bytes());
                }
                let at = match id {
                    1 => (5, 1),
                    2 => (6, 2),
                    4 => (14, 2),
                    7 => (8, 2),
                    18 => (10, 2),
                    19 => (12, 2),
                    3 => (16, 1),
                    22 => (17, 1),
                    6 => (18, 2),
                    23 => (20, 2),
                    _ => return Some(Err("unexpected QSID setter".into())),
                };
                rec[at.0..at.0 + at.1].copy_from_slice(&value.to_le_bytes()[..at.1]);
                let mut c = 0xffffu16;
                for &b in &rec[..22] {
                    c ^= (b as u16) << 8;
                    for _ in 0..8 {
                        c = if c & 0x8000 != 0 {
                            (c << 1) ^ 0x1021
                        } else {
                            c << 1
                        };
                    }
                }
                rec[22..24].copy_from_slice(&c.to_le_bytes());
            }
            (0xFD | 0xFE, 10) => {
                assert_eq!(p[0], if matches!(p[2], 22 | 23) { 0xFD } else { 0xFE });
                r[2] = p[2];
                let id = u16::from_le_bytes([p[2], p[3]]);
                r[0] = 0;
                let at = match id {
                    1 => 0x6AD,
                    2 => 0x6AE,
                    4 => 0x6B6,
                    7 => 0x6B0,
                    18 => 0x6B2,
                    19 => 0x6B4,
                    3 => 0x6b8,
                    22 => 0x6b9,
                    6 => 0x6ba,
                    23 => 0x6bc,
                    _ => return Some(Err("unexpected QSID".into())),
                };
                let width = if matches!(id, 1 | 3 | 22) { 1 } else { 2 };
                if nvm[0x6A8..0x6C0].iter().all(|b| *b == 0) {
                    let v: u16 = match id {
                        1 => 0,
                        2 => 40,
                        4 => 175,
                        7 => 200,
                        18 => 0,
                        19 => 80,
                        22 => 1,
                        23 => 300,
                        _ => 0,
                    };
                    r[1..1 + width].copy_from_slice(&v.to_le_bytes()[..width]);
                } else {
                    r[1..1 + width].copy_from_slice(&nvm[at..at + width]);
                }
            }
            _ => return Some(Err(format!("unexpected request {p:02x?}"))),
        }
        Some(fault(p, &mut r).map(|()| r))
    });
    (hid, log)
}

fn blank_nvm() -> Vec<u8> {
    let mut n = vec![0; 0x2800];
    n[..2].copy_from_slice(&[0xE6, 0xFE]);
    n[37..40].copy_from_slice(&[3, 0x20, 8]);
    n[0x7F1..0x7F3].copy_from_slice(&16u16.to_le_bytes());
    n
}

#[test]
fn beta6_qsid_setter_reads_back_and_preserves_neighboring_nvm_bytes() {
    let nvm = blank_nvm();
    let (hid, log) = qsid_transaction(nvm, |_, _| Ok(()));
    hid.set_qmk_setting_u16(2, 55).unwrap();
    let requests = log.requests();
    assert!(requests.iter().any(|p| p[..2] == [0xFE, 11]));
    assert!(requests.iter().filter(|p| p[..2] == [0xFD, 0]).count() > 4);
    assert!(hid.ak820_editing_ready());
}

#[test]
fn beta6_defaults_match_getters_before_first_edit() {
    for (prefix, id, value) in [(0xfe, 3, 0), (0xfd, 22, 1)] {
        let (hid, log) = qsid_transaction(blank_nvm(), |_, _| Ok(()));
        hid.usb_send(&[prefix, 11, id, 0, value]).unwrap();
        assert!(!log.requests().iter().any(|p| p[1] == 11));
        assert!(hid.ak820_editing_ready());
    }
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_setting_edits_use_the_exact_namespace_only_after_authorization() {
    use crate::ak820_edit::Edit;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    for (id, value, prefix) in [
        (22, 0, 0xfd),
        (23, 1000, 0xfd),
        (3, 127, 0xfe),
        (2, 10_000, 0xfe),
    ] {
        let edit = Edit::Qsid { id, value };
        let (locked, log) = HidDevice::test_loaded_ak820_image(ImageContract::Beta6);
        let mut other = crate::ak820_update::Source::current();
        other.code = "ee".repeat(32);
        locked.test_set_update_source(other);
        assert_eq!(
            edit.execute(&locked, &cancel).unwrap_err(),
            "saved_writes_unavailable"
        );
        assert!(log.requests().is_empty());

        let (hid, log) = qsid_transaction(blank_nvm(), |p, reply| {
            if p[..2] == [0xfe, 5] {
                reply[0] = 0;
            }
            Ok(())
        });
        assert_eq!(edit.execute(&hid, &cancel).unwrap_err(), "device_locked");
        assert_eq!(log.requests().len(), 2);

        // Only this in-memory transport grants simulated write permission.
        let (hid, log) = qsid_transaction(blank_nvm(), |_, _| Ok(()));
        edit.execute(&hid, &cancel).unwrap();
        let requests = log.requests();
        let [lo, hi] = value.to_le_bytes();
        let packets: Vec<_> = requests
            .iter()
            .filter(|p| matches!(p[1], 10 | 11))
            .map(|p| p[..6].to_vec())
            .collect();
        assert_eq!(
            packets,
            [
                vec![prefix, 11, id as u8, 0, lo, hi],
                vec![prefix, 10, id as u8, 0, 0, 0],
            ]
        );
        assert_eq!(requests[0][..2], [0xfd, 1]);
        assert_eq!(requests[1][..2], [0xfe, 5]);
    }
}

#[test]
fn beta6_private_settings_never_fall_back_to_classic_vial() {
    for (id, lo, hi) in [(22, 0, 0), (23, 0xe8, 3)] {
        for failure in [false, true] {
            let (hid, log) = qsid_transaction(blank_nvm(), move |p, reply| {
                if failure && p[..2] == [0xfd, 10] {
                    reply[1] ^= 1;
                }
                Ok(())
            });
            assert!(hid.usb_send(&[0xfe, 11, id, 0, lo, hi]).is_err());
            assert!(log.requests().is_empty());
            let result = hid.usb_send(&[0xfd, 11, id, 0, lo, hi]);
            assert_eq!(result.is_err(), failure, "ID {id}: {result:?}");
            let packets = log.requests();
            let wire: Vec<_> = packets
                .iter()
                .filter(|p| matches!(p[1], 10 | 11))
                .map(|p| (p[0], p[1], p[2]))
                .collect();
            assert_eq!(wire, [(0xfd, 11, id), (0xfd, 10, id)]);
            if failure {
                assert_eq!(packets.last().unwrap()[..4], [0xfd, 10, id, 0]);
                assert!(!hid.ak820_editing_ready());
            }
        }
    }
}

#[test]
fn beta6_unchanged_effective_setting_skips_setter_and_blank_materialization() {
    let nvm = blank_nvm();
    let (hid, log) = qsid_transaction(nvm, |_, _| Ok(()));
    hid.set_qmk_setting_u16(2, 40).unwrap();
    assert!(!log.requests().iter().any(|p| p[..2] == [0xFE, 11]));
    assert!(hid.ak820_editing_ready());
}

#[test]
fn beta6_typed_setting_fault_latches_without_retry() {
    let (hid, log) = qsid_transaction(blank_nvm(), |p, _| {
        if p[..2] == [0xFE, 11] {
            Err("scripted setter timeout".into())
        } else {
            Ok(())
        }
    });
    assert!(hid.set_qmk_setting_u16(2, 55).is_err());
    let before = log.requests().len();
    assert!(hid.set_qmk_setting_u16(2, 60).is_err());
    assert_eq!(log.requests().len(), before);
    assert!(hid.ak820_failure().is_some());
}

#[test]
fn inactive_tap_dance_and_key_override_are_rejected_before_transport() {
    let (hid, log) =
        HidDevice::test_beta2_ak820_device(crate::app::ak820_profile::ProfileId::Main, true);
    assert!(hid.set_tap_dance(0, 4, 5, 6, 7, 200).is_err());
    assert!(log.requests().is_empty());
    let (hid, log) =
        HidDevice::test_beta2_ak820_device(crate::app::ak820_profile::ProfileId::Onehand, true);
    assert!(hid
        .set_key_override(
            0,
            crate::hid::KeyOverrideRecord {
                trigger: 4,
                replacement: 5,
                layers: 1,
                trigger_mods: 0,
                negative_mod_mask: 0,
                suppressed_mods: 0,
                options: 1,
            },
        )
        .is_err());
    assert!(log.requests().is_empty());
}

#[test]
fn active_typed_dynamic_rows_preserve_neighbor_nvm_and_verify_readback() {
    let (hid, log) = HidDevice::test_scripted_settings_transport();
    let mut nvm = vec![0; 0x2800];
    nvm[..2].copy_from_slice(&[0xE6, 0xFE]);
    nvm[37..40].copy_from_slice(&[3, 0x20, 8]);
    nvm[0x7F1..0x7F3].copy_from_slice(&16u16.to_le_bytes());
    // Sentinel in an unrelated, validly-preserved byte catches broad rewrites.
    nvm[0x1200] = 0xA5;
    let preserved = std::sync::Arc::new(std::sync::Mutex::new(None));
    let preserved_reply = preserved.clone();
    log.respond_by(move |p| {
        let mut r = [0u8; 32];
        match (p[0], p[1]) {
            (0xFD, 1) => r = status(),
            (0xFD, 0) => {
                let at = u16::from_be_bytes([p[2], p[3]]) as usize;
                let n = p[4] as usize;
                if at < 0xC700 || at + n > 0xEF00 {
                    return Some(Err("NVM bounds".into()));
                }
                r[..5].copy_from_slice(&p[..5]);
                r[5..5 + n].copy_from_slice(&nvm[at - 0xC700..at - 0xC700 + n]);
            }
            (0xFE, 13) if matches!(p[2], 1 | 2 | 5 | 6) => {
                let td = matches!(p[2], 1 | 2);
                let index = p[3] as usize;
                let at = crate::ak820_typed_storage::slot_offset(td, index).unwrap();
                if matches!(p[2], 2 | 6) {
                    nvm[at..at + 10].copy_from_slice(&p[4..14]);
                    r = *p;
                    r[0] = 0;
                } else {
                    r[0] = 0;
                    r[1..11].copy_from_slice(&nvm[at..at + 10]);
                }
            }
            _ => {
                return Some(Err(format!(
                    "unexpected dynamic transaction request {p:02x?}"
                )))
            }
        }
        if p[0] == 0xFD
            && p[1] == 0
            && u16::from_be_bytes([p[2], p[3]]) as usize == 0xC700
            && nvm[0x1200] == 0xA5
        {
            *preserved_reply.lock().unwrap() = Some(nvm[0x1200]);
        }
        Some(Ok(r))
    });
    hid.set_tap_dance(0, 4, 5, 6, 7, 200).unwrap();
    hid.set_key_override(
        0,
        crate::hid::KeyOverrideRecord {
            trigger: 4,
            replacement: 5,
            layers: 1,
            trigger_mods: 0,
            negative_mod_mask: 0,
            suppressed_mods: 0,
            options: 1,
        },
    )
    .unwrap();
    assert_eq!(*preserved.lock().unwrap(), Some(0xA5));
    let writes = log
        .requests()
        .iter()
        .filter(|p| p[0] == 0xFE && p[1] == 13 && matches!(p[2], 2 | 6))
        .count();
    assert_eq!(writes, 2);
}
