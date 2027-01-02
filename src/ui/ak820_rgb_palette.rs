use super::*;
use crate::ak820_rgb::{slot_for_matrix, Palette, Rgb, LED_COUNT};
use crate::ak820_rgb_compositor::{Axis, Effect, Layer, QuietHours, Scene, MAX_SCENE_BYTES};
use crate::ak820_rgb_scheduler::Frame;
use crate::ui_icons::Icon;
use chrono::Timelike;
#[path = "ak820_rgb_files.rs"]
mod files;
#[path = "ak820_rgb_keyboard.rs"]
mod keyboard;
use crate::ak820_rgb_layers as layer_preview;
#[path = "ak820_rgb_navigation.rs"]
mod navigation;
#[path = "ak820_rgb_tools.rs"]
pub(super) mod tools;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RgbSection {
    Scenes,
    Music,
    OpenRgb,
    Applications,
}

/// The scene scroll offset must never determine the size of the canvas.
/// On short or narrow screens an inspector shares the vertical scroll area.
#[derive(Clone, Copy, Debug)]
struct SceneLayout {
    canvas_height: f32,
    side_panel: bool,
    show_stack: bool,
    tools_above: bool,
}

impl SceneLayout {
    fn fit(width: f32, room: f32, preview: bool, inspecting: bool) -> Self {
        let legend = if preview { 34. } else { 0. };
        let tools_above = width < 664. || room < 248.;
        let reserve = if width < 664. { 130. } else if room < 330. { 96. } else { 118. };
        let canvas_height = (room - legend - reserve).max(116.);
        let show_stack = !inspecting && width >= 968. && canvas_height >= 218.;
        let side_panel = show_stack || (inspecting && !tools_above);
        Self { canvas_height, side_panel, show_stack, tools_above }
    }
}

#[derive(Clone)]
struct Editor {
    scene: Scene,
    // Preserve the last editable state for undo without copying names,
    // masks and effect stops on every animation tick.
    observed_scene: Option<Scene>,
    // These are view state. Neither field is part of a preset or sent to the device.
    preview_layers: u8,
    visible_frame: Option<Frame>,
    // The dropper can sample a different key without changing the target.
    sampling: bool,
    solo: bool,
    last_view: Option<(u64, u64)>,
    selected: Vec<usize>,
    anchor: Option<usize>,
    draft: [u8; 3],
    detail: Option<tools::Detail>,
    drag_active: bool,
    membership_mode: keyboard::MembershipMode,
    board_gesture: Option<keyboard::BoardGesture>,
    pending_save: bool,
    save_error: bool,
    file: Option<files::Pending>,
    file_note: Option<String>,
    loaded_direct: Option<(u64, crate::ak820_rgb::direct::Snapshot)>,
    // None means no layer matches the selection. Swatches edit a draft for pinning.
    active_layer: Option<usize>,
    undo: Vec<Scene>,
    redo: Vec<Scene>,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            scene: Scene::default(),
            observed_scene: None,
            preview_layers: 0,
            visible_frame: None,
            sampling: false,
            solo: false,
            last_view: None,
            selected: Vec::new(),
            anchor: None,
            draft: [245, 103, 158],
            detail: None,
            drag_active: false,
            membership_mode: keyboard::MembershipMode::Select,
            board_gesture: None,
            pending_save: false,
            save_error: false,
            file: None,
            file_note: None,
            loaded_direct: None,
            active_layer: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl Editor {
    fn history_shortcut(&mut self, ctx: &egui::Context) -> bool {
        if ctx.egui_wants_keyboard_input() {
            return false;
        }
        let command = ctx.input_mut(|input| {
            if input.modifiers.alt {
                return None;
            }
            let mods = egui::Modifiers::COMMAND;
            if input.consume_key(mods | egui::Modifiers::SHIFT, egui::Key::Z) {
                Some(true)
            } else if input.consume_key(mods, egui::Key::Z) {
                Some(false)
            } else {
                None
            }
        });
        match command {
            Some(true) => self.redo_scene(),
            Some(false) => self.undo_scene(),
            None => false,
        }
    }

    fn normalize_active_layer(&mut self) {
        let last = self.scene.layers.len().checked_sub(1);
        self.active_layer = match (self.active_layer, last) {
            (Some(current), Some(last)) => Some(current.min(last)),
            (None, Some(_)) if self.selected.is_empty() => Some(0),
            _ => None,
        };
    }

    fn reset_selection(&mut self) {
        self.selected.clear();
        self.sampling = false;
        self.solo = false;
        self.anchor = None;
        self.active_layer = (!self.scene.layers.is_empty()).then_some(0);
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
        self.redo.push(std::mem::replace(&mut self.scene, previous));
        self.select_group_layer();
        true
    }

    fn redo_scene(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let previous = std::mem::replace(&mut self.scene, next);
        self.store_undo(previous);
        self.select_group_layer();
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
        self.normalize_active_layer();
        let Some(active) = self.active_layer else {
            return false;
        };
        let Some(target) = active.checked_add_signed(direction) else {
            return false;
        };
        if target >= len {
            return false;
        }
        self.scene.layers.swap(active, target);
        self.active_layer = Some(target);
        true
    }

    #[cfg(test)]
    fn set_active_mask_from_selection(&mut self) {
        let Some(layer) = self.active_layer.and_then(|i| self.scene.layers.get_mut(i)) else {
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
        (Effect::Spectrum, true) => "Спектр",
        (Effect::Spectrum, false) => "Spectrum",
        (Effect::Bass, true) => "Бас",
        (Effect::Bass, false) => "Bass",
        (Effect::OpenRgb, _) => "OpenRGB",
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
#[path = "ak820_rgb_library_ui.rs"]
mod library_ui;

#[path = "ak820_rgb_timeline.rs"]
mod timeline;
use timeline::{clock_id, PreviewClock};
pub(super) use timeline::{pause_button, preview_time};

fn animated(scene: &Scene) -> bool {
    animated_view(scene, None)
}

fn animated_view(scene: &Scene, solo: Option<usize>) -> bool {
    scene.layers.iter().enumerate().any(|(i, layer)| {
        solo.map_or(layer.enabled, |selected| i == selected)
            && layer.opacity != 0
            && !layer.mask.is_empty()
            && (layer.effect.feeds().any()
                || matches!(
                    layer.effect,
                    Effect::Wave | Effect::Breathing | Effect::Rain
                ))
    })
}

// Delay until the next quiet-hours endpoint, including the fraction of the
// current minute. A scene without an effective cap has no boundary to redraw.
fn boundary_delay(
    scene: &Scene,
    minute: u16,
    millis_in_minute: u32,
) -> Option<std::time::Duration> {
    let quiet = scene.quiet_hours.as_ref()?;
    if quiet.start_minute >= 1440
        || quiet.end_minute >= 1440
        || quiet.start_minute == quiet.end_minute
        || quiet.brightness
            >= scene
                .base
                .brightness
                .min(crate::ak820_rgb::RGB_MAX_BRIGHTNESS)
    {
        return None;
    }
    let minutes = [quiet.start_minute, quiet.end_minute]
        .into_iter()
        .map(|end| (u32::from(end) + 1440 - u32::from(minute)) % 1440)
        .map(|delta| if delta == 0 { 1440 } else { delta })
        .min()?;
    Some(std::time::Duration::from_millis(
        // Chrono can represent a leap second at the end of a minute.
        (u64::from(minutes) * 60_000).saturating_sub(u64::from(millis_in_minute)),
    ))
}

fn animation_delay(clock: PreviewClock, animated: bool) -> Option<std::time::Duration> {
    (animated && !clock.paused).then_some(std::time::Duration::from_millis(75))
}

pub(super) fn schedule_preview(ui: &egui::Ui, animated: bool, scenes: &[&Scene]) {
    let clock = ui
        .ctx()
        .data(|d| d.get_temp::<PreviewClock>(clock_id()))
        .unwrap_or_default();
    if let Some(delay) = animation_delay(clock, animated) {
        ui.ctx().request_repaint_after(delay);
    }
    if scenes.iter().all(|scene| scene.quiet_hours.is_none()) {
        return;
    }
    let now = chrono::Local::now();
    let minute = (now.hour() * 60 + now.minute()) as u16;
    let millis = now.second() * 1000 + now.nanosecond() / 1_000_000;
    for scene in scenes {
        if let Some(delay) = boundary_delay(scene, minute, millis) {
            ui.ctx().request_repaint_after(delay);
        }
    }
}

// Do not roll back a successful rename if the subsequent directory sync
// fails. A failed save before publication leaves the current settings intact.
fn save_lighting_settings(
    app: &mut EntropyApp,
    settings: AppSettings,
    ru: bool,
) -> Result<(), String> {
    let library = settings.ak820_library.as_deref();
    if let Some(rules) = &settings.ak820_lighting {
        rules.validate_shared(library).map_err(|_| {
            if ru {
                "Проверьте правила программ и ссылки на сцены в библиотеке."
            } else {
                "Check application rules and their links to library scenes."
            }
        })?;
    } else if let Some(library) = library {
        library.validate().map_err(|_| {
            if ru {
                "Проверьте сцены и группы клавиш в библиотеке."
            } else {
                "Check the scenes and key groups in the library."
            }
        })?;
    }
    if app.ak820_demo {
        app.app_settings = settings;
        return Ok(());
    }
    let mut published = false;
    let result = super::app_storage::save_settings_with_commit(&settings, &mut |saved| {
        app.app_settings = saved.clone();
        published = true;
    });
    result.map_err(|_| {
        match (published, ru) {
            (false, true) => "Не удалось сохранить подсветку на компьютере.",
            (false, false) => "Could not save lighting on this computer.",
            (true, true) => "Файл заменён, но подтвердить сохранение не удалось.",
            (true, false) => "File replaced. Could not confirm the save.",
        }
        .to_owned()
    })
}

impl EntropyApp {
    fn scene_draft_pending(&self, ctx: &egui::Context) -> bool {
        let key = egui::util::id_type_map::RawKey::new::<Editor>(self.ak820_editor_id());
        ctx.data(|d| {
            d.get_temp_raw(key)
                .and_then(|v| v.downcast_ref::<Editor>())
                .is_some_and(|e| e.pending_save || e.save_error)
        })
    }

    /// The demo has no persistent settings. Include an unfinished drag in the
    /// in-memory snapshot before a quit decision or a portable settings export.
    pub(super) fn flush_demo_scene(&mut self, ctx: &egui::Context) -> bool {
        if !self.ak820_demo || !self.scene_draft_pending(ctx) {
            return true;
        }
        let id = self.ak820_editor_id();
        let Some(mut editor) = ctx.data_mut(|d| d.remove_temp::<Editor>(id)) else {
            return false;
        };
        if !editor.save_error {
            editor.save_scene(self, self.app_settings.language == crate::i18n::Language::Russian);
        }
        let ready = !editor.pending_save && !editor.save_error;
        ctx.data_mut(|d| d.insert_temp(id, editor));
        ready
    }

    #[cfg(any(windows, test))]
    pub(super) fn unsaved_edits_prevent_install(&self, ctx: &egui::Context) -> bool {
        self.scene_draft_pending(ctx)
            || self.ak820_project_is_dirty()
            || self.ak820_demo_lighting_is_dirty()
    }

    pub(super) fn guard_unsaved_scene_quit(&mut self, ctx: &egui::Context) -> bool {
        let dirty = if self.ak820_demo {
            !self.flush_demo_scene(ctx)
        } else {
            self.scene_draft_pending(ctx)
        };
        if dirty {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("ak820_scene_quit_decision"), true));
            ctx.request_repaint();
        }
        dirty
    }

    pub(super) fn draw_unsaved_scene_quit(&mut self, ctx: &egui::Context) {
        let decision = egui::Id::unique("ak820_scene_quit_decision");
        if !ctx.data(|d| d.get_temp::<bool>(decision).unwrap_or(false)) {
            return;
        }
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let modal = egui::Modal::new(decision).show(ctx, |ui| {
            ui.heading(if ru { "Сцена не сохранена" } else { "Scene not saved" });
            ui.label(if ru { "Сохраните сцену или откажитесь от изменений перед выходом." } else { "Save the scene or discard the changes before quitting." });
            ui.horizontal_wrapped(|ui| (
                ui.button(if ru { "Повторить сохранение" } else { "Retry save" }).clicked(),
                ui.button(if ru { "Продолжить редактирование" } else { "Keep editing" }).clicked(),
                ui.button(if ru { "Не сохранять" } else { "Discard changes" }).clicked(),
            )).inner
        });
        if modal.inner.1 || modal.should_close() {
            ctx.data_mut(|d| d.remove::<bool>(decision));
        } else if modal.inner.0 {
            let id = self.ak820_editor_id();
            if let Some(mut editor) = ctx.data_mut(|d| d.remove_temp::<Editor>(id)) {
                editor.save_scene(self, ru);
                let saved = !editor.pending_save && !editor.save_error;
                ctx.data_mut(|d| d.insert_temp(id, editor));
                if saved {
                    ctx.data_mut(|d| d.remove::<bool>(decision));
                    self.request_explicit_quit(ctx);
                }
            }
        } else if modal.inner.2 {
            ctx.data_mut(|d| {
                d.remove::<bool>(decision);
                d.remove::<Editor>(self.ak820_editor_id());
            });
            self.request_explicit_quit(ctx);
        }
    }

    fn ak820_editor_id(&self) -> egui::Id {
        let profile = self
            .ak820_demo_profile
            .map(|p| p.as_str())
            .unwrap_or("live");
        egui::Id::unique(("ak820-rgb-editor", profile))
    }

    pub(super) fn ak820_scene_preferences_busy(&self, ctx: &egui::Context) -> bool {
        let key = egui::util::id_type_map::RawKey::new::<Editor>(self.ak820_editor_id());
        ctx.data(|d| {
            d.get_temp_raw(key)
                .and_then(|value| value.downcast_ref::<Editor>())
                .is_some_and(|e| e.file.is_some() || e.pending_save || e.save_error)
        })
    }

    pub(super) fn reload_ak820_scene_preferences(&self, ctx: &egui::Context) {
        let id = self.ak820_editor_id();
        ctx.data_mut(|d| d.remove::<Editor>(id));
        apps_ui::reset_selection(ctx, id.with("apps"));
        library_ui::reset(ctx, id.with("extra").with("library"));
    }

    /// Render the real AK820 physical key geometry with colors indexed only by
    /// the pinned matrix-to-LED map. This edits a local preview, not readback.
    pub(super) fn draw_ak820_rgb_palette(&mut self, ui: &mut egui::Ui, section: RgbSection) {
        let id = self.ak820_editor_id();
        // Move the editor out for this pass. Getting a cloned value would also
        // copy up to 32 history entries and every layer mask on each tick.
        let mut e = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<Editor>(id))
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
            self.confirm_rgb_playback(ui.ctx(), ru, true);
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
            e.sampling = false;
            e.solo = false;
            e.board_gesture = None;
            ui.ctx().data_mut(|d| d.insert_temp(id, e));
            return;
        }
        if e.detail != Some(tools::Detail::Layers) {
            e.membership_mode = keyboard::MembershipMode::Select;
        }
        let frame_no = ui.ctx().cumulative_frame_nr();
        if e.last_view.is_none_or(|(session, frame)| {
            session != self.connection_generation || frame_no.saturating_sub(frame) > 1
        }) {
            e.sampling = false;
            e.solo = false;
            e.board_gesture = None;
            e.drag_active = false;
        }
        e.last_view = Some((self.connection_generation, frame_no));
        if e.sampling
            && !self.modal_or_popup_open(ui.ctx())
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            e.sampling = false;
        }
        let before = e.observed_scene.take().unwrap_or_else(|| e.scene.clone());
        let pointer_down = ui.input(|i| i.pointer.primary_down());
        let locked = e.file.is_some();
        let mut history = !locked
            && !pointer_down
            && !self.modal_or_popup_open(ui.ctx())
            && e.history_shortcut(ui.ctx());
        let viewport_top = ui.cursor().top();
        let short = crate::ui_style::ResponsiveViewport::from_ctx(ui.ctx()).short();
        // Keep the keyboard in view on first entry, even with 200% zoom.
        // On demand, anchor the open tool above it in the same scroll area.
        let canvas_first = short && e.detail.is_none() && ui.clip_rect().height() < 182.;
        if !canvas_first {
            ui.add_enabled_ui(!locked, |ui| e.scenes_header(self, ui, id, ru));
            ui.add_space(if short { 2. } else { 6. });
        }
        self.confirm_rgb_playback(ui.ctx(), ru, false);
        let running = self.ak820_rgb_scene_running();
        if running {
            e.preview_layers = 0;
        }
        e.solo &= !running && e.active_layer.is_some_and(|i| i < e.scene.layers.len());
        let solo = e.active_layer.filter(|_| e.solo);
        let mut preview = if running {
            self.ak820_rgb_scene_preview()
        } else {
            schedule_preview(ui, animated_view(&e.scene, solo), &[&e.scene]);
            e.scene
                .render_view(
                    preview_time(ui),
                    local_minute,
                    crate::ak820_rgb::RGB_MAX_BRIGHTNESS,
                    solo,
                )
                .ok()
        };
        if e.preview_layers != 0 {
            let ready = self.ak820_demo
                || (0..6).all(|layer| {
                    (1 | e.preview_layers) & (1 << layer) == 0
                        || self.deferred_device_load.layer_status(layer).ready()
                });
            preview = self.layout.as_ref().filter(|_| ready).and_then(|layout| {
                layer_preview::overlay(
                    layout,
                    1 | e.preview_layers,
                    preview?,
                    e.scene.brightness_at(local_minute),
                )
            });
        }
        e.visible_frame = preview;
        let preview_cap = self
            .ak820_rgb_input_cap(local_minute)
            .unwrap_or_else(|| e.scene.brightness_at(local_minute));
        let toolbar_id = id.with(self.connection_generation);
        if locked || preview_cap == 0 || preview.is_none() {
            e.sampling = false;
        }
        let clip = ui.clip_rect();
        let room = clip.height() - (ui.cursor().top() - viewport_top);
        let width = ui.available_width();
        let layout = SceneLayout::fit(width, room, e.preview_layers != 0, e.detail.is_some());
        let available = layout.canvas_height;
        let stack_visible = layout.show_stack;
        let panel_id = id.with("extra");
        let inspector_above = layout.tools_above && e.detail.is_some();
        if inspector_above {
            e.details(self, ui, ru, false);
            ui.add_space(4.);
            let height = (room - 46.).clamp(162., 310.);
            e.properties(self, ui, panel_id, ru, height);
            ui.add_space(4.);
        }
        let board_top = ui.cursor().top();
        let draw_board = |ui: &mut egui::Ui, editor: &mut Editor, app: &EntropyApp, height| {
            ui.add_enabled_ui(!locked, |ui| {
                if let Some(index) = app.ak820_paint_keyboard_sized(
                    ui,
                    id,
                    preview,
                    None,
                    height,
                    app.ak820_rgb_sampled_layers().unwrap_or_else(|| {
                        if editor.preview_layers != 0 {
                            1 | editor.preview_layers
                        } else {
                            0
                        }
                    }),
                    Some(editor),
                ) {
                    if editor.sampling {
                        editor.sample_key(ui.ctx(), toolbar_id, index, preview_cap);
                    } else {
                        editor.choose_key(index, ui.input(|i| i.modifiers));
                    }
                }
            });
        };
        if layout.side_panel {
            // Keep the keyboard and inspector inside this actual column.
            // Expanding into the parent's clip also claims the scrollbar.
            let (row, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), available),
                egui::Sense::hover(),
            );
            let bounds = row;
            let mut workspace = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("scene-and-properties")
                    .max_rect(bounds)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            workspace.set_clip_rect(clip.intersect(bounds));
            workspace.horizontal_top(|ui| {
                let reserve = if width < 968. { 322. } else if stack_visible || e.detail == Some(tools::Detail::Stack) { 366. } else { 438. };
                let board_width = (ui.available_width() - reserve).clamp(262., 754.);
                ui.allocate_ui_with_layout(
                    egui::vec2(board_width, available),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.set_width(board_width);
                        ui.set_min_height(available);
                        ui.add_space(((available - board_width / 2.75) * 0.5).max(0.));
                        draw_board(ui, &mut e, self, available - 4.);
                    },
                );
                let (rule, _) =
                    ui.allocate_exact_size(egui::vec2(1., available), egui::Sense::hover());
                ui.painter().vline(
                    rule.center().x,
                    rule.y_range(),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), available),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        if stack_visible {
                            ui.add_enabled_ui(!locked, |ui| e.layer_stack(ui, panel_id, ru, available, running));
                        } else {
                            e.properties(self, ui, panel_id, ru, available);
                        }
                    },
                );
            });
        } else {
            let board_h = if short {
                (room - 8.).clamp(86., 184.)
            } else {
                available.clamp(116., 274.)
            };
            draw_board(ui, &mut e, self, board_h);
        }
        let board_rect = egui::Rect::from_x_y_ranges(
            ui.clip_rect().x_range(),
            board_top..=ui.cursor().top(),
        );
        ui.add_space(6.);
        if canvas_first {
            ui.add_enabled_ui(!locked, |ui| e.scenes_header(self, ui, id, ru));
            ui.add_space(4.);
        }
        if layout.tools_above && !inspector_above {
            e.details(self, ui, ru, false);
            if e.detail.is_some() {
                ui.scroll_to_rect(egui::Rect::from_min_size(
                    egui::pos2(ui.min_rect().left(), viewport_top), egui::vec2(1., 1.)
                ), Some(egui::Align::TOP));
            }
            ui.add_space(4.);
        }
        let was_sampling = e.sampling;
        history |= ui
            .add_enabled_ui(!locked, |ui| e.paint_bar(ui, toolbar_id, ru, preview_cap))
            .inner;
        if short && !was_sampling && e.sampling {
            ui.scroll_to_rect(board_rect, Some(egui::Align::Center));
        }
        if room >= 330. && e.detail.is_none() && e.preview_layers == 0 {
            let caption = match (ru, e.active_layer.and_then(|i| e.scene.layers.get(i))) {
                (true, Some(layer)) if layer.effect == Effect::OpenRgb => "Цвета задаёт OpenRGB. Палитра выбирает цвет для закрепления.".into(),
                (false, Some(layer)) if layer.effect == Effect::OpenRgb => "OpenRGB sets the layer colors. Swatches select a color to pin.".into(),
                (true, Some(layer)) => format!("Палитра меняет цвет слоя (клавиш {}). Закрепление добавит верхний слой для выбранных клавиш.", layer.mask.len()),
                (false, Some(layer)) => format!("Swatches recolor this layer ({} keys). Pin color adds a top layer for the selected keys.", layer.mask.len()),
                (true, None) => "Выберите клавиши и цвет, затем нажмите «Закрепить».".into(),
                (false, None) => "Select keys and a color, then click Pin color.".into(),
            };
            if running && self.ak820_rgb_apps_running() && !e.sampling {
                ui.weak(if ru {
                    "Показан кадр активной программы или рабочего стола. Правки меняют сцену рабочего стола."
                } else {
                    "The keyboard shows the active app or desktop. Edits change the desktop scene."
                });
            } else if e.scene.feeds().any() && !running && !e.sampling && solo.is_none() {
                ui.weak(if ru {
                    "Пример с тестовыми данными. Захват звука и сервер OpenRGB выключены."
                } else {
                    "Preview with simulated inputs. Audio capture and the OpenRGB server are off."
                });
            } else if e.sampling {
                ui.label(if ru {
                    "Нажмите клавишу на схеме, чтобы взять её цвет. Esc отменяет выбор."
                } else {
                    "Click a key to sample its color. Press Esc to cancel."
                });
            } else if let Some(i) = solo {
                ui.label(if ru {
                    format!(
                        "Предпросмотр слоя {} поверх основы. Файл сцены включает все слои.",
                        i + 1
                    )
                } else {
                    format!(
                        "Previewing layer {} over the base. Scene files include all layers.",
                        i + 1
                    )
                });
            } else {
                ui.weak(caption);
            }
        }
        if !layout.tools_above {
            ui.add_space(4.);
            e.details(self, ui, ru, stack_visible);
        }
        if e.scene != before {
            ui.ctx().request_repaint();
            if !history && !e.drag_active {
                e.push_undo(before);
            }
            e.drag_active = pointer_down && !history;
            e.pending_save = true;
            if self.ak820_rgb_scene_running() {
                self.ak820_rgb_scene_update(e.scene.clone());
            }
            e.observed_scene = Some(e.scene.clone());
        } else {
            e.observed_scene = Some(before);
        }
        if !pointer_down {
            e.drag_active = false;
            if e.pending_save && !e.save_error {
                e.save_scene(self, ru);
            }
        }
        if e.save_error {
            ui.horizontal_wrapped(|ui| {
                ui.weak(if ru {
                    "Не удалось сохранить сцену на компьютере."
                } else {
                    "Could not save this scene on this computer."
                });
                if tools::tool(
                    ui,
                    Icon::RefreshCw,
                    if ru {
                        "Повторить"
                    } else {
                        "Try again"
                    },
                    106.,
                    true,
                ) {
                    e.save_scene(self, ru);
                }
            });
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, e));
    }
}

impl Editor {
    fn save_scene(&mut self, app: &mut EntropyApp, ru: bool) {
        let mut rules = app.app_settings.ak820_lighting.clone().unwrap_or_default();
        rules.desktop = self.scene.encode_preset().ok();
        self.save_error = rules.desktop.is_none() || apps_ui::save_rules(app, rules, ru).is_err();
        self.pending_save = self.save_error;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsaved_scene_quit_preserves_pending_and_flushes_only_in_demo() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test();
        let id = app.ak820_editor_id();
        ctx.data_mut(|d| d.insert_temp(id, Editor { pending_save: true, ..Default::default() }));
        assert!(app.guard_unsaved_scene_quit(&ctx));
        assert!(ctx.data(|d| d.get_temp::<Editor>(id)).unwrap().pending_save);
        assert!(app.app_settings.ak820_lighting.is_none());
        app.ak820_demo = true;
        assert!(!app.guard_unsaved_scene_quit(&ctx));
        assert!(app.app_settings.ak820_lighting.as_ref().unwrap().desktop.is_some());
        assert!(!app.scene_draft_pending(&ctx));
        ctx.data_mut(|d| d.insert_temp(id, Editor {
            pending_save: true, save_error: true, ..Default::default()
        }));
        assert!(!app.flush_demo_scene(&ctx));
        assert!(app.guard_unsaved_scene_quit(&ctx));
        assert!(app.scene_draft_pending(&ctx));
    }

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
    fn pause_stops_ticks_and_resume_restores_them() {
        let mut clock = PreviewClock::default();
        assert_eq!(animation_delay(clock, false), None);
        assert_eq!(
            animation_delay(clock, true),
            Some(std::time::Duration::from_millis(75))
        );
        clock.toggle(10);
        assert_eq!(animation_delay(clock, true), None);
        clock.toggle(20);
        assert_eq!(
            animation_delay(clock, true),
            Some(std::time::Duration::from_millis(75))
        );
    }

    #[test]
    fn only_enabled_nonempty_nontransparent_animated_layers_need_ticks() {
        let mut scene = Scene::default();
        assert!(!animated(&scene));
        let mut layer = Layer {
            effect: Effect::Wave,
            ..Layer::default()
        };
        scene.layers.push(layer.clone());
        assert!(animated(&scene));
        layer.enabled = false;
        scene.layers[0] = layer.clone();
        assert!(!animated(&scene));
        layer.enabled = true;
        layer.mask.clear();
        scene.layers[0] = layer.clone();
        assert!(!animated(&scene));
        layer.mask.push(0);
        layer.opacity = 0;
        scene.layers[0] = layer.clone();
        assert!(!animated(&scene));
        layer.opacity = 255;
        for effect in [Effect::Solid, Effect::Gradient] {
            layer.effect = effect;
            scene.layers[0] = layer.clone();
            assert!(!animated(&scene));
        }
        for effect in [Effect::Breathing, Effect::Rain] {
            layer.effect = effect;
            scene.layers[0] = layer.clone();
            assert!(animated(&scene));
        }
    }

    #[test]
    fn quiet_hours_schedule_next_boundary_across_midnight() {
        let mut scene = Scene::default();
        scene.base.brightness = 100;
        scene.quiet_hours = Some(QuietHours {
            start_minute: 1320,
            end_minute: 420,
            brightness: 20,
        });
        assert_eq!(
            boundary_delay(&scene, 1319, 30_000),
            Some(std::time::Duration::from_secs(30))
        );
        assert_eq!(
            boundary_delay(&scene, 1319, 60_001),
            Some(std::time::Duration::ZERO)
        );
        assert_eq!(
            boundary_delay(&scene, 1439, 0),
            Some(std::time::Duration::from_secs(421 * 60))
        );
        assert_eq!(
            boundary_delay(&scene, 420, 0),
            Some(std::time::Duration::from_secs(900 * 60))
        );
        scene.quiet_hours.as_mut().unwrap().brightness = 100;
        assert_eq!(boundary_delay(&scene, 420, 0), None);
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
        e.active_layer = Some(0);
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
        e.active_layer = Some(usize::MAX);
        e.set_active_mask_from_selection();
        assert_eq!(
            e.scene
                .layers
                .iter()
                .map(|layer| layer.mask.clone())
                .collect::<Vec<_>>(),
            masks
        );
        assert_eq!(e.active_layer, Some(usize::MAX));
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
        e.active_layer = Some(2);

        e.replace_scene(Scene::default());
        assert_eq!(e.active_layer, None);
        assert!(e.undo_scene());
        assert_eq!(e.scene.layers.len(), 3);
        assert_eq!(e.active_layer, Some(0));
        assert!(!e.move_active_layer(-1));
        assert!(e.redo_scene());
        assert!(e.scene.layers.is_empty());
        assert_eq!(e.active_layer, None);
        assert!(!e.move_active_layer(1));
        assert!(e.undo_scene());
        e.active_layer = Some(usize::MAX);
        assert!(!e.move_active_layer(1));
        assert_eq!(e.active_layer, Some(2));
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


#[cfg(test)]
mod responsive_scene_tests {
    use super::SceneLayout;

    #[test]
    fn small_scenes_show_the_tools_before_the_scrollable_canvas() {
        for (width, height) in [(368., 72.), (512., 137.), (610., 254.), (812., 146.)] {
            for mode in [false, true] {
                let plan = SceneLayout::fit(width, height, false, mode);
                assert!(plan.tools_above);
                assert!(!plan.side_panel);
                assert!(plan.canvas_height >= 116.);
            }
        }
        let medium = SceneLayout::fit(746., 288., false, false);
        assert!(!medium.show_stack && !medium.side_panel && !medium.tools_above);
        let open = SceneLayout::fit(746., 288., false, true);
        assert!(open.side_panel && !open.show_stack);
        let wide = SceneLayout::fit(1120., 470., false, false);
        assert!(wide.show_stack && wide.side_panel);
    }

}
