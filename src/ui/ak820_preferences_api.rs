//! Local application preferences exposed to MCP. This never accesses a keyboard.
#[path = "ak820_preferences_api/startup.rs"]
pub(crate) mod startup;
#[path = "ak820_preferences_api/transfer.rs"]
mod transfer;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
pub(crate) use transfer::choose_update_report;

const MAX_SETTINGS_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Read {},
    InputLanguage {},
    /// Save editor preferences and lighting in a new, user-selected .entsettings file.
    /// Application rules in the local file may include executable paths.
    Export {
        revision: String,
        confirm_file_dialog: bool,
    },
    /// Import from a user-selected .entsettings file after saving a local backup.
    Import {
        revision: String,
        confirm_file_dialog: bool,
    },
    /// Report whether the current Linux USB access rule is installed.
    UsbRule {},
    /// Install the bundled USB rule after explicit approval and OS authorization.
    InstallUsbRule {
        revision: String,
        confirm_usb_rule: bool,
    },
    /// Report whether a custom backup folder is configured, without revealing it.
    BackupFolder {},
    /// Let the local user choose a backup folder in an OS dialog.
    ChooseBackupFolder {
        revision: String,
        confirm_folder_dialog: bool,
    },
    /// Restore the default backup folder.
    ResetBackupFolder {
        revision: String,
    },
    /// Check the optional GNOME Wayland focus extension without reading any window details into MCP.
    GnomeFocus {},
    /// Install and enable the bundled Entropy extension only after user consent.
    InstallGnomeFocus {
        revision: String,
        /// Let session bus clients read titles, app IDs and process IDs for active and background windows.
        confirm_session_window_details: bool,
    },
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
        /// Volatile Caps Word language override. Independent of indicator_enabled.
        #[serde(default)]
        sync_caps_word: Option<bool>,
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

impl Request {
    pub(crate) fn requires_control(&self) -> bool {
        matches!(
            self,
            Self::Set { .. }
                | Self::Export { .. }
                | Self::Import { .. }
                | Self::InstallGnomeFocus { .. }
                | Self::InstallUsbRule { .. }
                | Self::ChooseBackupFolder { .. }
                | Self::ResetBackupFolder { .. }
        )
    }
    pub(crate) fn interactive_stage(&self) -> Option<&'static str> {
        match self {
            Self::ChooseBackupFolder { .. } => Some("choosing_backup_folder"),
            Self::InstallUsbRule { .. } => Some("awaiting_usb_permission"),
            Self::Export { .. } => Some("exporting_preferences"),
            Self::Import { .. } => Some("importing_preferences"),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct Editor {
    mock_data: Option<Vec<u8>>,
    mock_transfer: Option<Vec<u8>>,
    mock_backup: Option<Vec<u8>>,
    mock_gnome_enabled: bool,
    mock_usb_installed: bool,
}

impl Editor {
    pub(crate) fn call(
        &mut self,
        req: Request,
        mock: bool,
        control: bool,
    ) -> Result<Value, String> {
        self.call_interactive(
            req,
            mock,
            control,
            &std::sync::atomic::AtomicBool::new(false),
            &|| Ok(()),
        )
    }

    pub(crate) fn call_interactive(
        &mut self,
        req: Request,
        mock: bool,
        control: bool,
        cancel: &std::sync::atomic::AtomicBool,
        begin_commit: &dyn Fn() -> Result<(), String>,
    ) -> Result<Value, String> {
        if req.requires_control() && !control {
            return Err("Changing local preferences requires explicit control".into());
        }
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("Operation cancelled".into());
        }
        match req {
            Request::Export {
                revision,
                confirm_file_dialog,
            } => self.transfer(
                transfer::Direction::Export,
                mock,
                &revision,
                confirm_file_dialog,
                cancel,
                begin_commit,
            ),
            Request::Import {
                revision,
                confirm_file_dialog,
            } => self.transfer(
                transfer::Direction::Import,
                mock,
                &revision,
                confirm_file_dialog,
                cancel,
                begin_commit,
            ),
            Request::UsbRule {} => self.usb_rule(mock, false),
            Request::InstallUsbRule {
                revision: expected,
                confirm_usb_rule,
            } => {
                if !confirm_usb_rule {
                    return Err("Confirm USB rule installation first".into());
                }
                self.check_revision(mock, &expected)?;
                if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err("Operation cancelled".into());
                }
                self.usb_rule(mock, true)
            }
            Request::BackupFolder {} => self.backup_folder(mock),
            Request::ResetBackupFolder { revision: expected } => {
                self.save_backup_folder(mock, &expected, None, cancel, begin_commit)
            }
            Request::ChooseBackupFolder {
                revision: expected,
                confirm_folder_dialog,
            } => {
                if !confirm_folder_dialog {
                    return Err("Confirm opening the folder dialog first".into());
                }
                self.check_revision(mock, &expected)?;
                if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err("Operation cancelled".into());
                }
                let selected = if mock {
                    Some(std::path::PathBuf::from(if cfg!(windows) {
                        "C:\\synthetic"
                    } else {
                        "/synthetic"
                    }))
                } else {
                    transfer::choose_folder(cancel)?
                };
                match selected {
                    Some(path) => {
                        self.save_backup_folder(mock, &expected, Some(path), cancel, begin_commit)
                    }
                    None => {
                        self.check_revision(mock, &expected)?;
                        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                            return Err("Operation cancelled".into());
                        }
                        Ok(json!({"cancelled":true,"synthetic":mock}))
                    }
                }
            }
            Request::Set { .. } => self.transaction(mock, |data| process(data, req)),
            Request::Read {} => self.view(mock, |bytes| Ok(process(bytes, req)?.0)),
            Request::GnomeFocus {} => self.gnome_focus(mock, false),
            Request::InstallGnomeFocus {
                revision: expected,
                confirm_session_window_details,
            } => {
                if !confirm_session_window_details {
                    return Err("Confirm sharing details of active and background windows on the session bus first".into());
                }
                self.view(mock, |bytes| {
                    process(bytes, Request::Read {})?;
                    if revision(bytes) != expected {
                        return Err("Local preferences changed. Read them again".into());
                    }
                    Ok(())
                })?;
                self.gnome_focus(mock, true)
            }
            Request::InputLanguage {} => {
                let settings = self.indicator(mock)?;
                // Sampling is explicit and returns only the supported language code.
                let language = if mock {
                    Some("en")
                } else {
                    crate::qmk_hid_host::Ak820LayoutDetector::new().current()
                };
                Ok(json!({"language":language,"available":language.is_some(),
                    "enabled":settings.enabled,"mode":settings.mode(language),"synthetic":mock,
                    "sync_caps_word":settings.sync_caps_word && crate::ak820_current::CAPS_WORD_SYNC,
                    "sync_caps_word_supported":crate::ak820_current::CAPS_WORD_SYNC}))
            }
        }
    }

    fn check_revision(&mut self, mock: bool, expected: &str) -> Result<(), String> {
        self.view(mock, |bytes| {
            process(bytes, Request::Read {})?;
            if revision(bytes) != expected {
                return Err("Local preferences changed. Read them again".into());
            }
            Ok(())
        })
    }

    fn usb_rule(&mut self, mock: bool, install: bool) -> Result<Value, String> {
        if mock {
            if install {
                self.mock_usb_installed = true;
            }
            return Ok(
                json!({"supported":true,"installed":self.mock_usb_installed,"synthetic":true}),
            );
        }
        #[cfg(target_os = "linux")]
        {
            if install {
                super::app_settings_ui::install_usb_rule()
                    .map_err(|_| "USB rule setup failed or was declined")?;
            }
            Ok(
                json!({"supported":true,"installed":super::app_settings_ui::linux_vial_udev_rules_installed(),"synthetic":false}),
            )
        }
        #[cfg(not(target_os = "linux"))]
        {
            if install {
                return Err("USB rule setup is available only on Linux".into());
            }
            Ok(json!({"supported":false,"installed":false,"synthetic":false}))
        }
    }

    fn backup_folder(&mut self, mock: bool) -> Result<Value, String> {
        self.view(mock, |bytes| {
            process(bytes, Request::Read {})?;
            let settings: super::AppSettings = serde_json::from_slice(bytes).map_err(|_| "Invalid local preferences")?;
            if let Some(path) = &settings.ak820_backup_folder {
                if !path.is_absolute() { return Err("Invalid backup folder preference".into()); }
            }
            Ok(json!({"custom":settings.ak820_backup_folder.is_some(),"revision":revision(bytes),"synthetic":mock}))
        })
    }

    fn save_backup_folder(
        &mut self,
        mock: bool,
        expected: &str,
        path: Option<std::path::PathBuf>,
        cancel: &std::sync::atomic::AtomicBool,
        begin_commit: &dyn Fn() -> Result<(), String>,
    ) -> Result<Value, String> {
        if let Some(path) = &path {
            let text = path.to_str().ok_or("Invalid selected folder")?;
            if !path.is_absolute() || text.len() > 4096 || text.chars().any(char::is_control) {
                return Err("Invalid selected folder".into());
            }
        }
        self.transaction(mock, |bytes| {
            process(bytes, Request::Read {})?;
            if revision(bytes) != expected { return Err("Local preferences changed. Read them again".into()); }
            if cancel.load(std::sync::atomic::Ordering::SeqCst) { return Err("Operation cancelled".into()); }
            let mut raw = crate::ak820_settings_backup::parse_json(bytes).map_err(|_| "Invalid local preferences")?;
            raw["ak820_backup_folder"] = serde_json::to_value(&path).map_err(|_| "Invalid selected folder")?;
            let updated = serde_json::to_vec_pretty(&raw).map_err(|_| "Cannot encode preferences")?;
            process(&updated, Request::Read {})?;
            begin_commit()?;
            Ok((json!({"custom":path.is_some(),"revision":revision(&updated),"cancelled":false,"synthetic":mock}), Some(updated)))
        })
    }

    fn gnome_focus(&mut self, mock: bool, install: bool) -> Result<Value, String> {
        let (supported, enabled, active) = if mock {
            self.mock_gnome_enabled |= install;
            (true, self.mock_gnome_enabled, self.mock_gnome_enabled)
        } else {
            #[cfg(target_os = "linux")]
            let status = crate::app_discovery::gnome_focus_for_mcp(install)?;
            #[cfg(not(target_os = "linux"))]
            let status: Option<(bool, bool)> = None;
            match status {
                Some((enabled, active)) => (true, enabled, active),
                None if install => return Err("GNOME Wayland is required".into()),
                None => (false, false, false),
            }
        };
        // This is a capability and consent check. No identity, PID, title,
        // executable or list of windows belongs in the client response.
        Ok(json!({
            "supported": supported, "enabled": enabled, "active": active,
            "restart_required": enabled && !active, "synthetic": mock,
            "shares_on_session_bus": ["window_titles", "application_ids", "process_ids"],
            "includes_background_windows": true
        }))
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
                if read_file(&path)? != updated {
                    return Err("Local preferences did not match after saving".into());
                }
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
            rules.validate_shared(settings.ak820_library.as_deref())?;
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
            let settings: super::AppSettings =
                serde_json::from_slice(bytes).map_err(|_| "Invalid local preferences")?;
            change
                .rules
                .validate_shared(settings.ak820_library.as_deref())?;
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
        sync_caps_word,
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
            && sync_caps_word.is_none()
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
        if indicator_enabled.is_some()
            || sync_caps_word.is_some()
            || indicator_english.is_some()
            || indicator_russian.is_some()
        {
            let mut indicator = settings.ak820_os_indicator;
            if let Some(sync) = sync_caps_word {
                if sync && !crate::ak820_current::CAPS_WORD_SYNC {
                    return Err("Caps Word input sync requires the matching AK820 firmware".into());
                }
                indicator.sync_caps_word = sync;
            }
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
            "sync_caps_word": settings.ak820_os_indicator.sync_caps_word && crate::ak820_current::CAPS_WORD_SYNC,
            "sync_caps_word_supported": crate::ak820_current::CAPS_WORD_SYNC,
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
    #[test]
    fn gnome_focus_requires_control_consent_and_the_current_revision() {
        let mut editor = Editor::default();
        let data = editor.call(Request::Read {}, true, false).unwrap();
        let current = data["revision"].as_str().unwrap();
        let request = |revision: &str, confirm_session_window_details| Request::InstallGnomeFocus {
            revision: revision.to_owned(),
            confirm_session_window_details,
        };
        assert!(editor.call(request(current, true), true, false).is_err());
        assert!(editor.call(request(current, false), true, true).is_err());
        assert!(editor.call(request("old", true), true, true).is_err());
        let initial = editor.call(Request::GnomeFocus {}, true, false).unwrap();
        assert_eq!(initial["enabled"], false);
        assert_eq!(initial["includes_background_windows"], true);
        assert!(initial.get("title").is_none());
        let enabled = editor.call(request(current, true), true, true).unwrap();
        assert_eq!(enabled["active"], true);
        assert_eq!(
            editor.call(Request::GnomeFocus {}, true, false).unwrap(),
            enabled
        );
        assert_eq!(editor.call(Request::Read {}, true, false).unwrap(), data);
    }

    #[test]
    fn host_operations_require_control_consent_and_current_revision() {
        use std::sync::atomic::AtomicBool;
        let mut editor = Editor::default();
        let revision = editor.call(Request::BackupFolder {}, true, false).unwrap()["revision"]
            .as_str()
            .unwrap()
            .to_owned();
        let install = |revision: &str, confirm_usb_rule| Request::InstallUsbRule {
            revision: revision.into(),
            confirm_usb_rule,
        };
        assert!(editor.call(install(&revision, true), true, false).is_err());
        assert!(editor.call(install(&revision, false), true, true).is_err());
        assert!(editor.call(install("stale", true), true, true).is_err());
        assert_eq!(
            editor.call(install(&revision, true), true, true).unwrap()["installed"],
            true
        );
        let choose = |revision: &str, confirm_folder_dialog| Request::ChooseBackupFolder {
            revision: revision.into(),
            confirm_folder_dialog,
        };
        assert!(editor.call(choose(&revision, true), true, false).is_err());
        assert!(editor.call(choose(&revision, false), true, true).is_err());
        assert!(editor.call(choose("stale", true), true, true).is_err());
        let cancelled = AtomicBool::new(true);
        assert!(editor
            .call_interactive(choose(&revision, true), true, true, &cancelled, &|| Ok(()))
            .is_err());
        let chosen = editor.call(choose(&revision, true), true, true).unwrap();
        assert_eq!(chosen["custom"], true);
        assert!(!chosen.to_string().contains("synthetic/"));
        assert!(editor
            .save_backup_folder(true, &revision, None, &AtomicBool::new(false), &|| Ok(()))
            .is_err());
        let current = chosen["revision"].as_str().unwrap();
        assert!(editor
            .save_backup_folder(true, current, None, &cancelled, &|| Ok(()))
            .is_err());
        let reset = editor
            .call(
                Request::ResetBackupFolder {
                    revision: current.into(),
                },
                true,
                true,
            )
            .unwrap();
        assert_eq!(reset["custom"], false);
        assert!(serde_json::from_str::<Request>(r#"{"action":"choose_backup_folder","revision":"x","confirm_folder_dialog":true,"path":"/tmp"}"#).is_err());
    }

    fn set(revision: String) -> Request {
        Request::Set {
            revision,
            theme: Some(Theme::Dark),
            language: None,
            ui_scale: None,
            close_to_tray_behavior: None,
            indicator_enabled: None,
            sync_caps_word: None,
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
    fn caps_word_preference_is_independent_and_requires_image_support() {
        let data = default_data();
        let (original, _) = process(&data, Request::Read {}).unwrap();
        assert_eq!(original["sync_caps_word"], false);
        assert_eq!(
            original["sync_caps_word_supported"],
            crate::ak820_current::CAPS_WORD_SYNC
        );
        let update = |revision: &Value, sync: bool| {
            serde_json::from_value(json!({
                "action": "set", "revision": revision, "sync_caps_word": sync
            }))
            .unwrap()
        };
        let result = process(&data, update(&original["revision"], true));
        if !crate::ak820_current::CAPS_WORD_SYNC {
            assert!(result.is_err());
            return;
        }
        let (_, updated) = result.unwrap();
        let updated = updated.unwrap();
        let (saved, _) = process(&updated, Request::Read {}).unwrap();
        assert_eq!(saved["sync_caps_word"], true);
        assert_eq!(saved["indicator"], original["indicator"]);
        assert!(process(&updated, update(&original["revision"], false)).is_err());
        let (_, cleared) = process(&updated, update(&saved["revision"], false)).unwrap();
        let (read, _) = process(&cleared.unwrap(), Request::Read {}).unwrap();
        assert_eq!(read["sync_caps_word"], false);
        assert_eq!(read["indicator"], original["indicator"]);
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
            ..Default::default()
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
