//! The native editor and MCP share an exact Vial settings contract.
//! Installer catalog flags, session controls and local archives have distinct scopes.
pub(crate) use crate::ak820_storage::SETTING_IDS;
use crate::ak820_storage::{self as storage, SettingsRecord, CAPS_WORD_LANGUAGE, LEADER_TIMEOUT};
use crate::app::ak820_profile::{self as profiles, FixedLimits, KeycodeSource, MatrixProfile};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

pub(crate) const RELEASE: &str = "v0.7.0-beta.1";
pub(crate) const DEFINITION: &[u8] = include_bytes!("../assets/ak820/beta0701-main.json");
pub(crate) const BUNDLE: &[u8] = include_bytes!("../assets/ak820/beta0701-firmware-bundle.zip");
pub(crate) const CATALOG: &[u8] = include_bytes!("../assets/ak820/beta0701-release-catalog.json");
pub(crate) const MATRIX: &[u8] = include_bytes!("../assets/ak820/beta0701-firmware-matrix.json");
pub(crate) const CAPABILITIES: &[u8] = include_bytes!("../assets/ak820/beta0701-capability-catalog.json");
/// Only change with the reviewed packed image, IHX and matching catalogs.
/// Never infer these actions from the shared v4 schema or a server response.
pub(crate) const EXPANDED_ACTIONS: bool = true;
/// An extension of GET 08 47, separately qualified for the exact packed
/// image. An untagged status or ordinary Direct v1 does not imply support.
pub(crate) const ACTIVE_LAYER_STATUS: bool = false;
/// The independent Caps Word override requires the tagged FD02 v2 lease.
/// Qualify it with the complete image. FD02 v1 alone cannot authorize it.
pub(crate) const CAPS_WORD_SYNC: bool = false;
pub(crate) const MODULES: &[&str] = &[
    "nkro",
    "grave-escape",
    "vialrgb-direct",
    "tap-dance",
    "key-overrides",
    "qmk-settings",
    "mac-pc",
    "os-indicators",
    "leader",
    "nkro-control",
    "one-shot",
    "space-cadet",
    "mouse-keys",
    "auto-shift",
    "gui-lock",
    "ctrl-gui-swap",
    "dynamic-macros",
];
pub(crate) const PACKED_CODE_SHA256: Option<&str> =
    Some("653a3e11c7df702fe675c20e0b6f3240b8e215ceb5851f3fd543b6d719164f26");
pub(crate) const IHX_SHA256: &str =
    "812c84353b2756f1739bf905368555fb204f5fa1821d396c11d1138e93cef82b";
pub(crate) const DEFINITION_SHA256: &str =
    "4dffc159a1f095f87faaa5252fb178bf9b806aa138964d70c52d8fb3285cc8cf";
/// The published installer does not grant saved-setting writes. The desktop
/// application implements the wired Vial controls independently. Never infer
/// these operations from a compatible editor, a downloaded catalog or a UID.
pub(crate) fn desktop_vial(source: &crate::ak820_update::Source) -> bool {
    source.supports_editor() && crate::ak820_update::bundled_identity().is_ok()
}
pub(crate) const LEADER_TIMEOUT_MS: u16 = 300;
pub(crate) const SAVED_RGB_MODES: &[(u8, u16)] =
    &[(1, 2), (2, 6), (3, 13), (4, 14), (5, 1), (6, 31)];
pub(crate) const RGB_MODES: &[u16] = &[0, 1, 2, 6, 13, 14, 31];

#[derive(serde::Deserialize)]
struct Candidate {
    default_layers: [Vec<u16>; 2],
    default_encoders: [[u16; 2]; 2],
    settings_defaults: Vec<u8>,
    fixed_limits: FixedLimits,
    #[serde(flatten)]
    matrix: MatrixProfile,
}

fn candidate() -> &'static Candidate {
    static CONTRACT: OnceLock<Candidate> = OnceLock::new();
    CONTRACT.get_or_init(|| {
        let data = DEFINITION;
        assert_eq!(format!("{:x}", Sha256::digest(data)), DEFINITION_SHA256);
        let candidate: Candidate = serde_json::from_slice(data).expect("bundled AK820 contract");
        assert!(candidate
            .default_layers
            .iter()
            .all(|keys| keys.len() == 16 * 8));
        let row = &candidate.matrix;
        let identity = row.settings_identity.as_ref().expect("settings identity");
        assert_eq!(row.profile, profiles::ProfileId::Main);
        assert_eq!(identity.profile, row.profile);
        assert_eq!(row.optional_features, MODULES);
        assert_eq!(
            row.capabilities.runtime_qmk_settings_ids,
            SETTING_IDS[..storage::VIAL_COUNT]
        );
        assert_eq!(
            row.capabilities.runtime_ak820_settings_ids,
            [22, 23, 24, 25]
        );
        assert_eq!(row.identity.ihx_sha256, IHX_SHA256);
        assert_eq!(identity.ihx_sha256, IHX_SHA256);
        assert_eq!(Some(identity.code_sha256.as_str()), PACKED_CODE_SHA256);
        assert_eq!(identity.nvm_schema, storage::SCHEMA);
        assert_eq!(identity.settings_record_version, Some(4));
        assert_eq!(
            identity.leader_default.as_ref().map(|d| d.milliseconds),
            Some(LEADER_TIMEOUT_MS)
        );
        let defaults = SettingsRecord::decode(&candidate.settings_defaults)
            .expect("bundled settings defaults");
        assert_eq!(defaults.get(LEADER_TIMEOUT), Ok(LEADER_TIMEOUT_MS));
        assert!(!row.release_approved && !row.installable);
        candidate
    })
}

pub(crate) fn matrix() -> &'static MatrixProfile {
    &candidate().matrix
}

/// Two factory layers from the linked image. Remaining layers are transparent.
pub(crate) fn default_layers() -> &'static [Vec<u16>; 2] {
    &candidate().default_layers
}

/// Indexed in Vial order, 0 for counterclockwise and 1 for clockwise.
pub(crate) fn default_encoders() -> &'static [[u16; 2]; 2] {
    &candidate().default_encoders
}

pub(crate) fn limits() -> &'static FixedLimits {
    &candidate().fixed_limits
}

/// Blank storage has no predecessor. It uses this exact image's C defaults.
/// A partially written or earlier record must not become a fresh default.
pub(crate) fn blank_settings(raw: &[u8]) -> bool {
    raw.len() == storage::QS_BYTES && (raw.iter().all(|&b| b == 0) || raw.iter().all(|&b| b == 255))
}

pub(crate) fn decode_settings(raw: &[u8]) -> Result<SettingsRecord, String> {
    if raw.len() != storage::QS_BYTES {
        return Err("Settings record requires 52 bytes".into());
    }
    if blank_settings(raw) {
        SettingsRecord::decode(&candidate().settings_defaults)
    } else {
        SettingsRecord::decode(raw)
    }
}

pub(crate) fn supports_keycode(code: u16, source: KeycodeSource) -> bool {
    profiles::supports_keycode_for_row(matrix(), code, source)
}

/// Names and wire units shared with the read-only reference report.
/// Availability and effective values still come from the precise source image.
pub(crate) fn setting_fields() -> [(u16, &'static str, serde_json::Value); 30] {
    use serde_json::json;
    [
        (1, "grave_escape", json!({"unit":"flags","bits":{"alt":1,"ctrl":2,"gui":4,"shift":8}})),
        (2, "combo_term", json!({"unit":"ms"})),
        (3, "auto_shift", json!({"unit":"flags","bits":{"enabled":1,"allow_modifiers":2,"exclude_special_keys":4,"exclude_numbers":8,"exclude_letters":16,"repeat":32,"no_auto_repeat":64}})),
        (4, "auto_shift_timeout", json!({"unit":"ms"})),
        (5, "one_shot_tap_toggle", json!({"unit":"taps"})),
        (6, "one_shot_timeout", json!({"unit":"ms","zero":"unlimited"})),
        (7, "tapping_term", json!({"unit":"ms"})),
        (9, "mouse_delay", json!({"unit":"ms"})),
        (10, "mouse_interval", json!({"unit":"ms"})),
        (11, "mouse_delta", json!({"unit":"steps"})),
        (12, "mouse_max_speed", json!({"unit":"multiplier"})),
        (13, "mouse_time_to_max", json!({"unit":"intervals"})),
        (14, "wheel_delay", json!({"unit":"ms"})),
        (15, "wheel_interval", json!({"unit":"ms"})),
        (16, "wheel_max_speed", json!({"unit":"multiplier"})),
        (17, "wheel_time_to_max", json!({"unit":"intervals"})),
        (18, "tap_delay", json!({"unit":"ms"})),
        (19, "caps_lock_delay", json!({"unit":"ms"})),
        (20, "tapping_toggle", json!({"unit":"taps"})),
        (21, "magic", json!({"unit":"flags","bits":{
            "swap_control_caps_lock":1, "caps_lock_to_control":2, "swap_left_alt_gui":4,
            "swap_right_alt_gui":8, "disable_gui":16, "swap_grave_escape":32,
            "swap_backslash_backspace":64, "nkro":128, "swap_left_control_gui":256,
            "swap_right_control_gui":512}})),
        (22, "permissive_hold", json!({"unit":"boolean"})),
        (23, "hold_on_other_press", json!({"unit":"boolean"})),
        (24, "retro_tapping", json!({"unit":"boolean"})),
        (25, "quick_tap_term", json!({"unit":"ms"})),
        (26, "chordal_hold", json!({"unit":"boolean"})),
        (27, "flow_tap_term", json!({"unit":"ms"})),
        (CAPS_WORD_LANGUAGE, "caps_word_language", json!({"unit":"choice","choices":{"en":0,"ru":1}})),
        (LEADER_TIMEOUT, "leader_timeout", json!({"unit":"ms"})),
        (storage::DEFAULT_LAYER_MASK, "default_layer_mask", json!({"unit":"choice","choices":{"layer_0":1,"layer_1":2,"layer_2":4,"layer_3":8,"layer_4":16,"layer_5":32}})),
        (storage::ONE_SHOT_ENABLED, "one_shot_enabled", json!({"unit":"boolean"})),
    ]
}

#[cfg(feature = "mcp")]
fn setting_descriptions() -> Vec<serde_json::Value> {
    use serde_json::json;
    let defaults = storage::KeyboardSettings::factory().expect("checked current defaults");
    setting_fields().into_iter().map(|(id, name, mut value)| {
        let (min, max) = storage::KeyboardSettings::bounds(id).expect("known setting");
        value["qsid"] = json!(storage::selector(id).expect("known selector").1);
        value["name"] = json!(name);
        value["namespace"] = json!(storage::namespace(id));
        value["wire_width_bytes"] = json!(storage::wire_width(id).expect("known width"));
        value["min"] = json!(min);
        value["max"] = json!(max);
        value["default"] = json!(defaults.get(id).expect("known default"));
        value
    }).collect()
}

#[cfg(feature = "mcp")]
pub(crate) fn catalog_resource() -> serde_json::Value {
    let limits = limits();
    let approved = crate::ak820_update::bundled_identity().is_ok();
    serde_json::json!({
        "release": RELEASE, "status": "beta", "profile": "main", "modules": MODULES,
        "hardware_validated": false, "settings_writes_authorized": false,
        "backup_authorized": false, "flashing_authorized": approved,
        "restore_authorized": false, "release_approved": approved,
        "desktop_vial": {"requires_exact_session":true, "settings":approved, "backup":approved,
            "restore":approved, "factory_reset":approved, "restore_and_reset_require_hold":true},
        "authorization_scope": "published_target", "update_requires_check": true,
        "update_requires_physical_confirmation": true,
        "ihx_sha256": IHX_SHA256, "packed_code_sha256": PACKED_CODE_SHA256,
        "settings_record_version": 4,
        "settings": setting_descriptions(),
        "led_mapping": crate::ak820_rgb::MAPPING_ID,
        "rgb_modes": RGB_MODES,
        "runtime_qmk_settings_ids": matrix().capabilities.runtime_qmk_settings_ids,
        "runtime_ak820_settings_ids": matrix().capabilities.runtime_ak820_settings_ids,
        "limits": {
            "layers": limits.layers, "macros": limits.macros, "macro_bytes": limits.macro_bytes,
            "combos": limits.combos, "combo_keys":4, "alt_repeat_keys":storage::ALT_REPEAT_COUNT, "tap_dance": limits.tap_dance,
            "key_overrides": limits.key_overrides, "encoders": limits.encoders,
            "rgb_leds": limits.rgb_leds, "rgb_maximum_brightness": limits.rgb_maximum_brightness
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820::ImageContract;

    #[test]
    fn current_keycodes_match_the_reference_for_every_code_and_source() {
        let expected: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../tests/fixtures/ak820-beta0701-keycodes.json"
        ))
        .unwrap();
        let check = |name: &str, accepts: &dyn Fn(u16) -> bool| {
            let actual: Vec<u8> = (0..=u16::MAX).map(|code| u8::from(accepts(code))).collect();
            let count = actual.iter().filter(|&&b| b != 0).count();
            assert_eq!(expected[name]["accepted"], count, "{name}");
            assert_eq!(
                expected[name]["sha256"],
                format!("{:x}", Sha256::digest(actual)),
                "{name}"
            );
        };
        use KeycodeSource::*;
        for (name, source) in [
            ("matrix", Matrix),
            ("encoder", Encoder),
            ("macro", Macro),
            ("macro-tap", MacroTap),
            ("macro-down", MacroDown),
            ("macro-up", MacroUp),
        ] {
            check(name, &|code| supports_keycode(code, source));
        }
        check("generated-output", &storage::generated_output);
        check("combo-input", &|code| ImageContract::CurrentMain.valid_combo([0,code,0,0],0));
        check("alt-repeat", &storage::alt_code);
        for (name, offset) in [("override-trigger", 0), ("override-output", 2)] {
            check(name, &|code| {
                let mut row = [4, 0, 4, 0, 63, 0, 1, 0, 0, 7];
                row[offset..offset + 2].copy_from_slice(&code.to_le_bytes());
                storage::key_override(&row).is_ok()
            });
        }
    }

    #[test]
    fn current_v4_values_cover_the_vial_form_and_both_keyboard_settings() {
        let mut settings = decode_settings(&[0; storage::QS_BYTES]).unwrap();
        for (id, low, high) in [
            (1, 0, 15),
            (2, 0, 10_000),
            (3, 0, 127),
            (4, 0, 1000),
            (6, 0, 60_000),
            (7, 0, 10_000),
            (18, 0, 1000),
            (19, 0, 1000),
            (22, 0, 1),
            (23, 0, 1),
            (CAPS_WORD_LANGUAGE, 0, 1),
            (LEADER_TIMEOUT, 1, 1000),
        ] {
            for value in [low, high] {
                settings
                    .set(id, value)
                    .unwrap_or_else(|e| panic!("ID {id}, {value}: {e}"));
                let decoded = decode_settings(&settings.encode()).unwrap();
                assert_eq!(decoded.get(id), Ok(value));
            }
            if low > 0 {
                assert!(settings.set(id, low - 1).is_err());
            }
            assert!(settings.set(id, high + 1).is_err());
            assert_eq!(settings.get(id), Ok(high));
        }
        for flags in 0..=u8::MAX {
            assert_eq!(settings.set(3, u16::from(flags)).is_ok(), flags < 128);
        }
    }

    #[test]
    fn only_a_verified_current_release_allows_desktop_vial() {
        let current = crate::ak820_update::Source::current();
        assert!(desktop_vial(&current));
        for change in 0..5 {
            let mut other = current.clone();
            match change {
                0 => other.tag.push_str(".1"),
                1 => other.code = IHX_SHA256.into(),
                2 => other.ihx = DEFINITION_SHA256.into(),
                3 => other.catalog.clear(),
                _ => other.settings_compatible = false,
            }
            assert!(!desktop_vial(&other));
        }
    }

    #[test]
    fn one_exact_editor_target() {
        let row = matrix();
        assert_eq!(row.capabilities.optional_modules.len(), 17);
        assert!(MODULES
            .iter()
            .all(|feature| ImageContract::CurrentMain.has_feature(feature)));
        assert_eq!(ImageContract::CurrentMain.qsid_ids(), SETTING_IDS);
        assert_eq!(ImageContract::CurrentMain.dynamic_counts(), (8, 8, 8, 8, 3));
        assert_eq!(ImageContract::CurrentMain.direct_protocol(), Some(1));
        assert!(ImageContract::CurrentMain.valid_combo([4, 5, 6, 7], 0x104));
        assert!(ImageContract::CurrentMain.valid_combo([0, 5, 6, 0], 0));
        assert!(!ImageContract::CurrentMain.valid_combo([4, 0, 6, 4], 0));
        let schema = storage::SCHEMA;
        let digest = PACKED_CODE_SHA256.unwrap();
        assert_eq!(
            crate::ak820::contract_for_hash(schema, digest),
            Some(ImageContract::CurrentMain)
        );
        for other in [IHX_SHA256, DEFINITION_SHA256, crate::ak820::CODE_SHA256] {
            assert_eq!(crate::ak820::contract_for_hash(schema, other), None);
        }
        assert_eq!(crate::ak820::contract_for_hash(schema - 1, digest), None);
        let limits = limits();
        assert_eq!(
            (
                limits.layers,
                limits.macros,
                limits.macro_bytes,
                limits.encoders
            ),
            (6, 16, 4096, 1)
        );
        assert_eq!((limits.rgb_leds, limits.rgb_maximum_brightness), (82, 160));
        assert!(ImageContract::CurrentMain.valid_combo([4, 5, 0, 0], 0x00a8));
        assert_eq!(ImageContract::CurrentMain.valid_combo([4, 5, 0, 0], 0x01a8), EXPANDED_ACTIONS);
        assert!(ImageContract::CurrentMain.valid_combo([4, 5, 0, 0], 0x7c73));
        assert!(supports_keycode(0x7c58, KeycodeSource::Matrix));
        assert!(!supports_keycode(0x7c58, KeycodeSource::Encoder));
    }
}
