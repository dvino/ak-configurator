//! Portable local example projects. This format is deliberately unrelated to
//! firmware backup archives: it contains no OEM ROM, device identity or restore
//! authorization. Canonical geometry comes from the bundled example template.
use crate::ak820_storage::{self as storage, slot_offset, SettingsRecord, SCHEMA};
use crate::ak820_typed_storage::{KeyOverride, TapDance};
use crate::app::ak820_offline_extensions::OfflineExtensions;
use crate::app::ak820_profile::{KeycodeSource, ProfileId};
use crate::app::{Ak820OfflineProfileProject, ComboEntry};
use crate::keyboard::KeyBinding;
use crate::keycode_picker::MacroAction;
use serde::{Deserialize, Serialize};

#[cfg(feature = "mcp")]
pub(crate) mod mcp;

type Result<T> = std::result::Result<T, String>;
const FORMAT: &str = "ak820-local-offline-example-project";
const MAX_JSON: usize = 2 * 1024 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Project {
    format: String,
    version: u32,
    target_release: String,
    profile_id: String,
    source_catalog_sha256: String,
    source_ihx_sha256: String,
    physical_keys: Vec<[u8; 2]>,
    encoder_directions: Vec<[u8; 2]>,
    layers: Vec<Vec<u16>>,
    encoders: Vec<Vec<u16>>,
    macros: Vec<Macro>,
    combos: Vec<Combo>,
    combo_term: Option<u16>,
    combo_descriptions: Vec<String>,
    tap_dance_names: Vec<String>,
    tap_dance_descriptions: Vec<String>,
    key_override_names: Vec<String>,
    key_override_descriptions: Vec<String>,
    alt_repeat_names: Vec<String>,
    alt_repeat_descriptions: Vec<String>,
    layer_names: Vec<String>,
    rgb: Rgb,
    extensions: Option<Records>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Macro {
    stream: Vec<u8>,
    actions: Vec<Action>,
    name: String,
    description: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    deny_unknown_fields,
    rename_all = "camelCase"
)]
enum Action {
    Text(String),
    Tap(u16),
    Down(u16),
    Up(u16),
    Delay(u16),
    Raw(Vec<u8>),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Combo {
    keys: [u16; 4],
    output: u16,
    layer: Option<u8>,
    name: String,
    color: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Rgb {
    effect: u16,
    brightness: u8,
    speed: u8,
    hue: u8,
    saturation: u8,
    last_enabled_effect: u16,
}
/// Only typed records are portable. Synthetic carrier bytes are never exported.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Records {
    schema: u32,
    settings: Vec<u8>,
    default_layer_mask: u8,
    one_shot_enabled: bool,
    tap_dance: Vec<Vec<u8>>,
    key_overrides: Vec<Vec<u8>>,
    alt_repeat_keys: Vec<Vec<u8>>,
}
fn require(ok: bool, message: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(message.into())
    }
}
fn vial(value: KeyBinding) -> Result<u16> {
    match value {
        KeyBinding::Vial(k) => Ok(k),
        _ => Err("Offline examples require Vial keycodes".into()),
    }
}
fn parse(raw: &[u8]) -> Result<Project> {
    require(raw.len() <= MAX_JSON, "Project exceeds size limit")?;
    let value = crate::ak820_settings_backup::parse_json(raw)?;
    let project: Project = serde_json::from_value(value).map_err(|e| e.to_string())?;
    require(
        project.format == FORMAT,
        "Unsupported offline project format",
    )?;
    require(project.version == 4, "Unsupported offline project version")?;
    require(
        project.target_release == crate::ak820_current::RELEASE,
        "Offline project targets a different firmware release",
    )?;
    require(
        project.source_catalog_sha256 == crate::ak820_current::DEFINITION_SHA256,
        "Project firmware catalog identity differs",
    )?;
    id(&project.profile_id)?;
    require(
        project.source_ihx_sha256 == crate::ak820_current::IHX_SHA256,
        "Project image identity differs from this profile",
    )?;
    require(
        serde_json::to_vec_pretty(&project)
            .map_err(|e| e.to_string())?
            .len()
            <= MAX_JSON,
        "Project exceeds normalized size limit",
    )?;
    Ok(project)
}
fn id(raw: &str) -> Result<ProfileId> {
    if raw == "main" {
        Ok(ProfileId::Main)
    } else {
        Err("Only the current main profile is supported".into())
    }
}
/// Read identity before constructing the canonical bundled profile template.
pub(crate) fn profile_id(raw: &[u8]) -> Result<ProfileId> {
    id(&parse(raw)?.profile_id)
}
fn check_code(profile: ProfileId, code: u16, source: KeycodeSource) -> Result<()> {
    require(
        profile == ProfileId::Main && crate::ak820::ImageContract::CurrentMain.assignable(code, source),
        "Keycode is unsupported for profile/source",
    )
}
fn validate_stream(profile: ProfileId, stream: &[u8]) -> Result<()> {
    let mut terminated = stream.to_vec();
    terminated.extend([0; 16]);
    require(
        crate::ak820_settings_backup::macro_logical_length(&terminated)? == stream.len() + 16,
        "Embedded macro terminator",
    )?;
    let mut at = 0;
    while at < stream.len() {
        if stream[at] != 1 {
            at += 1;
            continue;
        }
        let opcode = stream[at + 1];
        if opcode == 4 {
            at += 4;
            continue;
        }
        let width = if opcode <= 3 { 1 } else { 2 };
        let mut code = stream[at + 2] as u16;
        if width == 2 {
            code |= (stream[at + 3] as u16) << 8;
            if code >> 8 == 255 {
                code = (code & 255) << 8;
            }
        }
        let source = match opcode {
            1 | 5 => KeycodeSource::MacroTap,
            2 | 6 => KeycodeSource::MacroDown,
            _ => KeycodeSource::MacroUp,
        };
        check_code(profile, code, source)?;
        at += 2 + width;
    }
    Ok(())
}
impl Action {
    fn from_action(a: &MacroAction) -> Self {
        match a {
            MacroAction::Text(v) => Self::Text(v.clone()),
            MacroAction::Tap(v) => Self::Tap(*v),
            MacroAction::Down(v) => Self::Down(*v),
            MacroAction::Up(v) => Self::Up(*v),
            MacroAction::Delay(v) => Self::Delay(*v),
            MacroAction::Raw(v) => Self::Raw(v.clone()),
        }
    }
    fn action(&self) -> MacroAction {
        match self {
            Self::Text(v) => MacroAction::Text(v.clone()),
            Self::Tap(v) => MacroAction::Tap(*v),
            Self::Down(v) => MacroAction::Down(*v),
            Self::Up(v) => MacroAction::Up(*v),
            Self::Delay(v) => MacroAction::Delay(*v),
            Self::Raw(v) => MacroAction::Raw(v.clone()),
        }
    }
    fn bytes(&self) -> Result<Vec<u8>> {
        let mut out = vec![];
        match self {
            Self::Text(v) => {
                require(
                    v.bytes().all(|b| (2..128).contains(&b)),
                    "Macro text must be non-control ASCII",
                )?;
                out.extend(v.bytes());
            }
            Self::Raw(v) => out.extend(v),
            Self::Delay(ms) => {
                require(*ms <= 65024, "Macro delay exceeds wire capacity")?;
                out.extend([1, 4, (*ms % 255 + 1) as u8, (*ms / 255 + 1) as u8]);
            }
            Self::Tap(k) | Self::Down(k) | Self::Up(k) => {
                let op = match self {
                    Self::Tap(_) => 1,
                    Self::Down(_) => 2,
                    _ => 3,
                };
                if *k < 256 {
                    out.extend([1, op, *k as u8]);
                } else {
                    let wire = if k & 255 == 0 { 0xff00 | (k >> 8) } else { *k };
                    out.extend([1, op + 4]);
                    out.extend(wire.to_le_bytes());
                }
            }
        }
        Ok(out)
    }
}
fn carrier() -> Vec<u8> {
    storage::fresh_settings()
}
fn settings(raw: &[u8]) -> Result<SettingsRecord> {
    require(
        raw.len() == storage::QS_BYTES && raw[2] == 4,
        "Only canonical QS v4 is supported",
    )?;
    let value = crate::ak820_current::decode_settings(raw)?;
    require(raw == value.encode(), "Noncanonical QMK settings record")?;
    Ok(value)
}
impl Records {
    fn from_nvm(nvm: &[u8]) -> Result<Self> {
        let ext = OfflineExtensions::from_nvm(nvm)?;
        let raw = &ext.nvm()[storage::QS];
        let value = crate::ak820_current::decode_settings(raw)?;
        let rows = storage::Entries::decode_nvm(nvm)?;
        Ok(Self {
            schema: SCHEMA,
            settings: value.encode().to_vec(),
            default_layer_mask: nvm[3],
            one_shot_enabled: nvm[5] & 4 != 0,
            tap_dance: rows.tap_dance.iter().map(|r| r.to_vec()).collect(),
            key_overrides: rows.key_overrides.iter().map(|r| r.to_vec()).collect(),
            alt_repeat_keys: rows.alt_repeat_keys.iter().map(|r| r.to_vec()).collect(),
        })
    }
    fn keyboard_settings(&self) -> Result<storage::KeyboardSettings> {
        storage::KeyboardSettings::new(
            settings(&self.settings)?,
            self.default_layer_mask,
            self.one_shot_enabled,
        )
    }

    fn candidate(&self, profile: ProfileId) -> Result<Vec<u8>> {
        require(
            profile == ProfileId::Main
                && self.schema == SCHEMA
                && self.tap_dance.len() == 8
                && self.key_overrides.len() == 8
                && self.alt_repeat_keys.len() == 8,
            "Invalid typed record schema/count",
        )?;
        let keys = self.keyboard_settings()?;
        let mut nvm = carrier();
        for key in storage::HEADER_IDS {
            keys.apply_to(key, &mut nvm)?;
        }
        nvm[storage::QS].copy_from_slice(&self.settings);
        for i in 0..8 {
            let at = slot_offset(true, i)?;
            nvm[at..at + 10]
                .copy_from_slice(&TapDance::decode_current(&self.tap_dance[i])?.encode_current()?);
            let at = slot_offset(false, i)?;
            nvm[at..at + 10].copy_from_slice(&storage::key_override(&self.key_overrides[i])?);
            let at = storage::alt_offset(i)?;
            nvm[at..at + 6].copy_from_slice(&storage::alt_repeat(&self.alt_repeat_keys[i])?);
        }
        Ok(nvm)
    }
}
impl Project {
    fn validate(&self, template: &Ak820OfflineProfileProject) -> Result<()> {
        let profile = id(&self.profile_id)?;
        require(profile == template.profile, "Template profile differs")?;
        require(
            self.physical_keys
                == template
                    .layout
                    .keys
                    .iter()
                    .map(|k| [k.row, k.col])
                    .collect::<Vec<_>>()
                && self.physical_keys.len() == 83,
            "Physical key order/matrix differs",
        )?;
        require(
            self.encoder_directions
                == template
                    .layout
                    .encoders
                    .iter()
                    .map(|e| [e.encoder_idx, e.direction])
                    .collect::<Vec<_>>()
                && self.encoder_directions.len() == 2,
            "Encoder direction order differs",
        )?;
        require(
            self.layers.len() == 6
                && self.encoders.len() == 6
                && self.layer_names.len() == 6
                && self.macros.len() == 16
                && self.combos.len() == 8,
            "Invalid project record counts",
        )?;
        require(
            self.layer_names.iter().all(|n| n.chars().count() <= 12)
                && self
                    .combos
                    .iter()
                    .all(|combo| combo.name.chars().count() <= 12),
            "Invalid layer or Combo name",
        )?;
        for labels in [
            &self.combo_descriptions,
            &self.tap_dance_names,
            &self.tap_dance_descriptions,
            &self.key_override_names,
            &self.key_override_descriptions,
            &self.alt_repeat_names,
            &self.alt_repeat_descriptions,
        ] {
            require(
                labels.len() == 8 && labels.iter().all(|name| name.chars().count() <= 120),
                "Invalid rule metadata",
            )?;
        }
        for layer in &self.layers {
            require(layer.len() == 83, "Invalid matrix layer length")?;
            for &k in layer {
                check_code(profile, k, KeycodeSource::Matrix)?;
            }
        }
        for layer in &self.encoders {
            require(layer.len() == 2, "Invalid encoder layer length")?;
            for &k in layer {
                check_code(profile, k, KeycodeSource::Encoder)?;
            }
        }
        let mut stream_capacity = 16;
        let mut action_capacity = 16;
        for m in &self.macros {
            require(
                m.name.chars().count() <= 7 && m.description.chars().count() <= 120,
                "Macro metadata exceeds limits",
            )?;
            validate_stream(profile, &m.stream)?;
            stream_capacity += m.stream.len();
            let mut encoded = vec![];
            for a in &m.actions {
                encoded.extend(a.bytes()?);
            }
            validate_stream(profile, &encoded)?;
            action_capacity += encoded.len();
        }
        require(
            stream_capacity <= storage::MACRO_BYTES && action_capacity <= storage::MACRO_BYTES,
            "Macros exceed profile capacity",
        )?;
        require(
            self.combo_term.is_some_and(|v| {
                SettingsRecord::bounds(2).is_some_and(|(lo, hi)| (lo..=hi).contains(&v))
            }),
            "Invalid Combo term",
        )?;
        for c in &self.combos {
            require(
                c.layer.is_none()
                    && crate::ak820::ImageContract::CurrentMain.valid_combo(c.keys, c.output),
                "Unsupported Combo record",
            )?;
        }
        let effects = crate::ak820_current::RGB_MODES;
        require(
            self.rgb.brightness <= 160
                && effects.contains(&self.rgb.effect)
                && effects
                    .iter()
                    .any(|mode| *mode != 0 && *mode == self.rgb.last_enabled_effect),
            "Invalid saved RGB values",
        )?;
        require(
            self.extensions.is_some(),
            "Typed records do not match profile schema",
        )?;
        if let Some(records) = &self.extensions {
            records.candidate(profile)?;
            require(
                Some(settings(&records.settings)?.get(2)?) == self.combo_term,
                "Combo term differs from QMK settings",
            )?;
        }
        Ok(())
    }
}
/// Export only saved example fields; caller retains any unsaved editor draft.
pub(crate) fn export_project(p: &Ak820OfflineProfileProject) -> Result<Vec<u8>> {
    require(
        !p.extensions
            .as_ref()
            .is_some_and(OfflineExtensions::has_invalid_draft),
        "Correct or discard invalid module draft before saving",
    )?;
    require(
        p.macro_texts.len() == 16
            && p.macro_actions.len() == 16
            && p.macro_names.len() == 16
            && p.macro_descriptions.len() == 16
            && p.combo_entries.len() == 8
            && p.combo_names.len() == 8
            && p.combo_colors.len() == 8,
        "Incomplete in-memory example",
    )?;
    let doc = Project {
        format: FORMAT.into(),
        version: 4,
        target_release: crate::ak820_current::RELEASE.into(),
        profile_id: p.profile.as_str().into(),
        source_catalog_sha256: crate::ak820_current::DEFINITION_SHA256.into(),
        source_ihx_sha256: crate::ak820_current::IHX_SHA256.into(),
        physical_keys: p.layout.keys.iter().map(|k| [k.row, k.col]).collect(),
        encoder_directions: p
            .layout
            .encoders
            .iter()
            .map(|e| [e.encoder_idx, e.direction])
            .collect(),
        layers: p
            .layout
            .layers
            .iter()
            .map(|l| l.iter().copied().map(vial).collect())
            .collect::<Result<_>>()?,
        encoders: p.layout.encoder_layers.clone(),
        macros: (0..16)
            .map(|i| Macro {
                stream: p.macro_texts[i].clone(),
                actions: p.macro_actions[i].iter().map(Action::from_action).collect(),
                name: p.macro_names[i].clone(),
                description: p.macro_descriptions[i].clone(),
            })
            .collect(),
        combos: (0..8)
            .map(|i| {
                let entry = &p.combo_entries[i];
                require(
                    entry.extra_keys.is_empty(),
                    "AK820 supports two combo triggers",
                )?;
                let [a, b, x, y] = entry.keys;
                Ok(Combo {
                    keys: [vial(a)?, vial(b)?, vial(x)?, vial(y)?],
                    output: vial(entry.output)?,
                    layer: entry.layer,
                    name: p.combo_names[i].clone(),
                    color: p.combo_colors[i],
                })
            })
            .collect::<Result<_>>()?,
        combo_term: p.combo_term,
        combo_descriptions: p.combo_descriptions.clone(),
        tap_dance_names: p.tap_dance_names.clone(),
        tap_dance_descriptions: p.tap_dance_descriptions.clone(),
        key_override_names: p.key_override_names.clone(),
        key_override_descriptions: p.key_override_descriptions.clone(),
        alt_repeat_names: p.alt_repeat_names.clone(),
        alt_repeat_descriptions: p.alt_repeat_descriptions.clone(),
        layer_names: p.layer_names.clone(),
        rgb: Rgb {
            effect: p.rgb_settings.effect,
            brightness: p.rgb_settings.brightness,
            speed: p.rgb_settings.speed,
            hue: p.rgb_settings.hue,
            saturation: p.rgb_settings.saturation,
            last_enabled_effect: p.rgb_settings.last_enabled_effect,
        },
        extensions: p
            .extensions
            .as_ref()
            .map(|e| Records::from_nvm(e.nvm()))
            .transpose()?,
    };
    doc.validate(p)?;
    let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    require(bytes.len() <= MAX_JSON, "Project exceeds size limit")?;
    Ok(bytes)
}
/// Import transactionally using the bundled template for this exact profile.
/// The returned value is an offline example and confers no live authorization.
pub(crate) fn import_project(
    raw: &[u8],
    mut template: Ak820OfflineProfileProject,
) -> Result<Ak820OfflineProfileProject> {
    let doc = parse(raw)?;
    doc.validate(&template)?;
    template.layout.layers = doc
        .layers
        .into_iter()
        .map(|l| l.into_iter().map(KeyBinding::Vial).collect())
        .collect();
    template.layout.encoder_layers = doc.encoders;
    template.macro_texts = doc.macros.iter().map(|m| m.stream.clone()).collect();
    template.macro_actions = doc
        .macros
        .iter()
        .map(|m| m.actions.iter().map(Action::action).collect())
        .collect();
    template.macro_names = doc.macros.iter().map(|m| m.name.clone()).collect();
    template.macro_descriptions = doc.macros.into_iter().map(|m| m.description).collect();
    template.combo_entries = doc
        .combos
        .iter()
        .map(|c| ComboEntry::from_vial(c.keys, c.output, c.layer))
        .collect();
    template.combo_names = doc.combos.iter().map(|c| c.name.clone()).collect();
    template.combo_colors = doc.combos.iter().map(|c| c.color).collect();
    template.combo_term = doc.combo_term;
    template.combo_descriptions = doc.combo_descriptions;
    template.tap_dance_names = doc.tap_dance_names;
    template.tap_dance_descriptions = doc.tap_dance_descriptions;
    template.key_override_names = doc.key_override_names;
    template.key_override_descriptions = doc.key_override_descriptions;
    template.alt_repeat_names = doc.alt_repeat_names;
    template.alt_repeat_descriptions = doc.alt_repeat_descriptions;
    template.layer_names = doc.layer_names;
    template.rgb_settings.effect = doc.rgb.effect;
    template.rgb_settings.brightness = doc.rgb.brightness;
    template.rgb_settings.speed = doc.rgb.speed;
    template.rgb_settings.hue = doc.rgb.hue;
    template.rgb_settings.saturation = doc.rgb.saturation;
    template.rgb_settings.last_enabled_effect = doc.rgb.last_enabled_effect;
    template.extensions = doc
        .extensions
        .map(|r| {
            r.candidate(template.profile)
                .and_then(|n| OfflineExtensions::from_nvm(&n))
        })
        .transpose()?;
    Ok(template)
}

#[cfg(test)]
mod current_tests {
    use super::*;
    #[test]
    fn current_records_roundtrip_and_reject_prior_and_boundaries() {
        let nvm = carrier();
        let records = Records::from_nvm(&nvm).unwrap();
        assert_eq!(
            settings(&records.settings)
                .unwrap()
                .get(storage::CAPS_WORD_LANGUAGE)
                .unwrap(),
            1
        );
        assert_eq!(
            settings(&records.settings)
                .unwrap()
                .get(storage::LEADER_TIMEOUT)
                .unwrap(),
            crate::ak820_current::LEADER_TIMEOUT_MS
        );
        let rebuilt = records.candidate(ProfileId::Main).unwrap();
        assert_eq!(
            Records::from_nvm(&rebuilt).unwrap().settings,
            records.settings
        );
        let mut bad = records.clone();
        bad.settings[2] = 2;
        assert!(bad.candidate(ProfileId::Main).is_err());
        let mut bad = records.clone();
        bad.tap_dance[0][9] = 128;
        assert!(bad.candidate(ProfileId::Main).is_err());
        let mut bad = records;
        bad.key_overrides.pop();
        assert!(bad.candidate(ProfileId::Main).is_err());
        assert!(parse(br#"{"format":"ak820-local-offline-example-project","version":2}"#).is_err());
    }
}
