//! In-memory settings transactions for beta.7 and historical rejection tests.
//! No physical device or persistence across power loss is exercised.
use super::*;

fn status() -> [u8; 32] {
    let mut r = [0; 32];
    r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]);
    r
}

// Independent layout for the simulated keyboard. The C52 fixtures check real replies.
fn setting_slot(prefix: u8, id: u8) -> (usize, usize, u8) {
    match (prefix, id) {
        (0xfd, 22) => (17, 1, 0),
        (0xfd, 23) => (20, 2, 0),
        (0xfe, 1) => (5, 1, 0),
        (0xfe, 2) => (6, 2, 0),
        (0xfe, 3) => (16, 1, 0),
        (0xfe, 4) => (14, 2, 0),
        (0xfe, 5) => (22, 1, 0),
        (0xfe, 6) => (18, 2, 0),
        (0xfe, 7) => (8, 2, 0),
        (0xfe, 9..=17) => (32 + 2 * usize::from(id - 9), 2, 0),
        (0xfe, 18) => (10, 2, 0),
        (0xfe, 19) => (12, 2, 0),
        (0xfe, 20) => (23, 1, 0),
        (0xfe, 21) => (29, 2, 0),
        (0xfe, 22..=24) => (24, 1, 1 << (id - 22)),
        (0xfe, 25) => (25, 2, 0),
        (0xfe, 26) => (24, 1, 8),
        (0xfe, 27) => (27, 2, 0),
        _ => panic!("invalid selector {prefix:x} {id}"),
    }
}

const DEFAULTS: [u8; 52] = [
    81, 83, 4, 45, 255, 0, 40, 0, 200, 0, 0, 0, 80, 0, 175, 0, 0, 1, 136, 19, 44, 1, 5, 5, 0, 200,
    0, 0, 0, 0, 0, 0, 10, 0, 20, 0, 8, 0, 10, 0, 30, 0, 10, 0, 80, 0, 8, 0, 40, 0, 232, 163,
];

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
                if at < 0xD700 || at + n > 0xEF00 {
                    return Some(Err("NVM bounds".into()));
                }
                r[..5].copy_from_slice(&p[..5]);
                r[5..5 + n].copy_from_slice(&nvm[at - 0xD700..at - 0xD700 + n]);
            }
            (0xFE, 13) if (1..=8).contains(&p[2]) && p[3] < 8 => {
                let (base, len) = match p[2] {
                    1 | 2 => (0x6c4, 10),
                    3 | 4 => (0x658, 10),
                    5 | 6 => (0x718, 10),
                    7 | 8 => (0x7c0, 6),
                    _ => unreachable!(),
                };
                let at = base + len * usize::from(p[3]);
                r = *p;
                r[0] = 0;
                if p[2] % 2 == 0 {
                    nvm[at..at + len].copy_from_slice(&p[4..4 + len]);
                } else {
                    r[1..1 + len].copy_from_slice(&nvm[at..at + len]);
                }
            }
            (0xFD, 11) if matches!(p[2], 24 | 25) => {
                if p[2] == 24 {
                    nvm[3] = p[4];
                } else {
                    nvm[5] = (nvm[5] & !4) | (p[4] << 2);
                }
                r = *p;
                r[0] = 0;
            }
            (0xFD, 10) if matches!(p[2], 24 | 25) => {
                r[1] = if p[2] == 24 {
                    nvm[3]
                } else {
                    (nvm[5] >> 2) & 1
                };
                r[2] = p[2];
            }
            (0xFD | 0xFE, 11) => {
                let (at, width, mask) = setting_slot(p[0], p[2]);
                r = *p;
                r[0] = 0;
                let rec = &mut nvm[0x780..0x7b4];
                if rec.iter().all(|b| *b == 0) {
                    rec.copy_from_slice(&DEFAULTS);
                }
                if mask > 0 {
                    rec[at] = (rec[at] & !mask) | (p[4] * mask);
                } else {
                    rec[at..at + width].copy_from_slice(&p[4..4 + width]);
                }
                let mut c = 0xffffu16;
                for &b in &rec[..50] {
                    c ^= (b as u16) << 8;
                    for _ in 0..8 {
                        c = if c & 0x8000 != 0 {
                            (c << 1) ^ 0x1021
                        } else {
                            c << 1
                        };
                    }
                }
                rec[50..52].copy_from_slice(&c.to_le_bytes());
            }
            (0xFD | 0xFE, 10) => {
                let (at, width, mask) = setting_slot(p[0], p[2]);
                let rec = &nvm[0x780..0x7b4];
                let rec = if rec.iter().all(|b| *b == 0) {
                    &DEFAULTS[..]
                } else {
                    rec
                };
                r[2] = p[2];
                if mask > 0 {
                    r[1] = u8::from(rec[at] & mask != 0);
                } else {
                    r[1..1 + width].copy_from_slice(&rec[at..at + width]);
                }
            }
            _ => return Some(Err(format!("unexpected request {p:02x?}"))),
        }
        Some(fault(p, &mut r).map(|()| r))
    });
    (hid, log)
}

fn blank_nvm() -> Vec<u8> {
    let mut n = vec![0; 0x1800];
    n[..2].copy_from_slice(&[0xE6, 0xFE]);
    n[3] = 1;
    n[5] = 0x14;
    n[37..40].copy_from_slice(&[4, 0x20, 8]);
    n[0x7F1..0x7F3].copy_from_slice(&16u16.to_le_bytes());
    n
}

#[test]
fn beta7_qsid_setter_reads_back_and_preserves_neighboring_nvm_bytes() {
    let nvm = blank_nvm();
    let (hid, log) = qsid_transaction(nvm, |_, _| Ok(()));
    hid.set_qmk_setting_u16(2, 55).unwrap();
    let requests = log.requests();
    assert!(requests.iter().any(|p| p[..2] == [0xFE, 11]));
    assert!(requests.iter().filter(|p| p[..2] == [0xFD, 0]).count() > 4);
    assert!(hid.ak820_editing_ready());
}

#[test]
fn beta7_defaults_match_getters_before_first_edit() {
    for (prefix, id, value) in [(0xfe, 3, 0), (0xfd, 22, 1), (0xfd, 25, 1)] {
        let (hid, log) = qsid_transaction(blank_nvm(), |_, _| Ok(()));
        hid.usb_send(&[prefix, 11, id, 0, value]).unwrap();
        assert!(!log.requests().iter().any(|p| p[1] == 11));
        assert!(hid.ak820_editing_ready());
    }
}

#[test]
fn beta7_reselecting_saved_layer_sends_one_fd24_and_checks_it() {
    for mask in [1, 2, 4, 8, 16, 32] {
        let mut nvm = blank_nvm();
        nvm[3] = mask;
        let (hid, log) = qsid_transaction(nvm, |_, _| Ok(()));
        hid.usb_send(&[0xfd, 11, 24, 0, mask]).unwrap();
        let requests = log.requests();
        let edits: Vec<_> = requests
            .iter()
            .filter(|p| matches!(p[1], 10 | 11))
            .map(|p| &p[..5])
            .collect();
        assert_eq!(edits, [[0xfd, 11, 24, 0, mask], [0xfd, 10, 24, 0, 0]]);
        assert_eq!(
            requests
                .iter()
                .filter(|p| p[..2] == [0xfd, 0])
                .map(|p| usize::from(p[4]))
                .sum::<usize>(),
            2 * storage::SIZE
        );
        assert!(hid.ak820_editing_ready());
    }
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_setting_edits_use_the_exact_namespace_only_after_authorization() {
    use crate::ak820_edit::Edit;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    for (id, value, prefix) in [
        (22, 1, 0xfe),
        (23, 1, 0xfe),
        (21, 1023, 0xfe),
        (22, 0, 0xfd),
        (23, 1000, 0xfd),
        (24, 16, 0xfd),
        (25, 0, 0xfd),
        (3, 127, 0xfe),
        (2, 10_000, 0xfe),
    ] {
        let edit = Edit::Qsid {
            namespace: Some(if prefix == 0xfd {
                crate::ak820_edit::Namespace::Ak820
            } else {
                crate::ak820_edit::Namespace::Vial
            }),
            id,
            value,
        };
        let (locked, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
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
fn beta7_private_settings_never_fall_back_to_classic_vial() {
    for (id, lo, hi) in [(22, 0, 0), (23, 0xe8, 3)] {
        for failure in [false, true] {
            let (hid, log) = qsid_transaction(blank_nvm(), move |p, reply| {
                if failure && p[..2] == [0xfd, 10] {
                    reply[1] ^= 1;
                }
                Ok(())
            });
            assert!(hid.usb_send(&[0xfe, 11, id, 0, 2, 0]).is_err());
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
fn beta7_unchanged_effective_setting_skips_setter_and_blank_materialization() {
    let nvm = blank_nvm();
    let (hid, log) = qsid_transaction(nvm, |_, _| Ok(()));
    hid.set_qmk_setting_u16(2, 40).unwrap();
    assert!(!log.requests().iter().any(|p| p[..2] == [0xFE, 11]));
    assert!(hid.ak820_editing_ready());
}

#[test]
fn beta7_typed_setting_fault_latches_without_retry() {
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
    let mut nvm = blank_nvm();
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
                if at < 0xD700 || at + n > 0xEF00 {
                    return Some(Err("NVM bounds".into()));
                }
                r[..5].copy_from_slice(&p[..5]);
                r[5..5 + n].copy_from_slice(&nvm[at - 0xD700..at - 0xD700 + n]);
            }
            (0xFE, 13) if (1..=8).contains(&p[2]) => {
                let (base, len) = match p[2] {
                    1 | 2 => (0x6c4, 10),
                    3 | 4 => (0x658, 10),
                    5 | 6 => (0x718, 10),
                    7 | 8 => (0x7c0, 6),
                    _ => unreachable!(),
                };
                let at = base + len * usize::from(p[3]);
                r = *p;
                r[0] = 0;
                if p[2] % 2 == 0 {
                    nvm[at..at + len].copy_from_slice(&p[4..4 + len]);
                } else {
                    r[1..1 + len].copy_from_slice(&nvm[at..at + len]);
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
            && u16::from_be_bytes([p[2], p[3]]) as usize == 0xD700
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
    hid.set_combo(7, [4, 5, 6, 7], 8).unwrap();
    hid.set_alt_repeat_key(7, 4, 0x0105, 0x12, 10).unwrap();
    assert_eq!(*preserved.lock().unwrap(), Some(0xA5));
    let writes = log
        .requests()
        .iter()
        .filter(|p| p[0] == 0xFE && p[1] == 13 && matches!(p[2], 2 | 4 | 6 | 8))
        .count();
    assert_eq!(writes, 4);
}

#[test]
fn beta7_shared_page_faults_stop_and_latch_both_dynamic_setters() {
    // TD row 7 and KO row 0 overlap the same physical flash page.
    for (setter, fault) in [(2, 0), (2, 1), (2, 2), (6, 0), (6, 1), (6, 2)] {
        let (hid, log) = HidDevice::test_scripted_settings_transport();
        let mut nvm = blank_nvm();
        let mut written = false;
        log.respond_by(move |p| {
            let mut r = [0u8; 32];
            match (p[0], p[1]) {
                (0xfd, 1) => r = status(),
                (0xfd, 0) => {
                    let at = u16::from_be_bytes([p[2], p[3]]) as usize;
                    let len = usize::from(p[4]);
                    if at < 0xd700 || at + len > 0xef00 {
                        return Some(Err("NVM bounds".into()));
                    }
                    r[..5].copy_from_slice(&p[..5]);
                    r[5..5 + len].copy_from_slice(&nvm[at - 0xd700..at - 0xd700 + len]);
                }
                (0xfe, 13) if p[2] == setter => {
                    written = true;
                    let at = if setter == 2 { 0x6c4 + 7 * 10 } else { 0x718 };
                    nvm[at..at + 10].copy_from_slice(&p[4..14]);
                    if fault == 2 {
                        let sibling = if setter == 2 { 0x718 } else { 0x6c4 + 7 * 10 };
                        nvm[sibling] ^= 1;
                    }
                    if fault == 0 {
                        return Some(Err("injected SET timeout".into()));
                    }
                    r = *p;
                    r[0] = 0;
                }
                (0xfe, 13) if written && p[2] == setter - 1 => {
                    let at = if setter == 2 { 0x6c4 + 7 * 10 } else { 0x718 };
                    r[1..11].copy_from_slice(&nvm[at..at + 10]);
                    if fault == 1 {
                        r[1] ^= 1;
                    }
                }
                _ => return Some(Err(format!("unexpected request {p:02x?}"))),
            }
            Some(Ok(r))
        });
        let edit = || {
            if setter == 2 {
                hid.set_tap_dance(7, 4, 5, 6, 7, 200)
            } else {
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
            }
        };
        assert!(edit().is_err(), "setter={setter}, fault={fault}");
        let requests = log.requests();
        assert_eq!(
            requests
                .iter()
                .filter(|p| p[..3] == [0xfe, 13, setter])
                .count(),
            1
        );
        if fault == 0 {
            assert_eq!(requests.last().unwrap()[..3], [0xfe, 13, setter]);
        } else if fault == 1 {
            assert_eq!(requests.last().unwrap()[..3], [0xfe, 13, setter - 1]);
        }
        assert!(hid.ak820_failure().is_some());
        let count = requests.len();
        assert!(edit().is_err());
        assert_eq!(log.requests().len(), count, "latched write sent I/O");
    }
}

#[test]
fn beta7_macro_exact_capacity_and_overflow_before_io() {
    let (hid, log) = HidDevice::test_scripted_settings_transport();
    let mut uploaded = Vec::<u8>::new();
    log.respond_by(move |p| {
        let mut r = [0u8; 32];
        match (p[0], p[1]) {
            (0xfd, 1) => r = status(),
            (0xfe, 5) => {
                r.fill(0xff);
                r[..6].copy_from_slice(&[1, 0, 0, 0, 0, 5]);
            }
            (0x0f, _) => {
                let offset = u16::from_be_bytes([p[1], p[2]]) as usize;
                if offset != uploaded.len() {
                    return Some(Err("unexpected offset".into()));
                }
                uploaded.extend_from_slice(&p[4..4 + usize::from(p[3])]);
                r = *p;
            }
            (0xfd, 0) if p[2..5] == [0xde, 0xf0, 3] => {
                r[..5].copy_from_slice(&p[..5]);
                r[6..8].copy_from_slice(&(uploaded.len() as u16).to_le_bytes());
            }
            (0x0e, _) => {
                let offset = u16::from_be_bytes([p[1], p[2]]) as usize;
                let len = usize::from(p[3]);
                r[..4].copy_from_slice(&p[..4]);
                r[4..4 + len].copy_from_slice(&uploaded[offset..offset + len]);
            }
            _ => return Some(Err(format!("unexpected request {p:02x?}"))),
        }
        Some(Ok(r))
    });
    let mut exact = vec![b'a'; 4096 - 16];
    exact.extend([0; 16]);
    let mut oversized = exact.clone();
    oversized.push(0);
    assert!(hid.set_macro_buffer(&oversized).is_err());
    assert!(log.requests().is_empty());
    hid.set_macro_buffer(&exact).unwrap();
    let writes: Vec<_> = log
        .requests()
        .into_iter()
        .filter(|p| p[0] == 0x0f)
        .collect();
    assert_eq!(
        writes.iter().map(|p| usize::from(p[3])).sum::<usize>(),
        4096
    );
    assert_eq!(writes.last().unwrap()[3], 8);
    assert!(hid.ak820_editing_ready());
}
