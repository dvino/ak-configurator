//! Profile metadata and assignment rules for the current AK820 contract.
use serde::Deserialize;

#[cfg(test)]
#[path = "ak820_profile_fixtures.rs"]
mod fixtures;
#[cfg(test)]
pub(crate) use fixtures::*;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ProfileId {
    Main,
    #[cfg(test)]
    Game,
    #[cfg(test)]
    Mmo,
    #[cfg(test)]
    Typing,
    #[cfg(test)]
    Code,
    #[cfg(test)]
    Pointer,
    #[cfg(test)]
    Onehand,
    #[cfg(test)]
    Creative,
    #[cfg(test)]
    Shortcuts,
    #[cfg(test)]
    Multios,
}

impl ProfileId {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            #[cfg(test)]
            Self::Game => "game",
            #[cfg(test)]
            Self::Mmo => "mmo",
            #[cfg(test)]
            Self::Typing => "typing",
            #[cfg(test)]
            Self::Code => "code",
            #[cfg(test)]
            Self::Pointer => "pointer",
            #[cfg(test)]
            Self::Onehand => "onehand",
            #[cfg(test)]
            Self::Creative => "creative",
            #[cfg(test)]
            Self::Shortcuts => "shortcuts",
            #[cfg(test)]
            Self::Multios => "multios",
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct BuildIdentity {
    pub(crate) nvm_schema: u32,
    pub(crate) compiler_sha256: String,
    pub(crate) profile: String,
    pub(crate) configuration_sha256: String,
    pub(crate) source_manifest_sha256: String,
    pub(crate) ihx_sha256: String,
    pub(crate) map_sha256: String,
    pub(crate) mem_sha256: String,
    pub(crate) build_report_sha256: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MatrixProfile {
    pub(crate) identity: BuildIdentity,
    pub(crate) configuration: serde_json::Value,
    pub(crate) profile: ProfileId,
    pub(crate) installable: bool,
    pub(crate) release_approved: bool,
    pub(crate) optional_features: Vec<String>,
    pub(crate) capabilities: MatrixCapabilities,
    #[cfg(test)]
    pub(crate) measurement_status: String,
    #[cfg(test)]
    pub(crate) offline_tests_status: String,
    #[cfg(test)]
    pub(crate) runtime_status: String,
    #[cfg(test)]
    pub(crate) settings_status: Option<String>,
    pub(crate) settings_identity: Option<SettingsIdentity>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MatrixCapabilities {
    pub(crate) dynamic_entries: DynamicEntries,
    pub(crate) runtime_qmk_settings_ids: Vec<u16>,
    #[cfg_attr(test, serde(default))]
    pub(crate) runtime_ak820_settings_ids: Vec<u16>,
    pub(crate) optional_modules: std::collections::BTreeMap<String, bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SettingsIdentity {
    #[serde(default)]
    pub(crate) leader_default: Option<LeaderDefault>,
    #[serde(default)]
    pub(crate) direct_protocol: Option<u8>,
    #[serde(default)]
    pub(crate) macro_layer_tap: bool,
    #[serde(default)]
    pub(crate) combo_actions: Vec<String>,
    pub(crate) profile: ProfileId,
    pub(crate) definition_sha256: String,
    pub(crate) features: Vec<String>,
    pub(crate) supported_keycodes: Vec<u16>,
    pub(crate) combos_version: u8,
    pub(crate) extensions_version: Option<u8>,
    pub(crate) code_sha256: String,
    pub(crate) ihx_sha256: String,
    pub(crate) nvm_schema: u32,
    #[serde(default)]
    pub(crate) settings_record_version: Option<u8>,
    #[serde(default)]
    pub(crate) compact_controls_version: Option<u8>,
    #[serde(default)]
    pub(crate) combo_media: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LeaderDefault {
    pub(crate) format: String,
    pub(crate) milliseconds: u16,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DynamicEntries {
    pub(crate) combos: u8,
    pub(crate) tap_dance: u8,
    pub(crate) key_overrides: u8,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FixedLimits {
    pub(crate) layers: u8,
    pub(crate) encoders: u8,
    pub(crate) macros: u8,
    pub(crate) macro_bytes: u16,
    pub(crate) combos: u8,
    pub(crate) tap_dance: u8,
    pub(crate) key_overrides: u8,
    pub(crate) rgb_leds: u8,
    pub(crate) rgb_maximum_brightness: u8,
}

/// Source admission follows pinned settings_backup.image_keycode_supported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum KeycodeSource {
    Matrix,
    Encoder,
    Macro,
    MacroTap,
    MacroDown,
    MacroUp,
}

pub(crate) fn supports_keycode_for_row(
    row: &MatrixProfile,
    code: u16,
    source: KeycodeSource,
) -> bool {
    let enabled = |feature: &str| row.capabilities.optional_modules.get(feature) == Some(&true);
    if macro_layer_tap_keycode(code)
        && (source != KeycodeSource::Matrix
            || !row
                .settings_identity
                .as_ref()
                .is_some_and(|i| i.macro_layer_tap))
    {
        return false;
    }
    let classic = row
        .settings_identity
        .as_ref()
        .and_then(|id| id.compact_controls_version)
        == Some(4);
    if crate::ak820_current::EXPANDED_ACTIONS && classic
        && row.identity.ihx_sha256 == crate::ak820_current::IHX_SHA256
    {
        match code {
            0x7c10..=0x7c12 | 0x7c53..=0x7c57 | 0x7c70..=0x7c72 => {
                return enabled("dynamic-macros")
                    && matches!(source, KeycodeSource::Matrix | KeycodeSource::Encoder);
            }
            0x7c13..=0x7c15 if source == KeycodeSource::Encoder => return enabled("auto-shift"),
            0x782b..=0x782d => return true,
            _ => {}
        }
    }
    let additional_control = classic
        && (matches!(code, 0x7c7b | 0x52e0..=0x52e5)
            || (enabled("one-shot") && matches!(code, 0x5280..=0x5285 | 0x7c5a..=0x7c5c))
            || (enabled("space-cadet") && matches!(code, 0x7c18..=0x7c1e))
            || (matches!(code,0x7000..=0x7010 | 0x7014..=0x701d)
                && [
                    "qmk-settings",
                    "one-shot",
                    "gui-lock",
                    "mac-pc",
                    "ctrl-gui-swap",
                ]
                .into_iter()
                .all(enabled))
            || (enabled("mouse-keys")
                && (code < 0x4000 || (0x4000..0x4600).contains(&code))
                && matches!(code & 255, 0xcd..=0xdf)));
    let compact_control = matches!(code, 0x7c50..=0x7c52 | 0x7e00..=0x7e02);
    if compact_control {
        if source != KeycodeSource::Matrix
            || !row
                .settings_identity
                .as_ref()
                .and_then(|i| i.compact_controls_version)
                .is_some_and(|v| v >= 2)
        {
            return false;
        }
    } else if !additional_control && !keycode_supported(code, enabled) {
        return false;
    }
    if let Some(identity) = &row.settings_identity {
        if identity.supported_keycodes.binary_search(&code).is_err() {
            return false;
        }
    }
    if source != KeycodeSource::Matrix
        && (((0x5700..=0x5707).contains(&code) && !(classic && source == KeycodeSource::Encoder))
            || (0x7c53..=0x7c58).contains(&code)
            || (0x7c13..=0x7c15).contains(&code))
    {
        return false;
    }
    let is_macro = matches!(
        source,
        KeycodeSource::Macro
            | KeycodeSource::MacroTap
            | KeycodeSource::MacroDown
            | KeycodeSource::MacroUp
    );
    if classic
        && is_macro
        && matches!(code, 0x7c7b | 0x7c5a..=0x7c5c | 0x5280..=0x5285 | 0x52c0..=0x52c5 | 0x52e0..=0x52e5)
    {
        return false;
    }
    !(is_macro
        && ((0x7c5d..=0x7c5f).contains(&code) && source != KeycodeSource::MacroTap
            || matches!(code, 0x7c18..=0x7c1e)))
}

pub(crate) fn macro_layer_tap_keycode(code: u16) -> bool {
    (0x40..=0x45).contains(&(code >> 8)) && (0xf0..=0xff).contains(&(code & 255))
}

fn keycode_supported(code: u16, enabled: impl Fn(&str) -> bool) -> bool {
    let optional = match code {
        0x7c16 => Some("grave-escape"),
        0x7011..=0x7013 => Some("nkro-control"),
        0x7c1a | 0x7c1b | 0x7c1e => Some("space-cadet"),
        0x7009..=0x700b => Some("gui-lock"),
        0x701b..=0x701d => Some("ctrl-gui-swap"),
        0x7014..=0x7016 => Some("mac-pc"),
        0x7c13..=0x7c15 => Some("auto-shift"),
        0x7c53..=0x7c57 => Some("dynamic-macros"),
        0x7c58 => Some("leader"),
        0x5700..=0x5707 => Some("tap-dance"),
        0x7c5d..=0x7c5f => Some("key-overrides"),
        _ => None,
    };
    if optional.is_some_and(&enabled) {
        return true;
    }
    let basic = |value: u16| {
        matches!(value, 0 | 1 | 4..=0xc2 | 0xe0..=0xe7)
            || (enabled("mouse-keys") && matches!(value, 0xcd..=0xd5 | 0xd9..=0xdc))
    };
    match code {
        0..=255 => basic(code),
        256..=0x3fff => basic(code & 255),
        0x4000..=0x4fff => {
            macro_layer_tap_keycode(code) || ((code >> 8) & 15) < 6 && basic(code & 255)
        }
        0x5000..=0x51ff => ((code - 0x5000) >> 5) < 6,
        0x5200..=0x527f | 0x52c0..=0x52df => (code & 31) < 6,
        0x52a0..=0x52bf | 0x7700..=0x770f | 0x7820..=0x782a => true,
        0x7c00 | 0x7c01 | 0x7c02 | 0x7c03 | 0x7c73 | 0x7c77 | 0x7c78 | 0x7c79 | 0x7c7a => true,
        _ => false,
    }
}
