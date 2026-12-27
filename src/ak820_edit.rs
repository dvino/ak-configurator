//! Validated saved-setting requests for the exact candidate image.
use crate::ak820::ImageContract;
use crate::app::ak820_profile::KeycodeSource;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Edit {
    Key {
        layer: u8,
        row: u8,
        column: u8,
        binding: u16,
    },
    Encoder {
        layer: u8,
        direction: Direction,
        binding: u16,
    },
    Macros {
        slots: Vec<Vec<MacroAction>>,
    },
    Combo {
        index: u8,
        keys: [u16; 4],
        output: u16,
    },
    TapDance {
        index: u8,
        outputs: [u16; 4],
        term: u16,
    },
    KeyOverride {
        index: u8,
        trigger: u16,
        replacement: u16,
        layers: u16,
        trigger_mods: u8,
        negative_mod_mask: u8,
        suppressed_mods: u8,
        options: u8,
    },
    Qsid {
        id: u16,
        value: u16,
    },
    Rgb {
        effect: u16,
        speed: u8,
        hue: u8,
        saturation: u8,
        brightness: u8,
        /// Save the mode and its parameters in the keyboard. Direct
        /// palette colors and host animation frames remain temporary.
        #[serde(default)]
        save: bool,
    },
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Direction {
    Counterclockwise,
    Clockwise,
}
impl Direction {
    fn wire(&self) -> u8 {
        match self {
            Self::Counterclockwise => 0,
            Self::Clockwise => 1,
        }
    }
}
#[derive(Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum MacroAction {
    Text(String),
    Tap(u16),
    Down(u16),
    Up(u16),
    Delay(u16),
}

fn code(value: u16, source: KeycodeSource) -> Result<(), String> {
    if ImageContract::Beta6.assignable(value, source) {
        Ok(())
    } else {
        Err("invalid_binding".into())
    }
}
fn macro_slots(slots: &[Vec<MacroAction>]) -> Result<Vec<Vec<u8>>, String> {
    if slots.len() != 16 {
        return Err("invalid_macros".into());
    }
    let mut total = 16usize;
    let mut result = Vec::with_capacity(16);
    for slot in slots {
        let mut out = Vec::new();
        for action in slot {
            match action {
                MacroAction::Text(text) => {
                    if !text.bytes().all(|b| (2..128).contains(&b)) {
                        return Err("invalid_macros".into());
                    }
                    out.extend_from_slice(text.as_bytes());
                }
                MacroAction::Delay(ms) => {
                    if *ms > 65024 {
                        return Err("invalid_macros".into());
                    }
                    out.extend([1, 4, (*ms % 255 + 1) as u8, (*ms / 255 + 1) as u8]);
                }
                MacroAction::Tap(k) | MacroAction::Down(k) | MacroAction::Up(k) => {
                    let (op, source) = match action {
                        MacroAction::Tap(_) => (1, KeycodeSource::MacroTap),
                        MacroAction::Down(_) => (2, KeycodeSource::MacroDown),
                        _ => (3, KeycodeSource::MacroUp),
                    };
                    code(*k, source)?;
                    if *k < 256 {
                        out.extend([1, op, *k as u8]);
                    } else {
                        let wire = if k & 255 == 0 { 0xff00 | (k >> 8) } else { *k };
                        out.extend([1, op + 4]);
                        out.extend(wire.to_le_bytes());
                    }
                }
            }
            if out.len() > 8192 {
                return Err("invalid_macros".into());
            }
        }
        if out.contains(&0) {
            return Err("invalid_macros".into());
        }
        total = total.checked_add(out.len()).ok_or("invalid_macros")?;
        if total > 8192 {
            return Err("invalid_macros".into());
        }
        result.push(out);
    }
    Ok(result)
}
impl Edit {
    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::Key {
                layer,
                row,
                column,
                binding,
            } => {
                if *layer >= 6 {
                    return Err("invalid_location".into());
                }
                let project =
                    crate::app::ak820_local_project_template().map_err(|_| "invalid_location")?;
                if !project
                    .layout
                    .keys
                    .iter()
                    .any(|key| key.row == *row && key.col == *column)
                {
                    return Err("invalid_location".into());
                }
                code(*binding, KeycodeSource::Matrix)
            }
            Self::Encoder { layer, binding, .. } => {
                if *layer >= 6 {
                    return Err("invalid_location".into());
                }
                code(*binding, KeycodeSource::Encoder)
            }
            Self::Macros { slots } => macro_slots(slots).map(|_| ()),
            Self::Combo {
                index,
                keys,
                output,
            } => {
                if *index < 8 && ImageContract::Beta6.valid_combo(*keys, *output) {
                    Ok(())
                } else {
                    Err("invalid_combo".into())
                }
            }
            Self::TapDance {
                index,
                outputs,
                term,
            } => {
                if *index >= 8 {
                    return Err("invalid_tap_dance".into());
                }
                crate::ak820_typed_storage::TapDance {
                    outputs: *outputs,
                    term: *term,
                }
                .encode()
                .map(|_| ())
                .map_err(|_| "invalid_tap_dance".into())
            }
            Self::KeyOverride {
                index,
                trigger,
                replacement,
                layers,
                trigger_mods,
                negative_mod_mask,
                suppressed_mods,
                options,
            } => {
                if *index >= 8 {
                    return Err("invalid_key_override".into());
                }
                crate::ak820_typed_storage::KeyOverride {
                    trigger: *trigger,
                    replacement: *replacement,
                    layers: *layers,
                    mods: *trigger_mods,
                    negative: *negative_mod_mask,
                    suppressed: *suppressed_mods,
                    options: *options,
                }
                .encode()
                .map(|_| ())
                .map_err(|_| "invalid_key_override".into())
            }
            Self::Qsid { id, value } => crate::ak820_current::decode_settings(&[0; 24])
                .and_then(|mut s| s.set(*id, *value))
                .map_err(|_| "invalid_qsid".into()),
            Self::Rgb {
                effect, brightness, ..
            } => {
                if crate::ak820_current::RGB_MODES.contains(effect) && *brightness <= 160 {
                    Ok(())
                } else {
                    Err("invalid_rgb".into())
                }
            }
        }
    }
    pub(crate) fn volatile(&self) -> bool {
        matches!(self, Self::Rgb { save: false, .. })
    }
    pub(crate) fn execute(
        &self,
        hid: &crate::hid::HidDevice,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), String> {
        self.validate()?;
        if let Self::Rgb {
            effect,
            speed,
            hue,
            saturation,
            brightness,
            save: false,
        } = self
        {
            if hid.ak820_image() != Some(ImageContract::Beta6) || !hid.ak820_editing_ready() {
                return Err("volatile_write_unavailable".into());
            }
            return hid
                .ak820_set_rgb_guarded(
                    *effect,
                    *speed,
                    *hue,
                    *saturation,
                    *brightness,
                    false,
                    cancel,
                )
                .map_err(|_| "volatile_write_failed".into());
        }
        if hid.ak820_image() != Some(ImageContract::Beta6)
            || !hid.ak820_saved_writes_allowed()
            || !hid.ak820_editing_ready()
        {
            return Err("saved_writes_unavailable".into());
        }
        hid.ak820_storage_check()
            .map_err(|_| "storage_unavailable")?;
        if !hid
            .get_unlock_status()
            .map_err(|_| "unlock_status_unavailable")?
            .0
        {
            return Err("device_locked".into());
        }
        let result = match self {
            Self::Key {
                layer,
                row,
                column,
                binding,
            } => hid.set_keycode(*layer, *row, *column, *binding),
            Self::Encoder {
                layer,
                direction,
                binding,
            } => hid.set_encoder(*layer, 0, direction.wire(), *binding),
            Self::Macros { slots } => hid.write_macros(&macro_slots(slots)?),
            Self::Combo {
                index,
                keys,
                output,
            } => hid.set_combo(*index, *keys, *output),
            Self::TapDance {
                index,
                outputs,
                term,
            } => hid.set_tap_dance(
                *index, outputs[0], outputs[1], outputs[2], outputs[3], *term,
            ),
            Self::KeyOverride {
                index,
                trigger,
                replacement,
                layers,
                trigger_mods,
                negative_mod_mask,
                suppressed_mods,
                options,
            } => hid.set_key_override(
                *index,
                crate::hid::KeyOverrideRecord {
                    trigger: *trigger,
                    replacement: *replacement,
                    layers: *layers,
                    trigger_mods: *trigger_mods,
                    negative_mod_mask: *negative_mod_mask,
                    suppressed_mods: *suppressed_mods,
                    options: *options,
                },
            ),
            Self::Qsid { id, value } => {
                let packet = ImageContract::Beta6
                    .setting_set(*id, *value)
                    .ok_or("invalid_qsid")?;
                hid.usb_send(&packet).map(|_| ())
            }
            Self::Rgb {
                effect,
                speed,
                hue,
                saturation,
                brightness,
                save,
            } => hid.ak820_set_rgb_guarded(
                *effect,
                *speed,
                *hue,
                *saturation,
                *brightness,
                *save,
                cancel,
            ),
        };
        result.map_err(|_| "saved_write_failed".into())
    }
    pub(crate) fn simulate(
        &self,
        snapshot: &mut crate::app::ak820_snapshot::Snapshot,
    ) -> Result<(), String> {
        self.validate()?;
        let invalid = || "invalid_snapshot".to_owned();
        match self {
            Self::Key {
                layer,
                row,
                column,
                binding,
            } => {
                let layers = snapshot
                    .section_mut("layout")
                    .and_then(|s| s["layers"].as_array_mut())
                    .ok_or_else(invalid)?;
                let keys = layers
                    .get_mut(*layer as usize)
                    .and_then(|l| l["keys"].as_array_mut())
                    .ok_or_else(invalid)?;
                let key = keys
                    .iter_mut()
                    .find(|k| k["row"] == json!(row) && k["column"] == json!(column))
                    .ok_or_else(invalid)?;
                key["binding"] = json!(binding);
            }
            Self::Encoder {
                layer,
                direction,
                binding,
            } => {
                let layers = snapshot
                    .section_mut("layout")
                    .and_then(|s| s["layers"].as_array_mut())
                    .ok_or_else(invalid)?;
                let encoders = layers
                    .get_mut(*layer as usize)
                    .and_then(|l| l["encoders"].as_array_mut())
                    .ok_or_else(invalid)?;
                let label = if direction.wire() == 0 {
                    "counterclockwise"
                } else {
                    "clockwise"
                };
                let entry = encoders
                    .iter_mut()
                    .find(|e| e["index"] == 0 && e["direction"] == label)
                    .ok_or_else(invalid)?;
                entry["binding"] = json!(binding);
            }
            Self::Macros { slots } => snapshot.set_macros(macro_slots(slots)?),
            Self::Combo {
                index,
                keys,
                output,
            } => {
                *entry(snapshot, "combos", *index)? =
                    json!({"index":index,"keys":keys,"output":output});
            }
            Self::TapDance {
                index,
                outputs,
                term,
            } => {
                *entry(snapshot, "tap_dance", *index)? = json!({"index":index,"on_tap":outputs[0],"on_hold":outputs[1],"on_double_tap":outputs[2],"on_tap_hold":outputs[3],"tapping_term":term});
            }
            Self::KeyOverride {
                index,
                trigger,
                replacement,
                layers,
                trigger_mods,
                negative_mod_mask,
                suppressed_mods,
                options,
            } => {
                *entry(snapshot, "key_overrides", *index)? = json!({"index":index,"trigger":trigger,"replacement":replacement,"layers":layers,"trigger_mods":trigger_mods,"negative_mod_mask":negative_mod_mask,"suppressed_mods":suppressed_mods,"options":options});
            }
            Self::Qsid { id, value } => {
                let rows = snapshot
                    .section_mut("settings")
                    .and_then(|s| s["qsid"].as_array_mut())
                    .ok_or_else(invalid)?;
                let row = rows
                    .iter_mut()
                    .find(|r| r["id"] == json!(id))
                    .ok_or_else(invalid)?;
                row["value"] = json!(value);
            }
            Self::Rgb {
                effect,
                speed,
                hue,
                saturation,
                brightness,
                ..
            } => {
                let rgb = snapshot.section_mut("rgb").ok_or_else(invalid)?;
                rgb["effect"] = json!(effect);
                rgb["speed"] = json!(speed);
                rgb["hue"] = json!(hue);
                rgb["saturation"] = json!(saturation);
                rgb["brightness"] = json!(brightness);
                if *effect != 0 {
                    rgb["last_enabled_effect"] = json!(effect);
                }
            }
        }
        Ok(())
    }
}
fn entry<'a>(
    snapshot: &'a mut crate::app::ak820_snapshot::Snapshot,
    section: &str,
    index: u8,
) -> Result<&'a mut serde_json::Value, String> {
    snapshot
        .section_mut(section)
        .and_then(|s| s["entries"].as_array_mut())
        .and_then(|rows| rows.get_mut(index as usize))
        .ok_or_else(|| "invalid_snapshot".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edit(v: serde_json::Value) -> Edit {
        serde_json::from_value(v).unwrap()
    }
    #[test]
    fn rejects_invalid_and_unknown_requests() {
        for v in [
            json!({"kind":"encoder","layer":6,"direction":"clockwise","binding":4}),
            json!({"kind":"key","layer":0,"row":0,"column":0,"binding":0x7c00}),
            json!({"kind":"encoder","layer":0,"direction":"clockwise","binding":0x7c03}),
            json!({"kind":"combo","index":8,"keys":[4,5,0,0],"output":6}),
            json!({"kind":"tap_dance","index":0,"outputs":[4,0,0,0],"term":32768}),
            json!({"kind":"key_override","index":0,"trigger":4,"replacement":5,"layers":64,"trigger_mods":0,"negative_mod_mask":0,"suppressed_mods":0,"options":1}),
            json!({"kind":"qsid","id":23,"value":1001}),
            json!({"kind":"rgb","effect":1,"speed":0,"hue":0,"saturation":0,"brightness":161}),
            json!({"kind":"macros","slots":[]}),
            json!({"kind":"key","layer":0,"row":255,"column":255,"binding":4}),
        ] {
            assert!(edit(v).validate().is_err());
        }
        assert!(serde_json::from_value::<Edit>(json!({"kind":"rgb","effect":1,"speed":0,"hue":0,"saturation":0,"brightness":0,"extra":1})).is_err());
        assert!(serde_json::from_value::<MacroAction>(json!({"kind":"raw","value":[1]})).is_err());
        let mut slots: Vec<Vec<MacroAction>> = (0..16).map(|_| Vec::new()).collect();
        slots[0].push(MacroAction::Text("a".repeat(8177)));
        assert!(macro_slots(&slots).is_err());
    }
    #[test]
    fn simulated_changes_and_no_physical_io() {
        let mut snapshot = crate::app::ak820_snapshot::synthetic(false).unwrap();
        let change = edit(json!({"kind":"encoder","layer":0,"direction":"clockwise","binding":4}));
        change.simulate(&mut snapshot).unwrap();
        assert_eq!(
            snapshot.section("layout").unwrap()["layers"][0]["encoders"][1]["binding"],
            4
        );
        let (hid, recorder) =
            crate::hid::HidDevice::test_preverified_ak820_image(ImageContract::Beta6);
        assert!(change
            .execute(&hid, &std::sync::atomic::AtomicBool::new(false))
            .is_err());
        assert!(recorder.requests().is_empty());
    }
}
