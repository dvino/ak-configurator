//! Scripted getter-only host checks; no positive released-ROM qualification.
use super::*;
use crate::app::ak820_profile::ProfileId;
use std::sync::atomic::AtomicU32;

#[test]
fn mcp_backup_read_only_gate_denies_setters_and_unknown_without_transport() {
    let session = super::super::ReadOnlyHidSession::default();
    let sent = AtomicU32::new(0);
    for packet in [
        &[0x05, 0, 0, 0, 0, 0][..],
        &[0xfe, 0x0b, 23, 0, 0, 0][..],
        &[0xff][..],
    ] {
        assert!(session
            .send(packet, || {
                sent.fetch_add(1, Ordering::Relaxed);
                Ok([0; 32])
            })
            .is_err());
    }
    assert_eq!(sent.load(Ordering::Relaxed), 0);
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_backup_failed_bootstrap_cannot_admit_diagnostic_capture() {
    let (mut hid, log) = HidDevice::test_ak820_device(false);
    hid.read_only = Some(super::super::ReadOnlyHidSession::default());
    log.respond_by(|_| Some(Ok([0; 32])));
    assert!(hid
        .ak820_diagnostic_bootstrap(&AtomicBool::new(false))
        .is_err());
    let count = log.requests().len();
    assert!(hid
        .ak820_capture_backup(&AtomicBool::new(false), &AtomicU32::new(0))
        .is_err());
    assert_eq!(log.requests().len(), count);
    assert!(!hid.ak820_editing_ready());
}

#[test]
fn no_capture_packets_for_current_unverified_or_previous_images() {
    for image in [
        Some(ImageContract::CurrentMain),
        Some(ImageContract::Beta5(ProfileId::Main)),
        None,
    ] {
        let (hid, log) = HidDevice::test_ak820_device(true);
        hid.ak820.as_ref().unwrap().lock().unwrap().image = image;
        for cancelled in [false, true] {
            let progress = AtomicU32::new(99);
            assert!(hid
                .ak820_capture_backup(&AtomicBool::new(cancelled), &progress)
                .is_err());
            assert_eq!(progress.load(Ordering::Acquire), 0);
            assert!(log.requests().is_empty());
        }
    }
}

fn reconciliation_fixture() -> (Vec<u8>, serde_json::Value) {
    // Host-only durable model, intentionally no ROM/trust injection.
    let mut nvm = vec![0; 0x2800];
    nvm[..2].copy_from_slice(&[0xe6, 0xfe]);
    nvm[37..40].copy_from_slice(&[3, 0x20, 8]);
    nvm[24] = 5;
    nvm[27] = 80;
    nvm[0x6a8..0x6c0].copy_from_slice(&crate::ak820_typed_storage::QmkSettings::default().encode());
    nvm[0x7f1] = 46;
    nvm[0x800..0x81e].fill(b'x');
    nvm[0x81e..0x82e].fill(0);
    // Both directions differ, so accidental swapping cannot pass.
    nvm[0x640..0x644].copy_from_slice(&[0, 4, 0, 5]);
    let rgb = crate::ak820_settings_backup::rgb_wire_for_profile(
        &nvm[24..32],
        false,
        ProfileId::Shortcuts,
    )
    .unwrap();
    let settings = crate::ak820_settings_model::settings_from_nvm(&nvm, &rgb, true).unwrap();
    (nvm, settings)
}

fn modeled_getter(p: &[u8], nvm: &[u8]) -> [u8; 32] {
    modeled_getter_for_image(p, nvm, ImageContract::Beta2(ProfileId::Shortcuts))
}

pub(crate) fn modeled_getter_for_image(p: &[u8], nvm: &[u8], image: ImageContract) -> [u8; 32] {
    let contract = image.matrix_profile().unwrap();
    let current = image == ImageContract::CurrentMain;
    let mut r = [0; 32];
    match (p[0], p.get(1).copied().unwrap_or(0)) {
        (4, _) => {
            r[..4].copy_from_slice(p);
            let at = 0x40 + p[1] as usize * 256 + p[2] as usize * 16 + p[3] as usize * 2;
            r[4..6].copy_from_slice(&nvm[at..at + 2]);
        }
        (0xfe, 3) => {
            let at = 0x640 + p[2] as usize * 4;
            r[..2].copy_from_slice(&nvm[at + 2..at + 4]);
            r[2..4].copy_from_slice(&nvm[at..at + 2]);
        }
        (2, 2) => {
            r[..2].copy_from_slice(p);
            r[5] = nvm[40];
        }
        (0xfe, 13) if p[2] == 0 => {
            r[0] = contract.capabilities.dynamic_entries.tap_dance;
            r[1] = contract.capabilities.dynamic_entries.combos;
            r[2] = contract.capabilities.dynamic_entries.key_overrides;
            if current {
                r[3] = 8;
                r[31] = 3;
            }
        }
        (0xfe, 9) => {
            r.fill(0xff);
            for (i, id) in contract
                .capabilities
                .runtime_qmk_settings_ids
                .iter()
                .filter(|&&id| id > u16::from_le_bytes([p[2], p[3]]))
                .take(16)
                .enumerate()
            {
                r[i * 2..i * 2 + 2].copy_from_slice(&id.to_le_bytes());
            }
        }
        (0x0c, _) => {
            r[0] = 0x0c;
            r[1] = 16;
        }
        (0x0d, _) => {
            r[0] = 0x0d;
            r[1] = if current { 0x10 } else { 0x20 };
        }
        (0x0e, _) => {
            r[..4].copy_from_slice(p);
            let at = 0x800 + u16::from_be_bytes([p[1], p[2]]) as usize;
            r[4..4 + p[3] as usize].copy_from_slice(&nvm[at..at + p[3] as usize]);
        }
        (0xfe | 0xfd, 10) => {
            let id = u16::from_le_bytes([p[2], p[3]]);
            let key = image.setting_key(p[0], id).unwrap();
            let value = if current {
                storage::KeyboardSettings::from_nvm(nvm)
                    .unwrap()
                    .get(key)
                    .unwrap()
            } else {
                crate::ak820_typed_storage::Extensions::decode_nvm(nvm)
                    .unwrap()
                    .settings
                    .get(id)
                    .unwrap()
            };
            r[1..3].copy_from_slice(&value.to_le_bytes());
            if current && storage::wire_width(key) == Some(1) {
                r[2] = p[2];
            }
            if !current && matches!(id, 1 | 3 | 22) {
                r[2] = 0xa5;
            }
        }
        (0xfe, 13) if current && matches!(p[2], 1 | 3 | 5 | 7) => {
            let (at, len) = match p[2] {
                1 => (0x6c4, 10),
                3 => (0x658, 10),
                5 => (0x718, 10),
                7 => (0x7c0, 6),
                _ => unreachable!(),
            };
            let start = at + len * usize::from(p[3]);
            r[1..1 + len].copy_from_slice(&nvm[start..start + len]);
        }
        (0xfe, 13) if p[2] == 1 || p[2] == 5 => {
            let extensions = crate::ak820_typed_storage::NonQsExtensions::decode_nvm(nvm).unwrap();
            let raw = if p[2] == 1 {
                extensions.tap_dance[p[3] as usize].encode()
            } else {
                extensions.key_overrides[p[3] as usize].encode()
            }
            .unwrap();
            r[1..11].copy_from_slice(&raw);
        }
        (0xfe, 13) if p[2] == 3 => {} // Fixture's empty Combo getter.
        (8, 0x41) => {
            r[..2].copy_from_slice(p);
            r[2..8].copy_from_slice(
                &crate::ak820_settings_backup::rgb_wire_for_profile(
                    &nvm[24..32],
                    false,
                    image.profile().unwrap(),
                )
                .unwrap(),
            );
        }
        _ => panic!("unexpected modeled getter"),
    }
    r
}

#[test]
fn beta7_reconciles_each_v4_qsid_and_rejects_any_mismatch() {
    let profile = ProfileId::Main;
    let image = ImageContract::CurrentMain;
    for value in [1, 300, 1000] {
        let mut nvm = crate::ak820_update::current_defaults().unwrap().to_vec();
        let mut qs = crate::ak820_current::decode_settings(&nvm[storage::QS]).unwrap();
        qs.set(3, 29).unwrap();
        qs.set(22, 1).unwrap();
        qs.set(23, 1).unwrap();
        qs.set(storage::CAPS_WORD_LANGUAGE, 0).unwrap();
        qs.set(storage::LEADER_TIMEOUT, value).unwrap();
        nvm[storage::QS].copy_from_slice(&qs.encode());
        let rgb = crate::ak820_settings_backup::rgb_wire_for_profile(&nvm[24..32], false, profile)
            .unwrap();
        let settings = crate::ak820_settings_model::settings_from_nvm_for_contract(
            &nvm,
            &rgb,
            true,
            Some(image),
        )
        .unwrap();
        let mut ids = Vec::new();
        assert!(
            capture_reconcile_getters(profile, image, &nvm, &settings, &mut |p| {
                if matches!(p, [0xfe | 0xfd, 10, ..]) {
                    ids.push(
                        image
                            .setting_key(p[0], u16::from_le_bytes([p[2], p[3]]))
                            .unwrap(),
                    );
                }
                Ok(modeled_getter_for_image(p, &nvm, image))
            })
            .unwrap()
        );
        assert_eq!(ids, image.qsid_ids());
        for id in ids {
            let mut hit = false;
            let result = capture_reconcile_getters(profile, image, &nvm, &settings, &mut |p| {
                assert!(!hit, "continued after failed QSID {id}");
                let mut reply = modeled_getter_for_image(p, &nvm, image);
                if p == image.setting_get(id).unwrap() {
                    reply[if id == storage::LEADER_TIMEOUT { 2 } else { 1 }] ^= 1;
                    hit = true;
                }
                Ok(reply)
            });
            assert!(hit && result.is_err(), "missed QSID {id}");
        }
    }
}

#[test]
fn capture_reconciles_all_modeled_durable_getters_and_allows_volatile_rgb_difference() {
    let (nvm, settings) = reconciliation_fixture();
    let mut requests = Vec::new();
    assert!(capture_reconcile_getters(
        ProfileId::Shortcuts,
        ImageContract::Beta2(ProfileId::Shortcuts),
        &nvm,
        &settings,
        &mut |p| {
            requests.push(p.to_vec());
            Ok(modeled_getter(p, &nvm))
        }
    )
    .unwrap());
    assert_eq!(requests.iter().filter(|p| p[0] == 4).count(), 498);
    assert_eq!(requests.iter().filter(|p| p[0] == 0x0e).count(), 2);
    assert!(!capture_reconcile_getters(
        ProfileId::Shortcuts,
        ImageContract::Beta2(ProfileId::Shortcuts),
        &nvm,
        &settings,
        &mut |p| {
            let mut r = modeled_getter(p, &nvm);
            if p == [8, 0x41] {
                r[7] = 81;
            }
            Ok(r)
        }
    )
    .unwrap());
}

#[test]
fn beta7_refuses_older_settings_without_sending_a_qsid_request() {
    use crate::ak820_qs_versioned_offline::{RecordVersion, SettingsRecord};
    for version in [RecordVersion::V1, RecordVersion::V2] {
        let mut nvm = crate::ak820_update::current_defaults().unwrap().to_vec();
        let settings = serde_json::Value::Null;
        nvm[storage::QS.start..storage::QS.start + 24]
            .copy_from_slice(&SettingsRecord::defaults(version).unwrap().encode());
        let image = ImageContract::CurrentMain;
        let result = capture_reconcile_getters(ProfileId::Main, image, &nvm, &settings, &mut |p| {
            assert!(!matches!(p, [0xfe | 0xfd, 10, ..]));
            Ok(modeled_getter_for_image(p, &nvm, image))
        });
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("Invalid settings header"));
    }
}

#[test]
fn capture_modeled_getter_mismatches_stop_in_each_durable_section() {
    let (nvm, settings) = reconciliation_fixture();
    // Corrupt distinct fields/packets to check every reconciliation section.
    for target in 0..13 {
        let mut hit = false;
        let result = capture_reconcile_getters(
            ProfileId::Shortcuts,
            ImageContract::Beta2(ProfileId::Shortcuts),
            &nvm,
            &settings,
            &mut |p| {
                let mut r = modeled_getter(p, &nvm);
                let field = match target {
                    0 if p[0] == 4 => Some(4),
                    1 if p.starts_with(&[0xfe, 3]) => Some(0),
                    2 if p.starts_with(&[0xfe, 3]) => Some(2),
                    3 if p == [2, 2] => Some(5),
                    4 if p == [0xfe, 13, 0] => Some(1),
                    5 if p == [0xfe, 9, 0, 0] => Some(0),
                    6 if p[0] == 0x0c => Some(1),
                    7 if p[0] == 0x0e && p[2] == 28 => Some(4),
                    8 if p.starts_with(&[0xfe, 10]) => Some(1),
                    9 if p.starts_with(&[0xfe, 13, 1]) => Some(1),
                    10 if p.starts_with(&[0xfe, 13, 5]) => Some(1),
                    11 if p.starts_with(&[0xfe, 13, 3]) => Some(1),
                    12 if p == [8, 0x41] => Some(3),
                    _ => None,
                };
                if let Some(field) = field {
                    r[field] ^= 1;
                    hit = true;
                }
                Ok(r)
            },
        );
        assert!(hit, "modeled section not exercised: {target}");
        assert!(result.is_err(), "mismatch accepted: {target}");
    }
}
