//! Validated saved-setting requests for the exact candidate image.
use crate::ak820::ImageContract;
use crate::ak820_storage as storage;
use crate::app::ak820_profile::KeycodeSource;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Clone, PartialEq, Eq, Deserialize, JsonSchema)]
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
    AltRepeat {
        index: u8,
        keycode: u16,
        alt_keycode: u16,
        allowed_mods: u8,
        options: u8,
    },
    Qsid {
        /// Select vial or ak820 explicitly for the shared IDs 22 through 25.
        namespace: Option<Namespace>,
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
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Namespace {
    Vial,
    Ak820,
}

pub(crate) fn resolve_setting(namespace: Option<Namespace>, id: u16) -> Result<u16, String> {
    let prefix = match namespace {
        Some(Namespace::Ak820) => 0xfd,
        Some(Namespace::Vial) => 0xfe,
        None if matches!(id, 22..=25) => return Err("setting_namespace_required".into()),
        None => 0xfe,
    };
    storage::setting_key(prefix, id).ok_or_else(|| "invalid_qsid".into())
}

pub(crate) fn alt_entry(
    keycode: u16,
    alt_keycode: u16,
    allowed_mods: u8,
    options: u8,
) -> Result<[u8; 6], String> {
    let [a, b] = keycode.to_le_bytes();
    let [c, d] = alt_keycode.to_le_bytes();
    storage::alt_repeat(&[a, b, c, d, allowed_mods, options])
        .map_err(|_| "invalid_alt_repeat".into())
}

#[derive(Clone, PartialEq, Eq, Deserialize, JsonSchema)]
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
#[derive(Clone, PartialEq, Eq, Deserialize, JsonSchema)]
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
    if ImageContract::CurrentMain.assignable(value, source) {
        Ok(())
    } else {
        Err("invalid_binding".into())
    }
}
fn macro_slots(slots: &[Vec<MacroAction>]) -> Result<Vec<Vec<u8>>, String> {
    use crate::keycode_picker::MacroAction as Step;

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
                    if text.len() > storage::MACRO_BYTES - total - out.len()
                        || !text.bytes().all(|b| (2..128).contains(&b))
                    {
                        return Err("invalid_macros".into());
                    }
                    out.extend_from_slice(text.as_bytes());
                }
                MacroAction::Delay(ms) => {
                    if *ms > crate::keycode_picker::VIAL_MACRO_DELAY_MAX {
                        return Err("invalid_macros".into());
                    }
                    Step::Delay(*ms).append_vial_bytes(&mut out);
                }
                MacroAction::Tap(k) | MacroAction::Down(k) | MacroAction::Up(k) => {
                    let (step, source) = match action {
                        MacroAction::Tap(_) => (Step::Tap(*k), KeycodeSource::MacroTap),
                        MacroAction::Down(_) => (Step::Down(*k), KeycodeSource::MacroDown),
                        _ => (Step::Up(*k), KeycodeSource::MacroUp),
                    };
                    code(*k, source)?;
                    step.append_vial_bytes(&mut out);
                }
            }
            if out.len() > storage::MACRO_BYTES - total {
                return Err("invalid_macros".into());
            }
        }
        if out.contains(&0) {
            return Err("invalid_macros".into());
        }
        total += out.len();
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
                if *index < 8 && ImageContract::CurrentMain.valid_combo(*keys, *output) {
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
                .encode_current()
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
                .encode_current()
                .map(|_| ())
                .map_err(|_| "invalid_key_override".into())
            }
            Self::AltRepeat {
                index,
                keycode,
                alt_keycode,
                allowed_mods,
                options,
            } => {
                if *index >= 8 {
                    return Err("invalid_alt_repeat".into());
                }
                alt_entry(*keycode, *alt_keycode, *allowed_mods, *options).map(|_| ())
            }
            Self::Qsid {
                namespace,
                id,
                value,
            } => {
                let key = resolve_setting(*namespace, *id)?;
                ImageContract::CurrentMain
                    .setting_set(key, *value)
                    .map(|_| ())
                    .ok_or_else(|| "invalid_qsid".into())
            }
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
    pub(crate) fn matches_value(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Macros { slots: left }, Self::Macros { slots: right }) => {
                // Consecutive text actions can be decoded as one string.
                matches!((macro_slots(left),macro_slots(right)),(Ok(a),Ok(b)) if a==b)
            }
            _ => self == other,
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
            if hid.ak820_image() != Some(ImageContract::CurrentMain) || !hid.ak820_editing_ready() {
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
        if hid.ak820_image() != Some(ImageContract::CurrentMain)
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
            Self::AltRepeat {
                index,
                keycode,
                alt_keycode,
                allowed_mods,
                options,
            } => hid.set_alt_repeat_key(*index, *keycode, *alt_keycode, *allowed_mods, *options),
            Self::Qsid {
                namespace,
                id,
                value,
            } => {
                let key = resolve_setting(*namespace, *id)?;
                let packet = ImageContract::CurrentMain
                    .setting_set(key, *value)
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
    /// Reconstruct only the addressed value for session-local undo. A
    /// volatile light preview is never a substitute for the saved RGB record.
    pub(crate) fn value_in(&self, snapshot: &crate::app::ak820_snapshot::Snapshot) -> Option<Self> {
        fn word(value: &serde_json::Value) -> Option<u16> {
            value.as_u64()?.try_into().ok()
        }
        fn byte(value: &serde_json::Value) -> Option<u8> {
            value.as_u64()?.try_into().ok()
        }
        let row = |section: &str, index: u8| {
            let entries = snapshot.section(section)?;
            let record = entries["entries"].get(usize::from(index))?;
            (record["index"] == index).then(|| record.clone())
        };
        let value = match self {
            Self::Key {
                layer, row, column, ..
            } => {
                let layout = snapshot.section("layout")?;
                let key = layout["layers"][usize::from(*layer)]["keys"]
                    .as_array()?
                    .iter()
                    .find(|key| key["row"] == *row && key["column"] == *column)?;
                Self::Key {
                    layer: *layer,
                    row: *row,
                    column: *column,
                    binding: word(&key["binding"])?,
                }
            }
            Self::Encoder {
                layer, direction, ..
            } => {
                let layout = snapshot.section("layout")?;
                let label = if direction.wire() == 0 {
                    "counterclockwise"
                } else {
                    "clockwise"
                };
                let record = layout["layers"][usize::from(*layer)]["encoders"]
                    .as_array()?
                    .iter()
                    .find(|e| e["index"] == 0 && e["direction"] == label)?;
                Self::Encoder {
                    layer: *layer,
                    direction: direction.clone(),
                    binding: word(&record["binding"])?,
                }
            }
            Self::Macros { .. } => {
                use crate::keycode_picker::{
                    decode_macro_actions_for_image, MacroAction as Action,
                };
                let data = snapshot.macro_slots()?;
                let mut slots = Vec::with_capacity(data.len());
                for raw in data {
                    let mut actions = Vec::new();
                    for action in
                        decode_macro_actions_for_image(raw, Some(ImageContract::CurrentMain))
                    {
                        actions.push(match action {
                            Action::Tap(v) => MacroAction::Tap(v),
                            Action::Down(v) => MacroAction::Down(v),
                            Action::Up(v) => MacroAction::Up(v),
                            Action::Delay(v) => MacroAction::Delay(v),
                            Action::Text(v) => MacroAction::Text(v),
                            Action::Raw(_) => return None,
                        });
                    }
                    slots.push(actions);
                }
                // Refuse to turn an unrepresentable or noncanonical macro into
                // a different sequence when undoing a later edit.
                if macro_slots(&slots).ok()? != data {
                    return None;
                }
                Self::Macros { slots }
            }
            Self::Combo { index, .. } => {
                let r = row("combos", *index)?;
                Self::Combo {
                    index: *index,
                    keys: serde_json::from_value(r["keys"].clone()).ok()?,
                    output: word(&r["output"])?,
                }
            }
            Self::TapDance { index, .. } => {
                let r = row("tap_dance", *index)?;
                Self::TapDance {
                    index: *index,
                    outputs: [
                        word(&r["on_tap"])?,
                        word(&r["on_hold"])?,
                        word(&r["on_double_tap"])?,
                        word(&r["on_tap_hold"])?,
                    ],
                    term: word(&r["tapping_term"])?,
                }
            }
            Self::KeyOverride { index, .. } => {
                let r = row("key_overrides", *index)?;
                Self::KeyOverride {
                    index: *index,
                    trigger: word(&r["trigger"])?,
                    replacement: word(&r["replacement"])?,
                    layers: word(&r["layers"])?,
                    trigger_mods: byte(&r["trigger_mods"])?,
                    negative_mod_mask: byte(&r["negative_mod_mask"])?,
                    suppressed_mods: byte(&r["suppressed_mods"])?,
                    options: byte(&r["options"])?,
                }
            }
            Self::AltRepeat { index, .. } => {
                let r = row("alt_repeat", *index)?;
                Self::AltRepeat {
                    index: *index,
                    keycode: word(&r["keycode"])?,
                    alt_keycode: word(&r["alt_keycode"])?,
                    allowed_mods: byte(&r["allowed_mods"])?,
                    options: byte(&r["options"])?,
                }
            }
            Self::Qsid { namespace, id, .. } => {
                let settings = snapshot.section("settings")?;
                let name = storage::namespace(resolve_setting(*namespace, *id).ok()?);
                let r = settings["qsid"]
                    .as_array()?
                    .iter()
                    .find(|r| r["namespace"] == name && r["id"] == *id)?;
                Self::Qsid {
                    namespace: *namespace,
                    id: *id,
                    value: word(&r["value"])?,
                }
            }
            Self::Rgb { .. } => return None,
        };
        value.validate().ok()?;
        Some(value)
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
            Self::AltRepeat {
                index,
                keycode,
                alt_keycode,
                allowed_mods,
                options,
            } => {
                *entry(snapshot, "alt_repeat", *index)? = json!({"index":index,"keycode":keycode,"alt_keycode":alt_keycode,"allowed_mods":allowed_mods,"options":options});
            }
            Self::Qsid {
                namespace,
                id,
                value,
            } => {
                let key = resolve_setting(*namespace, *id)?;
                let rows = snapshot
                    .section_mut("settings")
                    .and_then(|s| s["qsid"].as_array_mut())
                    .ok_or_else(invalid)?;
                let row = rows
                    .iter_mut()
                    .find(|r| r["id"] == json!(id) && r["namespace"] == storage::namespace(key))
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
            json!({"kind":"key_override","index":0,"trigger":4,"replacement":5,"layers":64,"trigger_mods":0,"negative_mod_mask":0,"suppressed_mods":0,"options":64}),
            json!({"kind":"qsid","id":23,"value":1}),
            json!({"kind":"qsid","id":22,"value":1}),
            json!({"kind":"qsid","namespace":"ak820","id":23,"value":1001}),
            json!({"kind":"qsid","namespace":"ak820","id":1,"value":1}),
            json!({"kind":"qsid","namespace":"vial","id":23,"value":300}),
            json!({"kind":"qsid","namespace":"vial","id":0xfd16,"value":1}),
            json!({"kind":"alt_repeat","index":8,"keycode":4,"alt_keycode":5,"allowed_mods":0,"options":8}),
            json!({"kind":"alt_repeat","index":0,"keycode":4,"alt_keycode":0x7c00,"allowed_mods":0,"options":8}),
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
    fn current_ak820_consumer_macro_survives_typed_snapshot_and_undo() {
        let mut slots: Vec<Vec<MacroAction>> = (0..16).map(|_| Vec::new()).collect();
        for code in [0xbf, 0xc0, 0xc1, 0xc2] {
            slots[0].extend([
                MacroAction::Tap(code),
                MacroAction::Down(code),
                MacroAction::Up(code),
            ]);
        }
        let change = Edit::Macros { slots };
        change.validate().unwrap();
        let mut snapshot = crate::app::ak820_snapshot::synthetic(true).unwrap();
        change.simulate(&mut snapshot).unwrap();
        let page = snapshot
            .macro_page(0, 0)
            .expect("all four usages have typed steps");
        assert_eq!(page["actions"].as_array().unwrap().len(), 12);
        for (index, action) in page["actions"].as_array().unwrap().iter().enumerate() {
            assert_eq!(action["kind"], ["tap", "down", "up"][index % 3]);
            assert_eq!(action["value"], 0xbf + index / 3);
        }
        let previous = change.value_in(&snapshot).expect("lossless previous macro");
        assert!(change.matches_value(&previous));
        let hidden = crate::app::ak820_snapshot::synthetic(false).unwrap();
        assert!(change.value_in(&hidden).is_none());
        assert!(hidden.macro_page(0, 0).is_none());
        let mut raw = vec![vec![]; 16];
        raw[0] = vec![1, 1, 0xc3];
        snapshot.set_macros(raw);
        assert!(snapshot.macro_page(0, 0).is_none());
        assert!(change.value_in(&snapshot).is_none());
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
            crate::hid::HidDevice::test_preverified_ak820_image(ImageContract::CurrentMain);
        assert!(change
            .execute(&hid, &std::sync::atomic::AtomicBool::new(false))
            .is_err());
        assert!(recorder.requests().is_empty());
    }
}
