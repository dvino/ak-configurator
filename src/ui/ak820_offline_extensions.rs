//! In-memory editors for schema03 examples. No device or transport access.
use crate::ak820_qs_versioned_offline::SettingsRecord;
use crate::ak820_typed_storage::{slot_offset, KeyOverride, NonQsExtensions, TapDance};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Extensions {
    settings: SettingsRecord,
    tap_dance: [TapDance; 8],
    key_overrides: [KeyOverride; 8],
}
impl Extensions {
    fn decode_nvm(nvm: &[u8]) -> Result<Self, String> {
        if nvm.len() != 0x2800 || nvm[37..40] != [3, 0x20, 8] {
            return Err("Invalid offline carrier".into());
        }
        let raw = &nvm[0x6a8..0x6c0];
        let settings = crate::ak820_current::decode_settings(raw)?;
        let slots = NonQsExtensions::decode_nvm(nvm)?;
        Ok(Self {
            settings,
            tap_dance: slots.tap_dance,
            key_overrides: slots.key_overrides,
        })
    }
    fn apply_to_nvm(&self, before: &[u8], profile: ProfileId) -> Result<Vec<u8>, String> {
        if profile != ProfileId::Main {
            return Err("Only main is supported".into());
        }
        let old = Self::decode_nvm(before)?;
        let mut after = before.to_vec();
        if self.settings != old.settings {
            after[0x6a8..0x6c0].copy_from_slice(&self.settings.encode());
        }
        for i in 0..8 {
            let at = slot_offset(true, i)?;
            after[at..at + 10].copy_from_slice(&self.tap_dance[i].encode()?);
            let at = slot_offset(false, i)?;
            after[at..at + 10].copy_from_slice(&self.key_overrides[i].encode()?);
        }
        Ok(after)
    }
}
use crate::app::ak820_profile::ProfileId;
use crate::i18n::Language;

#[derive(Clone, Debug)]
pub(crate) struct OfflineExtensions {
    nvm: Vec<u8>,
    draft: Extensions,
    invalid: bool,
}
impl OfflineExtensions {
    pub(crate) fn from_nvm(nvm: &[u8]) -> Result<Self, String> {
        Ok(Self {
            nvm: nvm.to_vec(),
            draft: Extensions::decode_nvm(nvm)?,
            invalid: false,
        })
    }
    pub(crate) fn combo_term(&self) -> u16 {
        self.draft.settings.get(2).expect("QSID 2")
    }
    pub(crate) fn set_combo_term(&mut self, value: u16) -> Result<bool, String> {
        let mut next = self.clone();
        next.draft.settings.set(2, value)?;
        let changed = next.apply(ProfileId::Main);
        if next.invalid {
            return Err("Invalid module draft".into());
        }
        *self = next;
        Ok(changed)
    }
    pub(crate) fn has_invalid_draft(&self) -> bool {
        self.invalid
    }

    pub(crate) fn nvm(&self) -> &[u8] {
        &self.nvm
    }
    /// Validate the complete draft before replacing the in-memory candidate.
    fn apply(&mut self, profile: ProfileId) -> bool {
        match self.draft.apply_to_nvm(&self.nvm, profile) {
            Ok(candidate) => {
                let changed = candidate != self.nvm;
                self.nvm = candidate;
                self.invalid = false;
                changed
            }
            Err(_) => {
                self.invalid = true;
                false
            }
        }
    }
    fn discard(&mut self) {
        // Only validated candidates enter nvm.
        self.draft = Extensions::decode_nvm(&self.nvm).expect("validated offline NVM");
        self.invalid = false;
    }
}
fn text<'a>(language: Language, en: &'a str, ru: &'a str) -> &'a str {
    if language == Language::Russian {
        ru
    } else {
        en
    }
}
#[path = "ak820_offline_extensions/settings.rs"]
mod settings;

impl super::EntropyApp {
    /// Entropy's own editors own the visible slots. A project import replaces
    /// both editor tables together and cannot leave a pending write behind.
    pub(super) fn load_local_editors(&mut self) {
        let Some(extensions) = &self.ak820_offline_extensions else {
            return;
        };
        let model = &extensions.draft;
        self.combo_term = Some(extensions.combo_term());
        self.combo_term_dirty = false;
        self.combo_dirty = false;
        self.keycode_picker.supports_tap_dance = true;
        self.keycode_picker.tap_dance_entries = model
            .tap_dance
            .iter()
            .map(|row| crate::keycode_picker::TapDanceEntry {
                on_tap: row.outputs[0].into(),
                on_hold: row.outputs[1].into(),
                on_double_tap: row.outputs[2].into(),
                on_tap_hold: row.outputs[3].into(),
                tapping_term: row.term,
            })
            .collect();
        self.keycode_picker.tap_dance_dirty = false;
        self.keycode_picker.ak820_key_overrides_supported = true;
        self.key_override_entries = model
            .key_overrides
            .iter()
            .map(|row| super::KeyOverrideEntry {
                trigger: row.trigger.into(),
                replacement: row.replacement.into(),
                native: None,
                layers: row.layers,
                trigger_mods: row.mods,
                negative_mod_mask: row.negative,
                suppressed_mods: row.suppressed,
                options: super::KeyOverrideOptionsState::from_bits(row.options),
            })
            .collect();
        self.selected_key_override = 0;
        self.key_override_pending_slots.clear();
        self.key_override_dirty = false;
        self.key_override_undo_stack.clear();
        self.key_override_pick_target = None;
    }

    /// Check the entire local snapshot before offering it to the file worker.
    /// No device namespace or operation is consulted by this conversion.
    pub(super) fn local_editor_snapshot(&self) -> Result<OfflineExtensions, String> {
        let mut next = self
            .ak820_offline_extensions
            .clone()
            .ok_or("Missing AK820 settings")?;
        if next.invalid
            || self.keycode_picker.tap_dance_entries.len() != 8
            || self.key_override_entries.len() != 8
        {
            return Err("Missing or invalid AK820 editor entries".into());
        }
        let code = |binding| match binding {
            crate::keyboard::KeyBinding::Vial(code) => Ok(code),
            _ => Err("Invalid AK820 binding"),
        };
        for (i, row) in self.keycode_picker.tap_dance_entries.iter().enumerate() {
            next.draft.tap_dance[i] = TapDance {
                outputs: [
                    code(row.on_tap)?,
                    code(row.on_hold)?,
                    code(row.on_double_tap)?,
                    code(row.on_tap_hold)?,
                ],
                term: row.tapping_term,
            };
        }
        for (i, row) in self.key_override_entries.iter().enumerate() {
            if row.native.is_some() {
                return Err("Invalid AK820 replacement".into());
            }
            next.draft.key_overrides[i] = KeyOverride {
                trigger: code(row.trigger)?,
                replacement: code(row.replacement)?,
                layers: if row.layers == u16::MAX {
                    0x3f
                } else {
                    row.layers
                },
                mods: row.trigger_mods,
                negative: row.negative_mod_mask,
                suppressed: row.suppressed_mods,
                options: row.options.bits(),
            };
        }
        next.nvm = next.draft.apply_to_nvm(&next.nvm, ProfileId::Main)?;
        Ok(next)
    }
}

/// Projects own their draft. The connected editor starts from verified values and overlays pending changes.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn show_page(app: &mut super::EntropyApp, ui: &mut egui::Ui, rect: egui::Rect) {
    let lang = app.app_settings.language;
    let title = text(lang, "Key behavior", "Поведение клавиш");
    if app.ak820_demo {
        if let Some(state) = app.ak820_offline_extensions.as_mut() {
            super::settings_page(
                ui,
                rect,
                title,
                text(
                    lang,
                    "Changes stay in this project",
                    "Изменения действуют в этом проекте",
                ),
                |ui| {
                    if settings::show(ui, lang, &mut state.draft.settings, true)
                        && state.apply(ProfileId::Main)
                    {
                        app.combo_term = Some(state.combo_term());
                    }
                    if state.invalid {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            text(
                                lang,
                                "Check the selected values",
                                "Проверьте выбранные значения",
                            ),
                        );
                        if crate::ui_style::action_button(ui, text(lang, "Undo", "Отменить"), true)
                            .clicked()
                        {
                            state.discard();
                        }
                    }
                },
            );
            return;
        }
    } else if let Some(mut loaded) = app.ak820_key_behavior_snapshot().cloned() {
        let editable = !app.ak820_read_only_for_display();
        let pending = app.qmk_settings_write_pending()
            || app.settings_write_task.is_some()
            || !app.settings_write_queue.is_empty();
        for &id in crate::ak820_current::SETTING_IDS {
            if let Some(value) = app
                .pending_qmk_settings_write_value(id)
                .or_else(|| app.pending_settings_write_value(id))
            {
                let _ = loaded.set(id, value);
            }
        }
        let hint = if !editable {
            text(
                lang,
                "Keyboard settings · Read only",
                "Настройки клавиатуры · Только чтение",
            )
        } else if pending {
            text(lang, "Saving changes…", "Сохранение изменений…")
        } else {
            text(
                lang,
                "Changes are saved on the keyboard",
                "Изменения сохраняются в клавиатуре",
            )
        };
        super::settings_page(ui, rect, title, hint, |ui| {
            let previous = loaded.clone();
            if settings::show(ui, lang, &mut loaded, editable) && editable {
                for &id in crate::ak820_current::SETTING_IDS {
                    if let (Ok(old), Ok(new)) = (previous.get(id), loaded.get(id)) {
                        if old != new {
                            app.debounce_key_behavior(ui.ctx(), id, old, new);
                        }
                    }
                }
            }
        });
        return;
    }
    app.main_menu_tab = super::MainMenuTab::Keyboard;
}

#[cfg(test)]
mod current_tests {
    use super::*;
    #[test]
    fn native_editors_and_files_share_every_key_behavior_value() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = super::super::EntropyApp::new_ak820_demo(&cc);
        let export = |app: &super::super::EntropyApp| {
            crate::ak820_offline_project::export_project(
                &app.snapshot_current_ak820_project().unwrap(),
            )
            .unwrap()
        };
        let before = export(&app);
        let draft = app.ak820_offline_extensions.as_mut().unwrap();
        let values = [
            (1, 15),
            (2, 10_000),
            (3, 0x7f),
            (4, 0),
            (6, 60_000),
            (7, 0),
            (18, 1000),
            (19, 999),
            (22, 0),
            (23, 410),
        ];
        for (id, value) in values {
            draft.draft.settings.set(id, value).unwrap();
        }
        assert!(draft.apply(ProfileId::Main));
        app.combo_term = Some(draft.combo_term());
        let after = export(&app);
        assert_ne!(before, after);
        app.import_ak820_project_bytes(&before).unwrap();
        assert_eq!(app.combo_term, Some(40));
        app.import_ak820_project_bytes(&after).unwrap();
        assert_eq!(app.combo_term, Some(10_000));
        let snapshot = app.local_editor_snapshot().unwrap();
        for (id, value) in values {
            assert_eq!(snapshot.draft.settings.get(id).unwrap(), value);
        }
        assert_eq!(after, export(&app));
        assert!(app.undo_ak820_project_import());
        assert_eq!(before, export(&app));
        assert!(app.hid_device.is_none());
    }
    #[test]
    fn defaults_timing_and_v3_boundaries() {
        let mut nvm = vec![0; 0x2800];
        nvm[37..40].copy_from_slice(&[3, 0x20, 8]);
        let mut state = OfflineExtensions::from_nvm(&nvm).unwrap();
        assert_eq!(state.combo_term(), 40);
        assert!(state.set_combo_term(0).unwrap());
        assert_eq!(state.combo_term(), 0);
        assert!(state.set_combo_term(10_000).unwrap());
        assert!(state.set_combo_term(10_001).is_err());
        assert_eq!(
            OfflineExtensions::from_nvm(state.nvm())
                .unwrap()
                .combo_term(),
            10_000
        );
        let mut bad = state.nvm().to_vec();
        bad[0x6aa] = 2;
        assert!(OfflineExtensions::from_nvm(&bad).is_err());
        assert!(state.draft.settings.set(3, 2).is_ok());
        assert!(state.draft.settings.set(3, 127).is_ok());
        assert!(state.draft.settings.set(3, 128).is_err());
        assert!(state.draft.settings.set(3, 0x1d).is_ok());
        assert!(state.draft.settings.set(23, 1001).is_err());
    }
}
