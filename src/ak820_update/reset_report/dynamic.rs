// SPDX-License-Identifier: GPL-2.0-or-later
//! Read-only interpretation of the dynamic rows of a pinned NVM image.
use serde_json::{json, Value};

fn word(row: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([row[at], row[at + 1]])
}

fn modifiers(bits: u8) -> Value {
    let names = [
        "left_ctrl",
        "left_shift",
        "left_alt",
        "left_gui",
        "right_ctrl",
        "right_shift",
        "right_alt",
        "right_gui",
    ];
    json!({"mask": bits, "keys": names.iter().enumerate().filter_map(|(i, n)| (bits & (1 << i) != 0).then_some(*n)).collect::<Vec<_>>()})
}

fn combo(row: &[u8], index: usize, v4: bool) -> Value {
    let blank = row.iter().all(|&b| b == 0);
    let marker_ok = v4 || row[4..8] == [0x20, 0x08, 1, 0];
    let keys: Vec<u16> = (0..if v4 { 4 } else { 2 })
        .map(|i| word(row, i * 2))
        .collect();
    let output = word(row, 8);
    let status = if blank {
        "blank"
    } else if !marker_ok {
        "malformed"
    } else if keys
        .iter()
        .enumerate()
        .any(|(i, &k)| k != 0 && keys[..i].contains(&k))
    {
        "malformed"
    } else if keys.iter().filter(|&&k| k != 0).count() < 2 || output == 0 {
        "disabled"
    } else {
        "stored_unverified"
    };
    json!({"index": index, "status": status, "status_explanation": if status == "stored_unverified" { Some("Stored row; action validity and effective behavior for this exact image have not been verified.") } else { None }, "raw_hex": super::hex(row), "keys": keys.into_iter().map(super::action).collect::<Vec<_>>(), "output": super::action(output)})
}

fn dance(row: &[u8], index: usize) -> Value {
    let outputs: Vec<u16> = (0..4).map(|i| word(row, i * 2)).collect();
    let term = word(row, 8);
    let status = if term > 32767 {
        "malformed"
    } else if outputs.iter().all(|&x| x == 0) {
        "blank"
    } else {
        "stored_unverified"
    };
    json!({"index": index, "status": status, "status_explanation": if status == "stored_unverified" { Some("Stored row; action validity and effective behavior for this exact image have not been verified.") } else { None }, "raw_hex": super::hex(row), "on_tap": super::action(outputs[0]), "on_hold": super::action(outputs[1]), "on_double_tap": super::action(outputs[2]), "on_tap_hold": super::action(outputs[3]), "tapping_term_ms": term})
}

fn override_row(row: &[u8], index: usize) -> Value {
    let trigger = word(row, 0);
    let replacement = word(row, 2);
    let layers = word(row, 4);
    let options = row[9];
    let status = if row.iter().all(|&x| x == 0) {
        "blank"
    } else if options & 0x40 != 0 {
        "malformed"
    } else if options & 0x80 == 0 || trigger == 0 || layers == 0 || options & 7 == 0 {
        "disabled"
    } else {
        "stored_unverified"
    };
    json!({"index": index, "status": status, "status_explanation": if status == "stored_unverified" { Some("Stored row; action validity and effective behavior for this exact image have not been verified.") } else { None }, "raw_hex": super::hex(row), "trigger": super::action(trigger), "replacement": super::action(replacement), "layers_mask": layers, "trigger_mods": modifiers(row[6]), "negative_mod_mask": modifiers(row[7]), "suppressed_mods": modifiers(row[8]), "options": {"raw": options, "activation_trigger_down": options & 1 != 0, "activation_required_mod_down": options & 2 != 0, "activation_negative_mod_up": options & 4 != 0, "one_mod": options & 8 != 0, "no_reregister_trigger": options & 16 != 0, "no_unregister_on_other_key_down": options & 32 != 0, "enabled": options & 128 != 0}})
}

fn alt_repeat(row: &[u8], index: usize) -> Value {
    let options = row[5];
    let status = if row.iter().all(|&x| x == 0) {
        "blank"
    } else if options & 0xf0 != 0 {
        "malformed"
    } else if options & 8 == 0 || word(row, 0) == 0 {
        "disabled"
    } else {
        "stored_unverified"
    };
    json!({"index": index, "status": status, "status_explanation": if status == "stored_unverified" { Some("Stored row; action validity and effective behavior for this exact image have not been verified.") } else { None }, "raw_hex": super::hex(row), "keycode": super::action(word(row, 0)), "alt_keycode": super::action(word(row, 2)), "allowed_mods": modifiers(row[4]), "options": {"raw": options, "default": options & 1 != 0, "bidirectional": options & 2 != 0, "ignore_handedness": options & 4 != 0, "enabled": options & 8 != 0}})
}

fn leader(v4: bool) -> Value {
    let mut mappings: Vec<Value> = (0..16)
        .map(|i| {
            let key = if i < 10 { 0x1e + i } else { 4 + i - 10 };
            json!({"key": super::action(key as u16), "macro_index": i})
        })
        .collect();
    if v4 {
        for (start, count, macro_start) in [(0x3a, 12, 0), (0x59, 10, 0), (0x68, 4, 12)] {
            for i in 0..count {
                mappings.push(json!({"key": super::action((start + i) as u16), "macro_index": macro_start + i}));
            }
        }
    }
    json!({"status":"active", "mappings":mappings, "other_basic_keys":"consumed_without_output", "non_basic_keys":"cancel_and_continue"})
}

/// The caller must establish the exact image and a complete, validated NVM.
pub(super) fn describe(nvm: &[u8], caps: &super::Capabilities) -> Value {
    let combos: Vec<Value> = (0..8)
        .map(|i| combo(&nvm[0x658 + 10 * i..0x662 + 10 * i], i, caps.v4))
        .collect();
    let slots = |dance_slot: bool| -> Vec<Value> {
        (0..8)
            .map(|i| {
                let at = if caps.v4 {
                    crate::ak820_storage::slot_offset(dance_slot, i).expect("fixed slot")
                } else {
                    crate::ak820_typed_storage::slot_offset(dance_slot, i).expect("fixed slot")
                };
                if dance_slot {
                    dance(&nvm[at..at + 10], i)
                } else {
                    override_row(&nvm[at..at + 10], i)
                }
            })
            .collect()
    };
    let alt: Vec<Value> = if caps.v4 {
        (0..8)
            .map(|i| alt_repeat(&nvm[0x7c0 + 6 * i..0x7c6 + 6 * i], i))
            .collect()
    } else {
        Vec::new()
    };
    json!({"combos": combos, "tap_dance": if caps.dance { json!(slots(true)) } else { Value::Null }, "key_overrides": if caps.overrides { json!(slots(false)) } else { Value::Null }, "alt_repeat": if caps.v4 { json!(alt) } else { Value::Null }, "leader": if caps.leader { leader(caps.v4) } else { json!({"status":"disabled"}) }})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_combo_marker_and_four_key_layout() {
        let row = [4, 0, 5, 0, 0x20, 8, 1, 0, 6, 0];
        assert_eq!(combo(&row, 0, false)["status"], "stored_unverified");
        let mut bad = row;
        bad[6] = 2;
        assert_eq!(combo(&bad, 0, false)["status"], "malformed");
        assert_eq!(
            combo(&[4, 0, 5, 0, 6, 0, 7, 0, 8, 0], 0, true)["keys"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
    }
    #[test]
    fn records_preserve_disabled_and_reserved_bits() {
        assert_eq!(
            dance(&[0, 0, 0, 0, 0, 0, 0, 0, 200, 0], 0)["status"],
            "blank"
        );
        let mut row = [0; 10];
        row[9] = 0x40;
        assert_eq!(override_row(&row, 0)["status"], "malformed");
        assert_eq!(alt_repeat(&[4, 0, 5, 0, 2, 0], 0)["status"], "disabled");
        assert_eq!(alt_repeat(&[4, 0, 5, 0, 2, 0x10], 0)["status"], "malformed");
    }
    #[test]
    fn duplicate_inputs_and_unverified_actions_are_not_configured() {
        let duplicate = [4, 0, 4, 0, 0x20, 8, 1, 0, 6, 0];
        let result = combo(&duplicate, 0, false);
        assert_eq!(result["status"], "malformed");
        assert_eq!(result["raw_hex"], super::super::hex(&duplicate));
        assert_eq!(
            combo(&[4, 0, 5, 0, 4, 0, 0, 0, 6, 0], 0, true)["status"],
            "malformed"
        );
        for v4 in [false, true] {
            let mut row = if v4 {
                [4, 0, 5, 0, 0, 0, 0, 0, 0xff, 0xff]
            } else {
                [4, 0, 5, 0, 0x20, 8, 1, 0, 0xff, 0xff]
            };
            assert_eq!(combo(&row, 0, v4)["status"], "stored_unverified");
            row[8] = 6;
            row[9] = 0;
            assert_eq!(combo(&row, 0, v4)["status"], "stored_unverified");
        }
        assert_eq!(
            dance(&[0xff, 0xff, 0, 0, 0, 0, 0, 0, 200, 0], 0)["status"],
            "stored_unverified"
        );
        assert_eq!(
            dance(&[4, 0, 0, 0, 0, 0, 0, 0, 200, 0], 0)["status"],
            "stored_unverified"
        );
        assert_eq!(
            override_row(&[0xff, 0xff, 4, 0, 1, 0, 0, 0, 0, 0x81], 0)["status"],
            "stored_unverified"
        );
        assert_eq!(
            override_row(&[4, 0, 0xff, 0xff, 1, 0, 0, 0, 0, 0x81], 0)["status"],
            "stored_unverified"
        );
        assert_eq!(
            override_row(&[4, 0, 5, 0, 1, 0, 0, 0, 0, 0x81], 0)["status"],
            "stored_unverified"
        );
        assert_eq!(
            alt_repeat(&[4, 0, 5, 0, 0, 8], 0)["status"],
            "stored_unverified"
        );
    }
    #[test]
    fn leader_release_mapping_counts() {
        assert_eq!(leader(false)["mappings"].as_array().unwrap().len(), 16);
        assert_eq!(leader(true)["mappings"].as_array().unwrap().len(), 42);
    }
}
