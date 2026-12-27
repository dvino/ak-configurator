//! Local application preferences exposed to MCP. This never accesses a keyboard.
#[path = "ak820_preferences_api/startup.rs"]
pub(crate) mod startup;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const MAX_SETTINGS_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Read {},
    InputLanguage {},
    Set {
        revision: String,
        #[serde(default)]
        theme: Option<Theme>,
        #[serde(default)]
        language: Option<Language>,
        #[serde(default)]
        ui_scale: Option<f32>,
        #[serde(default)]
        close_to_tray_behavior: Option<CloseBehavior>,
        #[serde(default)]
        indicator_enabled: Option<bool>,
        #[serde(default)]
        indicator_english: Option<IndicatorMode>,
        #[serde(default)]
        indicator_russian: Option<IndicatorMode>,
        #[serde(default)]
        accent: Option<Accent>,
        #[serde(default)]
        key_legend_layout: Option<LegendSelection>,
        #[serde(default)]
        show_made_by_signature: Option<bool>,
        #[serde(default)]
        show_shifted_number_symbols: Option<bool>,
        #[serde(default)]
        layer_hover_preview: Option<bool>,
        #[serde(default)]
        encoder_hover_enlarge: Option<bool>,
        #[serde(default)]
        middle_click_assigns_transparent: Option<bool>,
        #[serde(default)]
        guided_settings_enabled: Option<bool>,
        #[serde(default)]
        reduce_guided_motion: Option<bool>,
        /// Opt in to local desktop logs on the next launch. Logs are never returned by MCP.
        #[serde(default)]
        diagnostics_enabled: Option<bool>,
    },
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Language {
    English,
    Russian,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CloseBehavior {
    Ask,
    Close,
    Tray,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IndicatorMode {
    Normal,
    Off,
    On,
    Breathing,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Accent {
    Rose,
    Violet,
    Blue,
    Amber,
    Copper,
    Teal,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LegendSelection {
    layout: LegendLayout,
    order: LegendOrder,
}
#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) enum LegendLayout {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
    #[serde(rename = "ru-engineering")]
    RussianEngineering,
    #[serde(rename = "ru-typewriter")]
    RussianTypewriter,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LegendOrder {
    EnglishFirst,
    SecondaryFirst,
}

#[derive(Default)]
pub(crate) struct Editor {
    mock_data: Option<Vec<u8>>,
}

impl Editor {
    pub(crate) fn call(
        &mut self,
        req: Request,
        mock: bool,
        control: bool,
    ) -> Result<Value, String> {
        if matches!(&req, Request::Set { .. }) && !control {
            return Err("Changing local preferences requires explicit control".into());
        }
        match req {
            Request::Set { .. } => self.transaction(mock, |data| process(data, req)),
            Request::Read {} => self.view(mock, |bytes| Ok(process(bytes, req)?.0)),
            Request::InputLanguage {} => {
                let settings = self.indicator(mock)?;
                // Sampling is explicit and returns only the supported language code.
                let language = if mock {
                    Some("en")
                } else {
                    crate::qmk_hid_host::Ak820LayoutDetector::new().current()
                };
                Ok(json!({"language":language,"available":language.is_some(),
                    "enabled":settings.enabled,"mode":settings.mode(language),"synthetic":mock}))
            }
        }
    }

    /// Desktop preferences are atomically replaced. Readers can use a complete
    /// snapshot while the GUI runs. A writer must still lock and compare revisions.
    fn view<T>(
        &mut self,
        mock: bool,
        read: impl FnOnce(&[u8]) -> Result<T, String>,
    ) -> Result<T, String> {
        if mock {
            return read(self.mock_data.get_or_insert_with(default_data));
        }
        let bytes = read_file(&super::app_storage::app_settings_path())?;
        read(&bytes)
    }

    pub(crate) fn indicator(
        &mut self,
        mock: bool,
    ) -> Result<crate::ak820_os_indicator::Settings, String> {
        self.view(mock, |bytes| {
            process(bytes, Request::Read {})?;
            let settings: super::AppSettings =
                serde_json::from_slice(bytes).map_err(|_| "Invalid local preferences")?;
            Ok(settings.ak820_os_indicator)
        })
    }

    fn transaction<T>(
        &mut self,
        mock: bool,
        f: impl FnOnce(&[u8]) -> Result<(T, Option<Vec<u8>>), String>,
    ) -> Result<T, String> {
        if mock {
            let data = self.mock_data.get_or_insert_with(default_data);
            let (response, updated) = f(data)?;
            if let Some(updated) = updated {
                *data = updated;
            }
            return Ok(response);
        }
        // Keep the native instance lock across comparison and atomic save.
        super::with_mcp_settings_guard(|| {
            let path = super::app_storage::app_settings_path();
            let data = read_file(&path)?;
            let (response, updated) = f(&data)?;
            if let Some(updated) = updated {
                write_file(&path, &updated)?;
            }
            Ok(response)
        })
    }

    pub(crate) fn read_lighting(&mut self, mock: bool) -> Result<DesktopLighting, String> {
        self.view(mock, |bytes| {
            process(bytes, Request::Read {})?;
            let settings: super::AppSettings =
                serde_json::from_slice(bytes).map_err(|_| "Invalid local preferences")?;
            let rules = settings.ak820_lighting.unwrap_or_default();
            rules.compile()?;
            if rules.desktop.is_some() && rules.desktop_scene().is_none() {
                return Err("Invalid saved desktop scene".into());
            }
            if let Some(music) = &settings.ak820_music {
                music.validate()?;
            }
            Ok(DesktopLighting {
                revision: revision(bytes),
                rules,
                music: settings.ak820_music,
            })
        })
    }

    pub(crate) fn save_lighting(
        &mut self,
        mock: bool,
        control: bool,
        change: DesktopLighting,
    ) -> Result<String, String> {
        if !control {
            return Err("Changing lighting preferences requires explicit control".into());
        }
        change.rules.compile()?;
        if change.rules.desktop_scene().is_none() {
            return Err("Invalid desktop scene".into());
        }
        if let Some(music) = &change.music {
            music.validate()?;
        }
        self.transaction(mock, |bytes| {
            if revision(bytes) != change.revision {
                return Err("Local preferences changed. Read them again".into());
            }
            process(bytes, Request::Read {})?;
            let mut raw: Value =
                serde_json::from_slice(bytes).map_err(|_| "Invalid local preferences")?;
            raw["ak820_lighting"] =
                serde_json::to_value(change.rules).map_err(|_| "Cannot encode desktop scene")?;
            if let Some(music) = change.music {
                raw["ak820_music"] =
                    serde_json::to_value(music).map_err(|_| "Cannot encode music preferences")?;
            }
            let updated =
                serde_json::to_vec_pretty(&raw).map_err(|_| "Cannot encode preferences")?;
            process(&updated, Request::Read {})?;
            Ok((revision(&updated), Some(updated)))
        })
    }
}

/// Only the lighting section crosses this boundary. Paths, session data and
/// unrelated application preferences are never part of a lighting result.
pub(crate) struct DesktopLighting {
    pub(crate) revision: String,
    pub(crate) rules: crate::ak820_rgb_apps::Rules,
    pub(crate) music: Option<crate::ak820_rgb_audio::Options>,
}

fn default_data() -> Vec<u8> {
    serde_json::to_vec(&super::AppSettings::default()).expect("serialize default settings")
}

fn read_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err("Local preferences must be a regular file".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(default_data()),
        Err(_) => return Err("Cannot inspect local preferences".into()),
        Ok(_) => {}
    }
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(_) => return Err("Cannot read local preferences".into()),
    };
    let mut data = Vec::new();
    file.take(MAX_SETTINGS_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Cannot read local preferences".to_owned())?;
    if data.len() as u64 > MAX_SETTINGS_BYTES {
        return Err("Local preferences exceed the size limit".into());
    }
    Ok(data)
}

fn write_file(path: &std::path::Path, data: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Cannot save local preferences")?;
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| "Cannot save local preferences")?;
    temp.write_all(data)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| "Cannot save local preferences")?;
    super::app_storage::replace_local_file(temp, path)
        .map_err(|_| "Cannot save local preferences")?;
    #[cfg(unix)]
    std::fs::File::open(parent)
        .and_then(|f| f.sync_all())
        .map_err(|_| "Cannot sync local preferences")?;
    Ok(())
}

fn revision(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn process(data: &[u8], req: Request) -> Result<(Value, Option<Vec<u8>>), String> {
    if data.len() as u64 > MAX_SETTINGS_BYTES {
        return Err("Local preferences exceed the size limit".into());
    }
    // The desktop accepts missing optional fields. Preserve the original
    // document on writes, including unknown host settings and absent fields.
    let mut raw =
        crate::ak820_settings_backup::parse_json(data).map_err(|_| "Invalid local preferences")?;
    let obj = raw.as_object_mut().ok_or("Invalid local preferences")?;
    if obj.is_empty() {
        return Err("Local preferences are empty".into());
    }
    let mut settings: super::AppSettings =
        serde_json::from_slice(data).map_err(|_| "Invalid local preferences")?;
    super::app_storage::apply_app_settings_migrations(
        &mut settings,
        std::str::from_utf8(data).ok(),
    );
    let current_revision = revision(data);
    if let Request::Set {
        revision,
        theme,
        language,
        ui_scale,
        close_to_tray_behavior,
        indicator_enabled,
        indicator_english,
        indicator_russian,
        accent,
        key_legend_layout,
        show_made_by_signature,
        show_shifted_number_symbols,
        layer_hover_preview,
        encoder_hover_enlarge,
        middle_click_assigns_transparent,
        guided_settings_enabled,
        reduce_guided_motion,
        diagnostics_enabled,
    } = req
    {
        if revision != current_revision {
            return Err("Local preferences changed; read them again".into());
        }
        if theme.is_none()
            && language.is_none()
            && ui_scale.is_none()
            && close_to_tray_behavior.is_none()
            && indicator_enabled.is_none()
            && indicator_english.is_none()
            && indicator_russian.is_none()
            && accent.is_none()
            && key_legend_layout.is_none()
            && show_made_by_signature.is_none()
            && show_shifted_number_symbols.is_none()
            && layer_hover_preview.is_none()
            && encoder_hover_enlarge.is_none()
            && middle_click_assigns_transparent.is_none()
            && guided_settings_enabled.is_none()
            && reduce_guided_motion.is_none()
            && diagnostics_enabled.is_none()
        {
            return Err("No preference changes supplied".into());
        }
        if let Some(v) = accent {
            let color = match v {
                Accent::Rose => super::AppAccentColor::Rose,
                Accent::Violet => super::AppAccentColor::Violet,
                Accent::Blue => super::AppAccentColor::Blue,
                Accent::Amber => super::AppAccentColor::Amber,
                Accent::Copper => super::AppAccentColor::Copper,
                Accent::Teal => super::AppAccentColor::Slate,
            };
            obj.insert("accent_color".into(), json!(color));
        }
        if let Some(v) = key_legend_layout {
            let layout = match v.layout {
                LegendLayout::English => "en",
                LegendLayout::Russian => "ru",
                LegendLayout::RussianEngineering => "ru-engineering",
                LegendLayout::RussianTypewriter => "ru-typewriter",
            };
            let order = match v.order {
                LegendOrder::EnglishFirst => "english_first",
                LegendOrder::SecondaryFirst => "secondary_first",
            };
            if layout == "en" && order != "english_first" {
                return Err("English legends require english_first order".into());
            }
            obj.insert(
                "key_legend_layout".into(),
                json!({"layout":layout,"order":order}),
            );
        }
        if let Some(v) = show_made_by_signature {
            obj.insert("show_made_by_signature".into(), json!(v));
        }
        if let Some(v) = show_shifted_number_symbols {
            obj.insert("show_shifted_number_symbols".into(), json!(v));
        }
        if let Some(v) = layer_hover_preview {
            obj.insert("layer_hover_preview".into(), json!(v));
        }
        if let Some(v) = encoder_hover_enlarge {
            obj.insert("encoder_hover_enlarge".into(), json!(v));
        }
        if let Some(v) = middle_click_assigns_transparent {
            obj.insert("middle_click_assigns_transparent".into(), json!(v));
        }
        if let Some(v) = guided_settings_enabled {
            obj.insert("guided_settings_enabled".into(), json!(v));
        }
        if let Some(v) = diagnostics_enabled {
            obj.insert("diagnostics_enabled".into(), json!(v));
        }
        if let Some(v) = reduce_guided_motion {
            obj.insert("reduce_guided_motion".into(), json!(v));
        }
        if let Some(v) = theme {
            let preference = match v {
                Theme::System => egui::ThemePreference::System,
                Theme::Light => egui::ThemePreference::Light,
                Theme::Dark => egui::ThemePreference::Dark,
            };
            // The desktop treats dark_mode as an alias. Never persist both.
            obj.remove("dark_mode");
            obj.insert("theme_preference".into(), json!(preference));
        }
        if let Some(v) = language {
            obj.insert(
                "language".into(),
                json!(match v {
                    Language::English => "english",
                    Language::Russian => "russian",
                }),
            );
        }
        if let Some(v) = ui_scale {
            if !v.is_finite()
                || !(super::UI_SCALE_MIN..=super::UI_SCALE_MAX).contains(&v)
                || (super::clamp_ui_scale(v) - v).abs() > 0.0001
            {
                return Err("UI scale must be between 0.5 and 2.0 in increments of 0.1".into());
            }
            obj.insert("ui_scale".into(), json!(v));
        }
        if let Some(v) = close_to_tray_behavior {
            let (behavior, legacy) = match v {
                CloseBehavior::Ask => ("ask", false),
                CloseBehavior::Close => ("close", false),
                CloseBehavior::Tray => ("tray", true),
            };
            obj.insert("close_to_tray_behavior".into(), json!(behavior));
            obj.insert("minimize_to_tray_on_close".into(), json!(legacy));
        }
        if indicator_enabled.is_some() || indicator_english.is_some() || indicator_russian.is_some()
        {
            let mut indicator = settings.ak820_os_indicator;
            if let Some(v) = indicator_enabled {
                indicator.enabled = v;
            }
            for (key, mode) in [("en", indicator_english), ("ru", indicator_russian)] {
                use crate::ak820_os_indicator::Mode;
                if let Some(mode) = mode {
                    indicator.layouts.insert(
                        key.into(),
                        match mode {
                            IndicatorMode::Normal => Mode::Normal,
                            IndicatorMode::Off => Mode::Off,
                            IndicatorMode::On => Mode::On,
                            IndicatorMode::Breathing => Mode::Breathing,
                        },
                    );
                }
            }
            obj.insert("ak820_os_indicator".into(), json!(indicator));
        }
        let updated =
            serde_json::to_vec_pretty(&raw).map_err(|_| "Cannot encode local preferences")?;
        if updated.len() as u64 > MAX_SETTINGS_BYTES {
            return Err("Local preferences exceed the size limit".into());
        }
        let (response, _) = process(&updated, Request::Read {})?;
        return Ok((response, Some(updated)));
    }
    let theme = match settings.theme_preference {
        egui::ThemePreference::System => "system",
        egui::ThemePreference::Light => "light",
        egui::ThemePreference::Dark => "dark",
    };
    Ok((
        json!({
            "revision": current_revision, "theme": theme, "language": settings.language,
            "accent": match settings.accent_color {
                super::AppAccentColor::Rose => "rose", super::AppAccentColor::Violet => "violet",
                super::AppAccentColor::Blue => "blue", super::AppAccentColor::Amber => "amber",
                super::AppAccentColor::Copper => "copper", super::AppAccentColor::Slate => "teal",
            },
            "key_legend_layout": settings.key_legend_layout,
            "show_made_by_signature": settings.show_made_by_signature,
            "show_shifted_number_symbols": settings.show_shifted_number_symbols,
            "layer_hover_preview": settings.layer_hover_preview,
            "encoder_hover_enlarge": settings.encoder_hover_enlarge,
            "middle_click_assigns_transparent": settings.middle_click_assigns_transparent,
            "guided_settings_enabled": settings.guided_settings_enabled,
            "reduce_guided_motion": settings.reduce_guided_motion,
            "diagnostics_enabled": settings.diagnostics_enabled,
            "ui_scale": settings.ui_scale, "close_to_tray_behavior": settings.close_to_tray_behavior,
            "indicator": {
                "enabled": settings.ak820_os_indicator.enabled,
                "english": settings.ak820_os_indicator.layouts.get("en"),
                "russian": settings.ak820_os_indicator.layouts.get("ru")
            }
        }),
        None,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn set(revision: String) -> Request {
        Request::Set {
            revision,
            theme: Some(Theme::Dark),
            language: None,
            ui_scale: None,
            close_to_tray_behavior: None,
            indicator_enabled: None,
            indicator_english: None,
            indicator_russian: None,
            accent: None,
            key_legend_layout: None,
            show_made_by_signature: None,
            show_shifted_number_symbols: None,
            layer_hover_preview: None,
            encoder_hover_enlarge: None,
            middle_click_assigns_transparent: None,
            guided_settings_enabled: None,
            reduce_guided_motion: None,
            diagnostics_enabled: None,
        }
    }
    #[test]
    fn revisions_prevent_stale_updates_and_unknown_fields_survive() {
        let mut value: Value = serde_json::from_slice(&default_data()).unwrap();
        value["future_setting"] = json!({"keep": 7});
        let data = serde_json::to_vec(&value).unwrap();
        let (read, _) = process(&data, Request::Read {}).unwrap();
        let (_, updated) =
            process(&data, set(read["revision"].as_str().unwrap().to_owned())).unwrap();
        let updated = updated.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&updated).unwrap()["future_setting"],
            json!({"keep": 7})
        );
        assert!(process(&updated, set(read["revision"].as_str().unwrap().to_owned())).is_err());
    }
    #[test]
    fn desktop_defaults_and_explicit_edits_work_with_absent_optional_fields() {
        let mut data: Value = serde_json::from_slice(&default_data()).unwrap();
        let fields = data.as_object_mut().unwrap();
        for key in [
            "ak820_release_observation",
            "ak820_os_indicator",
            "close_to_tray_behavior",
            "reduce_guided_motion",
        ] {
            fields.remove(key);
        }
        data["minimize_to_tray_on_close"] = json!(true);
        data["future_setting"] = json!({"kept": true});
        let mut editor = Editor {
            mock_data: Some(serde_json::to_vec(&data).unwrap()),
        };
        let read = editor.call(Request::Read {}, true, false).unwrap();
        assert_eq!(read["close_to_tray_behavior"], "tray");
        assert_eq!(read["indicator"]["english"], "off");
        assert_eq!(read["indicator"]["russian"], "on");
        assert!(!editor.indicator(true).unwrap().enabled);
        assert!(editor.read_lighting(true).is_ok());
        let reply = editor
            .call(set(read["revision"].as_str().unwrap().into()), true, true)
            .unwrap();
        let saved: Value = serde_json::from_slice(editor.mock_data.as_ref().unwrap()).unwrap();
        assert!(saved.get("ak820_release_observation").is_none());
        assert!(saved.get("ak820_os_indicator").is_none());
        let change = json!({"action":"set","revision":reply["revision"],"indicator_enabled":true,"indicator_russian":"breathing"});
        let reply = editor
            .call(serde_json::from_value(change).unwrap(), true, true)
            .unwrap();
        assert_eq!(reply["indicator"]["russian"], "breathing");
        assert_eq!(reply["indicator"]["english"], "off");
        let saved: Value = serde_json::from_slice(editor.mock_data.as_ref().unwrap()).unwrap();
        assert_eq!(saved["future_setting"], data["future_setting"]);
        assert!(saved.get("ak820_release_observation").is_none());
        let desktop: super::super::AppSettings = serde_json::from_value(saved).unwrap();
        assert!(desktop.ak820_os_indicator.enabled);
    }
    #[test]
    fn malformed_partial_and_oversized_are_rejected() {
        assert!(process(br#"{"dark_mode":false,"dark_mode":true}"#, Request::Read {}).is_err());
        assert!(process(
            br#"{"dark_mode":false,"ak820_os_indicator":5}"#,
            Request::Read {}
        )
        .is_err());
        assert!(process(b"{", Request::Read {}).is_err());
        assert!(process(b"{}", Request::Read {}).is_err());
        assert!(process(
            &vec![b' '; MAX_SETTINGS_BYTES as usize + 1],
            Request::Read {}
        )
        .is_err());
    }
    #[test]
    fn mock_updates_stay_in_memory_and_require_revision() {
        let mut editor = Editor::default();
        let read = editor.call(Request::Read {}, true, false).unwrap();
        assert!(editor
            .call(
                set(read["revision"].as_str().unwrap().to_owned()),
                true,
                false
            )
            .is_err());
        let changed = editor
            .call(
                set(read["revision"].as_str().unwrap().to_owned()),
                true,
                true,
            )
            .unwrap();
        assert_eq!(read["theme"], "system");
        assert_eq!(changed["theme"], "dark");
        assert!(editor
            .call(
                set(read["revision"].as_str().unwrap().to_owned()),
                true,
                true
            )
            .is_err());
    }
    #[test]
    fn theme_switch_preserves_unrelated_preferences_and_replaces_the_desktop_alias() {
        let mut settings: Value = serde_json::from_slice(&default_data()).unwrap();
        settings.as_object_mut().unwrap().remove("theme_preference");
        settings["dark_mode"] = json!(false);
        settings["future"] = json!(42);
        let mut bytes = serde_json::to_vec(&settings).unwrap();
        let (mut current, _) = process(&bytes, Request::Read {}).unwrap();
        assert_eq!(current["theme"], "light");
        for theme in ["system", "dark", "light"] {
            let request = json!({"action":"set", "revision":current["revision"], "theme":theme});
            let (response, saved) =
                process(&bytes, serde_json::from_value(request).unwrap()).unwrap();
            bytes = saved.unwrap();
            let raw: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(raw.get("dark_mode").is_none());
            assert!(raw.get("theme_preference").is_some());
            assert_eq!(raw["future"], 42);
            current = process(&bytes, Request::Read {}).unwrap().0;
            assert_eq!(current, response);
            assert_eq!(current["theme"], theme);
        }
    }
    #[test]
    fn appearance_edits_follow_desktop_storage_and_reject_invalid_selectors() {
        let mut editor = Editor::default();
        let read = editor.call(Request::Read {}, true, false).unwrap();
        let request = json!({"action":"set", "revision":read["revision"],
            "accent":"teal", "key_legend_layout":{"layout":"ru-engineering","order":"secondary_first"},
            "show_made_by_signature":false, "show_shifted_number_symbols":false,
            "layer_hover_preview":false, "encoder_hover_enlarge":false,
            "middle_click_assigns_transparent":true, "guided_settings_enabled":false,
            "reduce_guided_motion":true, "diagnostics_enabled":true});
        assert!(editor
            .call(
                serde_json::from_value(request.clone()).unwrap(),
                true,
                false
            )
            .is_err());
        let changed = editor
            .call(serde_json::from_value(request.clone()).unwrap(), true, true)
            .unwrap();
        assert_eq!(changed["accent"], "teal");
        assert_eq!(changed["key_legend_layout"], request["key_legend_layout"]);
        for field in [
            "show_made_by_signature",
            "show_shifted_number_symbols",
            "layer_hover_preview",
            "encoder_hover_enlarge",
            "middle_click_assigns_transparent",
            "guided_settings_enabled",
            "reduce_guided_motion",
            "diagnostics_enabled",
        ] {
            assert_eq!(changed[field], request[field]);
        }
        let saved: Value = serde_json::from_slice(editor.mock_data.as_ref().unwrap()).unwrap();
        assert_eq!(saved["accent_color"], "Slate");
        let desktop: super::super::AppSettings = serde_json::from_value(saved).unwrap();
        assert!(desktop.middle_click_assigns_transparent);
        assert!(editor
            .call(serde_json::from_value(request).unwrap(), true, true)
            .is_err());
        for bad in [
            json!({"accent":"slate"}),
            json!({"key_legend_layout":{"layout":"unknown","order":"english_first"}}),
            json!({"key_legend_layout":{"layout":"ru","order":"unknown"}}),
            json!({"key_legend_layout":{"layout":"ru","order":"english_first","extra":1}}),
            json!({"layer_hover_preview":"true"}),
        ] {
            let mut value = json!({"action":"set","revision":changed["revision"]});
            value
                .as_object_mut()
                .unwrap()
                .extend(bad.as_object().unwrap().clone());
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
        let invalid = json!({"action":"set","revision":changed["revision"],
            "key_legend_layout":{"layout":"en","order":"secondary_first"}});
        assert!(editor
            .call(serde_json::from_value(invalid).unwrap(), true, true)
            .is_err());
    }

    #[test]
    fn requests_reject_unknown_fields() {
        assert!(serde_json::from_value::<Request>(json!({"action":"read", "path":"x"})).is_err());
    }
}
