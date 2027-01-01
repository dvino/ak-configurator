//! Synthetic, preverified beta.7 connection reads; no CODE identity or hardware is verified.
use super::*;
use crate::ak820_storage::{self as storage, CAPS_WORD_LANGUAGE, LEADER_TIMEOUT};

const VIAL_IDS: [u16; 26] = [
    1, 2, 3, 4, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
];

fn test_device() -> crate::device::Device {
    crate::device::Device {
        name: "synthetic beta.7".into(),
        manufacturer: "AJAZZ".into(),
        vendor_id: crate::ak820::VID,
        product_id: crate::ak820::PID,
        serial_number: String::new(),
        bus_type: "USB".into(),
        path: "offline-script".into(),
        instance_token: String::new(),
        firmware: crate::firmware::FirmwareProtocol::Vial,
    }
}

pub(super) fn beta7_scripted(
    alter: Option<&'static str>,
) -> (crate::hid::HidDevice, crate::hid::TestHidRecorder) {
    scripted_with(alter, |_, _| Ok(()))
}

fn scripted(
    fault: impl Fn(&[u8; 32], &mut [u8; 32]) -> Result<(), String> + Send + 'static,
) -> (crate::hid::HidDevice, crate::hid::TestHidRecorder) {
    scripted_with(None, fault)
}

fn scripted_with(
    alter: Option<&'static str>,
    fault: impl Fn(&[u8; 32], &mut [u8; 32]) -> Result<(), String> + Send + 'static,
) -> (crate::hid::HidDevice, crate::hid::TestHidRecorder) {
    use crate::ak820_rgb::SLOT_MAP;
    let (hid, log) =
        crate::hid::HidDevice::test_preverified_ak820_image(crate::ak820::ImageContract::CurrentMain);
    let image = hid.ak820_image().unwrap();
    let mut compressed = Vec::new();
    lzma_rs::xz_compress(
        &mut &include_bytes!("../../assets/ak820/layout.json")[..],
        &mut compressed,
    )
    .unwrap();
    let demo: serde_json::Value =
        serde_json::from_str(include_str!("../../assets/ak820/demo-keymap.json")).unwrap();
    let base: Vec<u16> = demo["base_layer"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u16)
        .collect();
    let mut nvm = storage::fresh_settings();
    nvm[..2].copy_from_slice(&[0xE6, 0xFE]);
    nvm[37..40].copy_from_slice(&image.schema().to_le_bytes()[..3]);
    for layer in 0..6 {
        for (i, &code) in base.iter().enumerate() {
            let row = i / 8;
            let col = i % 8;
            let at = 0x40 + layer * 256 + row * 16 + col * 2;
            nvm[at..at + 2].copy_from_slice(&(if layer == 0 { code } else { 1 }).to_be_bytes());
        }
        for dir in 0..2 {
            let at = 0x640 + layer * 4 + (1 - dir) * 2;
            nvm[at..at + 2]
                .copy_from_slice(&(0x80 + (dir as u16) * 16 + layer as u16).to_be_bytes());
        }
    }
    nvm[0x7F1..0x7F3].copy_from_slice(&16u16.to_le_bytes());
    nvm[0x18] = 5;
    nvm[0x19] = 80;
    nvm[0x1A] = 200;
    nvm[0x1B] = 100;
    nvm[0x1C] = 42;
    if alter == Some("old_qs") {
        let legacy = crate::ak820_qs_versioned_offline::SettingsRecord::defaults(
            crate::ak820_qs_versioned_offline::RecordVersion::V1,
        )
        .unwrap()
        .encode();
        nvm[storage::QS.start..storage::QS.start + legacy.len()].copy_from_slice(&legacy);
    } else if matches!(alter, Some("v4") | Some("bad_crc")) {
        let mut record = crate::ak820_current::decode_settings(&[0; 52]).unwrap();
        record.set(3, 9).unwrap();
        record.set(LEADER_TIMEOUT, 456).unwrap();
        nvm[storage::QS].copy_from_slice(&record.encode());
        if alter == Some("bad_crc") {
            nvm[storage::QS.end - 1] ^= 1;
        }
    }
    let ids = VIAL_IDS;
    let modes: Vec<u8> = image.rgb_modes().to_vec();
    let counts = image.dynamic_counts();
    let mut nvm_passes = 0usize;
    let mut direct = crate::ak820_rgb::direct::tests::Fake::default();
    let mut mode = [2, 0, 42, 80, 200, 100];
    log.respond_by(move |p| {
        let mut r = [0u8; 32];
        match (p[0], p[1]) {
            (1, _) => r[..3].copy_from_slice(&[1, 0, 9]),
            (4 | 5, 0) if alter == Some("shared") && p[2..4] == [0, 0] => {
                if p[0] == 5 {
                    nvm[0x40..0x42].copy_from_slice(&p[4..6]);
                }
                r[..4].copy_from_slice(&p[..4]);
                r[4..6].copy_from_slice(&nvm[0x40..0x42]);
            }
            (0xFE, 0) => {
                r[..4].copy_from_slice(&6u32.to_le_bytes());
                r[4..12].copy_from_slice(&crate::ak820::VIAL_UID.to_le_bytes());
            }
            (0xFE, 1) => r[..4].copy_from_slice(&(compressed.len() as u32).to_le_bytes()),
            (0xFE, 2) => {
                let at = u32::from_le_bytes(p[2..6].try_into().unwrap()) as usize * 32;
                if at >= compressed.len() {
                    return Some(Err("definition block outside fixture".into()));
                }
                let n = (compressed.len() - at).min(32);
                r[..n].copy_from_slice(&compressed[at..at + n]);
            }
            (0x11, _) => {
                r[0] = 0x11;
                r[1] = 6;
            }
            (0x0C, _) => {
                r[0] = 0x0C;
                r[1] = 16;
            }
            (0x0D, _) => r[..3].copy_from_slice(&[0x0D, 0x10, 0]),
            (0xFE, 13) if p[2] == 0 => {
                r[..4].copy_from_slice(&[counts.0, counts.1, counts.2, counts.3]);
                r[31] = counts.4;
            }
            (0x12, _) => {
                let at = u16::from_be_bytes([p[1], p[2]]) as usize;
                let n = p[3] as usize;
                r[..4].copy_from_slice(&p[..4]);
                r[4..4 + n].copy_from_slice(&nvm[0x40 + at..0x40 + at + n]);
            }
            (0xFE, 3) => {
                let layer = p[2] as usize;
                // Vial getter emits CCW then CW. Storage is CW then CCW.
                let at = 0x640 + layer * 4;
                r[..2].copy_from_slice(&nvm[at + 2..at + 4]);
                r[2..4].copy_from_slice(&nvm[at..at + 2]);
            }
            (0x0E, _) => {
                r[..4].copy_from_slice(&p[..4]);
            }
            (0xFE, 13) if p[2] == 3 => {}
            (0xFE, 13) if p[2] == 1 => {
                r[0] = 0;
                r[9..11].copy_from_slice(&200u16.to_le_bytes());
            }
            (0xFE, 13) if matches!(p[2], 5 | 7) => {
                r[0] = 0;
            }
            (0xFE, 13) if matches!(p[2], 2 | 4 | 6 | 8) => {
                return Some(Err(
                    "read-only connection issued a typed setter opcode".into()
                ));
            }
            (0xFE, 9) => {
                r.fill(0xFF);
                let mut q = ids.iter().copied().chain([0xFFFF]).collect::<Vec<_>>();
                q.retain(|id| *id > u16::from_le_bytes([p[2], p[3]]));
                for (i, id) in q.iter().take(16).enumerate() {
                    r[i * 2..i * 2 + 2].copy_from_slice(&id.to_le_bytes());
                }
            }
            (0xFE | 0xFD, 10) => {
                let id = u16::from_le_bytes([p[2], p[3]]);
                // Wire defaults are intentionally independent of the NVM codec.
                let v: u16 = match (p[0], id) {
                    (0xfd, 22) => 1,
                    (0xfd, 23) if alter == Some("v4") => 456,
                    (0xfd, 23) => 300,
                    (0xfd, 24 | 25) => 1,
                    (0xfe, 3) if alter == Some("v4") => 9,
                    (0xfe, 1 | 3 | 18 | 21..=24 | 26 | 27) => 0,
                    (0xfe, 2 | 17) => 40,
                    (0xfe, 4) => 175,
                    (0xfe, 5 | 20) => 5,
                    (0xfe, 6) => 5000,
                    (0xfe, 7 | 25) => 200,
                    (0xfe, 9 | 12 | 14) => 10,
                    (0xfe, 10) => 20,
                    (0xfe, 11 | 16) => 8,
                    (0xfe, 13) => 30,
                    (0xfe, 15 | 19) => 80,
                    _ => panic!("unexpected QSID {id}"),
                };
                r[1..3].copy_from_slice(&v.to_le_bytes());
                if (p[0] == 0xfe && matches!(id, 1 | 3 | 5 | 20 | 22..=24 | 26))
                    || (p[0] == 0xfd && matches!(id, 22 | 24 | 25))
                {
                    r[2] = p[2];
                }
            }
            (8, 0x40) => r[..5].copy_from_slice(&[8, 0x40, 1, 0, 160]),
            (8, 0x41) => {
                r[..2].copy_from_slice(&[8, 0x41]);
                r[2..8].copy_from_slice(&mode);
            }
            (7, 0x41) if alter == Some("shared") => {
                mode.copy_from_slice(&p[2..8]);
                r = *p;
            }
            (7, _) | (8, 0x45..=0x47) if alter == Some("shared") => {
                return Some(direct.send(p).map_err(|e| e.to_string()));
            }
            (8, 0x42) => {
                r.fill(0xFF);
                r[..2].copy_from_slice(&[8, 0x42]);
                for (i, e) in modes.iter().filter(|&&e| e != 0).enumerate() {
                    r[2 + i * 2..4 + i * 2].copy_from_slice(&(*e as u16).to_le_bytes());
                }
            }
            (8, 0x43) => r[..4].copy_from_slice(&[8, 0x43, 82, 0]),
            (8, 0x44) => {
                let idx = p[2] as usize;
                let slot = SLOT_MAP[idx];
                r[..7].copy_from_slice(&[8, 0x44, p[2], p[3], 4, slot >> 3, slot & 7]);
            }
            (0xFD, 0) => {
                let at = u16::from_be_bytes([p[2], p[3]]) as usize;
                let n = p[4] as usize;
                r[..5].copy_from_slice(&p[..5]);
                if at == 0xD700 {
                    nvm_passes += 1;
                }
                r[5..5 + n].copy_from_slice(&nvm[at - 0xD700..at - 0xD700 + n]);
                if alter == Some("nvm") && nvm_passes > 2 && at == 0xD700 {
                    r[5] ^= 1;
                }
            }
            (0xFD, 1) => r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]),
            (0xFE, 5) => {
                r.fill(0xFF);
                r[..6].copy_from_slice(&[u8::from(alter == Some("shared")), 0, 0, 0, 0, 5]);
            }
            _ => return Some(Err(format!("unexpected beta7 request: {p:02x?}"))),
        }
        if alter == Some("storage") && p[..2] == [0xFD, 1] {
            r[2] = 0;
        }
        if alter == Some("td") && p[..3] == [0xFE, 13, 1] {
            r[1] ^= 1;
        }
        if alter == Some("ko") && p[..3] == [0xFE, 13, 5] {
            r[1] ^= 1;
        }
        if alter == Some("qcount") && p[..2] == [0xFE, 13] && p[2] == 0 {
            r[0] = r[0].wrapping_add(1);
        }
        if alter == Some("keymap") && p[0] == 0x12 {
            r[4] ^= 1;
        }
        if (alter == Some("typed") && p[..2] == [0xFE, 10])
            || (alter == Some("leader") && p[..4] == [0xFD, 10, 23, 0])
            || (alter == Some("caps") && p[..4] == [0xFD, 10, 22, 0])
            || (alter == Some("layer") && p[..4] == [0xFD, 10, 24, 0])
            || (alter == Some("oneshot") && p[..4] == [0xFD, 10, 25, 0])
        {
            r[1] ^= 1;
        }
        if alter == Some("definition") && p[..2] == [0xFE, 2] {
            r[0] ^= 1;
        }
        if alter == Some("mixed") && p[..2] == [0xFE, 9] {
            r[16..20].copy_from_slice(&[22, 0, 23, 0]);
        }
        if alter == Some("duplicate") && p[..2] == [0xFE, 9] {
            r[16..18].copy_from_slice(&[19, 0]);
        }
        if alter == Some("qsid") && p[..2] == [0xFE, 9] {
            r[..2].copy_from_slice(&0x7777u16.to_le_bytes());
        }
        Some(fault(p, &mut r).map(|_| r))
    });
    (hid, log)
}

fn assert_read_only(log: &crate::hid::TestHidRecorder) {
    let requests = log.requests();
    assert!(!requests.is_empty() && requests.len() < 2500);
    for p in &requests {
        assert!(
            matches!(p[0], 1 | 0x0C | 0x0D | 0x0E | 0x11 | 0x12)
                || (p[0] == 8 && matches!(p[1], 0x40..=0x44))
                || (p[0] == 0xFD && p[1] <= 1)
                || matches!(&p[..4], [0xFD, 10, 22..=25, 0])
                || (p[0] == 0xFE
                    && (matches!(p[1], 0..=3 | 5 | 9 | 10)
                        || (p[1] == 13 && matches!(p[2], 0 | 1 | 3 | 5 | 7)))),
            "non-read packet"
        );
    }
    assert!(log
        .requests()
        .iter()
        .all(|p| !matches!(p[0], 0x05 | 0x07 | 0x0F)));
    assert!(log.requests().iter().all(
        |p| !(p[0] == 0xFE && (matches!(p[1], 6..=8) || (p[1] == 13 && matches!(p[2], 2 | 6))))
    ));
}

#[test]
fn preverified_beta7_complete_synthetic_read() {
    let (hid, log) = beta7_scripted(None);
    let result = load_verified_ak820(&test_device(), hid, |_| Ok(())).unwrap();
    assert_eq!(result.layer_count, 6);
    assert_eq!(result.layout.layers.len(), 6);
    assert_eq!(result.supported_qmk_settings, VIAL_IDS);
    let behavior = result.ak820_key_behavior.as_ref().unwrap();
    assert_eq!(behavior.get(2).unwrap(), result.combo_term.unwrap());
    assert_eq!(behavior.get(3).unwrap(), 0);
    assert_eq!(behavior.get(CAPS_WORD_LANGUAGE).unwrap(), 1);
    assert_eq!(behavior.get(LEADER_TIMEOUT).unwrap(), 300);
    assert!(result.hid_device.as_ref().unwrap().ak820_editing_ready());
    assert_read_only(&log);
    let (hid, _) = beta7_scripted(Some("v4"));
    let saved = load_verified_ak820(&test_device(), hid, |_| Ok(())).unwrap();
    let behavior = saved.ak820_key_behavior.unwrap();
    assert_eq!(behavior.get(3).unwrap(), 9);
    assert_eq!(behavior.get(LEADER_TIMEOUT).unwrap(), 456);
    let ids: Vec<_> = log
        .requests()
        .iter()
        .filter(|p| matches!(p[0], 0xFD | 0xFE) && p[1] == 10)
        .map(|p| (p[0], p[2]))
        .collect();
    assert_eq!(
        ids,
        VIAL_IDS
            .into_iter()
            .map(|id| (0xfe, id as u8))
            .chain((22..=25).map(|id| (0xfd, id)))
            .collect::<Vec<_>>()
    );
}

#[test]
fn preverified_beta7_rejects_mismatches_and_storage_fault() {
    for fault in [
        "definition",
        "keymap",
        "typed",
        "leader",
        "caps",
        "layer",
        "oneshot",
        "mixed",
        "duplicate",
        "qcount",
        "qsid",
        "nvm",
        "storage",
        "td",
        "ko",
        "old_qs",
        "bad_crc",
    ] {
        let (hid, log) = beta7_scripted(Some(fault));
        assert!(
            load_verified_ak820(&test_device(), hid, |_| Ok(())).is_err(),
            "{fault}"
        );
        assert_read_only(&log);
    }
}

#[test]
fn older_preverified_images_are_rejected_before_hid_reads() {
    use crate::ak820::ImageContract::*;
    use crate::app::ak820_profile::ProfileId::Main;
    for image in [Alpha3, Beta2(Main), Beta3(Main), Beta4(Main), Beta5(Main)] {
        let (hid, log) = crate::hid::HidDevice::test_preverified_ak820_image(image);
        assert!(load_verified_ak820(&test_device(), hid, |_| Ok(())).is_err());
        assert!(log.requests().is_empty());
    }
}

#[test]
fn beta7_public_definition_matches_exact_image_identity() {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../assets/ak820/layout.json")).unwrap();
    let mut canonical = serde_json::to_vec_pretty(&json).unwrap();
    canonical.push(b'\n');
    let identity = crate::ak820::ImageContract::CurrentMain
        .matrix_profile()
        .unwrap()
        .settings_identity
        .as_ref()
        .unwrap();
    assert_eq!(
        crate::ak820_settings_backup::sha256(&canonical),
        identity.definition_sha256
    );
}

#[test]
fn beta7_blank_qs_defaults_and_legacy_record_rejection() {
    let blank = [0; 52];
    let qs = crate::ak820_current::decode_settings(&blank).unwrap();
    for (id, value) in [
        (1, 0),
        (2, 40),
        (3, 0),
        (4, 175),
        (6, 5000),
        (7, 200),
        (18, 0),
        (19, 80),
        (22, 0),
        (23, 0),
        (CAPS_WORD_LANGUAGE, 1),
        (LEADER_TIMEOUT, 300),
    ] {
        assert_eq!(qs.get(id).unwrap(), value);
    }
    let legacy = crate::ak820_qs_versioned_offline::SettingsRecord::defaults(
        crate::ak820_qs_versioned_offline::RecordVersion::V1,
    )
    .unwrap()
    .encode();
    assert!(crate::ak820_current::decode_settings(&legacy).is_err());
}

#[test]
fn complete_verified_connection_reads_actual_definition_and_all_settings() {
    let (hid, log) = scripted(|_, _| Ok(()));
    assert!(!hid.ak820_editing_ready());
    let result = load_verified_ak820(&test_device(), hid, |_| Ok(())).unwrap();
    assert_eq!(result.layer_count, 6);
    assert_eq!(result.layout.keys.len(), 83);
    assert_eq!(result.layout.layers.len(), 6);
    assert!(result.layout.layers.iter().all(|layer| layer.len() == 83));
    let unique: std::collections::HashSet<_> = result
        .layout
        .keys
        .iter()
        .map(|key| (key.row, key.col))
        .collect();
    assert_eq!(unique.len(), 83);
    for layer in 0..6 {
        for (i, encoder) in result.layout.encoders.iter().enumerate() {
            assert_eq!(
                result.layout.encoder_layers[layer][i],
                if encoder.direction == 0 {
                    0x80 + layer as u16
                } else {
                    0x90 + layer as u16
                }
            );
        }
    }
    let demo: serde_json::Value =
        serde_json::from_str(include_str!("../../assets/ak820/demo-keymap.json")).unwrap();
    for (i, key) in result.layout.keys.iter().enumerate() {
        let expected = demo["base_layer"][key.row as usize * 8 + key.col as usize]
            .as_u64()
            .unwrap() as u16;
        assert_eq!(result.layout.layers[0][i].vial_keycode(), expected);
        assert_eq!(result.layout.layers[5][i].vial_keycode(), 1);
    }
    assert_eq!(result.macro_texts.len(), 16);
    assert!(result.macro_texts.iter().all(|m| m.is_empty()));
    assert_eq!(result.combo_entries.len(), 8);
    assert_eq!(
        (
            result.rgb_settings.effect,
            result.rgb_settings.max_brightness,
            result.rgb_settings.brightness
        ),
        (2, 160, 100)
    );
    assert_eq!(
        result.rgb_settings.supported_effects,
        vec![0, 1, 2, 6, 13, 14, 31]
    );
    assert!(result.vial_features.repeat_key && result.vial_features.alt_repeat_key);
    assert!(result.vial_features.persistent_default_layer && result.vial_features.layer_lock);
    assert!(result.about_info.qmk_settings);
    assert!(result.mouse_keys_settings.supported);
    assert!(result.layout.live_features.is_empty());
    assert!(!result.layout.live_features.extended_host_protocol);
    assert_eq!(
        (
            result.rgb_settings.speed,
            result.rgb_settings.hue,
            result.rgb_settings.saturation
        ),
        (42, 80, 200)
    );
    assert_eq!(result.about_info.macro_memory_bytes, Some(4096));
    assert!(!result.supports_rmk_native_key_actions);
    assert_eq!(result.supported_qmk_settings.len(), 26);
    assert_eq!(result.alt_repeat_entries.len(), 8);
    assert_eq!(result.tap_dance_entries.len(), 8);
    assert_eq!(result.key_override_entries.len(), 8);
    assert!(result.hid_device.as_ref().unwrap().ak820_editing_ready());
    assert_read_only(&log);
}

#[test]
fn required_read_timeouts_never_return_a_partial_success() {
    for prefix in [
        vec![0x12],
        vec![0x0E],
        vec![0xFE, 13, 3],
        vec![0xFE, 13, 1],
        vec![0xFE, 13, 5],
        vec![0xFE, 13, 7],
        vec![0xFE, 10],
        vec![0xFD, 10, 22],
        vec![0xFD, 10, 23],
        vec![0xFD, 10, 24],
        vec![0xFD, 10, 25],
        vec![0xFD, 0],
        vec![8, 0x44],
        vec![0xFE, 3],
        vec![8, 0x41],
    ] {
        let target = prefix.clone();
        let (hid, log) = scripted(move |p, _| {
            if p.starts_with(&target) {
                Err("offline injected timeout".into())
            } else {
                Ok(())
            }
        });
        assert!(
            load_verified_ak820(&test_device(), hid, |_| Ok(())).is_err(),
            "prefix {prefix:x?}"
        );
        assert_read_only(&log);
        assert_eq!(
            log.requests()
                .iter()
                .filter(|p| p.starts_with(&prefix))
                .count(),
            1,
            "failed reads must not retry for {prefix:x?}"
        );
    }
}

#[test]
fn malformed_required_payloads_and_wrong_capacities_are_rejected() {
    // Encoder replies have no status/length marker in Vial: transport failure
    // is covered above; arbitrary four-byte encoder data cannot signal truncation.
    for case in 0..15 {
        let (hid, log) = scripted(move |p, r| {
            match case {
                0 if p[0] == 0x12 => r[3] ^= 1,
                1 if p[0] == 0x0E => r[4] = 0xFF,
                2 if p[..3] == [0xFE, 13, 3] => r[0] = 1,
                3 if p[..2] == [8, 0x41] => r[7] = 161,
                4 if p[0] == 0x11 => r[1] = 5,
                5 if p[0] == 0x0C => r[1] = 15,
                6 if p[0] == 0x0D => r[2] = 1,
                7 if p[..3] == [0xFE, 13, 0] => r[1] = 7,
                8 if p[..2] == [0xFD, 1] => r[4] = 1,
                9 if p[..2] == [8, 0x40] => r[4] = 159,
                10 if p[..3] == [0xFE, 10, 1] => r[2] = 3,
                11 if p[..3] == [0xFE, 10, 3] => r[2] = 1,
                12 if p[..3] == [0xFE, 10, 2] => r[31] = 1,
                13 if p[..3] == [0xFD, 10, 22] => r[2] = 1,
                14 if p[..3] == [0xFD, 10, 23] => r[3] = 1,
                _ => {}
            }
            Ok(())
        });
        assert!(
            load_verified_ak820(&test_device(), hid, |_| Ok(())).is_err(),
            "case {case}"
        );
        assert_read_only(&log);
    }
}

#[test]
fn current_example_has_both_public_layers_and_vial_encoder_order() {
    let example = crate::app::ak820_local_project_template().unwrap().layout;
    let at = |layer: usize, row: u8, column: u8| {
        let key = example
            .keys
            .iter()
            .position(|k| k.row == row && k.col == column)
            .unwrap();
        example.layers[layer][key].vial_keycode()
    };
    assert_eq!(at(1, 11, 0), 0xA9);
    assert_eq!(at(1, 14, 2), 0x7820);
    assert_eq!(at(1, 15, 1), 0x7821);
    assert_eq!(
        example.layers[1]
            .iter()
            .filter(|k| k.vial_keycode() > 1)
            .count(),
        21
    );
    for (index, encoder) in example.encoders.iter().enumerate() {
        let dir = encoder.direction as usize;
        assert_eq!(example.encoder_layers[0][index], [0xaa, 0xa9][dir]);
        assert_eq!(example.encoder_layers[1][index], [0xbc, 0xbb][dir]);
        for layer in 2..6 {
            assert_eq!(example.encoder_layers[layer][index], 1);
        }
    }
}

// The non-settings reads still use the synthetic transport. Every settings
// packet below was returned by the linked beta.7 code on a simulated C52.
#[test]
fn replay_linked_vial_and_private_settings_through_the_connection() {
    #[derive(serde::Deserialize)]
    struct Capture {
        ihx_sha256: String,
        cases: Vec<Case>,
    }
    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        record: Vec<u8>,
        replies: Vec<(u8, u8, u8, [u8; 32])>,
    }
    let fixture: Capture = serde_json::from_str(include_str!(
        "../../tests/fixtures/ak820-beta0701-vial-settings.json"
    ))
    .unwrap();
    assert_eq!(fixture.ihx_sha256, crate::ak820_current::IHX_SHA256);
    assert_eq!(fixture.cases.len(), 3);
    for (case, expected) in fixture
        .cases
        .into_iter()
        .zip(["default", "minimum", "maximum"])
    {
        assert_eq!(case.name, expected);
        let record: [u8; 52] = case.record.try_into().unwrap();
        let mut replies = case.replies;
        assert_eq!(replies.len(), 58);
        let layer = if expected == "maximum" { 32 } else { 1 };
        let enabled = u8::from(expected != "minimum");
        let rejected = replies.split_off(33);
        // Only full pages require another query. The extra cursor tests termination.
        assert_eq!(replies.remove(2), (0xfe, 9, 27, [0xff; 32]));
        let next = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cursor = next.clone();
        let (hid, log) = scripted(move |p, r| {
            if p[..2] == [0xfd, 0] {
                // A 52-byte record crosses 27-byte read windows.
                let start = usize::from(u16::from_be_bytes([p[2], p[3]]));
                for (offset, out) in r[5..5 + usize::from(p[4])].iter_mut().enumerate() {
                    if start + offset == storage::START + 3 {
                        *out = layer;
                    }
                    if start + offset == storage::START + 5 {
                        *out = 0x10 | (enabled << 2);
                    }
                    if let Some(byte) = record
                        .get((start + offset).wrapping_sub(storage::START + storage::QS.start))
                    {
                        *out = *byte;
                    }
                }
            } else if matches!(p[0], 0xfe | 0xfd) && matches!(p[1], 9 | 10) {
                let i = cursor.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let (prefix, op, id, actual) = replies[i];
                assert_eq!(p[..4], [prefix, op, id, 0]);
                assert!(p[4..].iter().all(|&b| b == 0));
                *r = actual;
            }
            Ok(())
        });
        let result = load_verified_ak820(&test_device(), hid, |_| Ok(())).unwrap();
        assert_eq!(next.load(std::sync::atomic::Ordering::Relaxed), 32);
        let saved = result.ak820_key_behavior.as_ref().unwrap();
        assert_eq!(saved.get(storage::DEFAULT_LAYER_MASK), Ok(layer.into()));
        assert_eq!(saved.get(storage::ONE_SHOT_ENABLED), Ok(enabled.into()));
        assert_eq!(result.ak820_key_behavior.unwrap().record.encode(), record);
        assert_eq!(result.supported_qmk_settings, VIAL_IDS);
        assert_read_only(&log);
        let image = crate::ak820::ImageContract::CurrentMain;
        let mut ids = Vec::new();
        for (prefix, op, id, reply) in rejected {
            assert_eq!(op, 10);
            assert!(matches!(prefix, 0xfd | 0xfe));
            assert_eq!(storage::setting_key(prefix, u16::from(id)), None);
            assert_eq!(reply[..4], [255, 10, id, 0]);
            ids.push((prefix, u16::from(id)));
            // Each rejected packet gets a fresh session. A previous fault
            // must not mask a later admission error.
            let (hid, log) = crate::hid::HidDevice::test_preverified_ak820_image(image);
            assert!(hid.usb_send(&[prefix, op, id, 0]).is_err());
            assert!(log.requests().is_empty());
        }
        assert_eq!(
            ids,
            [(0xfe, 0), (0xfe, 8), (0xfe, 28)]
                .into_iter()
                .chain(
                    VIAL_IDS
                        .into_iter()
                        .filter(|id| !matches!(id, 22..=25))
                        .map(|id| (0xfd, id))
                )
                .collect::<Vec<_>>()
        );
    }
}

// The C52 model supplies all replies after the separate image check. The
// fixture omits trailing zeros only. Match all 32 bytes and the exact order.
#[test]
fn replay_linked_connection_rgb_restore_and_lock() {
    use crate::ak820_os_indicator::Mode;
    use crate::hid::{Ak820RgbRestoreResult, Ak820RgbStreamResult};
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicBool;

    type Exchange = (Vec<u8>, Vec<u8>);
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Capture {
        ihx_sha256: String,
        connection: Vec<Exchange>,
        built_in: Vec<Exchange>,
        direct: Vec<Exchange>,
        lock: Vec<Exchange>,
    }
    fn packet(bytes: &[u8]) -> [u8; 32] {
        assert_ne!(bytes.last(), Some(&0));
        let mut block = [0; 32];
        block[..bytes.len()].copy_from_slice(bytes);
        block
    }
    let trace: Capture = serde_json::from_str(include_str!(
        "../../tests/fixtures/ak820-beta0701-session.json"
    ))
    .unwrap();
    assert_eq!(trace.ihx_sha256, crate::ak820_current::IHX_SHA256);
    assert_eq!(trace.connection.len(), 692);

    for (mode, lighting) in [(2, trace.built_in), (1, trace.direct)] {
        let mut packets: VecDeque<_> = trace
            .connection
            .iter()
            .chain(&lighting)
            .chain(&trace.lock)
            .map(|(q, r)| (packet(q), packet(r)))
            .collect();
        let count = packets.len();
        let (hid, log) =
            crate::hid::HidDevice::test_preverified_ak820_image(crate::ak820::ImageContract::CurrentMain);
        log.respond_by(move |p| {
            let (request, reply) = packets.pop_front().expect("unrecorded request");
            assert_eq!(request, *p, "packet {}", count - packets.len());
            Some(Ok(reply))
        });
        let loaded = load_verified_ak820(&test_device(), hid, |_| Ok(())).unwrap();
        assert_read_only(&log);
        assert_eq!(log.requests().len(), trace.connection.len());
        assert_eq!(loaded.layout.layers.len(), 6);
        assert_eq!(loaded.supported_qmk_settings, VIAL_IDS);
        let behavior = loaded.ak820_key_behavior.as_ref().unwrap();
        assert_eq!(behavior.get(CAPS_WORD_LANGUAGE).unwrap(), 1);
        assert_eq!(behavior.get(LEADER_TIMEOUT).unwrap(), 300);
        let hid = loaded.hid_device.as_ref().unwrap().as_vial().unwrap();
        assert!(hid.ak820_editing_ready() && !hid.ak820_saved_writes_allowed());
        for indicator in [
            Mode::Normal,
            Mode::Breathing,
            Mode::Off,
            Mode::Off,
            Mode::On,
            Mode::Normal,
        ] {
            hid.ak820_os_indicator_set(indicator).unwrap();
        }
        let cancel = AtomicBool::new(false);
        let frame =
            std::array::from_fn(|i| [(i + 11) as u8, (130 - i) as u8, (2 * i).min(160) as u8]);
        let Ak820RgbStreamResult::Applied(first) =
            hid.ak820_stream_rgb_frame(&frame, None, &cancel).unwrap()
        else {
            panic!("first frame was not applied")
        };
        let Ak820RgbStreamResult::Applied(second) = hid
            .ak820_stream_rgb_frame(&[[160, 0, 0]; 82], Some(&first), &cancel)
            .unwrap()
        else {
            panic!("second frame was not applied")
        };
        assert_eq!(
            hid.ak820_restore_rgb_stream(&second, &cancel).unwrap(),
            Ak820RgbRestoreResult::Restored([mode, 0, 96, 0, 255, 80])
        );
        assert!(hid.ak820_editing_ready() && !hid.ak820_saved_writes_allowed());
        // The simulated matrix supplies no key, Esc alone, an interrupted
        // hold, a full three seconds, then a second hold cancelled by Lock.
        let check_status = |unlocked, pending| {
            assert_eq!(
                hid.get_unlock_status_with_progress().unwrap(),
                (unlocked, pending, vec![(0, 0), (0, 5)])
            );
        };
        check_status(false, false);
        hid.unlock_start().unwrap();
        check_status(false, true);
        for ticks in [30, 30, 30, 30, 16, 30, 30, 15, 1, 0] {
            assert_eq!(hid.unlock_poll().unwrap(), (ticks == 0, ticks != 0, ticks));
        }
        check_status(true, false);
        assert!(!hid.ak820_saved_writes_allowed());
        assert_eq!(hid.ak820_lock_verified().unwrap(), [(0, 0), (0, 5)]);
        hid.unlock_start().unwrap();
        assert_eq!(hid.unlock_poll().unwrap(), (false, true, 30));
        // Still waiting after 65 seconds in the linked keyboard model.
        check_status(false, true);
        assert_eq!(hid.ak820_lock_verified().unwrap(), [(0, 0), (0, 5)]);
        assert_eq!(log.requests().len(), count);
    }
}
