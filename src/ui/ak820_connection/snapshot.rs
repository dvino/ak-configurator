//! Owned, presentation-free view of a fully reconciled beta.6 read.
use serde_json::{json, Value};

pub(crate) struct Snapshot {
    layout: Value,
    settings: Value,
    rgb: Value,
    combos: Value,
    tap_dance: Value,
    key_overrides: Value,
    macros: Value,
    macro_data: Option<Vec<Vec<u8>>>,
}

impl Snapshot {
    pub(crate) fn section(&self, name: &str) -> Option<Value> {
        Some(
            match name {
                "layout" => &self.layout,
                "settings" => &self.settings,
                "rgb" => &self.rgb,
                "combos" => &self.combos,
                "tap_dance" => &self.tap_dance,
                "key_overrides" => &self.key_overrides,
                "macros" => &self.macros,
                _ => return None,
            }
            .clone(),
        )
    }

    pub(crate) fn section_mut(&mut self, name: &str) -> Option<&mut Value> {
        Some(match name {
            "layout" => &mut self.layout,
            "settings" => &mut self.settings,
            "rgb" => &mut self.rgb,
            "combos" => &mut self.combos,
            "tap_dance" => &mut self.tap_dance,
            "key_overrides" => &mut self.key_overrides,
            "macros" => &mut self.macros,
            _ => return None,
        })
    }

    pub(crate) fn set_macros(&mut self, data: Vec<Vec<u8>>) {
        let lengths: Vec<_> = data.iter().map(Vec::len).collect();
        self.macros = json!({"count":lengths.len(), "lengths":lengths});
        if self.macro_data.is_some() {
            self.macro_data = Some(data);
        }
    }

    /// Retain the typed source bytes only in an explicitly opted-in session.
    /// No raw-byte fallback, text in errors, or all-slots content response.
    pub(crate) fn macro_page(&self, slot: usize, offset: usize) -> Option<Value> {
        use crate::keycode_picker::{decode_macro_actions, MacroAction::*};
        let raw = self.macro_data.as_ref()?.get(slot)?;
        let actions = decode_macro_actions(raw);
        if offset > actions.len() || actions.iter().any(|a| matches!(a, Raw(_))) {
            return None;
        }
        let end = (offset + 64).min(actions.len());
        let page: Vec<_> = actions[offset..end]
            .iter()
            .map(|action| match action {
                Text(v) => json!({"kind":"text","value":v}),
                Tap(v) => json!({"kind":"tap","value":v}),
                Down(v) => json!({"kind":"down","value":v}),
                Up(v) => json!({"kind":"up","value":v}),
                Delay(v) => json!({"kind":"delay","value":v}),
                Raw(_) => unreachable!(),
            })
            .collect();
        Some(
            json!({"slot":slot, "offset":offset, "length":raw.len(), "actions":page,
            "total":actions.len(),"next":(end < actions.len()).then_some(end)}),
        )
    }
}

/// No device data enters the mock. Its geometry and initial assignments
/// come from the same shipped example as the native offline editor.
pub(crate) fn synthetic(expose: bool) -> Result<Snapshot, String> {
    let project = crate::app::ak820_local_project_template()?;
    let layout = project.layout;
    let layers:Vec<_> = (0..layout.layers.len()).map(|layer| {
        let keys:Vec<_> = layout.keys.iter().enumerate().map(|(i,key)|json!({
            "index":i,"row":key.row,"column":key.col,"led":crate::ak820_rgb::slot_for_matrix(key.row,key.col),"binding":layout.layers[layer][i].vial_keycode()
        })).collect();
        let encoders:Vec<_> = layout.encoders.iter().enumerate().map(|(i,encoder)|json!({
            "index":encoder.encoder_idx,"direction":if encoder.direction==0 {"counterclockwise"}else{"clockwise"},
            "binding":layout.encoder_layers[layer][i]
        })).collect();
        json!({"layer":layer, "keys":keys, "encoders":encoders})
    }).collect();
    let settings = crate::ak820_current::decode_settings(&[0; 24])?;
    let qsid = settings_rows(&settings)?;
    let empty = |fields: Value| -> Value {
        let entries: Vec<_> = (0..8)
            .map(|i| {
                let mut fields = fields.clone();
                fields["index"] = json!(i);
                fields
            })
            .collect();
        json!({"entries": entries})
    };
    Ok(Snapshot {
        layout: json!({"rows":layout.rows,"columns":layout.cols,"layers":layers}),
        settings: json!({"qsid":qsid,"capabilities":{"layers":6,"macros":16,"macro_buffer_bytes":8192,"combos":8,"tap_dance":8,"key_overrides":8},"vial_lock":{"unlocked":false,"unlock_keys":[]}}),
        rgb: json!({"effect":0,"brightness":0,"speed":0,"hue":0,"saturation":0,"max_brightness":160,"supported_effects":crate::ak820_current::RGB_MODES,"last_enabled_effect":2}),
        combos: empty(json!({"keys":[0,0,0,0],"output":0})),
        tap_dance: empty(
            json!({"on_tap":0,"on_hold":0,"on_double_tap":0,"on_tap_hold":0,"tapping_term":0}),
        ),
        key_overrides: empty(
            json!({"trigger":0,"replacement":0,"layers":0,"trigger_mods":0,"negative_mod_mask":0,"suppressed_mods":0,"options":0}),
        ),
        macros: json!({"count":16,"lengths":vec![0;16]}),
        macro_data: expose.then(|| vec![vec![]; 16]),
    })
}

fn settings_rows(
    settings: &crate::ak820_qs_versioned_offline::SettingsRecord,
) -> Result<Vec<Value>, String> {
    crate::ak820::ImageContract::Beta6
        .qsid_ids()
        .iter()
        .map(|&id| Ok(json!({"id":id, "value":settings.get(id)?})))
        .collect()
}

pub(crate) fn load(
    device: &crate::device::Device,
    hid: crate::hid::HidDevice,
    expose: bool,
    check: impl Fn() -> Result<(), String>,
) -> Result<(crate::hid::HidDevice, Snapshot), String> {
    let cancelled = std::cell::Cell::new(false);
    let mut result = super::load_verified_ak820(device, hid, |_| {
        check().map_err(|_| {
            cancelled.set(true);
            "cancelled".to_owned()
        })
    })
    .map_err(|_| {
        if cancelled.get() {
            "cancelled"
        } else {
            "snapshot_read_failed"
        }
        .to_owned()
    })?;
    if check().is_err() {
        return Err("cancelled".to_owned());
    }
    let layout = &result.layout;
    let layers: Vec<Value> = (0..result.layer_count).map(|layer| {
        let keys: Vec<Value> = layout.keys.iter().enumerate().map(|(i, key)| json!({
            "index": i, "row": key.row, "column": key.col, "led": crate::ak820_rgb::slot_for_matrix(key.row,key.col),
            "binding": layout.layers[layer][i].vial_keycode(),
        })).collect();
        let encoders: Vec<Value> = layout.encoders.iter().enumerate().map(|(i, encoder)| json!({
            "index": encoder.encoder_idx, "direction": if encoder.direction == 0 { "counterclockwise" } else { "clockwise" },
            "binding": layout.encoder_layers[layer][i],
        })).collect();
        json!({"layer": layer, "keys": keys, "encoders": encoders})
    }).collect();
    let rgb = &result.rgb_settings;
    let combo_rows: Vec<Value> = result
        .combo_entries
        .iter()
        .enumerate()
        .map(|(index, row)| {
            json!({
                "index": index, "keys": row.keys, "output": row.output.vial_keycode(),
            })
        })
        .collect();
    let tap_rows: Vec<Value> = result.tap_dance_entries.iter().enumerate().map(|(index, row)| json!({
        "index": index, "on_tap": row.on_tap.vial_keycode(), "on_hold": row.on_hold.vial_keycode(),
        "on_double_tap": row.on_double_tap.vial_keycode(), "on_tap_hold": row.on_tap_hold.vial_keycode(), "tapping_term": row.tapping_term,
    })).collect();
    let override_rows: Vec<Value> = result.key_override_entries.iter().enumerate().map(|(index, row)| json!({
        "index": index, "trigger": row.trigger.vial_keycode(), "replacement": row.replacement.vial_keycode(),
        "layers": row.layers, "trigger_mods": row.trigger_mods, "negative_mod_mask": row.negative_mod_mask,
        "suppressed_mods": row.suppressed_mods, "options": row.options.bits(),
    })).collect();
    let macro_lengths: Vec<usize> = result.macro_texts.iter().map(Vec::len).collect();
    let settings = result
        .ak820_key_behavior
        .as_ref()
        .ok_or("snapshot_read_failed")?;
    let qsid_rows = settings_rows(settings)?;
    let (unlocked, unlock_keys) = result
        .vial_unlock_status
        .take()
        .ok_or("snapshot_read_failed")?;
    let snapshot = Snapshot {
        layout: json!({"rows": layout.rows, "columns": layout.cols, "layers": layers}),
        settings: json!({"qsid": qsid_rows, "capabilities": {"layers": result.layer_count,
            "macros": macro_lengths.len(), "macro_buffer_bytes": result.about_info.macro_memory_bytes,
            "combos": combo_rows.len(), "tap_dance": tap_rows.len(), "key_overrides": override_rows.len()},
            "vial_lock": {"unlocked": unlocked, "unlock_keys": unlock_keys}}),
        rgb: json!({"effect": rgb.effect, "speed": rgb.speed, "hue": rgb.hue,
            "saturation": rgb.saturation, "brightness": rgb.brightness, "max_brightness": rgb.max_brightness,
            "supported_effects": rgb.supported_effects, "last_enabled_effect": rgb.last_enabled_effect}),
        combos: json!({"entries": combo_rows}),
        tap_dance: json!({"entries": tap_rows}),
        key_overrides: json!({"entries": override_rows}),
        macros: json!({"count": macro_lengths.len(), "lengths": macro_lengths}),
        macro_data: expose.then(|| std::mem::take(&mut result.macro_texts)),
    };
    let hid = result
        .hid_device
        .take()
        .ok_or("snapshot_read_failed")?
        .into_vial()
        .map_err(|_| "snapshot_read_failed")?;
    Ok((hid, snapshot))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> crate::device::Device {
        crate::device::Device {
            name: "synthetic beta.6".into(),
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

    #[test]
    fn typed_macro_pages_never_include_another_slot_or_an_unparsed_byte() {
        let slots = vec![[1, 1, 4].repeat(65), b"other text".to_vec(), vec![1, 2]];
        let mut hidden = synthetic(false).unwrap();
        hidden.set_macros(slots.clone());
        assert!(hidden.macro_data.is_none());
        assert!(hidden.macro_page(0, 0).is_none());
        let mut visible = synthetic(true).unwrap();
        visible.set_macros(slots);
        let first = visible.macro_page(0, 0).unwrap();
        assert_eq!(first["next"], 64);
        assert!(!first.to_string().contains("other text"));
        let last = visible.macro_page(0, 64).unwrap();
        assert!(last["next"].is_null());
        assert_eq!(last["actions"], json!([{"kind":"tap","value":4}]));
        assert!(visible.macro_page(0, 66).is_none());
        assert!(visible.macro_page(2, 0).is_none());
        assert!(visible.macro_page(16, 0).is_none());
    }

    #[test]
    fn read_only_session_loads_all_ten_settings_and_blocks_non_getters() {
        let session = crate::hid::ReadOnlyHidSession::default();
        let (hid, log) = super::super::protocol_tests::beta6_scripted(None);
        let (hid, snapshot) = load(&device(), hid.test_guarded(session.clone()), false, || {
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{e}, refused: {:?}", session.refused_requests()));
        assert!(session.refused_requests().is_empty());
        assert!(session.failed_reads().is_empty());
        let rows = snapshot.section("settings").unwrap();
        let ids = rows["qsid"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, [1, 2, 3, 4, 6, 7, 18, 19, 22, 23]);
        let before = log.requests().len();
        let forbidden: &[&[u8]] = &[
            &[0xfd, 10],
            &[0xfd, 10, 22],
            &[0xfd, 10, 22, 1],
            &[0xfd, 10, 21, 0],
            &[0xfd, 10, 22, 0, 1],
            &[0xfd, 10, 24, 0],
            &[0xfd, 11, 22, 0, 1],
            &[0xfd, 11, 23, 0, 1, 0],
            &[0xfd, 12],
            &[0xfe, 11, 2, 0, 1],
        ];
        for packet in forbidden {
            assert!(hid.usb_send(packet).is_err());
        }
        assert_eq!(session.refused_requests().len(), forbidden.len());
        assert_eq!(log.requests().len(), before);
    }

    #[test]
    fn synthetic_snapshot_has_all_sections_and_no_macro_payload() {
        let (hid, _) = super::super::protocol_tests::beta6_scripted(None);
        let (_, snapshot) = load(&device(), hid, false, || Ok(())).unwrap();
        assert_eq!(
            snapshot.section("layout").unwrap()["layers"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
        assert_eq!(
            snapshot.section("settings").unwrap()["qsid"]
                .as_array()
                .unwrap()
                .len(),
            10
        );
        assert!(snapshot.section("settings").unwrap()["qsid"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == 23));
        for name in ["rgb", "combos", "tap_dance", "key_overrides", "macros"] {
            assert!(snapshot.section(name).unwrap().is_object());
        }
        assert!(snapshot.section("unknown").is_none());
        assert!(snapshot.macro_data.is_none());
        assert_eq!(snapshot.macro_page(0, 0), None);
    }

    #[test]
    fn cancellation_is_sanitized() {
        let (hid, _) = super::super::protocol_tests::beta6_scripted(None);
        assert!(
            matches!(load(&device(), hid, false, || Err("private".into())), Err(error) if error == "cancelled")
        );
    }
}
