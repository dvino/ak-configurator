use super::*;
use crate::ak820_storage as storage;

#[cfg(feature = "mcp")]
#[path = "ak820_connection/snapshot.rs"]
pub(crate) mod snapshot;

const EXPECTED_LAYERS: usize = 6;
const EXPECTED_ROWS: usize = 16;
const EXPECTED_COLS: usize = 8;
const EXPECTED_KEYS: usize = 83;
const EXPECTED_ENCODERS: usize = 1;
const EXPECTED_MACROS: u8 = 16;
const EXPECTED_MACRO_BYTES: u16 = storage::MACRO_BYTES as u16;
const EXPECTED_COMBOS: u8 = 8;

pub(super) fn apply_tap_hold(settings: &mut TapHoldSettingsState, id: u16, value: u16) {
    match id {
        7 => settings.tapping_term = value,
        18 => settings.tap_code_delay = value,
        19 => settings.tap_hold_caps_delay = value,
        20 => settings.tapping_toggle = value,
        22 => settings.permissive_hold = value != 0,
        23 => settings.hold_on_other_key_press = value != 0,
        24 => settings.retro_tapping = value != 0,
        25 => settings.quick_tap_term = value,
        26 => settings.chordal_hold = value != 0,
        27 => settings.flow_tap = value,
        _ => return,
    }
    settings.supported = true;
    settings.set_qsid_supported(id);
    settings.set_qsid_loaded(id);
}

pub(super) fn apply_mouse(settings: &mut MouseKeysSettingsState, id: u16, value: u16) {
    match id {
        9 => settings.delay = value,
        10 => settings.interval = value,
        11 => settings.move_delta = value,
        12 => settings.max_speed = value,
        13 => settings.time_to_max = value,
        14 => settings.wheel_delay = value,
        15 => settings.wheel_interval = value,
        16 => settings.wheel_max_speed = value,
        17 => settings.wheel_time_to_max = value,
        _ => return,
    }
    settings.supported = true;
    settings.loaded_qsids.mark(id);
}

fn validate_ak820_layout(layout: &KeyboardLayout) -> Result<(), String> {
    if (layout.rows, layout.cols, layout.keys.len())
        != (EXPECTED_ROWS, EXPECTED_COLS, EXPECTED_KEYS)
    {
        return Err(format!(
            "AK820 layout contract mismatch: expected {EXPECTED_ROWS}x{EXPECTED_COLS} matrix and {EXPECTED_KEYS} physical keys, got {}x{} and {} keys",
            layout.rows,
            layout.cols,
            layout.keys.len()
        ));
    }
    let mut coordinates = std::collections::HashSet::with_capacity(layout.keys.len());
    for key in &layout.keys {
        if key.row as usize >= layout.rows || key.col as usize >= layout.cols {
            return Err(format!(
                "AK820 layout has an out-of-matrix physical key at ({},{})",
                key.row, key.col
            ));
        }
        if !coordinates.insert((key.row, key.col)) {
            return Err(format!(
                "AK820 layout has duplicate physical-key coordinate ({},{})",
                key.row, key.col
            ));
        }
        if crate::ak820::MATRIX_MASK[key.row as usize] & (1 << key.col) == 0 {
            return Err(format!(
                "AK820 layout has no physical key at ({},{})",
                key.row, key.col
            ));
        }
    }
    if layout.encoders.len() != 2
        || layout.encoder_count() != EXPECTED_ENCODERS
        || layout
            .encoders
            .iter()
            .any(|encoder| encoder.encoder_idx != 0 || encoder.direction > 1)
        || layout.encoders[0].direction == layout.encoders[1].direction
    {
        return Err(format!(
            "AK820 layout must describe one encoder with two directions; definition has {} encoder slots",
            layout.encoders.len()
        ));
    }
    Ok(())
}

pub(super) fn load_ak820(
    dev: &crate::device::Device,
    dev_conn: crate::hid::HidDevice,
    progress: impl Fn(&str) -> Result<(), String>,
) -> Result<ConnectResult, String> {
    progress("Verifying AK820 firmware identity…")?;
    dev_conn
        .verify_ak820_firmware(|message| progress(message))
        .map_err(|error| format!("AK820 firmware verification failed: {error:#}"))?;
    load_verified_ak820(dev, dev_conn, progress)
}

pub(super) fn load_verified_ak820(
    dev: &crate::device::Device,
    dev_conn: crate::hid::HidDevice,
    progress: impl Fn(&str) -> Result<(), String>,
) -> Result<ConnectResult, String> {
    load_verified_with_rgb(dev, dev_conn, progress).map(|(result, _)| result)
}

// Saved RGB can differ from a temporary preview. Keep the header verified
// against the same NVM read as the rest of the editor state.
fn load_verified_with_rgb(
    dev: &crate::device::Device,
    dev_conn: crate::hid::HidDevice,
    progress: impl Fn(&str) -> Result<(), String>,
) -> Result<(ConnectResult, [u8; 8]), String> {
    let image = dev_conn
        .ak820_image()
        .ok_or("AK820 image has not been verified")?;
    if image != crate::ak820::ImageContract::CurrentMain {
        return Err("Unsupported AK820 build. Connect the matching 0.7.0-beta.1 keyboard.".into());
    }
    progress("Reading AK820 protocol identity…")?;
    let via_protocol = dev_conn
        .get_protocol_version()
        .map_err(|e| format!("VIA protocol read failed: {e:#}"))?;
    let (vial_protocol, keyboard_id) = dev_conn
        .get_keyboard_id()
        .map_err(|e| format!("Vial identity read failed: {e:#}"))?;
    if via_protocol != 9 || vial_protocol != 6 || keyboard_id != crate::ak820::VIAL_UID {
        return Err(format!(
            "Unsupported AK820 protocol identity (VIA {via_protocol}, Vial {vial_protocol}, UID {keyboard_id:016X}); settings remain read-only."
        ));
    }

    progress("Reading fresh AK820 layout definition…")?;
    let definition_size = dev_conn
        .get_definition_size()
        .map_err(|e| format!("Layout size read failed: {e:#}"))?;
    let json = dev_conn
        .get_layout_json_with_size_and_progress(definition_size, |completed, total| {
            if total > 0 {
                progress(&format!(
                    "Reading AK820 layout definition… {completed}/{total}"
                ))
                .map_err(anyhow::Error::msg)?;
            }
            Ok(())
        })
        .map_err(|e| format!("Layout read failed: {e:#}"))?;
    let mut layout =
        KeyboardLayout::from_vial_json(&json).map_err(|e| format!("Layout parse failed: {e:#}"))?;
    validate_ak820_layout(&layout)?;
    if image.profile().is_some() {
        let identity = image
            .matrix_profile()
            .ok_or("Missing exact image profile")?
            .settings_identity
            .as_ref()
            .ok_or("AK820 profile lacks an exact settings identity")?;
        // The firmware's definition digest uses sorted, indented UTF-8 JSON.
        // Geometry contains fractions, unlike the integer-only backup format.
        let mut encoded = serde_json::to_vec_pretty(&json).map_err(|e| e.to_string())?;
        encoded.push(b'\n');
        if crate::ak820_settings_backup::sha256(&encoded) != identity.definition_sha256 {
            return Err("AK820 definition differs from its exact image contract".into());
        }
    }
    layout.live_features = Default::default();
    layout.custom_keycodes.clear();
    layout.lighting_mode = Some("vialrgb".to_owned());
    layout.supports_rgb = true;

    progress("Checking AK820 protocol capacities…")?;
    let layer_count = dev_conn
        .get_layer_count()
        .map_err(|e| format!("Layer count read failed: {e:#}"))? as usize;
    let macro_count = dev_conn
        .get_macro_count()
        .map_err(|e| format!("Macro count read failed: {e:#}"))?;
    let macro_memory_bytes = dev_conn
        .get_macro_buffer_size()
        .map_err(|e| format!("Macro buffer size read failed: {e:#}"))?;
    let dynamic = dev_conn
        .get_dynamic_entry_counts()
        .map_err(|e| format!("Dynamic entry count read failed: {e:#}"))?;
    if layer_count != EXPECTED_LAYERS
        || macro_count != EXPECTED_MACROS
        || macro_memory_bytes != EXPECTED_MACRO_BYTES
        || dynamic != image.dynamic_counts()
    {
        return Err(format!(
            "AK820 capacity mismatch (layers {layer_count}, macros {macro_count}/{macro_memory_bytes} bytes, dynamic {dynamic:?}); settings remain read-only."
        ));
    }

    progress("Reading all AK820 keymaps…")?;
    let keymap = dev_conn
        .get_keymap_buffer(layer_count, layout.rows, layout.cols)
        .map_err(|e| format!("Complete keymap read failed: {e:#}"))?;
    let expected_size = layer_count
        .checked_mul(layout.rows)
        .and_then(|n| n.checked_mul(layout.cols))
        .ok_or("AK820 keymap size overflow")?;
    if keymap.len() != expected_size {
        return Err(format!(
            "AK820 keymap length mismatch: expected {expected_size}, got {}",
            keymap.len()
        ));
    }
    layout.layers =
        vec![vec![crate::keyboard::KeyBinding::default(); layout.keys.len()]; layer_count];
    for layer in 0..layer_count {
        for (key_index, key) in layout.keys.iter().enumerate() {
            let index = layer * layout.rows * layout.cols
                + key.row as usize * layout.cols
                + key.col as usize;
            if !image.supports_keycode(keymap[index], ak820_profile::KeycodeSource::Matrix) {
                return Err("AK820 keymap contains an action unavailable in this profile".into());
            }
            layout.layers[layer][key_index] = keymap[index].into();
        }
    }

    progress("Reading all AK820 encoder mappings…")?;
    layout.encoder_layers = vec![vec![0; layout.encoders.len()]; layer_count];
    for layer in 0..layer_count {
        let (ccw, cw) = dev_conn
            .get_encoder(layer as u8, 0)
            .map_err(|e| format!("Encoder read failed for layer {layer}: {e:#}"))?;
        if [ccw, cw]
            .iter()
            .any(|&code| !image.supports_keycode(code, ak820_profile::KeycodeSource::Encoder))
        {
            return Err(
                "AK820 encoder contains an action unavailable for this source/profile".into(),
            );
        }
        for (index, encoder) in layout.encoders.iter().enumerate() {
            layout.encoder_layers[layer][index] = if encoder.direction == 0 { ccw } else { cw };
        }
    }

    progress("Reading complete AK820 macro buffer…")?;
    let macro_buffer = dev_conn
        .get_macro_buffer(macro_memory_bytes, macro_count)
        .map_err(|e| format!("Complete macro buffer read failed: {e:#}"))?;
    dev_conn
        .ak820_validate_macro_snapshot(&macro_buffer)
        .map_err(|e| format!("AK820 macro actions differ from the image contract: {e:#}"))?;
    let macro_texts = crate::hid::HidDevice::parse_macros(&macro_buffer, macro_count);
    if macro_texts.len() != macro_count as usize {
        return Err("AK820 macro parser returned an incomplete macro set".to_owned());
    }

    progress("Reading and validating AK820 combos…")?;
    let mut combo_entries = Vec::with_capacity(EXPECTED_COMBOS as usize);
    for index in 0..EXPECTED_COMBOS {
        let (keys, output) = dev_conn
            .get_combo(index)
            .map_err(|e| format!("Combo {index} read failed: {e:#}"))?;
        if !image.valid_combo(keys, output) {
            return Err(format!(
                "AK820 combo {index} is invalid; settings remain read-only."
            ));
        }
        combo_entries.push(ComboEntry::from_vial(keys, output, None));
    }

    progress("Reading AK820 RGB state…")?;
    let (rgb_version, max_brightness) = dev_conn
        .get_vialrgb_info()
        .map_err(|e| format!("VialRGB info read failed: {e:#}"))?;
    if rgb_version != 1 || max_brightness != 160 {
        return Err(format!(
            "Unsupported AK820 VialRGB info (version {rgb_version}, max brightness {max_brightness}); settings remain read-only."
        ));
    }
    let (effect, speed, hue, saturation, brightness) = dev_conn
        .get_vialrgb_mode()
        .map_err(|e| format!("VialRGB mode read failed: {e:#}"))?;
    let supported_effects = dev_conn
        .get_vialrgb_supported_effects()
        .map_err(|e| format!("VialRGB mode list read failed: {e:#}"))?;
    let expected_rgb_modes: Vec<u16> = image.rgb_modes().iter().map(|&mode| mode as u16).collect();
    if supported_effects != expected_rgb_modes {
        return Err(format!(
            "AK820 VialRGB modes mismatch: expected {expected_rgb_modes:?}, got {supported_effects:?}; settings remain read-only."
        ));
    }
    if !supported_effects.contains(&effect) || brightness > max_brightness {
        return Err("AK820 VialRGB state is outside the verified capability range; settings remain read-only.".to_owned());
    }
    if image.profile().is_some() && image.rgb_modes().contains(&1) {
        progress("Checking AK820 per-key RGB mapping…")?;
        dev_conn
            .ak820_validate_led_map()
            .map_err(|e| format!("AK820 LED mapping: {e:#}"))?;
    }
    let rgb_settings = RgbSettingsState {
        loaded: true,
        supported: true,
        kind: RgbSupportKind::VialRgb,
        effect,
        brightness,
        speed,
        hue,
        saturation,
        max_brightness,
        supported_effects,
        last_enabled_effect: if effect == 0 { 2 } else { effect },
    };
    let saved_header = dev_conn
        .ak820_read_rom(storage::START, 40)
        .map_err(|e| format!("AK820 saved settings read failed: {e:#}"))?;
    if saved_header[..2] != [0xE6, 0xFE]
        || saved_header[37..40] != image.schema().to_le_bytes()[..3]
    {
        return Err("AK820 saved settings have an unknown schema".to_owned());
    }
    let saved_mode = image
        .saved_rgb_mode(saved_header[24] >> 2)
        .ok_or("AK820 saved RGB mode is invalid")? as u16;
    let mut rgb_settings = rgb_settings;
    if effect == 0 {
        rgb_settings.last_enabled_effect = saved_mode;
    }

    let mut tap_dance_entries = Vec::new();
    let mut key_override_entries = Vec::new();
    let mut alt_repeat_entries = Vec::new();
    let mut mouse_keys_settings = MouseKeysSettingsState::default();
    let mut magic_settings = MagicSettingsState::default();
    let mut combo_term = Some(40);
    let mut auto_shift_timeout = None;
    let mut auto_shift_options = AutoShiftOptionsState::default();
    let mut one_shot_settings = OneShotSettingsState::default();
    let mut caps_word_ruleset = None;
    let mut tap_hold_settings = TapHoldSettingsState::default();
    let mut grave_escape_settings = GraveEscapeSettingsState::default();
    let mut supported_qmk_settings = Vec::new();
    let mut ak820_key_behavior = None;
    if image.profile().is_some() {
        progress("Reading and reconciling AK820 module storage…")?;
        let nvm = dev_conn
            .ak820_read_rom(storage::START, storage::SIZE)
            .map_err(|e| format!("Complete NVM read failed: {e:#}"))?;
        let storage = crate::ak820_settings_model::validate_nvm_structure(&nvm, image.schema())?;
        let qs = storage::KeyboardSettings::from_nvm(&nvm)?;
        let metadata = storage.validate_macros(&nvm)?;
        if nvm[..40] != saved_header
            || nvm[0x40..0x640]
                != keymap
                    .iter()
                    .flat_map(|key| key.to_be_bytes())
                    .collect::<Vec<_>>()
        {
            return Err("AK820 keymap or saved header differs from its NVM snapshot".into());
        }
        for layer in 0..layer_count {
            for (index, encoder) in layout.encoders.iter().enumerate() {
                let at = 0x640 + layer * 4 + (1 - encoder.direction as usize) * 2;
                if u16::from_be_bytes([nvm[at], nvm[at + 1]]) != layout.encoder_layers[layer][index]
                {
                    return Err("AK820 encoder getter differs from NVM".into());
                }
            }
        }
        if metadata.published_macro_length != macro_buffer.len()
            || nvm[metadata.macro_offset..metadata.macro_offset + metadata.published_macro_length]
                != macro_buffer
        {
            return Err("AK820 macro getter differs from NVM".into());
        }
        // Derivation checks the saved Combo marker/version before comparing
        // its exposed wire fields. Reserved storage bytes remain untouched.
        crate::ak820_settings_model::settings_from_nvm_for_contract(
            &nvm,
            &[effect as u8, 0, speed, hue, saturation, brightness],
            true,
            Some(image),
        )?;
        for (index, combo) in combo_entries.iter().enumerate() {
            let raw = &nvm[0x658 + index * 10..0x662 + index * 10];
            let keys = [
                u16::from_le_bytes([raw[0], raw[1]]),
                u16::from_le_bytes([raw[2], raw[3]]),
                u16::from_le_bytes([raw[4], raw[5]]),
                u16::from_le_bytes([raw[6], raw[7]]),
            ];
            let output = u16::from_le_bytes([raw[8], raw[9]]);
            if combo != &ComboEntry::from_vial(keys, output, None) {
                return Err("AK820 Combo getter differs from NVM".into());
            }
        }
        ak820_key_behavior = Some(qs.clone());
        let extensions = storage::Entries::decode_nvm(&nvm)?;
        for (request, expected) in image.settings_pages() {
            let query = dev_conn
                .usb_send(&request)
                .map_err(|e| format!("QMK Settings query failed: {e:#}"))?;
            if query != expected {
                return Err("AK820 QMK Settings IDs differ from the image contract".into());
            }
        }
        // Keep private IDs out of Entropy's generic tap-hold controls.
        supported_qmk_settings = image
            .matrix_profile()
            .unwrap()
            .capabilities
            .runtime_qmk_settings_ids
            .clone();
        for &id in image.qsid_ids() {
            let request = image.setting_get(id).ok_or("Unknown AK820 setting")?;
            let label = crate::ak820_storage::storage_key(id);
            let reply = dev_conn
                .usb_send(&request)
                .map_err(|e| format!("QSID {label} read failed: {e:#}"))?;
            let actual = image
                .setting_value(id, &reply)
                .ok_or_else(|| format!("QSID {label} reply does not match the image contract"))?;
            if qs.get(id)? != actual {
                return Err(format!(
                    "AK820 QSID {label} getter differs from stored settings"
                ));
            }
            match id {
                1 => {
                    grave_escape_settings = GraveEscapeSettingsState {
                        bits: actual as u8,
                        supported: true,
                    }
                }
                2 => combo_term = Some(actual),
                3 => {
                    auto_shift_options = AutoShiftOptionsState::from_bits(actual as u8);
                    auto_shift_options.loaded = true;
                }
                4 => auto_shift_timeout = Some(actual),
                5 | 6 => {
                    if id == 5 {
                        one_shot_settings.tap_toggle = actual as u8;
                    } else {
                        one_shot_settings.timeout = actual;
                    }
                    one_shot_settings.supported = true;
                    one_shot_settings.set_qsid_supported(id);
                }
                7 | 18..=20 | 22..=27 => apply_tap_hold(&mut tap_hold_settings, id, actual),
                9..=17 => apply_mouse(&mut mouse_keys_settings, id, actual),
                21 => {
                    magic_settings = MagicSettingsState {
                        bits: actual,
                        supported: true,
                    }
                }
                storage::CAPS_WORD_LANGUAGE => caps_word_ruleset = Some(actual as u8),
                storage::LEADER_TIMEOUT
                | storage::ONE_SHOT_ENABLED
                | storage::DEFAULT_LAYER_MASK => {}
                _ => return Err("Unknown AK820 QSID".into()),
            }
        }
        for index in 0..dynamic.0 {
            let actual = dev_conn
                .get_tap_dance(index)
                .map_err(|e| format!("Tap Dance {index}: {e:#}"))?;
            let row = crate::ak820_typed_storage::TapDance::decode_current(
                &extensions.tap_dance[index as usize],
            )?;
            if actual
                != (
                    row.outputs[0],
                    row.outputs[1],
                    row.outputs[2],
                    row.outputs[3],
                    row.term,
                )
            {
                return Err(format!("AK820 Tap Dance {index} getter differs from NVM"));
            }
            tap_dance_entries.push(crate::keycode_picker::TapDanceEntry {
                on_tap: row.outputs[0].into(),
                on_hold: row.outputs[1].into(),
                on_double_tap: row.outputs[2].into(),
                on_tap_hold: row.outputs[3].into(),
                tapping_term: row.term,
            });
        }
        for index in 0..dynamic.2 {
            let actual = dev_conn
                .get_key_override(index)
                .map_err(|e| format!("Key Override {index}: {e:#}"))?;
            let row = crate::ak820_typed_storage::KeyOverride::decode_current(
                &extensions.key_overrides[index as usize],
            )?;
            if actual
                != (
                    row.trigger,
                    row.replacement,
                    row.layers,
                    row.mods,
                    row.negative,
                    row.suppressed,
                    row.options,
                )
            {
                return Err(format!(
                    "AK820 Key Override {index} getter differs from NVM"
                ));
            }
            key_override_entries.push(KeyOverrideEntry {
                trigger: row.trigger.into(),
                replacement: row.replacement.into(),
                native: None,
                layers: row.layers,
                trigger_mods: row.mods,
                negative_mod_mask: row.negative,
                suppressed_mods: row.suppressed,
                options: KeyOverrideOptionsState::from_bits(row.options),
            });
        }
        for index in 0..dynamic.3 {
            let (keycode, alt_keycode, allowed_mods, options) = dev_conn
                .get_alt_repeat_key(index)
                .map_err(|e| format!("Alternate Repeat {index}: {e:#}"))?;
            let row = extensions.alt_repeat_keys[index as usize];
            if row[..2] != keycode.to_le_bytes()
                || row[2..4] != alt_keycode.to_le_bytes()
                || row[4..] != [allowed_mods, options]
            {
                return Err(format!(
                    "AK820 Alternate Repeat {index} getter differs from NVM"
                ));
            }
            alt_repeat_entries.push(AltRepeatKeyEntry {
                keycode,
                alt_keycode,
                allowed_mods,
                options: AltRepeatKeyOptionsState::from_bits(options),
            });
        }
        if dev_conn
            .ak820_read_rom(storage::START, storage::SIZE)
            .map_err(|e| format!("NVM stability read failed: {e:#}"))?
            != nvm
        {
            return Err("AK820 settings changed during connection; read settings again".into());
        }
    }

    progress("Checking AK820 settings storage…")?;
    dev_conn
        .ak820_storage_check()
        .map_err(|e| format!("AK820 settings storage check failed: {e:#}"))?;
    let vial_unlock_status = dev_conn
        .get_unlock_status()
        .map_err(|e| format!("AK820 unlock state read failed: {e:#}"))?;
    progress("Enabling verified AK820 settings…")?;
    dev_conn
        .ak820_enable_settings()
        .map_err(|e| format!("AK820 settings initialization failed: {e:#}"))?;

    let about_info = DeviceAboutInfo {
        manufacturer: dev.manufacturer.clone(),
        product: dev.name.clone(),
        definition_product_name: None,
        vendor_id: dev.vendor_id,
        product_id: dev.product_id,
        path: dev.path.clone(),
        firmware_version: Some(
            dev_conn
                .ak820_update_source()
                .map(|source| source.tag)
                .unwrap_or_else(|| image.label()),
        ),
        supports_application_layouts: false,
        application_layout_geometry: None,
        application_layout_probe_failed: false,
        firmware_update_target: None,
        supports_battery_halves: false,
        battery_refresh_mode: BatteryRefreshMode::Legacy,
        battery_halves: None,
        via_protocol,
        vial_protocol,
        keyboard_id,
        macro_entries: macro_texts.len(),
        macro_memory_bytes: Some(macro_memory_bytes),
        supports_macro_delays: true,
        supports_macro_ext_keycodes: true,
        macro_ext_keycodes_disabled_reason: None,
        tap_dance_entries: tap_dance_entries.len(),
        combo_entries: combo_entries.len(),
        key_override_entries: key_override_entries.len(),
        alt_repeat_entries: alt_repeat_entries.len(),
        caps_word: true,
        caps_word_ruleset,
        layer_lock: true,
        qmk_settings: !supported_qmk_settings.is_empty(),
        rynk: None,
    };
    let layer_names_from_firmware = vec![false; layer_count];
    let result = ConnectResult {
        ak820_key_behavior,
        device_name: dev.name.clone(),
        keyboard_id,
        vial_unlock_status: Some(vial_unlock_status),
        hid_device: Some(dev_conn.into()),
        layout,
        layer_count,
        about_info,
        macro_texts,
        supports_macro_ext_keycodes: true,
        supports_rmk_native_key_actions: false,
        supports_universal_numero: false,
        supports_universal_symbols: false,
        supports_universal_russian_letters: false,
        supports_extended_russian_letters: false,
        supports_rmk_native_combo_output: false,
        supports_rmk_native_tap_dance_actions: false,
        magic_keycodes: crate::keycode::QMK_MAGIC_KEYCODE_ALL_MASK,
        supports_rmk_combo_layers: false,
        macro_ext_keycodes_disabled_reason: None,
        tap_dance_entries,
        combo_entries,
        combo_term,
        auto_shift_options,
        auto_shift_timeout,
        mouse_keys_settings,
        touchpad_settings: Default::default(),
        bluetooth_settings: Default::default(),
        module_settings: Default::default(),
        tap_hold_settings,
        magic_settings,
        one_shot_settings,
        grave_escape_settings,
        layer_led_settings: Default::default(),
        rgb_settings,
        display_settings: Default::default(),
        layout_options_value: None,
        key_override_entries,
        alt_repeat_entries,
        vial_features: VialFeatureSupport {
            action_firmware: crate::action_support::FirmwareFamily::Qmk,
            action_evidence: Default::default(),
            universal_macros: false,
            caps_word: true,
            layer_lock: true,
            persistent_default_layer: true,
            repeat_key: true,
            alt_repeat_key: true,
        },
        layer_names_from_firmware,
        supported_qmk_settings,
        deferred_load: DeferredDeviceLoadState::complete(layer_count),
        rynk_read_losses: Vec::new(),
    };
    let mut saved_rgb = [0; 8];
    saved_rgb.copy_from_slice(&saved_header[24..32]);
    Ok((result, saved_rgb))
}

#[cfg(test)]
#[path = "ak820_connection_tests.rs"]
mod protocol_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_alpha3_definition_matches_physical_contract() {
        let text = include_str!("../../assets/ak820/layout.json");
        let json: serde_json::Value = serde_json::from_str(text).unwrap();
        let layout = KeyboardLayout::from_vial_json(&json).unwrap();
        validate_ak820_layout(&layout).unwrap();
    }

    #[test]
    fn layout_contract_rejects_duplicate_coordinates() {
        let text = include_str!("../../assets/ak820/layout.json");
        let json: serde_json::Value = serde_json::from_str(text).unwrap();
        let mut layout = KeyboardLayout::from_vial_json(&json).unwrap();
        layout.keys[1].row = layout.keys[0].row;
        layout.keys[1].col = layout.keys[0].col;
        assert!(validate_ak820_layout(&layout).is_err());
    }
}
