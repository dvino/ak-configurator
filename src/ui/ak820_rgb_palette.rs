use super::*;
use crate::ak820_rgb::{slot_for_matrix, Palette, Rgb, LED_COUNT};
use crate::ak820_rgb_compositor::{Axis, Effect, Layer, QuietHours, Scene, MAX_SCENE_BYTES};
use chrono::Timelike;
#[path = "ak820_rgb_files.rs"]
mod files;
#[path = "ak820_rgb_keyboard.rs"]
mod keyboard;
#[path = "ak820_rgb_tools.rs"]
pub(super) mod tools;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RgbSection {
    Scenes,
    Music,
    OpenRgb,
    Applications,
}

#[derive(Clone)]
struct Editor {
    scene: Scene,
    selected: Vec<usize>,
    anchor: Option<usize>,
    draft: [u8; 3],
    detail: Option<tools::Detail>,
    drag_active: bool,
    pending_save: bool,
    save_error: bool,
    file: Option<files::Pending>,
    file_note: Option<String>,
    loaded_direct: Option<(u64, crate::ak820_rgb::direct::Snapshot)>,
    active_layer: usize,
    undo: Vec<Scene>,
    redo: Vec<Scene>,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            scene: Scene::default(),
            selected: Vec::new(),
            anchor: None,
            draft: [245, 103, 158],
            detail: None,
            drag_active: false,
            pending_save: false,
            save_error: false,
            file: None,
            file_note: None,
            loaded_direct: None,
            active_layer: 0,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl Editor {
    fn normalize_active_layer(&mut self) {
        self.active_layer = self
            .active_layer
            .min(self.scene.layers.len().saturating_sub(1));
    }

    fn store_undo(&mut self, scene: Scene) {
        self.undo.push(scene);
        if self.undo.len() > 32 {
            self.undo.remove(0);
        }
    }

    fn push_undo(&mut self, scene: Scene) {
        self.store_undo(scene);
        self.redo.clear();
    }

    fn undo_scene(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.scene.clone());
        self.scene = previous;
        self.normalize_active_layer();
        true
    }

    fn redo_scene(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.store_undo(self.scene.clone());
        self.scene = next;
        self.normalize_active_layer();
        true
    }

    #[cfg(test)]
    fn replace_scene(&mut self, next: Scene) {
        self.push_undo(self.scene.clone());
        self.scene = next;
        self.normalize_active_layer();
    }

    fn move_active_layer(&mut self, direction: isize) -> bool {
        let len = self.scene.layers.len();
        if self.active_layer >= len {
            self.normalize_active_layer();
        }
        let Some(target) = self.active_layer.checked_add_signed(direction) else {
            return false;
        };
        if target >= len {
            return false;
        }
        self.scene.layers.swap(self.active_layer, target);
        self.active_layer = target;
        true
    }

    #[cfg(test)]
    fn set_active_mask_from_selection(&mut self) {
        let Some(layer) = self.scene.layers.get_mut(self.active_layer) else {
            return;
        };
        layer.mask = normalized_mask(&self.selected);
    }
}

fn normalized_mask(indices: &[usize]) -> Vec<usize> {
    let mut mask: Vec<_> = indices.iter().copied().filter(|&i| i < LED_COUNT).collect();
    mask.sort_unstable();
    mask.dedup();
    mask
}

fn effect_label(effect: Effect, russian: bool) -> &'static str {
    match (effect, russian) {
        (Effect::Solid, true) => "Сплошной",
        (Effect::Gradient, true) => "Градиент",
        (Effect::Wave, true) => "Волна",
        (Effect::Breathing, true) => "Дыхание",
        (Effect::Rain, true) => "Дождь",
        (Effect::Solid, false) => "Solid",
        (Effect::Gradient, false) => "Gradient",
        (Effect::Wave, false) => "Wave",
        (Effect::Breathing, false) => "Breathing",
        (Effect::Rain, false) => "Rain",
    }
}

fn axis_label(axis: Axis, russian: bool) -> &'static str {
    match (axis, russian) {
        (Axis::Horizontal, true) => "По горизонтали",
        (Axis::Vertical, true) => "По вертикали",
        (Axis::Horizontal, false) => "Horizontal",
        (Axis::Vertical, false) => "Vertical",
    }
}

use crate::ak820_rgb_apps::{base_keycodes, Look};

fn base_key_groups() -> [Vec<(u8, u8)>; 6] {
    let keys = base_keycodes();
    let mut groups: [Vec<(u8, u8)>; 6] = std::array::from_fn(|_| Vec::new());
    for (matrix, value) in keys.iter().enumerate() {
        let kc = *value;
        let row = (matrix / 8) as u8;
        let col = (matrix % 8) as u8;
        let group = if [26, 22, 4, 7].contains(&kc) {
            Some(0)
        }
        // WASD
        else if [0x52, 0x51, 0x50, 0x4f].contains(&kc) {
            Some(1)
        }
        // arrows
        else if (0x3a..=0x45).contains(&kc) {
            Some(2)
        }
        // F1-F12
        else if (0x1e..=0x27).contains(&kc) {
            Some(3)
        }
        // number row
        else if [0xe0, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7].contains(&kc) {
            Some(4)
        }
        // modifiers
        else if [0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f, 0x50, 0x51, 0x52, 0x49].contains(&kc) {
            Some(5)
        } else {
            None
        };
        if let Some(g) = group {
            groups[g].push((row, col));
        }
    }
    groups
}

#[path = "ak820_rgb_apps_ui.rs"]
mod apps_ui;

#[derive(Clone, Copy, Default)]
struct PreviewClock {
    paused_at: Option<u64>,
    paused_total: u64,
}
impl PreviewClock {
    fn toggle(&mut self, now: u64) {
        if let Some(at) = self.paused_at.take() {
            self.paused_total = self.paused_total.saturating_add(now.saturating_sub(at));
        } else {
            self.paused_at = Some(now);
        }
    }
    fn sample(self, now: u64) -> u64 {
        self.paused_at
            .unwrap_or(now)
            .saturating_sub(self.paused_total)
    }
}
fn clock_id() -> egui::Id {
    egui::Id::unique("ak820-lighting-preview-time")
}
pub(super) fn pause_button(ui: &mut egui::Ui, ru: bool) {
    let mut clock = ui
        .ctx()
        .data(|d| d.get_temp::<PreviewClock>(clock_id()))
        .unwrap_or_default();
    let label = match (ru, clock.paused_at.is_some()) {
        (true, false) => "Пауза",
        (true, true) => "Продолжить",
        (false, false) => "Pause",
        (false, true) => "Resume",
    };
    if tools::button(ui, label, 116., true) {
        clock.toggle(ui.input(|i| (i.time * 1000.) as u64));
        ui.ctx().data_mut(|d| d.insert_temp(clock_id(), clock));
    }
}

pub(super) fn preview_time(ui: &egui::Ui) -> u64 {
    let clock = ui
        .ctx()
        .data(|d| d.get_temp::<PreviewClock>(clock_id()))
        .unwrap_or_default();
    if clock.paused_at.is_none() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(75));
    }
    clock.sample(ui.input(|input| (input.time * 1000.) as u64))
}

impl EntropyApp {
    fn ak820_editor_id(&self) -> egui::Id {
        let profile = self
            .ak820_demo_profile
            .map(|p| p.as_str())
            .unwrap_or("live");
        egui::Id::unique(("ak820-rgb-editor", profile))
    }

    pub(super) fn ak820_scene_preferences_busy(&self, ctx: &egui::Context) -> bool {
        ctx.data(|d| d.get_temp::<Editor>(self.ak820_editor_id()))
            .is_some_and(|editor| editor.file.is_some() || editor.pending_save || editor.save_error)
    }

    pub(super) fn reload_ak820_scene_preferences(&self, ctx: &egui::Context) {
        let id = self.ak820_editor_id();
        ctx.data_mut(|d| d.remove::<Editor>(id));
        apps_ui::reset_selection(ctx, id.with("apps"));
    }

    /// Render the real AK820 physical key geometry with colors indexed only by
    /// the pinned matrix-to-LED map. This edits a local preview, not readback.
    pub(super) fn draw_ak820_rgb_palette(&mut self, ui: &mut egui::Ui, section: RgbSection) {
        let id = self.ak820_editor_id();
        let mut e = ui
            .ctx()
            .data(|d| d.get_temp::<Editor>(id))
            .unwrap_or_else(|| Editor {
                scene: self
                    .app_settings
                    .ak820_lighting
                    .as_ref()
                    .and_then(|r| r.desktop_scene())
                    .unwrap_or_else(|| Look::Aurora.scene()),
                ..Default::default()
            });
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let local_now = chrono::Local::now();
        let local_minute = (local_now.hour() * 60 + local_now.minute()) as u16;
        if section == RgbSection::Applications {
            apps_ui::apps_page(self, ui, id.with("apps"), &e.scene, ru, local_minute);
        }
        if section == RgbSection::Music {
            self.draw_ak820_rgb_inputs(
                ui,
                &e.scene,
                super::ak820_rgb_inputs::RgbInputSection::Music,
            );
        } else if section == RgbSection::OpenRgb {
            self.draw_ak820_rgb_inputs(
                ui,
                &e.scene,
                super::ak820_rgb_inputs::RgbInputSection::OpenRgb,
            );
        }
        if section != RgbSection::Scenes {
            ui.ctx().data_mut(|d| d.insert_temp(id, e));
            return;
        }
        let before = e.scene.clone();
        let pointer_down = ui.input(|i| i.pointer.primary_down());
        let locked = e.file.is_some();
        let mut history = false;
        ui.add_enabled_ui(!locked, |ui| {
            e.scenes_header(self, ui, id, ru);
            ui.add_space(6.);
            let preview = self
                .ak820_rgb_scene_preview()
                .filter(|_| self.ak820_rgb_scene_running())
                .or_else(|| e.scene.render(preview_time(ui), local_minute).ok());
            if let Some(index) = self.ak820_paint_keyboard(ui, id, preview, Some(&e.selected)) {
                e.choose_key(index, ui.input(|i| i.modifiers));
            }
            ui.add_space(6.);
            history = e.paint_bar(ui, id, ru);
            if ui.ctx().content_rect().height() >= 560. {
                ui.weak(match (ru, e.selected.is_empty()) {
                    (true, true) => "Выберите клавишу или группу, затем нажмите на цвет.",
                    (false, true) => "Select a key or group, then click a color.",
                    (true, false) => "Ctrl добавляет клавишу. Shift выделяет диапазон.",
                    (false, false) => "Ctrl adds a key. Shift selects a range.",
                });
            }
        });
        ui.add_space(4.);
        e.details(self, ui, id.with("extra"), ru);
        if e.scene != before {
            if !history && !e.drag_active {
                e.push_undo(before);
            }
            e.drag_active = pointer_down && !history;
            e.pending_save = true;
            if self.ak820_rgb_scene_running() {
                self.ak820_rgb_scene_update(e.scene.clone());
            }
        }
        if !pointer_down {
            e.drag_active = false;
            if e.pending_save && e.scene.validate().is_ok() {
                e.pending_save = false;
                let mut rules = self.app_settings.ak820_lighting.clone().unwrap_or_default();
                rules.desktop = e.scene.encode_preset().ok();
                e.save_error =
                    rules.desktop.is_none() || apps_ui::save_rules(self, rules, ru).is_err();
            }
        }
        if e.save_error {
            ui.horizontal_wrapped(|ui| {
                ui.weak(if ru {
                    "Не удалось сохранить сцену на компьютере."
                } else {
                    "Could not save this scene on this computer."
                });
                if tools::button(
                    ui,
                    if ru {
                        "Повторить"
                    } else {
                        "Try again"
                    },
                    106.,
                    true,
                ) {
                    e.pending_save = true;
                }
            });
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_pause_does_not_jump_when_resumed() {
        let mut clock = PreviewClock::default();
        assert_eq!(clock.sample(3100), 3100);
        clock.toggle(3100);
        assert_eq!(clock.sample(4021), 3100);
        clock.toggle(5200);
        assert_eq!(clock.sample(5300), 3200);
    }
    #[test]
    fn selection_is_sorted_and_does_not_emit_duplicate_indices() {
        let mut editor = Editor::default();
        editor.choose_key(5, egui::Modifiers::NONE);
        editor.choose_key(1, egui::Modifiers::CTRL);
        assert_eq!(editor.selected, [1, 5]);
        editor.choose_key(4, egui::Modifiers::SHIFT);
        assert_eq!(editor.selected, [1, 2, 3, 4]);
        editor.choose_key(3, egui::Modifiers::COMMAND);
        assert_eq!(editor.selected, [1, 2, 4]);
        editor.choose_key(LED_COUNT, egui::Modifiers::NONE);
        assert_eq!(editor.selected, [1, 2, 4]);
    }

    #[test]
    fn browsing_sections_preserves_scene_and_undo_without_starting_a_source() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        let id = egui::Id::unique(("ak820-rgb-editor", "main"));
        let mut editor = Editor::default();
        editor.push_undo(editor.scene.clone());
        editor.scene.base.brightness = 73;
        editor.selected = vec![3, 7];
        let expected = editor.scene.clone();
        cc.egui_ctx.data_mut(|d| d.insert_temp(id, editor));
        for language in crate::i18n::Language::ALL {
            app.app_settings.language = language;
            for section in [
                RgbSection::Scenes,
                RgbSection::Music,
                RgbSection::OpenRgb,
                RgbSection::Scenes,
            ] {
                let _ = crate::app::discard_texture_deltas(cc.egui_ctx.run_ui(
                    egui::RawInput::default(),
                    |ui| {
                        ui.push_id(format!("{section:?}"), |ui| {
                            app.draw_ak820_rgb_palette(ui, section)
                        });
                    },
                ));
                let saved = cc.egui_ctx.data(|d| d.get_temp::<Editor>(id).unwrap());
                assert_eq!(saved.scene, expected);
                assert_eq!(saved.selected, vec![3, 7]);
                assert_eq!(saved.undo.len(), 1);
                assert!(!app.ak820_rgb_scene_running());
                assert!(app.hid_device.is_none());
            }
        }
    }
    #[test]
    fn mapping_resolves_physical_rows_and_encoder_press_is_unlit() {
        assert_eq!(slot_for_matrix(0, 0), Some(0));
        assert_eq!(slot_for_matrix(13, 0), None);
        assert_eq!(slot_for_matrix(15, 7), None);
        assert_eq!(slot_for_matrix(16, 0), None);
        assert_eq!(slot_for_matrix(0, 8), None);
    }

    #[test]
    fn editor_history_is_bounded_and_restores_scene_snapshots() {
        let mut e = Editor::default();
        for i in 0..40 {
            e.push_undo(e.scene.clone());
            e.scene.base.brightness = i as u8;
        }
        assert_eq!(e.undo.len(), 32);
        assert!(e.undo_scene());
        assert_eq!(e.scene.base.brightness, 38);
        assert!(e.redo_scene());
        assert_eq!(e.scene.base.brightness, 39);
    }

    #[test]
    fn mask_normalization_handles_empty_duplicates_and_invalid_indices() {
        let mut e = Editor::default();
        e.scene.layers.push(Layer::default());
        e.selected = vec![4, 1, 4, LED_COUNT, 1];
        e.set_active_mask_from_selection();
        assert_eq!(e.scene.layers[0].mask, vec![1, 4]);
        e.selected.clear();
        e.set_active_mask_from_selection();
        assert!(e.scene.layers[0].mask.is_empty());
        assert!(Scene::decode_preset("{bad json").is_err());
        e.scene.layers.push(Layer {
            mask: vec![2, 3],
            ..Layer::default()
        });
        e.selected = vec![LED_COUNT - 1, usize::MAX, 0, LED_COUNT - 1];
        e.set_active_mask_from_selection();
        assert_eq!(e.scene.layers[0].mask, vec![0, LED_COUNT - 1]);
        assert_eq!(e.scene.layers[1].mask, vec![2, 3]);
        let masks: Vec<_> = e
            .scene
            .layers
            .iter()
            .map(|layer| layer.mask.clone())
            .collect();
        e.active_layer = usize::MAX;
        e.set_active_mask_from_selection();
        assert_eq!(
            e.scene
                .layers
                .iter()
                .map(|layer| layer.mask.clone())
                .collect::<Vec<_>>(),
            masks
        );
        assert_eq!(e.active_layer, usize::MAX);
        e.scene.layers.clear();
        e.set_active_mask_from_selection();
        assert!(e.scene.layers.is_empty());
        assert_eq!(
            e.selected,
            vec![LED_COUNT - 1, usize::MAX, 0, LED_COUNT - 1]
        );
    }

    #[test]
    fn imported_scene_replaces_current_scene_and_remains_undoable() {
        let mut e = Editor::default();
        e.scene.base.brightness = 81;
        let imported = Scene {
            base: Palette {
                brightness: 42,
                ..Palette::default()
            },
            ..Scene::default()
        };
        e.replace_scene(imported);
        assert_eq!(e.scene.base.brightness, 42);
        assert!(e.undo_scene());
        assert_eq!(e.scene.base.brightness, 81);
        assert!(e.redo_scene());
        assert_eq!(e.scene.base.brightness, 42);
    }

    #[test]
    fn active_layer_stays_valid_after_import_and_undo() {
        let mut e = Editor::default();
        e.scene.layers = vec![Layer::default(), Layer::default(), Layer::default()];
        e.active_layer = 2;

        e.replace_scene(Scene::default());
        assert_eq!(e.active_layer, 0);
        assert!(e.undo_scene());
        assert_eq!(e.scene.layers.len(), 3);
        assert!(e.active_layer < e.scene.layers.len());
        assert!(!e.move_active_layer(-1));
        assert!(e.redo_scene());
        assert!(e.scene.layers.is_empty());
        assert_eq!(e.active_layer, 0);
        assert!(!e.move_active_layer(1));
        assert!(e.undo_scene());
        e.active_layer = usize::MAX;
        assert!(!e.move_active_layer(1));
        assert_eq!(e.active_layer, 2);
    }

    #[test]
    fn effect_and_axis_controls_have_russian_labels() {
        assert_eq!(effect_label(Effect::Breathing, true), "Дыхание");
        assert_eq!(effect_label(Effect::Breathing, false), "Breathing");
        assert_eq!(axis_label(Axis::Vertical, true), "По вертикали");
    }

    #[test]
    fn invalid_quiet_hours_are_rejected_before_live_start() {
        let scene = Scene {
            quiet_hours: Some(QuietHours {
                start_minute: 480,
                end_minute: 480,
                brightness: 32,
            }),
            ..Scene::default()
        };
        assert!(scene.validate().is_err());
    }
}
