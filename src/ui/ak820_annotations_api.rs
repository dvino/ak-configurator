//! Local editor metadata for the pinned AK820 desktop namespace.
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

// The product descriptor in the 0.7.0-beta.1 firmware's keyboard info; the desktop
// uses the HID product string as its local metadata namespace.
const DEVICE: &str = "AK820 wired RGB (VS11K28A)";
const MAX_FILE: u64 = 1024 * 1024;
// Match the single-line fields of the desktop editors. Values count
// Unicode characters, so translated names get the same allowance.
fn text_limit(target: Target, field: Field) -> usize {
    match (target, field) {
        (Target::Macro | Target::TapDance, Field::Name) => {
            crate::keycode_picker::MACRO_NAME_CHAR_LIMIT
        }
        (Target::Macro, Field::Description) => crate::keycode_picker::MACRO_DESCRIPTION_CHAR_LIMIT,
        (Target::TapDance, Field::Description) => 96,
        (_, Field::Color) => 0,
        _ => 12,
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Target {
    Layer,
    Macro,
    TapDance,
    Combo,
    KeyOverride,
    AltRepeat,
}
impl Target {
    fn count(self) -> usize {
        match self {
            Self::Layer => 6,
            Self::Macro => 16,
            _ => 8,
        }
    }
    fn prefix(self) -> &'static str {
        match self {
            Self::Layer => "layer",
            Self::Macro => "macro",
            Self::TapDance => "tap_dance",
            Self::Combo => "combo",
            Self::KeyOverride => "key_override",
            Self::AltRepeat => "alt_repeat",
        }
    }
}
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Field {
    Name,
    Description,
    Color,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Read {
        target: Target,
        field: Field,
    },
    SetText {
        target: Target,
        field: Field,
        index: usize,
        value: String,
        revision: String,
    },
    SetColor {
        index: usize,
        value: u32,
        revision: String,
    },
    Clear {
        target: Target,
        field: Field,
        index: usize,
        revision: String,
    },
}
impl Request {
    pub(crate) fn requires_control(&self) -> bool {
        !matches!(self, Self::Read { .. })
    }
}

#[derive(Default)]
pub(crate) struct Editor {
    mock: std::collections::BTreeMap<String, Vec<u8>>,
}
impl Editor {
    pub(crate) fn call(
        &mut self,
        req: Request,
        mock: bool,
        control: bool,
        expose_bindings: bool,
    ) -> Result<Value, String> {
        if !expose_bindings {
            return Err("Local annotations require --mcp-expose-bindings".into());
        }
        if req.requires_control() && !control {
            return Err("Changing local annotations requires control".into());
        }
        let (target, field) = match &req {
            Request::Read { target, field }
            | Request::SetText { target, field, .. }
            | Request::Clear { target, field, .. } => (*target, *field),
            Request::SetColor { .. } => (Target::Combo, Field::Color),
        };
        let key = file_key(target, field)?;
        if mock {
            let data = self
                .mock
                .entry(key)
                .or_insert_with(|| default_bytes(target));
            let (response, updated) = process(data, target, field, req)?;
            if let Some(updated) = updated {
                *data = updated;
            }
            return Ok(response);
        }
        let root = super::app_storage::storage_config_dir()
            .ok_or("Local configuration directory unavailable")?
            .join(crate::APP_ID);
        let path = root.join(&key);
        // Desktop writes use atomic replacement. Read exactly one saved snapshot
        // without blocking the GUI. Only mutations may enter the commit path.
        if matches!(req, Request::Read { .. }) {
            let data = read_file(&path, target)?;
            return process(&data, target, field, req).map(|(response, _)| response);
        }
        super::with_mcp_settings_guard(|| {
            let data = read_file(&path, target)?;
            let (response, updated) = process(&data, target, field, req)?;
            if let Some(data) = updated {
                std::fs::create_dir_all(&root)
                    .map_err(|_| "Cannot create local configuration directory")?;
                let mut temp = tempfile::NamedTempFile::new_in(&root)
                    .map_err(|_| "Cannot save local annotations")?;
                temp.write_all(&data)
                    .and_then(|_| temp.as_file().sync_all())
                    .map_err(|_| "Cannot save local annotations")?;
                super::app_storage::replace_local_file(temp, &path)
                    .map_err(|_| "Cannot save local annotations")?;
                #[cfg(unix)]
                std::fs::File::open(&root)
                    .and_then(|f| f.sync_all())
                    .map_err(|_| "Cannot sync local annotations")?;
            }
            Ok(response)
        })
    }
}
fn file_key(target: Target, field: Field) -> Result<String, String> {
    let suffix = match (target, field) {
        (Target::Layer, Field::Name) => "names",
        (Target::Macro, Field::Name | Field::Description) => "metadata",
        (
            Target::TapDance | Target::Combo | Target::KeyOverride | Target::AltRepeat,
            Field::Name,
        ) => "names",
        (
            Target::TapDance | Target::Combo | Target::KeyOverride | Target::AltRepeat,
            Field::Description,
        ) => "descriptions",
        (Target::Combo, Field::Color) => "colors",
        _ => return Err("This annotation field is not available for the target".into()),
    };
    Ok(format!(
        "{}_{}_{}.json",
        target.prefix(),
        suffix,
        super::app_storage::device_id_slug(DEVICE)
    ))
}
fn default_bytes(target: Target) -> Vec<u8> {
    if matches!(target, Target::Macro) {
        b"{}".to_vec()
    } else {
        b"[]".to_vec()
    }
}
fn read_file(path: &std::path::Path, target: Target) -> Result<Vec<u8>, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(default_bytes(target)),
        Ok(m) if m.file_type().is_file() => (),
        _ => return Err("Cannot inspect local annotations".into()),
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| "Cannot read local annotations")?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read local annotations")?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("Local annotations exceed the size limit".into());
    }
    Ok(bytes)
}
fn revision(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn process(
    bytes: &[u8],
    target: Target,
    field: Field,
    req: Request,
) -> Result<(Value, Option<Vec<u8>>), String> {
    if bytes.len() as u64 > MAX_FILE {
        return Err("Local annotations exceed the size limit".into());
    }
    let mut document: Value =
        crate::ak820_settings_backup::parse_json(bytes).map_err(|_| "Invalid local annotations")?;
    if matches!(target, Target::Macro) {
        // Both fields share a document. Don't silently overwrite a malformed
        // sibling field that the desktop could not read back.
        serde_json::from_value::<super::app_storage::MacroMetadata>(document.clone())
            .map_err(|_| "Invalid macro metadata")?;
    }
    let array = if matches!(target, Target::Macro) {
        let object = document.as_object_mut().ok_or("Invalid macro metadata")?;
        let key = if matches!(field, Field::Name) {
            "names"
        } else {
            "descriptions"
        };
        object
            .entry(key)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or("Invalid macro metadata")?
    } else {
        document.as_array_mut().ok_or("Invalid local annotations")?
    };
    let is_color = matches!(field, Field::Color);
    if array.iter().any(|v| {
        if is_color {
            v.as_u64().is_none_or(|n| n > 0xffffff)
        } else {
            v.as_str().is_none()
        }
    }) {
        return Err("Invalid local annotation values".into());
    }
    let empty = |i: usize| match (target, field) {
        (Target::Layer, Field::Name) => json!(i.to_string()),
        (_, Field::Color) => json!(super::COMBO_NO_COLOR),
        _ => json!(""),
    };
    if is_color {
        let mut colors: Vec<u32> = array.iter().map(|n| n.as_u64().unwrap() as u32).collect();
        super::migrate_legacy_combo_default_colors(&mut colors);
        super::normalize_combo_colors(&mut colors, target.count());
        for (v, color) in array.iter_mut().zip(colors) {
            *v = json!(color);
        }
    }
    while array.len() < target.count() {
        array.push(empty(array.len()));
    }
    let change = match req {
        Request::Read { .. } => None,
        Request::SetText {
            index,
            value,
            revision: expected,
            ..
        } => {
            if is_color
                || value.chars().count() > text_limit(target, field)
                || value.chars().any(char::is_control)
            {
                return Err("Invalid annotation text".into());
            }
            Some((index, json!(value), expected))
        }
        Request::SetColor {
            index,
            value,
            revision: expected,
        } => {
            if value > 0xffffff {
                return Err("Invalid combo color".into());
            }
            Some((index, json!(value), expected))
        }
        Request::Clear {
            index,
            revision: expected,
            ..
        } => Some((index, empty(index), expected)),
    };
    if let Some((index, value, expected)) = change {
        if index >= target.count() {
            return Err("Annotation index is out of range".into());
        }
        if revision(bytes) != expected {
            return Err("Local annotations changed. Read them again".into());
        }
        if is_color
            && value != json!(0)
            && array
                .iter()
                .enumerate()
                .any(|(i, v)| i != index && i < target.count() && *v == value)
        {
            return Err("Combo colors must be distinct".into());
        }
        array[index] = value;
        // The desktop migrates the old default palette to no colors on load.
        if is_color
            && !array.is_empty()
            && array
                .iter()
                .enumerate()
                .all(|(i, color)| color.as_u64() == Some(super::combo_default_color(i) as u64))
        {
            return Err("This color sequence is reserved for desktop legacy migration".into());
        }
        let values = array
            .iter()
            .take(target.count())
            .cloned()
            .collect::<Vec<_>>();
        if serde_json::to_vec(&values)
            .map_err(|_| "Cannot encode local annotations")?
            .len()
            > 60 * 1024
        {
            return Err("Local annotation response exceeds the page limit".into());
        }
        let updated =
            serde_json::to_vec(&document).map_err(|_| "Cannot encode local annotations")?;
        if updated.len() as u64 > MAX_FILE {
            return Err("Local annotations exceed the size limit".into());
        }
        Ok((
            json!({"revision":revision(&updated), "values":values}),
            Some(updated),
        ))
    } else {
        let values = array
            .iter()
            .take(target.count())
            .cloned()
            .collect::<Vec<_>>();
        if serde_json::to_vec(&values)
            .map_err(|_| "Cannot encode local annotations")?
            .len()
            > 60 * 1024
        {
            return Err("Local annotation response exceeds the page limit".into());
        }
        Ok((json!({"revision":revision(bytes), "values":values}), None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn desktop_owner_allows_saved_snapshots_but_blocks_changes() {
        let _scope = super::super::ScopedTempConfig::new();
        let _desktop = crate::desktop_lock().unwrap().unwrap();
        let mut editor = Editor::default();
        let read = || Request::Read { target: Target::Layer, field: Field::Name };
        assert!(editor.call(read(), false, true, false).is_err());
        super::super::save_layer_names(&["First".into()], DEVICE);
        let first = editor.call(read(), false, false, true).unwrap();
        assert_eq!(first["values"][0], "First");
        let change = || Request::SetText {
            target: Target::Layer, field: Field::Name, index: 0,
            value: "MCP".into(), revision: first["revision"].as_str().unwrap().into(),
        };
        assert!(editor.call(change(), false, true, true).unwrap_err().contains("Close"));
        super::super::save_layer_names(&["Second".into()], DEVICE);
        let second = editor.call(read(), false, false, true).unwrap();
        assert_eq!(second["values"][0], "Second");
        assert_ne!(first["revision"], second["revision"]);
        drop(_desktop);
        assert!(editor.call(change(), false, true, true).unwrap_err().contains("changed"));
    }

    #[test]
    fn mock_privacy_revision_and_field_preservation() {
        let mut editor = Editor::default();
        let request = || Request::Read {
            target: Target::Macro,
            field: Field::Name,
        };
        assert!(editor.call(request(), true, false, false).is_err());
        let first = editor.call(request(), true, false, true).unwrap();
        let rev = first["revision"].as_str().unwrap().to_owned();
        let set = || Request::SetText {
            target: Target::Macro,
            field: Field::Name,
            index: 0,
            value: "Example".into(),
            revision: rev.clone(),
        };
        assert!(editor.call(set(), true, false, true).is_err());
        editor.call(set(), true, true, true).unwrap();
        assert!(editor.call(set(), true, true, true).is_err());
        let desc = editor
            .call(
                Request::Read {
                    target: Target::Macro,
                    field: Field::Description,
                },
                true,
                false,
                true,
            )
            .unwrap();
        assert_eq!(desc["values"], json!(vec![""; 16]));
        assert_eq!(
            editor.call(request(), true, false, true).unwrap()["values"][0],
            "Example"
        );
    }
    #[test]
    fn desktop_readers_observe_the_same_names_notes_and_colors() {
        use super::super::app_storage::*;
        let _dir = ScopedTempConfig::new();
        let mut editor = Editor::default();
        for target in [
            Target::Layer,
            Target::Macro,
            Target::TapDance,
            Target::Combo,
            Target::KeyOverride,
            Target::AltRepeat,
        ] {
            for field in [Field::Name, Field::Description] {
                if matches!((target, field), (Target::Layer, Field::Description)) {
                    continue;
                }
                let revision = editor
                    .call(Request::Read { target, field }, false, false, true)
                    .unwrap()["revision"]
                    .as_str()
                    .unwrap()
                    .to_string();
                let set = |value: &str| Request::SetText {
                    target,
                    field,
                    index: 1,
                    revision: revision.clone(),
                    value: value.into(),
                };
                for invalid in [
                    "я".repeat(text_limit(target, field) + 1),
                    "line\n2".to_string(),
                ] {
                    assert!(editor.call(set(&invalid), false, true, true).is_err());
                }
                let value = if matches!(field, Field::Name) {
                    "Имя"
                } else {
                    "Заметка"
                };
                let result = editor.call(set(value), false, true, true).unwrap();
                assert_eq!(result["values"][1], value);
                let read = editor
                    .call(Request::Read { target, field }, false, false, true)
                    .unwrap();
                assert_eq!(result, read);
            }
        }
        assert_eq!(&load_layer_names(DEVICE)[..3], &["0", "Имя", "2"]);
        let meta = load_macro_metadata(DEVICE);
        for values in [
            meta.names,
            load_tap_dance_names(DEVICE),
            load_combo_names(DEVICE),
            load_key_override_names(DEVICE),
            load_alt_repeat_names(DEVICE),
        ] {
            assert_eq!(values[1], "Имя");
        }
        for values in [
            meta.descriptions,
            load_tap_dance_descriptions(DEVICE),
            load_rule_descriptions(RuleMetadataFeature::Combo, DEVICE),
            load_rule_descriptions(RuleMetadataFeature::KeyOverride, DEVICE),
            load_rule_descriptions(RuleMetadataFeature::AltRepeat, DEVICE),
        ] {
            assert_eq!(values[1], "Заметка");
        }
        save_combo_colors(&[super::super::combo_default_color(0)], DEVICE);
        let read = editor
            .call(
                Request::Read {
                    target: Target::Combo,
                    field: Field::Color,
                },
                false,
                false,
                true,
            )
            .unwrap();
        assert_eq!(read["values"], json!(vec![0; 8]));
        let update = editor
            .call(
                Request::SetColor {
                    index: 0,
                    value: 0x123456,
                    revision: read["revision"].as_str().unwrap().into(),
                },
                false,
                true,
                true,
            )
            .unwrap();
        assert_eq!(load_combo_colors(DEVICE)[0], 0x123456);
        assert!(editor
            .call(
                Request::SetColor {
                    index: 1,
                    value: 0x123456,
                    revision: update["revision"].as_str().unwrap().into()
                },
                false,
                true,
                true
            )
            .is_err());
    }

    #[test]
    fn desktop_formats_and_bounds() {
        assert_eq!(
            file_key(Target::Macro, Field::Name).unwrap(),
            file_key(Target::Macro, Field::Description).unwrap()
        );
        assert!(file_key(Target::Layer, Field::Description).is_err());
        let bytes = br#"{"names":["before","keep"],"descriptions":["note"],"future":true}"#;
        let req = Request::SetText {
            target: Target::Macro,
            field: Field::Name,
            index: 0,
            value: "after".into(),
            revision: revision(bytes),
        };
        let (_, updated) = process(bytes, Target::Macro, Field::Name, req).unwrap();
        let result: Value = serde_json::from_slice(&updated.unwrap()).unwrap();
        assert_eq!(result["descriptions"], json!(["note"]));
        assert_eq!(result["future"], true);
        assert_eq!(result["names"][1], "keep");
        assert!(serde_json::from_value::<Request>(
            json!({"action":"read","target":"layer","field":"name","path":"x"})
        )
        .is_err());
        let req = Request::Clear {
            target: Target::Layer,
            field: Field::Name,
            index: 6,
            revision: revision(b"[]"),
        };
        assert!(process(b"[]", Target::Layer, Field::Name, req).is_err());
    }
}
