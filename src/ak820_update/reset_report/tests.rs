// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn synthetic(schema: u32) -> Vec<u8> {
    let mut n = vec![0; storage::END - storage::nvm_start(schema).unwrap()];
    n[..2].copy_from_slice(&[0xe6, 0xfe]);
    n[3] = 4;
    n[5] = 4;
    n[24..29].copy_from_slice(&[21, 64, 128, 160, 1]);
    n[37..40].copy_from_slice(&schema.to_le_bytes()[..3]);
    n[0x7f1..0x7f3].copy_from_slice(&16u16.to_le_bytes());
    n[0x40..0x42].copy_from_slice(&0x1234u16.to_be_bytes());
    n[0x640..0x644].copy_from_slice(&[0, 4, 0, 5]);
    n
}

fn field<'a>(v: &'a Value, ns: &str, id: u16) -> &'a Value {
    v["settings"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["namespace"] == ns && f["id"] == id)
        .unwrap()
}

#[test]
fn archived_profiles_match_both_pins_and_every_published_selector() {
    // Large historical matrices are test-only, never shipped to read these reports.
    let mut seen = std::collections::BTreeSet::new();
    for matrix in [
        include_str!("../../../assets/ak820/beta5-firmware-matrix.json"),
        include_str!("../../../assets/ak820/beta6-firmware-matrix.json"),
        include_str!("../../../assets/ak820/beta7-firmware-matrix.json"),
        include_str!("../../../assets/ak820/beta0701-firmware-matrix.json"),
    ] {
        let doc: Value = serde_json::from_str(matrix).unwrap();
        for row in doc["profiles"].as_array().unwrap() {
            let identity = &row["settings_identity"];
            let caps = &row["capabilities"];
            let source = Source::pinned(identity["code_sha256"].as_str().unwrap()).unwrap();
            assert!(seen.insert(source.code.clone()));
            assert_eq!(source.ihx, identity["ihx_sha256"]);
            assert_eq!(identity["leader_default"]["milliseconds"], 300);
            let record = synthetic(source.schema());
            let v = report_nvm(&source, &record, None).unwrap();
            assert_eq!(v["source"]["profile"], row["profile"]);
            for (ns, name) in [
                ("vial", "runtime_qmk_settings_ids"),
                ("ak820", "runtime_ak820_settings_ids"),
            ] {
                let mut ids = v["settings"]["fields"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|f| f["namespace"] == ns)
                    .map(|f| f["id"].as_u64().unwrap())
                    .collect::<Vec<_>>();
                ids.sort();
                let expected = caps[name].as_array().cloned().unwrap_or_default();
                assert_eq!(json!(ids), json!(expected), "{} {ns}", row["profile"]);
            }
            for name in ["tap_dance", "key_overrides", "combos"] {
                let count = v["dynamic"][name].as_array().map_or(0, Vec::len);
                assert_eq!(caps["dynamic_entries"][name], count);
            }
            let direct = identity["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == "vialrgb-direct");
            assert_eq!(
                v["settings"]["saved_lighting"]["vialrgb_effect"],
                if direct { 1 } else { 31 }
            );
            assert_eq!(v["layers"].as_array().unwrap().len(), 6);
            for layer in v["layers"].as_array().unwrap() {
                let keys = layer["keys"].as_array().unwrap();
                assert_eq!(keys.len(), 83);
                assert_eq!(
                    keys.iter().filter(|k| k["encoder_press"] == true).count(),
                    1
                );
            }
            assert_eq!(v["layers"][0]["keys"][0]["action"]["hex"], "0x1234");
            assert_eq!(v["layers"][0]["encoder"]["clockwise"]["hex"], "0x0004");
            assert_eq!(
                v["layers"][0]["encoder"]["counterclockwise"]["hex"],
                "0x0005"
            );
            assert_eq!(v["macros"]["entries"].as_array().unwrap().len(), 16);
            assert_eq!(v["raw_nvm"]["hex"], hex(&record));
            if source.schema() == storage::SCHEMA {
                assert_eq!(field(&v, "vial", 22)["name"], "permissive_hold");
                assert_eq!(field(&v, "ak820", 22)["name"], "caps_word_language");
                assert_eq!(field(&v, "ak820", 24)["value"], 4);
                assert_eq!(field(&v, "ak820", 25)["value"], 1);
                assert_eq!(field(&v, "vial", 2)["origin"], "unknown");
            } else if source.beta5_index().is_some() {
                assert_eq!(field(&v, "vial", 22)["name"], "caps_word_language");
            }
        }
    }
    assert_eq!(seen.len(), 13);
}

#[test]
fn references_never_normalize_historical_records_or_replace_corrupt_values() {
    use crate::ak820_qs_versioned_offline::{RecordVersion, SettingsRecord};
    let source = super::super::catalog::first_previous();
    let mut nvm = synthetic(source.schema());
    for version in [RecordVersion::V1, RecordVersion::V2] {
        let mut settings = SettingsRecord::defaults(version).unwrap();
        settings.set(2, 99).unwrap();
        nvm[0x6a8..0x6c0].copy_from_slice(&settings.encode());
        let v = report_nvm(&source, &nvm, None).unwrap();
        assert_eq!(field(&v, "vial", 2)["value"], 99);
        assert_eq!(field(&v, "vial", 23)["origin"], "source_upgrade");
        assert_eq!(field(&v, "vial", 23)["value"], 300);
        assert!(field(&v, "vial", 23)["stored_value"].is_null());
        assert_eq!(
            field(&v, "vial", 22)["stored_value"].is_null(),
            version == RecordVersion::V1
        );
        assert_eq!(field(&v, "vial", 22)["value"], 0);
        if version == RecordVersion::V1 {
            assert_eq!(field(&v, "vial", 3)["origin"], "source_upgrade");
            assert_eq!(field(&v, "vial", 3)["value"], 1);
            assert_eq!(field(&v, "vial", 6)["value"], 0);
        }
        let other = report_nvm(&beta6(), &nvm, None).unwrap();
        assert_eq!(other["settings"]["record_status"], "undecoded");
        assert_eq!(field(&other, "vial", 2)["origin"], "unknown");
        nvm[0x6af] ^= 1;
        let v = report_nvm(&source, &nvm, None).unwrap();
        assert_eq!(v["settings"]["record_status"], "undecoded");
        assert_eq!(field(&v, "vial", 2)["origin"], "unknown");
    }
    let source = Source::current();
    let mut nvm = synthetic(source.schema());
    let mut record = storage::KeyboardSettings::factory().unwrap();
    record.set(storage::CAPS_WORD_LANGUAGE, 1).unwrap();
    record.set(22, 0).unwrap();
    record.apply_to(22, &mut nvm).unwrap();
    let v = report_nvm(&source, &nvm, None).unwrap();
    assert_eq!(field(&v, "vial", 22)["value"], 0);
    assert_eq!(field(&v, "ak820", 22)["value"], 1);
}

#[test]
fn report_keeps_text_delay_and_full_width_macro_operands() {
    let source = Source::current();
    let mut nvm = synthetic(source.schema());
    let data = [b'a', 1, 1, 4, 1, 4, 255, 255, 1, 5, 0x7e, 0xff];
    nvm[0x800..0x800 + data.len()].copy_from_slice(&data);
    nvm[0x7f1] = (16 + data.len()) as u8;
    let v = report_nvm(&source, &nvm, None).unwrap();
    let slot = &v["macros"]["entries"][0];
    assert_eq!(slot["raw_hex"], hex(&data));
    assert_eq!(slot["steps"][0]["text_ascii"], "a");
    assert_eq!(slot["steps"][1]["action"]["hex"], "0x0004");
    assert_eq!(slot["steps"][2]["milliseconds"], 65024);
    assert_eq!(slot["steps"][3]["action"]["hex"], "0x7E00");
    assert_eq!(slot["steps"][3]["operands_hex"], "7eff");
}

#[test]
fn reject_unknown_identity_truncated_or_busy_settings_and_untrusted_rom() {
    let mut source = Source::current();
    let mut nvm = synthetic(source.schema());
    assert!(render(&source, &[]).is_err());
    assert!(render(&source, &vec![0; 65536]).is_err());
    assert!(report_nvm(&source, &nvm[..100], None).is_err());
    nvm[0x7f0] = 1;
    assert!(report_nvm(&source, &nvm, None).is_err());
    nvm[0x7f0] = 0;
    source.ihx = "0".repeat(64);
    assert!(report_nvm(&source, &nvm, None).is_err());
    source.code = "0".repeat(64);
    assert!(report_nvm(&source, &nvm, None).is_err());
}

fn beta6() -> Source {
    Source::pinned("2753259a729a92f0a47745a93c7b89cd356af16fb5ee0795889411f9a4a64c00").unwrap()
}

#[test]
fn same_crc_valid_header_obeys_the_bounds_of_the_installed_image() {
    let source = super::super::catalog::first_previous();
    let mut nvm = synthetic(source.schema());
    let base = [
        81, 83, 3, 17, 255, 0, 40, 0, 200, 0, 0, 0, 80, 0, 175, 0, 1, 1, 0, 0, 44, 1,
    ];
    for (offset, byte) in [
        (16, 1),
        (16, 2),
        (6, 0),
        (8, 0),
        (14, 0),
        (10, 101),
        (12, 101),
        (19, 150),
    ] {
        let row = &mut nvm[0x6a8..0x6c0];
        row[..22].copy_from_slice(&base);
        row[offset] = byte;
        let crc = crate::ak820_typed_storage::crc(&row[..22]);
        row[22..].copy_from_slice(&crc.to_le_bytes());
        let five = report_nvm(&source, &nvm, None).unwrap();
        let six = report_nvm(&beta6(), &nvm, None).unwrap();
        assert_eq!(
            five["settings"]["record_status"],
            if (offset, byte) == (16, 1) {
                "stored"
            } else {
                "undecoded"
            }
        );
        assert_eq!(six["settings"]["record_status"], "stored");
        assert_eq!(
            five["settings"]["record_hex"],
            six["settings"]["record_hex"]
        );
    }
}
