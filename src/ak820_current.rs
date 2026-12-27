//! The native editor and MCP share an exact Vial settings contract.
//! Installer catalog flags, session controls and local archives have distinct scopes.
use crate::app::ak820_profile::{self as profiles, FixedLimits, KeycodeSource, MatrixProfile};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

pub(crate) const RELEASE: &str = "v0.6.0-beta.6";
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
    Some("2753259a729a92f0a47745a93c7b89cd356af16fb5ee0795889411f9a4a64c00");
pub(crate) const IHX_SHA256: &str =
    "6b21159c2c3fc88475eea40bc872bb8d1a8be7d94a9d5a1d6d3aef48eb7fc64a";
pub(crate) const DEFINITION_SHA256: &str =
    "2906dee1f52483f582df8f81be064b7e05a559d710164f9f615aabbee303ea49";
/// The published installer does not grant saved-setting writes. The desktop
/// application implements the wired Vial controls independently. Never infer
/// these operations from a compatible editor, a downloaded catalog or a UID.
pub(crate) fn desktop_vial(source: &crate::ak820_update::Source) -> bool {
    source == &crate::ak820_update::Source::current()
        && crate::ak820_update::bundled_identity().is_ok()
}
pub(crate) const LEADER_TIMEOUT_MS: u16 = 300;
/// Editor order. Classic Vial only discovers the first eight settings.
pub(crate) const SETTING_IDS: &[u16] = &[1, 2, 3, 4, 6, 7, 18, 19, 22, 23];
pub(crate) const SAVED_RGB_MODES: &[(u8, u16)] =
    &[(1, 2), (2, 6), (3, 13), (4, 14), (5, 1), (6, 31)];
pub(crate) const RGB_MODES: &[u16] = &[0, 1, 2, 6, 13, 14, 31];

#[derive(serde::Deserialize)]
struct Candidate {
    default_layers: [Vec<u16>; 2],
    default_encoders: [[u16; 2]; 2],
    settings_defaults: [u8; 24],
    fixed_limits: FixedLimits,
    #[serde(flatten)]
    matrix: MatrixProfile,
}

fn candidate() -> &'static Candidate {
    static CONTRACT: OnceLock<Candidate> = OnceLock::new();
    CONTRACT.get_or_init(|| {
        let data = include_bytes!("../assets/ak820/beta6-main.json");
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
        assert_eq!(row.capabilities.runtime_qmk_settings_ids, SETTING_IDS[..8]);
        assert_eq!(
            row.capabilities.runtime_ak820_settings_ids,
            SETTING_IDS[8..]
        );
        assert_eq!(row.identity.ihx_sha256, IHX_SHA256);
        assert_eq!(identity.ihx_sha256, IHX_SHA256);
        assert_eq!(Some(identity.code_sha256.as_str()), PACKED_CODE_SHA256);
        assert_eq!(identity.nvm_schema, crate::ak820_typed_storage::SCHEMA);
        assert_eq!(identity.settings_record_version, Some(3));
        assert_eq!(
            identity.leader_default.as_ref().map(|d| d.milliseconds),
            Some(LEADER_TIMEOUT_MS)
        );
        let defaults = crate::ak820_qs_versioned_offline::SettingsRecord::decode_current_record(
            &candidate.settings_defaults,
        )
        .expect("bundled settings defaults");
        assert_eq!(defaults.get(23), Ok(LEADER_TIMEOUT_MS));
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
/// Persisted records must already be v3, even when older records share a schema.
pub(crate) fn decode_settings(
    raw: &[u8],
) -> Result<crate::ak820_qs_versioned_offline::SettingsRecord, String> {
    let raw: &[u8; 24] = raw.try_into().map_err(|_| "QS record requires 24 bytes")?;
    let record = if raw == &[0; 24] || raw == &[255; 24] {
        &candidate().settings_defaults
    } else {
        raw
    };
    crate::ak820_qs_versioned_offline::SettingsRecord::decode_current_record(record)
}

pub(crate) fn supports_keycode(code: u16, source: KeycodeSource) -> bool {
    profiles::supports_keycode_for_row(matrix(), code, source)
}

#[cfg(feature = "mcp")]
fn setting_descriptions() -> Vec<serde_json::Value> {
    use crate::ak820_qs_versioned_offline::SettingsRecord;
    use serde_json::json;
    let defaults = decode_settings(&[0; 24]).expect("checked current defaults");
    [
        (1, "grave_escape", json!({"unit":"flags","bits":{"alt":1,"ctrl":2,"gui":4,"shift":8}})),
        (2, "combo_term", json!({"unit":"ms"})),
        (3, "auto_shift", json!({"unit":"flags","bits":{"enabled":1,"allow_modifiers":2,"exclude_special_keys":4,"exclude_numbers":8,"exclude_letters":16,"repeat":32,"no_auto_repeat":64}})),
        (4, "auto_shift_timeout", json!({"unit":"ms"})),
        (6, "one_shot_timeout", json!({"unit":"ms","zero":"unlimited"})),
        (7, "tapping_term", json!({"unit":"ms"})),
        (18, "tap_delay", json!({"unit":"ms"})),
        (19, "caps_lock_delay", json!({"unit":"ms"})),
        (22, "caps_word_language", json!({"unit":"choice","choices":{"en":0,"ru":1}})),
        (23, "leader_timeout", json!({"unit":"ms"})),
    ].into_iter().map(|(id, name, mut value)| {
        let (min, max) = SettingsRecord::bounds(id).expect("known setting");
        value["qsid"] = json!(id);
        value["name"] = json!(name);
        value["namespace"] = json!(if matrix().capabilities.runtime_ak820_settings_ids.contains(&id) {
            "ak820"
        } else {
            "vial"
        });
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
        "settings_record_version": 3,
        "settings": setting_descriptions(),
        "led_mapping": crate::ak820_rgb::MAPPING_ID,
        "rgb_modes": RGB_MODES,
        "runtime_qmk_settings_ids": matrix().capabilities.runtime_qmk_settings_ids,
        "runtime_ak820_settings_ids": matrix().capabilities.runtime_ak820_settings_ids,
        "limits": {
            "layers": limits.layers, "macros": limits.macros, "macro_bytes": limits.macro_bytes,
            "combos": limits.combos, "tap_dance": limits.tap_dance,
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
    fn current_v3_values_cover_the_vial_form_and_both_keyboard_settings() {
        let mut settings = decode_settings(&[0; 24]).unwrap();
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
            (23, 1, 1000),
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
                _ => other.editor_compatible = false,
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
            .all(|feature| ImageContract::Beta6.has_feature(feature)));
        assert_eq!(
            ImageContract::Beta6.qsid_ids(),
            &[1, 2, 3, 4, 6, 7, 18, 19, 22, 23]
        );
        assert_eq!(ImageContract::Beta6.dynamic_counts(), (8, 8, 8, 0, 1));
        assert_eq!(ImageContract::Beta6.direct_protocol(), Some(1));
        let schema = crate::ak820_typed_storage::SCHEMA;
        let digest = PACKED_CODE_SHA256.unwrap();
        assert_eq!(
            crate::ak820::contract_for_hash(schema, digest),
            Some(ImageContract::Beta6)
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
            (6, 16, 8192, 1)
        );
        assert_eq!((limits.rgb_leds, limits.rgb_maximum_brightness), (82, 160));
        assert!(ImageContract::Beta6.valid_combo([4, 5, 0, 0], 0x00a8));
        assert!(!ImageContract::Beta6.valid_combo([4, 5, 0, 0], 0x01a8));
        assert!(ImageContract::Beta6.valid_combo([4, 5, 0, 0], 0x7c73));
        assert!(supports_keycode(0x7c58, KeycodeSource::Matrix));
        assert!(!supports_keycode(0x7c58, KeycodeSource::Encoder));
    }
}
