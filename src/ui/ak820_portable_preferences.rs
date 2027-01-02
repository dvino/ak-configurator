// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared native/MCP .entsettings boundary. Never deserialize a portable
//! file into the live profile. Only the fields listed here may cross over.
use super::{app_storage, file_browser, AppSettings, CloseToTrayBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 16 * 1024 * 1024;
const FORMAT: &str = "entropy.app-settings";
const VERSION: u16 = 1;

#[derive(Serialize, Deserialize)]
struct Bundle {
    format: String,
    version: u16,
    created_by: String,
    created_at: String,
    settings: Portable,
}

// Earlier AK Configurator exports included other host-specific fields.
// Ignore these, both at the top level and inside settings. File paths in
// application rules are local matching data and never go to an MCP client.
#[derive(Serialize, Deserialize)]
pub(super) struct Portable {
    theme_preference: egui::ThemePreference,
    language: crate::i18n::Language,
    accent_color: super::AppAccentColor,
    ui_scale: f32,
    close_to_tray_behavior: CloseToTrayBehavior,
    key_legend_layout: crate::key_legends::KeyLegendLayout,
    show_shifted_number_symbols: bool,
    show_made_by_signature: bool,
    layer_hover_preview: bool,
    encoder_hover_enlarge: bool,
    middle_click_assigns_transparent: bool,
    guided_settings_enabled: bool,
    reduce_guided_motion: bool,
    ak820_lighting: Option<crate::ak820_rgb_apps::Rules>,
    // Older exports have no library. An omitted field preserves local scenes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ak820_library: Option<std::sync::Arc<crate::ak820_rgb_library::Library>>,
    ak820_music: Option<crate::ak820_rgb_audio::Options>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    Invalid,
    Busy,
    Read,
    Write,
    Backup,
    Save,
    Unverified,
    DemoUnsaved,
}

impl Error {
    pub(super) fn message(self, lang: crate::i18n::Language) -> &'static str {
        if self == Self::DemoUnsaved {
            return if lang == crate::i18n::Language::Russian { "Подсветка в файле отличается от текущей. Сначала экспортируйте изменённые настройки подсветки, затем повторите импорт." } else { "The file's lighting differs from the current settings. Export the changed lighting settings, then import again." };
        }
        crate::i18n::tr_catalog(
            lang,
            match self {
                Self::Invalid => "entsettings.invalid_portable",
                Self::Busy => "entsettings.lighting_busy",
                Self::Read => "entsettings.portable_read_error",
                Self::Write => "entsettings.portable_write_error",
                Self::Backup => "entsettings.backup_error",
                Self::Save => "entsettings.save_error",
                Self::Unverified => "entsettings.save_unverified",
                Self::DemoUnsaved => unreachable!(),
            },
        )
    }

    #[cfg(feature = "mcp")]
    pub(super) fn mcp(self) -> String {
        self.message(crate::i18n::Language::English).to_owned()
    }
}

impl Portable {
    pub(super) fn from_settings(settings: &AppSettings) -> Result<Self, Error> {
        Self {
            theme_preference: settings.theme_preference,
            language: settings.language,
            accent_color: settings.accent_color,
            ui_scale: settings.ui_scale,
            close_to_tray_behavior: settings.close_to_tray_behavior,
            key_legend_layout: settings.key_legend_layout,
            show_shifted_number_symbols: settings.show_shifted_number_symbols,
            show_made_by_signature: settings.show_made_by_signature,
            layer_hover_preview: settings.layer_hover_preview,
            encoder_hover_enlarge: settings.encoder_hover_enlarge,
            middle_click_assigns_transparent: settings.middle_click_assigns_transparent,
            guided_settings_enabled: settings.guided_settings_enabled,
            reduce_guided_motion: settings.reduce_guided_motion,
            ak820_lighting: settings.ak820_lighting.clone(),
            // Backups must be able to restore an empty library after an import.
            ak820_library: Some(settings.ak820_library.clone().unwrap_or_default()),
            ak820_music: settings.ak820_music.clone(),
        }
        .validated()
    }

    fn validated(self) -> Result<Self, Error> {
        if !self.ui_scale.is_finite()
            || !(super::UI_SCALE_MIN..=super::UI_SCALE_MAX).contains(&self.ui_scale)
            || (super::clamp_ui_scale(self.ui_scale) - self.ui_scale).abs() > 0.0001
        {
            return Err(Error::Invalid);
        }
        if let Some(rules) = &self.ak820_lighting {
            rules
                .validate_shared(self.ak820_library.as_deref())
                .map_err(|_| Error::Invalid)?;
            if rules.desktop.is_some() && rules.desktop_scene().is_none() {
                return Err(Error::Invalid);
            }
        }
        if let Some(library) = &self.ak820_library {
            library.validate().map_err(|_| Error::Invalid)?;
        }
        if let Some(music) = &self.ak820_music {
            music.validate().map_err(|_| Error::Invalid)?;
        }
        Ok(self)
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid);
        }
        let doc = crate::ak820_settings_backup::parse_json(bytes).map_err(|_| Error::Invalid)?;
        if !doc.is_object() || !doc["settings"].is_object() {
            return Err(Error::Invalid);
        }
        let legend = doc["settings"]["key_legend_layout"].clone();
        let bundle: Bundle = serde_json::from_value(doc).map_err(|_| Error::Invalid)?;
        if bundle.format != FORMAT
            || bundle.version != VERSION
            || bundle.created_by != "AK Configurator"
            || serde_json::to_value(bundle.settings.key_legend_layout)
                .map_err(|_| Error::Invalid)?
                != legend
        {
            return Err(Error::Invalid);
        }
        bundle.settings.validated()
    }

    pub(super) fn read(path: &Path) -> Result<Self, Error> {
        let bytes = file_browser::read_sized_file(path, MAX_BYTES).map_err(|_| Error::Read)?;
        Self::decode(&bytes)
    }

    pub(super) fn encode(self) -> Result<Vec<u8>, Error> {
        let bytes = serde_json::to_vec_pretty(&Bundle {
            format: FORMAT.into(),
            version: VERSION,
            created_by: "AK Configurator".into(),
            created_at: chrono::Local::now().to_rfc3339(),
            settings: self,
        })
        .map_err(|_| Error::Invalid)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::Invalid);
        }
        Ok(bytes)
    }

    /// Keep unknown local fields as well as local paths, identities and
    /// opt-ins. The same canonical patch is used by the desktop and MCP.
    pub(super) fn merge(&self, mut local: Value) -> Result<Value, Error> {
        let fields = serde_json::to_value(self).map_err(|_| Error::Invalid)?;
        let Value::Object(fields) = fields else {
            return Err(Error::Invalid);
        };
        let object = local.as_object_mut().ok_or(Error::Invalid)?;
        object.remove("dark_mode");
        object.extend(fields);
        local["minimize_to_tray_on_close"] =
            Value::Bool(self.close_to_tray_behavior == CloseToTrayBehavior::Tray);
        Ok(local)
    }

    pub(super) fn save(self, path: &Path) -> Result<(), Error> {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("entsettings"))
        {
            return Err(Error::Write);
        }
        let bytes = self.encode()?;
        file_browser::write_new_file(path, &bytes).map_err(|_| Error::Write)?;
        #[cfg(unix)]
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::File::open(parent)
                .and_then(|f| f.sync_all())
                .map_err(|_| Error::Write)?;
        }
        if file_browser::read_sized_file(path, MAX_BYTES).map_err(|_| Error::Write)? != bytes {
            return Err(Error::Write);
        }
        Ok(())
    }

    pub(super) fn backup(self) -> Result<PathBuf, Error> {
        let path = app_storage::app_settings_path();
        self.backup_in(path.parent().ok_or(Error::Backup)?.join("backups"))
    }

    fn backup_in(self, dir: PathBuf) -> Result<PathBuf, Error> {
        std::fs::create_dir_all(&dir).map_err(|_| Error::Backup)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%f");
        let path = dir.join(format!("auto-backup-app-settings-{stamp}.entsettings"));
        self.save(&path).map_err(|_| Error::Backup)?;
        Ok(path)
    }
}

impl super::EntropyApp {
    pub(super) fn import_ak820_preferences(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
    ) -> Result<PathBuf, Error> {
        if !self.flush_demo_scene(ctx) { return Err(Error::Busy); }
        let dirty = self.ak820_demo_lighting_is_dirty();
        let result = self.import_preferences_with(ctx, path, app_storage::save_settings_with_commit);
        if result.is_ok() && !dirty { self.acknowledge_demo_lighting(); }
        result
    }

    fn import_preferences_with(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        save: impl FnOnce(&AppSettings, &mut dyn FnMut(&AppSettings)) -> anyhow::Result<()>,
    ) -> Result<PathBuf, Error> {
        if self.ak820_rgb_scene_running()
            || self.ak820_rgb_scene_owns_hid()
            || self.ak820_scene_preferences_busy(ctx)
            || self.ak820_music_preferences_busy(ctx)
        {
            return Err(Error::Busy);
        }
        let mut incoming = Portable::read(path)?;
        if incoming.ak820_library.is_none() {
            incoming.ak820_library =
                Some(self.app_settings.ak820_library.clone().unwrap_or_default());
        }
        // A matching import must leave the live editor and its undo history
        // intact. Compare the complete fields, including their versions.
        let preserve_lighting = self.ak820_demo_lighting_is_dirty();
        if preserve_lighting && (incoming.ak820_lighting != self.app_settings.ak820_lighting
            || incoming.ak820_library != Some(self.app_settings.ak820_library.clone().unwrap_or_default())
            || incoming.ak820_music != self.app_settings.ak820_music)
        {
            return Err(Error::DemoUnsaved);
        }
        let current = serde_json::to_value(&self.app_settings).map_err(|_| Error::Backup)?;
        let mut settings: AppSettings =
            serde_json::from_value(incoming.merge(current)?).map_err(|_| Error::Invalid)?;
        if preserve_lighting {
            // An absent local library and the exported empty library are
            // equivalent, but changing representation would alter the digest.
            settings.ak820_library = self.app_settings.ak820_library.clone();
        }
        let backup = Portable::from_settings(&self.app_settings)?.backup()?;
        let mut committed = None;
        let result = save(&settings, &mut |published| {
            committed = Some(published.clone())
        });
        // A successful rename changes the authoritative file. Keep the UI
        // aligned even when directory sync or subsequent verification fails.
        self.app_settings = committed.ok_or(Error::Save)?;
        self.keycode_picker.language = self.app_settings.language;
        crate::ui_style::set_accent(self.app_settings.accent_color.color());
        ctx.set_zoom_factor(self.app_settings.ui_scale);
        self.sticky_layout_last_size = None;
        if !self.app_settings.layer_hover_preview {
            self.hover_layer = None;
        }
        #[cfg(target_os = "windows")]
        if !self.app_settings.minimize_to_tray_on_close {
            self.tray_icon = None;
        }
        if !preserve_lighting {
            self.reload_ak820_scene_preferences(ctx);
            self.reload_ak820_music_preferences(ctx);
        }
        ctx.request_repaint();
        result.map_err(|_| Error::Unverified)?;
        let saved = app_storage::read_settings_for_save(&app_storage::app_settings_path())
            .map_err(|_| Error::Unverified)?
            .ok_or(Error::Unverified)?;
        let checked = Portable::from_settings(&saved).map_err(|_| Error::Unverified)?;
        if serde_json::to_value(checked).map_err(|_| Error::Unverified)?
            != serde_json::to_value(incoming).map_err(|_| Error::Unverified)?
        {
            return Err(Error::Unverified);
        }
        self.app_settings
            .ak820_recovery_manifests
            .extend(saved.ak820_recovery_manifests);
        Ok(backup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820_rgb_apps::{Look, Rules};
    use crate::i18n::Language;
    use serde_json::json;

    fn portable_example() -> AppSettings {
        AppSettings {
            ui_scale: 1.4,
            language: Language::Russian,
            theme_preference: egui::ThemePreference::Dark,
            close_to_tray_behavior: CloseToTrayBehavior::Tray,
            ak820_lighting: Some(Rules {
                entries: Vec::new(),
                desktop: Some(Look::Sunset.scene().encode_preset().unwrap()),
            }),
            ak820_library: Some({
                let mut library = crate::ak820_rgb_library::Library::default();
                library.add_group("Arrows", &[2, 4, 6]).unwrap();
                library.add_scene("Dusk", &Look::Sunset.scene()).unwrap();
                std::sync::Arc::new(library)
            }),
            ak820_music: Some(crate::ak820_rgb_audio::Options {
                sensitivity: 201,
                ..Default::default()
            }),
            ..AppSettings::default()
        }
    }

    fn document() -> Value {
        let bytes = Portable::from_settings(&portable_example())
            .unwrap()
            .encode()
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn shared_scene_import_requires_matching_library_and_preset() {
        let mut settings = portable_example();
        let saved = settings
            .ak820_library
            .as_ref()
            .unwrap()
            .find_scene("Dusk")
            .unwrap()
            .clone();
        settings
            .ak820_lighting
            .as_mut()
            .unwrap()
            .bind_shared(
                crate::ak820_rgb_apps::Target::named("game").unwrap(),
                &saved,
            )
            .unwrap();
        let bytes = Portable::from_settings(&settings)
            .unwrap()
            .encode()
            .unwrap();
        assert!(Portable::decode(&bytes).is_ok());
        let mut doc: Value = serde_json::from_slice(&bytes).unwrap();
        doc["settings"]["ak820_library"]["scenes"][0]["name"] = json!("Other");
        assert!(Portable::decode(&serde_json::to_vec(&doc).unwrap()).is_err());
        doc["settings"]["ak820_library"]["scenes"][0]["name"] = json!("Dusk");
        doc["settings"]["ak820_library"]["scenes"][0]["preset"] =
            json!(Look::Game.scene().encode_preset().unwrap());
        assert!(Portable::decode(&serde_json::to_vec(&doc).unwrap()).is_err());
    }

    #[test]
    fn only_editor_preferences_and_lighting_can_cross_the_file_boundary() {
        let mut settings = portable_example();
        settings.diagnostics_enabled = true;
        settings.ak820_os_indicator.enabled = true;
        settings.ak820_os_indicator.sync_caps_word = true;
        settings.launch_at_startup = true;
        settings.text_expander_enabled = true;
        settings.ak820_backup_folder = Some("private-folder".into());
        settings
            .ak820_recovery_manifests
            .insert("private-receipt".into());
        settings.text_expander_app_blacklist = "private-text".into();
        let exported = Portable::from_settings(&settings)
            .unwrap()
            .encode()
            .unwrap();
        let text = std::str::from_utf8(&exported).unwrap();
        for local in [
            "private-",
            "ak820_os_indicator",
            "ak820_backup_folder",
            "launch_at_startup",
            "diagnostics_enabled",
            "text_expander",
            "ak820_release_observation",
            "ak820_recovery_manifests",
        ] {
            assert!(!text.contains(local), "export included {local}");
        }
        let mut legacy: Value = serde_json::from_slice(&exported).unwrap();
        legacy["settings"] = serde_json::to_value(&settings).unwrap();
        legacy["text_expander_extra_files"] = json!([{"file_name":"unrelated.json","rules":[]}]);
        let current = json!({"future":{"untouched":true},"ak820_release_observation":{"blocked":true},
            "ak820_backup_folder":"local","dark_mode":false,"diagnostics_enabled":false});
        for input in [exported, serde_json::to_vec(&legacy).unwrap()] {
            let patch = Portable::decode(&input).unwrap();
            let saved = patch.merge(current.clone()).unwrap();
            assert!(saved.get("dark_mode").is_none());
            assert_eq!(saved["future"], current["future"]);
            let local: AppSettings = serde_json::from_value(saved).unwrap();
            assert!(!local.ak820_os_indicator.enabled);
            assert!(!local.ak820_os_indicator.sync_caps_word);
            assert!(
                !local.launch_at_startup
                    && !local.diagnostics_enabled
                    && !local.text_expander_enabled
            );
            assert!(local.ak820_recovery_manifests.is_empty());
            assert!(local.ak820_release_observation.blocked);
            assert_eq!(local.ak820_backup_folder, Some("local".into()));
            assert_eq!(local.ak820_lighting, settings.ak820_lighting);
            assert_eq!(local.ak820_music, settings.ak820_music);
            assert_eq!(local.ak820_library, settings.ak820_library);
            assert_eq!(local.theme_preference, egui::ThemePreference::Dark);
            assert_eq!(local.language, Language::Russian);
            assert!(local.minimize_to_tray_on_close);
        }
    }

    #[test]
    fn malformed_or_unsupported_files_do_not_change_settings() {
        for (pointer, value) in [
            ("/version", json!(2)),
            ("/created_by", json!("other")),
            ("/format", json!("ak820.project")),
            ("/settings", json!({})),
            ("/settings/key_legend_layout/layout", json!("unknown")),
            ("/settings/ui_scale", json!(0.7 + 0.05)),
            ("/settings/ak820_library/groups/0/leds", json!([82])),
            ("/settings/ak820_library/scenes/0/preset", json!("bad")),
            ("/settings/ak820_library/version", json!(2)),
            ("/settings/ak820_music/sensitivity", json!(0)),
            ("/settings/ak820_lighting/desktop", json!("invalid")),
            ("/settings/ak820_lighting/entries", json!([{}])),
        ] {
            let mut input = document();
            *input.pointer_mut(pointer).unwrap() = value;
            assert!(
                Portable::decode(&serde_json::to_vec(&input).unwrap()).is_err(),
                "{pointer}"
            );
        }
        let bytes =
            serde_json::to_string(&document())
                .unwrap()
                .replacen('{', r#"{"version":1,"#, 1);
        assert!(Portable::decode(bytes.as_bytes()).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("too-large.entsettings");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert_eq!(Portable::read(&path).err(), Some(Error::Read));
        assert_eq!(Portable::read(dir.path()).err(), Some(Error::Read));
    }

    #[test]
    fn missing_library_preserves_local_groups_and_backup_can_restore_an_empty_library() {
        let settings = portable_example();
        let mut legacy = document();
        legacy["settings"]
            .as_object_mut()
            .unwrap()
            .remove("ak820_library");
        let incoming = Portable::decode(&serde_json::to_vec(&legacy).unwrap()).unwrap();
        let current = serde_json::to_value(&settings).unwrap();
        let merged = incoming.merge(current.clone()).unwrap();
        assert_eq!(current["ak820_library"], merged["ak820_library"]);
        let empty = Portable::from_settings(&AppSettings::default())
            .unwrap()
            .encode()
            .unwrap();
        let restored = Portable::decode(&empty).unwrap().merge(merged).unwrap();
        assert_eq!(restored["ak820_library"]["groups"], json!([]));
        assert_eq!(restored["ak820_library"]["scenes"], json!([]));
    }

    #[test]
    fn native_demo_picker_delivers_preferences_via_the_regular_frame_loop() {
        for case in ["matching", "different", "cancelled", "invalid"] {
            let root = app_storage::ScopedTempConfig::new();
            let ctx = egui::Context::default();
            let mut app = crate::app::EntropyApp::new_ak820_demo_for_context(&ctx);
            app.app_settings.language = Language::English;
            app.app_settings.ak820_music = Some(Default::default());
            let path = root.path().join("incoming.entsettings");
            let mut incoming = Portable::from_settings(&app.app_settings).unwrap();
            incoming.language = Language::Russian;
            if case == "different" {
                incoming.ak820_music = None;
            }
            if case == "invalid" {
                std::fs::write(&path, b"not-json").unwrap();
            } else {
                incoming.save(&path).unwrap();
            }
            crate::app::file_dialog::set_test_dialog_result((case != "cancelled").then_some(path));
            app.import_entsettings_dialog();
            app.poll_file_dialog(&ctx);
            assert_eq!(app.import_pending(), case != "cancelled");
            for time in [1.0, 1.1, 1.2] {
                let input = egui::RawInput { time: Some(time), ..Default::default() };
                let _ = crate::app::discard_texture_deltas(ctx.run_ui(input, |ui| {
                    eframe::App::logic(&mut app, ui.ctx(), &mut eframe::Frame::_new_kittest());
                }));
            }
            assert!(!app.import_pending(), "{case}");
            assert_eq!(app.import_report_open, case != "cancelled");
            assert_eq!(app.app_settings.language == Language::Russian, case == "matching");
            assert!(app.ak820_demo_lighting_is_dirty());
            assert!(app.app_settings.ak820_music.is_some());
            assert!(app.hid_device.is_none());
        }
    }

    #[test]
    fn dirty_demo_matching_import_stays_dirty_and_divergent_import_is_refused() {
        let root = app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let mut app = crate::app::EntropyApp::new_ak820_demo_for_context(&ctx);
        app.app_settings.ak820_music = Some(Default::default());
        assert!(app.ak820_demo_lighting_is_dirty());
        let library_before = app.app_settings.ak820_library.clone();
        let path = root.path().join("matching.entsettings");
        let mut incoming = Portable::from_settings(&app.app_settings).unwrap();
        incoming.language = Language::Russian;
        incoming.save(&path).unwrap();
        app.import_entsettings_from_path(&ctx, &path).unwrap();
        assert_eq!(app.app_settings.language, Language::Russian);
        assert!(app.ak820_demo_lighting_is_dirty());
        assert_eq!(app.app_settings.ak820_library, library_before);

        let different = root.path().join("different.entsettings");
        let mut incoming = Portable::from_settings(&app.app_settings).unwrap();
        incoming.ak820_music = None;
        incoming.save(&different).unwrap();
        let before = std::fs::read(app_storage::app_settings_path()).unwrap();
        assert_eq!(app.import_ak820_preferences(&ctx, &different), Err(Error::DemoUnsaved));
        assert_eq!(std::fs::read(app_storage::app_settings_path()).unwrap(), before);
        assert!(app.ak820_demo_lighting_is_dirty());
    }

    #[test]
    fn dirty_demo_matching_import_failure_never_acknowledges_lighting() {
        let root = app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let mut app = crate::app::EntropyApp::new_ak820_demo_for_context(&ctx);
        app.app_settings.ak820_music = Some(Default::default());
        let path = root.path().join("matching.entsettings");
        Portable::from_settings(&app.app_settings).unwrap().save(&path).unwrap();
        assert_eq!(app.import_preferences_with(&ctx, &path, |_, _| anyhow::bail!("before publish")), Err(Error::Save));
        assert!(app.ak820_demo_lighting_is_dirty());
        assert_eq!(app.import_preferences_with(&ctx, &path, |settings, published| {
            app_storage::save_settings_with_commit(settings, published)?;
            anyhow::bail!("after publish")
        }), Err(Error::Unverified));
        assert!(app.ak820_demo_lighting_is_dirty());
    }

    #[test]
    fn native_import_preserves_unknown_local_fields_without_exporting_them() {
        let root = app_storage::ScopedTempConfig::new();
        let mut app = crate::app::EntropyApp::new_inert_for_test();
        let path = app_storage::app_settings_path();
        let mut local = serde_json::to_value(&app.app_settings).unwrap();
        local["future_local"] = json!({"secret":"local only"});
        local["typing_trainer"]["future_option"] = json!("also local");
        local.as_object_mut().unwrap().remove("theme_preference");
        local["dark_mode"] = json!(false);
        let source = root.path().join("transfer.entsettings");
        let mut file: Value = serde_json::from_slice(
            &Portable::from_settings(&portable_example())
                .unwrap()
                .encode()
                .unwrap(),
        )
        .unwrap();
        file["settings"]["future_local"] = json!("untrusted");
        std::fs::write(&source, serde_json::to_vec(&file).unwrap()).unwrap();
        let ctx = egui::Context::default();
        // A section with its own closed schema must still reject an extra
        // field. Keep the unrecognized file intact until it is corrected.
        let mut invalid = local.clone();
        invalid["ak820_os_indicator"]["future_option"] = json!("not allowed");
        let bad = serde_json::to_vec(&invalid).unwrap();
        std::fs::write(&path, &bad).unwrap();
        assert_eq!(
            app.import_ak820_preferences(&ctx, &source),
            Err(Error::Save)
        );
        assert_eq!(std::fs::read(&path).unwrap(), bad);
        std::fs::write(&path, serde_json::to_vec(&local).unwrap()).unwrap();
        let backup = app.import_ak820_preferences(&ctx, &source).unwrap();
        let verify = || {
            let value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(value["future_local"], local["future_local"]);
            assert_eq!(value["typing_trainer"]["future_option"], "also local");
            assert!(value.get("dark_mode").is_none());
        };
        verify();
        assert!(!std::fs::read_to_string(&backup)
            .unwrap()
            .contains("local only"));
        app_storage::record_ak820_recovery_manifest(&path, &"a".repeat(64)).unwrap();
        verify();
        app.import_ak820_preferences(&ctx, &backup).unwrap();
        app_storage::try_save_app_settings(&app.app_settings).unwrap();
        assert!(app.app_settings.ak820_lighting.is_none());
        verify();
        // An edit inside the same section must not erase a newer app's keys.
        app.app_settings.typing_trainer.numbers_enabled = true;
        app_storage::try_save_app_settings(&app.app_settings).unwrap();
        verify();
        let saved = app_storage::read_settings_for_save(&path).unwrap().unwrap();
        assert!(saved.typing_trainer.numbers_enabled);
        assert!(saved.ak820_lighting.is_none());
        assert!(saved.ak820_recovery_manifests.contains(&"a".repeat(64)));
    }

    #[test]
    fn native_import_distinguishes_failure_before_and_after_publish() {
        let root = app_storage::ScopedTempConfig::new();
        let mut app = crate::app::EntropyApp::new_inert_for_test();
        app.app_settings.language = Language::English;
        app.app_settings.ui_scale = 1.0;
        app_storage::try_save_app_settings(&app.app_settings).unwrap();
        let path = app_storage::app_settings_path();
        let source = root.path().join("incoming.entsettings");
        Portable::from_settings(&portable_example())
            .unwrap()
            .save(&source)
            .unwrap();
        let ctx = egui::Context::default();
        let before = std::fs::read(&path).unwrap();
        let early =
            app.import_preferences_with(&ctx, &source, |_, _| anyhow::bail!("before rename"));
        assert_eq!(early, Err(Error::Save));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(app.app_settings.language, Language::English);
        let late = app.import_preferences_with(&ctx, &source, |settings, published| {
            app_storage::save_settings_with_commit(settings, published)?;
            anyhow::bail!("directory sync failed")
        });
        assert_eq!(late, Err(Error::Unverified));
        assert_eq!(app.app_settings.language, Language::Russian);
        assert_eq!(app.keycode_picker.language, Language::Russian);
        assert_eq!(app.app_settings.ui_scale, 1.4);
        app_storage::try_save_app_settings(&app.app_settings).unwrap();
        assert_eq!(
            app_storage::read_settings_for_save(&path)
                .unwrap()
                .unwrap()
                .language,
            Language::Russian
        );
        // A late read error cannot revive the settings from before the rename.
        app.app_settings.language = Language::English;
        let missing = app.import_preferences_with(&ctx, &source, |settings, published| {
            app_storage::save_settings_with_commit(settings, published)?;
            std::fs::remove_file(&path)?;
            Ok(())
        });
        assert_eq!(missing, Err(Error::Unverified));
        assert_eq!(app.app_settings.language, Language::Russian);
    }

    #[test]
    fn native_import_creates_a_reusable_copy_and_never_clobbers_an_export() {
        let root = app_storage::ScopedTempConfig::new();
        let path = root.path().join("portable.entsettings");
        let ctx = egui::Context::default();
        let mut app = crate::app::EntropyApp::new_inert_for_test();
        app.app_settings.language = Language::English;
        app.app_settings.diagnostics_enabled = true;
        app.app_settings.ui_scale = 1.0;
        app.app_settings.ak820_os_indicator.enabled = true;
        let new = portable_example();
        Portable::from_settings(&new).unwrap().save(&path).unwrap();
        assert_eq!(
            Portable::from_settings(&app.app_settings)
                .unwrap()
                .save(&path),
            Err(Error::Write)
        );
        let backup = app.import_ak820_preferences(&ctx, &path).unwrap();
        assert_eq!(app.app_settings.language, Language::Russian);
        assert_eq!(app.app_settings.ak820_lighting, new.ak820_lighting);
        assert_eq!(app.app_settings.ak820_library, new.ak820_library);
        assert_eq!(app.app_settings.ui_scale, 1.4);
        assert!(
            app.app_settings.ak820_os_indicator.enabled && app.app_settings.diagnostics_enabled
        );
        let another = app.import_ak820_preferences(&ctx, &backup).unwrap();
        assert_ne!(another, backup);
        assert_eq!(app.app_settings.language, Language::English);
        assert_eq!(app.app_settings.ui_scale, 1.0);
        assert!(
            app.app_settings.ak820_os_indicator.enabled && app.app_settings.diagnostics_enabled
        );
        assert!(app.app_settings.ak820_lighting.is_none());
        let settings_path = app_storage::app_settings_path();
        let saved = std::fs::read(&settings_path).unwrap();
        std::fs::write(&path, "malformed").unwrap();
        assert_eq!(
            app.import_ak820_preferences(&ctx, &path),
            Err(Error::Invalid)
        );
        assert_eq!(std::fs::read(&settings_path).unwrap(), saved);
        assert_eq!(app.app_settings.language, Language::English);
        assert_eq!(backup.parent().unwrap().read_dir().unwrap().count(), 2);
    }
}
