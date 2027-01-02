//! Local, demo-only project portability. No device session or backup archive.
use super::{Ak820OfflineProfileProject, EntropyApp};

use std::path::Path;

const MAX_PROJECT_BYTES: u64 = 2 * 1024 * 1024;
const WINDOW_ID: &str = "ak820_local_project_open";
const DECISION_ID: &str = "ak820_unsaved_project_decision";

#[derive(Clone)]
enum DeferredAction {
    Quit,
    Import(std::sync::Arc<Vec<u8>>),
}

#[derive(Clone)]
struct UnsavedDecision {
    action: DeferredAction,
    saving: bool,
    lighting_dirty: bool,
    project_dirty: bool,
}

pub(super) fn guard_quit(app: &EntropyApp, ctx: &egui::Context) -> bool {
    if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("ak820_discard_quit"))).unwrap_or(false) {
        return false;
    }
    if ctx.data(|d| d.get_temp::<UnsavedDecision>(egui::Id::unique(DECISION_ID)).is_some()) {
        return true;
    }
    let lighting_dirty = app.ak820_demo_lighting_is_dirty();
    let project_dirty = app.ak820_project_is_dirty();
    if !project_dirty && !lighting_dirty {
        return false;
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(DECISION_ID), UnsavedDecision {
        action: DeferredAction::Quit, saving: false, lighting_dirty, project_dirty,
    }));
    ctx.request_repaint();
    true
}

#[cfg(not(target_arch = "wasm32"))]
fn finish_deferred(app: &mut EntropyApp, ctx: &egui::Context, saved: bool) {
    let id = egui::Id::unique(DECISION_ID);
    let decision = ctx.data_mut(|d| {
        let decision = d.get_temp::<UnsavedDecision>(id);
        d.remove::<UnsavedDecision>(id);
        decision
    });
    let Some(decision) = decision else { return };
    if !saved {
        return;
    }
    if app.ak820_project_is_dirty() {
        project_message(app, ctx, "The project changed while saving. Save it again before continuing.", "Проект изменился во время сохранения. Сохраните его ещё раз, прежде чем продолжить.");
        return;
    }
    match decision.action {
        DeferredAction::Quit => app.request_explicit_quit(ctx),
        DeferredAction::Import(raw) => apply_deferred_import(app, ctx, &raw),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn draw_unsaved_decision(app: &mut EntropyApp, ctx: &egui::Context) {
    let id = egui::Id::unique(DECISION_ID);
    let Some(mut decision) = ctx.data(|d| d.get_temp::<UnsavedDecision>(id)) else { return };
    if decision.saving {
        // Keep the save form reachable until it finishes or is cancelled.
        app.main_menu_tab = super::MainMenuTab::Settings;
        app.settings_tab = super::SettingsTab::OfflineProject;
        return;
    }
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    let tr = |en, ru_text| if ru { ru_text } else { en };
    let dialog_busy = app.pending_file_dialog.is_some() || app.import_pending();
    let modal = egui::Modal::new(id).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 48.0).clamp(100.0, 508.0));
        ui.spacing_mut().item_spacing.y = 7.0;
        ui.heading(tr("Save changes?", "Сохранить изменения?"));
        let project_dirty = decision.project_dirty;
        let mut choice = (false, false, false, false);
        egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 90.0).max(80.0)).show(ui, |ui| {
            if project_dirty { ui.label(tr("The offline project has unsaved changes.", "В офлайн-проекте есть несохранённые изменения.")); }
            if decision.lighting_dirty {
                ui.label(tr("Lighting changes are unsaved. Export includes scenes and application rules with local paths.", "Изменения подсветки не сохранены. В файл настроек войдут сцены и правила приложений с локальными путями."));
                if matches!(&decision.action, DeferredAction::Quit) {
                    ui.label(tr("After exporting, choose Quit again to continue.", "После экспорта снова выберите выход, чтобы продолжить."));
                }
            }
            if dialog_busy {
                ui.label(tr("Finish the open file dialog before continuing.", "Сначала завершите работу с открытым файлом."));
            }
            ui.horizontal_wrapped(|ui| {
                if project_dirty {
                    choice.0 = ui.add_enabled(!dialog_busy, egui::Button::new(tr("Save project…", "Сохранить проект…"))).clicked();
                }
                if decision.lighting_dirty {
                    choice.3 = ui.add_enabled(!dialog_busy, egui::Button::new(tr("Export settings…", "Экспорт настроек…"))).clicked();
                }
                choice.1 = ui.add_enabled(!dialog_busy, egui::Button::new(tr("Discard changes", "Не сохранять"))).clicked();
                choice.2 = ui.button(tr("Keep editing", "Продолжить редактирование")).clicked();
            });
        });
        choice
    });
    if modal.inner.2 || modal.should_close() {
        ctx.data_mut(|d| d.remove::<UnsavedDecision>(id));
    } else if modal.inner.1 {
        ctx.data_mut(|d| d.remove::<UnsavedDecision>(id));
        match decision.action {
            DeferredAction::Quit => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique("ak820_discard_quit"), true));
                app.request_explicit_quit(ctx);
            }
            DeferredAction::Import(raw) => apply_deferred_import(app, ctx, &raw),
        }
    } else if modal.inner.3 {
        app.export_entsettings_dialog();
        if app.pending_file_dialog.is_some() {
            ctx.data_mut(|d| d.remove::<UnsavedDecision>(id));
        }
    } else if modal.inner.0 {
        decision.saving = true;
        ctx.data_mut(|d| d.insert_temp(id, decision));
        app.main_menu_tab = super::MainMenuTab::Settings;
        app.settings_tab = super::SettingsTab::OfflineProject;
        open(ctx);
        let mut form = PathEntry { save: true, generation: app.connection_generation,
            profile: app.ak820_demo_profile, ..Default::default() };
        if super::file_browser::FileBrowser::native_available(app) {
            form.browser = Some(std::sync::Arc::new(std::sync::Mutex::new(
                choose_project_file(app, true, "project.ak820project.json", ctx))));
            form.native_started = true;
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("ak820_local_project_path_entry"), form));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn project_message(app: &EntropyApp, ctx: &egui::Context, en: &str, ru: &str) {
    let message = if app.app_settings.language == crate::i18n::Language::Russian { ru } else { en };
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("ak820_local_project_message"), message.to_owned()));
}

#[cfg(not(target_arch = "wasm32"))]
fn show_import_error(app: &EntropyApp, ctx: &egui::Context, error: &crate::ak820_offline_project::ImportDiagnostic) {
    use crate::ak820_offline_project::{AssignmentLocation, ImportDiagnostic};
    use std::fmt::Write as _;
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    let (ImportDiagnostic::Incompatible { total, shown }, Some(layout)) = (error, app.layout.as_ref()) else {
        return project_message(app, ctx,
            "Could not open this file. Check its format and firmware version.",
            "Не удалось открыть файл. Проверьте формат и версию прошивки.");
    };
    let mut message = if ru {
        format!("Проект не открыт. Несовместимых назначений — {total}.")
    } else {
        format!("Project not opened. Incompatible assignments found — {total}.")
    };
    for item in shown {
        let (index, encoder) = match item.location {
            AssignmentLocation::Matrix(index) => (index, false),
            AssignmentLocation::Encoder(index) => (index, true),
        };
        let name = app.ak820_position_label(layout, index, encoder);
        let layer = if ru { "Слой" } else { "Layer" };
        let _ = write!(message, "\n{layer} {} · {name} · 0x{:04X}", item.layer, item.code);
    }
    if *total > shown.len() {
        let more = *total - shown.len();
        let _ = write!(message, "\n{} {more}", if ru { "И ещё" } else { "More" });
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("ak820_local_project_message"), message));
}

#[cfg(not(target_arch = "wasm32"))]
fn accept_opened_project(app: &mut EntropyApp, ctx: &egui::Context, raw: Vec<u8>) {
    // Defer only a fully validated file. Revalidate it against a fresh snapshot
    // after the save/discard decision. A clean project needs just one parse.
    if !app.ak820_project_is_dirty() {
        return apply_deferred_import(app, ctx, &raw);
    }
    let validation = app.snapshot_current_ak820_project()
        .map_err(crate::ak820_offline_project::ImportDiagnostic::from)
        .and_then(|current| crate::ak820_offline_project::import_project_diagnostic(&raw, current));
    match validation {
        Err(error) => show_import_error(app, ctx, &error),
        Ok(_) => {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique(DECISION_ID), UnsavedDecision {
                action: DeferredAction::Import(std::sync::Arc::new(raw)),
                saving: false, lighting_dirty: false, project_dirty: true,
            }));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_deferred_import(app: &mut EntropyApp, ctx: &egui::Context, raw: &[u8]) {
    match app.import_ak820_project_bytes_diagnostic(raw) {
        Ok(()) => project_message(app, ctx, "Project opened", "Проект открыт"),
        Err(error) => show_import_error(app, ctx, &error),
    }
}

pub(crate) fn open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(WINDOW_ID), true));
}
pub(crate) fn close(ctx: &egui::Context) {
    if is_busy(ctx) {
        return;
    }
    ctx.data_mut(|d| {
        if d.get_temp::<UnsavedDecision>(egui::Id::unique(DECISION_ID)).is_some_and(|decision| decision.saving) {
            d.remove::<UnsavedDecision>(egui::Id::unique(DECISION_ID));
        }
        d.insert_temp(egui::Id::unique(WINDOW_ID), false);
        #[cfg(not(target_arch = "wasm32"))]
        {
            d.remove::<PathEntry>(egui::Id::unique("ak820_local_project_path_entry"));
        }
    });
}
pub(crate) fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::unique(WINDOW_ID))
            .unwrap_or(false)
    })
}

impl EntropyApp {
    fn demo_lighting_snapshot(&self) -> Option<([u8; 32], [u8; 32])> {
        use sha2::{Digest, Sha256};
        let rules = self.app_settings.ak820_lighting.as_ref();
        let desktop = rules.and_then(|r| r.desktop.as_deref()).unwrap_or_default();
        let bindings = rules.map_or(&[][..], |r| r.entries.as_slice());
        let mut other = Sha256::new();
        // Compare only the portable lighting fields. A full desktop scene and
        // all the other preferences can be exported independently.
        serde_json::to_writer(&mut other, &(
            bindings, &self.app_settings.ak820_library, &self.app_settings.ak820_music,
        )).ok()?;
        Some((Sha256::digest(desktop.as_bytes()).into(), other.finalize().into()))
    }

    pub(crate) fn acknowledge_demo_lighting(&mut self) {
        if self.ak820_demo { self.ak820_demo_lighting_baseline = self.demo_lighting_snapshot(); }
    }

    pub(crate) fn acknowledge_demo_scene(&mut self, scene: &crate::ak820_rgb_compositor::Scene) {
        if !self.ak820_demo { return; }
        use sha2::{Digest, Sha256};
        let Ok(encoded) = scene.encode_preset() else { return };
        let desktop = self.app_settings.ak820_lighting.as_ref().and_then(|r| r.desktop.as_deref());
        if desktop == Some(encoded.as_str()) {
            if let Some((baseline, _)) = self.ak820_demo_lighting_baseline.as_mut() {
                *baseline = Sha256::digest(encoded.as_bytes()).into();
            }
        }
    }

    pub(crate) fn ak820_demo_lighting_is_dirty(&self) -> bool {
        self.ak820_demo && match (&self.ak820_demo_lighting_baseline, self.demo_lighting_snapshot()) {
            (Some(baseline), Some(current)) => *baseline != current,
            _ => true,
        }
    }

    pub(crate) fn ak820_project_digest(&self) -> Result<[u8; 32], String> {
        use sha2::{Digest, Sha256};
        let project = self.snapshot_current_ak820_project()?;
        let bytes = crate::ak820_offline_project::export_project(&project)?;
        Ok(Sha256::digest(bytes).into())
    }

    pub(crate) fn ak820_project_is_dirty(&self) -> bool {
        self.ak820_demo && match (self.ak820_project_baseline, self.ak820_project_digest()) {
            (Some(baseline), Ok(current)) => baseline != current,
            _ => true,
        }
    }

    fn editing_current_demo_layer(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        { self.editing_layer_generation == Some(self.connection_generation) }
        #[cfg(target_arch = "wasm32")]
        { true }
    }

    pub(crate) fn snapshot_current_ak820_project(
        &self,
    ) -> Result<Ak820OfflineProfileProject, String> {
        if !self.ak820_demo {
            return Err("Offline projects require demo mode".into());
        }
        let mut layout = self.layout.clone().ok_or("Offline layout is unavailable")?;
        let mut layer_names = self.layer_names.clone();
        // Window close, Ctrl+Q or a completed import can precede focus loss
        // in the layer field. Use the same draft for the digest, Save and Undo.
        if let Some(i) = self.editing_layer.filter(|&i| {
            !self.application_layout_editor_active && self.editing_layer_layout_id.is_none()
                && i < self.layer_count && self.editing_current_demo_layer()
        }) {
            let name = self.editing_layer_text.trim();
            if !name.is_empty() && name.chars().count() <= super::layout_layer_switcher::LAYER_NAME_LIMIT {
                layer_names.resize(self.layer_count, String::new());
                layer_names[i] = name.into();
                layout.layer_names.clone_from(&layer_names);
            }
        }
        Ok(Ak820OfflineProfileProject {
            profile: self.ak820_demo_profile.ok_or("Project is unavailable")?,
            layout,
            macro_texts: self.keycode_picker.macro_texts.clone(),
            macro_actions: self.keycode_picker.macro_actions.clone(),
            macro_names: self.keycode_picker.macro_names.clone(),
            macro_descriptions: self.keycode_picker.macro_descriptions.clone(),
            combo_entries: self.combo_entries.clone(),
            combo_names: self.combo_names.clone(),
            combo_colors: self.combo_colors.clone(),
            combo_term: self.combo_term,
            layer_names,
            rgb_settings: self.rgb_settings.clone(),
            combo_descriptions: self.combo_descriptions.clone(),
            tap_dance_names: self.keycode_picker.tap_dance_names.clone(),
            tap_dance_descriptions: self.keycode_picker.tap_dance_descriptions.clone(),
            key_override_names: self.key_override_names.clone(),
            key_override_descriptions: self.key_override_descriptions.clone(),
            alt_repeat_names: self.alt_repeat_names.clone(),
            alt_repeat_descriptions: self.alt_repeat_descriptions.clone(),
            extensions: Some(self.local_editor_snapshot()?),
        })
    }

    pub(crate) fn import_ak820_project_bytes(&mut self, raw: &[u8]) -> Result<(), String> {
        self.import_ak820_project_bytes_diagnostic(raw).map_err(|error| error.to_string())
    }

    fn import_ak820_project_bytes_diagnostic(&mut self, raw: &[u8]) -> std::result::Result<(), crate::ak820_offline_project::ImportDiagnostic> {
        let current = self.snapshot_current_ak820_project()?;
        let imported = crate::ak820_offline_project::import_project_diagnostic(raw, current.clone())?;
        self.ak820_offline_import_undo = Some(current);
        self.apply_ak820_project(imported);
        self.ak820_project_baseline = self.ak820_project_digest().ok();
        Ok(())
    }

    pub(crate) fn undo_ak820_project_import(&mut self) -> bool {
        if !self.ak820_demo {
            return false;
        }
        let Some(previous) = self.ak820_offline_import_undo.take() else {
            return false;
        };
        self.apply_ak820_project(previous);
        true
    }

    pub(super) fn apply_ak820_project(&mut self, project: Ak820OfflineProfileProject) {
        #[cfg(not(target_arch = "wasm32"))]
        self.ak820_rgb_scene_stop();
        self.layout = Some(project.layout);
        self.keycode_picker.macro_texts = project.macro_texts;
        self.keycode_picker.macro_actions = project.macro_actions;
        self.keycode_picker.macro_names = project.macro_names;
        self.keycode_picker.macro_descriptions = project.macro_descriptions;
        self.combo_entries = project.combo_entries;
        self.combo_synced_entries = self.combo_entries.clone();
        self.combo_names = project.combo_names;
        self.combo_colors = project.combo_colors;
        self.combo_term = project.combo_term;
        self.layer_names = project.layer_names;
        self.keycode_picker.layer_names = self.layer_names.clone();
        self.rgb_settings = project.rgb_settings;
        self.ak820_offline_extensions = project.extensions;
        self.combo_descriptions = project.combo_descriptions;
        self.keycode_picker.tap_dance_names = project.tap_dance_names;
        self.keycode_picker.tap_dance_descriptions = project.tap_dance_descriptions;
        self.key_override_names = project.key_override_names;
        self.key_override_descriptions = project.key_override_descriptions;
        self.alt_repeat_names = project.alt_repeat_names;
        self.alt_repeat_descriptions = project.alt_repeat_descriptions;
        self.load_local_editors();
        self.keycode_picker.reset_offline_profile_context();
        self.undo_stack.clear();
        self.assignment_redo.clear();
        self.assignment_baselines.clear();
        self.layer_clipboard = None;
        self.editing_layer = None;
        self.editing_layer_text.clear();
        self.editing_layer_layout_id = None;
        self.editing_layer_device_key = None;
        self.editing_layer_focus_requested = false;
        self.selected_layer = 0;
        self.selected_key = None;
        self.selected_encoder = None;
        self.pending_handed_swap = None;
        self.pending_middle_click_assignments.clear();
        self.pending_layout_undo = false;
        self.combo_undo_stack.clear();
        self.selected_combo = 0;
        self.combo_pick_target = None;
        self.key_override_undo_stack.clear();
        self.key_override_pick_target = None;
        self.alt_repeat_undo_stack.clear();
        self.alt_repeat_pick_target = None;
    }
}

fn read_project(path: &Path) -> Result<Vec<u8>, String> {
    super::file_browser::read_sized_file(path, MAX_PROJECT_BYTES)
}
use super::file_browser::write_new_file as write_project;

#[cfg(not(target_arch = "wasm32"))]
enum FileOutcome {
    Cancelled,
    Saved([u8; 32]),
    Loaded(Vec<u8>),
}

#[cfg(not(target_arch = "wasm32"))]
fn run_file_operation(
    save: bool,
    path: Option<std::path::PathBuf>,
    exported: Option<Vec<u8>>,
) -> Result<FileOutcome, String> {
    let Some(path) = path else {
        return Ok(FileOutcome::Cancelled);
    };
    if save {
        use sha2::{Digest, Sha256};
        let bytes = exported.as_deref().ok_or("Export snapshot is unavailable")?;
        write_project(
            &path,
            bytes,
        )?;
        Ok(FileOutcome::Saved(Sha256::digest(bytes).into()))
    } else {
        Ok(FileOutcome::Loaded(read_project(&path)?))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn receive_file_result(
    result: Result<Result<FileOutcome, String>, std::sync::mpsc::TryRecvError>,
) -> Option<Result<FileOutcome, String>> {
    match result {
        Ok(result) => Some(result),
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            Some(Err("Local project operation worker disconnected".to_owned()))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
static FILE_WORKER_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(target_arch = "wasm32"))]
struct WorkerPermit(&'static std::sync::atomic::AtomicBool);

#[cfg(not(target_arch = "wasm32"))]
impl WorkerPermit {
    fn acquire(busy: &'static std::sync::atomic::AtomicBool) -> Option<Self> {
        busy.compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::Acquire,
            std::sync::atomic::Ordering::Relaxed,
        )
        .ok()
        .map(|_| Self(busy))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WorkerPermit {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
struct PendingDialog {
    generation: u64,
    profile: Option<super::ak820_profile::ProfileId>,
    result:
        std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<Result<FileOutcome, String>>>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Default)]
struct PathEntry {
    save: bool,
    path: String,
    confirm: bool,
    generation: u64,
    profile: Option<super::ak820_profile::ProfileId>,
    browser: Option<std::sync::Arc<std::sync::Mutex<super::file_browser::FileBrowser>>>,
    browser_error: bool,
    native_started: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl PathEntry {
    // The native Open/Save dialog already asks for a filename and explicit
    // confirmation. A directory or a typed path still needs the in-app form.
    fn finish_browser(&mut self, result: super::file_browser::BrowserResult) -> Option<bool> {
        use super::file_browser::BrowserResult;
        let native = std::mem::take(&mut self.native_started);
        let confirmed =
            native && matches!(&result, BrowserResult::Selected(path) if path.is_absolute());
        self.select(result);
        (confirmed && !self.browser_error).then_some(self.save)
    }

    fn select(&mut self, result: super::file_browser::BrowserResult) {
        use super::file_browser::BrowserResult;
        let selected = match result {
            BrowserResult::Cancelled => None,
            BrowserResult::Selected(path) => Some((path, false)),
            BrowserResult::Directory(path) if self.save => Some((path, true)),
            _ => None,
        };
        if let Some((mut path, directory)) = selected {
            if directory {
                path.push("");
            }
            if let Some(path) = path.to_str() {
                self.path = path.to_owned();
                self.confirm = false;
                self.browser_error = false;
            } else {
                self.path.clear();
                self.browser_error = true;
            }
        }
        self.browser = None;
    }
}

pub(crate) fn is_busy(ctx: &egui::Context) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        ctx.data(|d| {
            d.get_temp::<PendingDialog>(egui::Id::unique("ak820_local_project_dialog"))
                .is_some()
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        false
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn choose_project_file(
    app: &mut EntropyApp,
    save: bool,
    filename: &str,
    ctx: &egui::Context,
) -> super::file_browser::FileBrowser {
    use super::file_browser::{BrowserMode, FileBrowser};
    let directory = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    if save {
        FileBrowser::save(app, directory, filename, ctx)
    } else {
        FileBrowser::pick(app, directory, BrowserMode::File, ctx)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn project_file_actions(ui: &mut egui::Ui, caption: &str, open: &str, save: &str) -> Option<bool> {
    use crate::ui_icons::Icon;
    use crate::ui_style::{icon_button, settings_list_row, ResponsiveMetrics};
    let metrics = ResponsiveMetrics::from_ctx(ui.ctx());
    let row_width = ui.available_width();
    let controls = (row_width * 0.62).min(metrics.value(280.0));
    let gap = metrics.value(8.0);
    let mut choice = None;
    settings_list_row(
        ui,
        row_width,
        metrics.settings_row_height(),
        caption,
        true,
        controls,
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let size = egui::vec2((controls - gap) * 0.5, metrics.settings_control_height());
            if icon_button(ui, Icon::FolderOpen, open, size, true).clicked() {
                choice = Some(false);
            }
            if icon_button(ui, Icon::Save, save, size, true).clicked() {
                choice = Some(true);
            }
        },
    );
    choice
}

/// Render in the main content area while this page is open.
pub(crate) fn show_page(app: &mut EntropyApp, ui: &mut egui::Ui, rect: egui::Rect) {
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    super::settings_page(
        ui,
        rect,
        if ru {
            "Офлайн-проект"
        } else {
            "Offline project"
        },
        if ru {
            "Изменения сохраняются только в файл"
        } else {
            "Changes are saved to a file on this computer"
        },
        |ui| show(app, ui),
    );
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn poll_project_worker(app: &mut EntropyApp, ctx: &egui::Context) {
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    let tr = |en, ru_text| if ru { ru_text } else { en };
    let pending_id = egui::Id::unique("ak820_local_project_dialog");
    let message_id = egui::Id::unique("ak820_local_project_message");
        let pending = ctx.data(|d| d.get_temp::<PendingDialog>(pending_id));
        if let Some(pending) = &pending {
            let result = receive_file_result(pending.result.lock().unwrap().try_recv());
            if let Some(result) = result {
                ctx.data_mut(|d| d.remove::<PendingDialog>(pending_id));
                if !is_open(ctx)
                    || !app.ak820_demo
                    || pending.generation != app.connection_generation
                    || pending.profile != app.ak820_demo_profile
                {
                    finish_deferred(app, ctx, false);
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            message_id,
                            tr(
                                "Project changed; result discarded",
                                "Проект изменился; результат отклонён",
                            )
                            .to_owned(),
                        )
                    });
                } else {
                    match result {
                        Err(_) => {
                            finish_deferred(app, ctx, false);
                            ctx.data_mut(|d| d.insert_temp(message_id, tr("Could not read or save the project file. Check the path and permissions; saving requires a new file.", "Не удалось прочитать или сохранить файл проекта. Проверьте путь и права доступа; для сохранения нужен новый файл.").to_owned()));
                        }
                        Ok(FileOutcome::Loaded(raw)) => accept_opened_project(app, ctx, raw),
                        Ok(FileOutcome::Saved(digest)) => {
                            app.ak820_project_baseline = Some(digest);
                            ctx.data_mut(|d| {
                                d.insert_temp(
                                    message_id,
                                    tr("Project saved", "Проект сохранён").to_owned(),
                                );
                            });
                            finish_deferred(app, ctx, true);
                        }
                        Ok(FileOutcome::Cancelled) => { finish_deferred(app, ctx, false); }
                    }
                }
                ctx.input_mut(|i| i.pointer = egui::PointerState::default());
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
 }

pub(crate) fn show(app: &mut EntropyApp, ui: &mut egui::Ui) {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    poll_project_worker(app, ui.ctx());
    let ctx = ui.ctx().clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let ru = app.app_settings.language == crate::i18n::Language::Russian;
        let tr = |en, ru_text| if ru { ru_text } else { en };
        let pending_id = egui::Id::unique("ak820_local_project_dialog");
        let message_id = egui::Id::unique("ak820_local_project_message");
        let entry_id = egui::Id::unique("ak820_local_project_path_entry");
        let mut entry = ctx.data(|d| d.get_temp::<PathEntry>(entry_id));
        let pending = ctx.data(|d| d.get_temp::<PendingDialog>(pending_id));
        if !is_open(&ctx) || !app.ak820_demo {
            return;
        }
        let mut action = None;
        let mut cancel_entry = false;
        {
            egui::ScrollArea::vertical()
                .id_salt("ak820_local_project_content")
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    let width = crate::ui_style::settings_page_list_width(ui);
                    ui.vertical_centered(|ui| {
                    ui.set_max_width(width);
                    if entry.is_none() && pending.is_none() {
                        if let Some(save) = project_file_actions(
                            ui,
                            tr("Project file", "Файл проекта"),
                            tr("Open…", "Открыть…"),
                            tr("Save…", "Сохранить…"),
                        ) {
                            let mut form = PathEntry {
                                save,
                                generation: app.connection_generation,
                                profile: app.ak820_demo_profile,
                                ..Default::default()
                            };
                            if super::file_browser::FileBrowser::native_available(app) {
                                let browser = choose_project_file(app, save, "project.ak820project.json", &ctx);
                                form.browser = Some(std::sync::Arc::new(std::sync::Mutex::new(browser)));
                                form.native_started = true;
                            }
                            ctx.data_mut(|d| d.remove::<String>(message_id));
                            entry = Some(form);
                        }
                        if app.ak820_offline_import_undo.is_some() {
                            let row_width = ui.available_width();
                            let metrics = crate::ui_style::ResponsiveMetrics::from_ctx(ui.ctx());
                            let control_width = (row_width * 0.62).min(metrics.value(280.0));
                            let confirm_id = message_id.with(("undo_import", app.connection_generation));
                            crate::ui_style::settings_list_row(ui, row_width, metrics.settings_row_height(), tr("Imported project", "Импортированный проект"), true, control_width, |ui| {
                                if crate::ui_style::modern_button(ui, tr("Undo import", "Отменить импорт"), egui::vec2(control_width, 32.0), true).clicked() {
                                    ctx.data_mut(|d| d.insert_temp(confirm_id, true));
                                }
                            });
                            if ctx.data_mut(|d| d.get_temp::<bool>(confirm_id)).unwrap_or(false) {
                                let modal = egui::Modal::new(confirm_id).show(&ctx, |ui| {
                                    ui.set_max_width(360.0);
                                    ui.heading(tr("Undo import?", "Отменить импорт?"));
                                    ui.label(tr(
                                        "This restores the previous project. All edits made after import will be lost.",
                                        "Будет восстановлен предыдущий проект. Все правки после импорта будут потеряны.",
                                    ));
                                    ui.horizontal_wrapped(|ui| {
                                        let cancel = ui.button(tr("Cancel", "Отмена")).clicked();
                                        let restore = ui.button(tr("Restore previous project", "Вернуть прежний проект")).clicked();
                                        (cancel, restore)
                                    }).inner
                                });
                                let cancelled = modal.inner.0 || modal.should_close();
                                if cancelled || modal.inner.1 {
                                    ctx.data_mut(|d| d.remove::<bool>(confirm_id));
                                    if modal.inner.1 && !cancelled {
                                        app.undo_ak820_project_import();
                                    }
                                }
                            }
                        }
                    }
                    if let Some(form) = &mut entry {
                        if let Some(browser) = form.browser.clone() {
                            let result = browser.lock().unwrap().show(ui, ru);
                            if let Some(result) = result {
                                let cancelled = matches!(result, super::file_browser::BrowserResult::Cancelled);
                                cancel_entry = cancelled && form.native_started;
                                action = form.finish_browser(result);
                            }
                        }
                        if form.browser.is_none() && !cancel_entry && action.is_none() {
                            if form.browser_error { ui.label(tr("Selected path cannot be represented as text", "Выбранный путь нельзя представить текстом")); }
                            if !form.confirm {
                                ui.heading(if form.save { tr("Save project", "Сохранить проект") } else { tr("Open project", "Открыть проект") });
                                let path_label = ui.label(tr("Project file path", "Путь к файлу проекта"));
                                ui.add(egui::TextEdit::singleline(&mut form.path).desired_width(ui.available_width())).labelled_by(path_label.id);
                                if ui.button(tr("Browse…", "Обзор…")).clicked() {
                                    form.native_started = super::file_browser::FileBrowser::native_available(app);
                                    let browser = choose_project_file(app, form.save, "project.ak820project.json", &ctx);
                                    form.browser = Some(std::sync::Arc::new(std::sync::Mutex::new(browser)));
                                }
                            } else {
                                ui.label(tr("Saving creates a new file only; existing files are never replaced.", "Сохранение создаёт только новый файл и не заменяет существующие."));
                                ui.label(&form.path);
                            }
                            ui.horizontal_wrapped(|ui| {
                                let label = if form.save { tr("Save", "Сохранить") } else { tr("Open", "Открыть") };
                                if crate::ui_style::icon_button(ui, if form.save { crate::ui_icons::Icon::Save } else { crate::ui_icons::Icon::FolderOpen }, label, egui::vec2(150.0, 34.0), !form.path.trim().is_empty() && form.browser.is_none()).clicked() {
                                    if form.save && !form.confirm { form.confirm = true; } else { action = Some(form.save); }
                                }
                                if crate::ui_style::modern_button(ui, tr("Cancel", "Отмена"), egui::vec2(150.0, 34.0), form.browser.is_none()).clicked() { cancel_entry = true; }
                            });
                        }
                    }
                    if pending.is_some() {
                        ui.label(tr("Working…", "Выполняется…"));
                    }
                    if let Some(message) = ctx.data(|d| d.get_temp::<String>(message_id)) {
                        ui.label(message);
                    }
                    });
                });
        }
        if cancel_entry {
            entry = None;
            finish_deferred(app, &ctx, false);
        }
        if let Some(save) = action {
            if entry.as_ref().is_none_or(|form| {
                form.generation != app.connection_generation
                    || form.profile != app.ak820_demo_profile
            }) {
                finish_deferred(app, &ctx, false);
                ctx.data_mut(|d| {
                    d.remove::<PathEntry>(entry_id);
                    d.insert_temp(
                        message_id,
                        tr(
                            "Project changed; select the file again",
                            "Проект изменился; выберите файл снова",
                        )
                        .to_owned(),
                    );
                });
                return;
            }
            let Some(permit) = WorkerPermit::acquire(&FILE_WORKER_BUSY) else {
                ctx.data_mut(|d| {
                    d.insert_temp(
                        message_id,
                        tr(
                            "A project file operation is still running",
                            "Операция с файлом проекта ещё выполняется",
                        )
                        .to_owned(),
                    )
                });
                return;
            };
            let exported = if save {
                match app
                    .snapshot_current_ak820_project()
                    .and_then(|p| crate::ak820_offline_project::export_project(&p))
                {
                    Ok(bytes) => Some(bytes),
                    Err(_) => {
                        finish_deferred(app, &ctx, false);
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                message_id,
                                tr(
                                    "Could not save this project. Check the project values.",
                                    "Не удалось сохранить проект. Проверьте значения проекта.",
                                )
                                .to_owned(),
                            )
                        });
                        return;
                    }
                }
            } else {
                None
            };
            let path = entry.take().map(|form| std::path::PathBuf::from(form.path));
            let (tx, rx) = std::sync::mpsc::channel();
            ctx.data_mut(|d| {
                d.insert_temp(
                    pending_id,
                    PendingDialog {
                        generation: app.connection_generation,
                        profile: app.ak820_demo_profile,
                        result: std::sync::Arc::new(std::sync::Mutex::new(rx)),
                    },
                )
            });
            let repaint = ctx.clone();
            if std::thread::Builder::new()
                .spawn(move || {
                    let _permit = permit;
                    let _ = tx.send(run_file_operation(save, path, exported));
                    repaint.request_repaint();
                })
                .is_err()
            {
                finish_deferred(app, &ctx, false);
                ctx.data_mut(|d| {
                    d.remove::<PendingDialog>(pending_id);
                    d.insert_temp(
                        message_id,
                        tr(
                            "Could not start project worker",
                            "Не удалось запустить обработку проекта",
                        )
                        .to_owned(),
                    );
                });
            }
        }
        ctx.data_mut(|d| {
            if let Some(entry) = entry {
                d.insert_temp(entry_id, entry);
            } else {
                d.remove::<PathEntry>(entry_id);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> EntropyApp {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        EntropyApp::new_ak820_demo(&cc)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_pending_layer_rename_is_part_of_quit_save_and_import_undo() {
        let mut target = app();
        let original = export(&target);
        let ctx = egui::Context::default();
        target.editing_layer = Some(0);
        target.editing_layer_generation = Some(target.connection_generation);
        target.editing_layer_text = "  Навигация ".into();
        assert!(target.ak820_project_is_dirty());
        assert!(guard_quit(&target, &ctx));
        assert!(guard_quit(&target, &ctx));
        let snapshot = target.snapshot_current_ak820_project().unwrap();
        assert_eq!(snapshot.layer_names[0], "Навигация");
        assert_eq!(snapshot.layout.layer_names, snapshot.layer_names);
        let saved = export(&target);
        let mut reopened = app();
        reopened.import_ak820_project_bytes(&saved).unwrap();
        assert_eq!(reopened.layer_names[0], "Навигация");
        assert!(!reopened.ak820_project_is_dirty());
        target.import_ak820_project_bytes(&original).unwrap();
        assert!(target.editing_layer.is_none());
        assert!(target.undo_ak820_project_import());
        assert_eq!(target.layer_names[0], "Навигация");
        assert!(target.ak820_project_is_dirty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cancelled_stale_and_application_renames_do_not_touch_the_demo_file() {
        let mut target = app();
        let original = export(&target);
        target.editing_layer = Some(0);
        target.editing_layer_text = "Only in app".into();
        target.editing_layer_generation = Some(target.connection_generation.wrapping_add(1));
        assert_eq!(export(&target), original);
        target.editing_layer_generation = Some(target.connection_generation);
        target.application_layout_editor_active = true;
        assert_eq!(export(&target), original);
        target.application_layout_editor_active = false;
        target.editing_layer = None;
        assert_eq!(export(&target), original);
    }

    #[test]
    fn project_baseline_tracks_changes_reverts_import_and_saved_snapshot() {
        let mut target = app();
        assert!(!target.ak820_project_is_dirty());
        let original = export(&target);
        let old_name = target.layer_names[0].clone();
        assert!(target.rename_ak820_offline_layer(0, "Changed"));
        assert!(target.ak820_project_is_dirty());
        assert!(target.rename_ak820_offline_layer(0, &old_name));
        assert!(!target.ak820_project_is_dirty());
        assert!(target.rename_ak820_offline_layer(0, "Changed"));
        let snapshot = export(&target);
        let dir = tempfile::tempdir().unwrap();
        assert!(run_file_operation(true, Some(dir.path().to_path_buf()), Some(snapshot.clone())).is_err());
        assert!(target.ak820_project_is_dirty());
        assert!(matches!(run_file_operation(true, None, Some(snapshot.clone())).unwrap(), FileOutcome::Cancelled));
        assert!(target.ak820_project_is_dirty());
        let FileOutcome::Saved(digest) = run_file_operation(true, Some(dir.path().join("project")), Some(snapshot)).unwrap() else { panic!("expected save") };
        target.ak820_project_baseline = Some(digest);
        assert!(!target.ak820_project_is_dirty());
        assert!(target.import_ak820_project_bytes(&original).is_ok());
        assert!(!target.ak820_project_is_dirty());
        assert!(target.undo_ak820_project_import());
        assert!(target.ak820_project_is_dirty());
    }

    #[test]
    fn deferred_quit_requires_success_and_unchanged_saved_snapshot() {
        let mut target = app();
        target.rename_ak820_offline_layer(0, "Changed");
        let ctx = egui::Context::default();
        assert!(guard_quit(&target, &ctx));
        finish_deferred(&mut target, &ctx, false);
        assert!(!target.force_close_requested);
        assert!(guard_quit(&target, &ctx));
        let saved = target.ak820_project_digest().unwrap();
        target.rename_ak820_offline_layer(0, "Later");
        target.ak820_project_baseline = Some(saved);
        finish_deferred(&mut target, &ctx, true);
        assert!(!target.force_close_requested);
        assert!(target.ak820_project_is_dirty());
        assert!(guard_quit(&target, &ctx));
        target.ak820_project_baseline = target.ak820_project_digest().ok();
        let output = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
            finish_deferred(&mut target, &ctx, true);
        }));
        assert!(target.force_close_requested);
        assert!(output.viewport_output.values().any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close)));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn opening_incompatible_files_names_physical_keys_and_knob_without_a_discard_prompt() {
        use crate::app::ak820_profile::KeycodeSource;
        let rejected = |source| (0..=u16::MAX).find(|&code|
            !crate::ak820::ImageContract::CurrentMain.assignable(code, source)).unwrap();
        for lang in [crate::i18n::Language::English, crate::i18n::Language::Russian] {
            for dirty in [false, true] {
                let mut target = app();
                target.app_settings.language = lang;
                target.ak820_project_baseline = Some(target.ak820_project_digest().unwrap());
                if dirty { target.rename_ak820_offline_layer(0, "Changed"); }
                let before = export(&target);
                let mut doc: serde_json::Value = serde_json::from_slice(&before).unwrap();
                doc["layers"][0][0] = rejected(KeycodeSource::Matrix).into();
                doc["encoders"][2][0] = rejected(KeycodeSource::Encoder).into();
                let ctx = egui::Context::default();
                accept_opened_project(&mut target, &ctx, serde_json::to_vec(&doc).unwrap());
                let message = ctx.data(|d| d.get_temp::<String>(egui::Id::unique("ak820_local_project_message"))).unwrap();
                assert!(message.contains("Esc") || message.contains("ESC"), "{message}");
                assert!(message.contains(if lang == crate::i18n::Language::Russian { "Ручка" } else { "Knob" }));
                assert_eq!(message.lines().count(), 3);
                assert!(ctx.data(|d| d.get_temp::<UnsavedDecision>(egui::Id::unique(DECISION_ID))).is_none());
                assert_eq!(export(&target), before);
                assert_eq!(target.ak820_project_is_dirty(), dirty);
            }
        }
    }

    #[test]
    fn deferred_rejection_reports_incompatibility_and_preserves_state() {
        let mut target = app();
        let original = export(&target);
        target.import_ak820_project_bytes(&original).unwrap();
        target.rename_ak820_offline_layer(0, "Changed");
        let before = export(&target);
        let mut doc: serde_json::Value = serde_json::from_slice(&original).unwrap();
        let code = (0..=u16::MAX).find(|&code| !crate::ak820::ImageContract::CurrentMain.assignable(code, crate::app::ak820_profile::KeycodeSource::Matrix)).unwrap();
        doc["layers"][0][0] = code.into();
        let raw = serde_json::to_vec(&doc).unwrap();
        let ctx = egui::Context::default();
        apply_deferred_import(&mut target, &ctx, &raw);
        let message = ctx.data(|d| d.get_temp::<String>(egui::Id::unique("ak820_local_project_message"))).unwrap();
        assert!(message.contains("1"));
        assert!(message.contains(&format!("0x{code:04X}")));
        assert_eq!(export(&target), before);
        assert!(target.ak820_project_is_dirty());
        assert!(target.undo_ak820_project_import());
    }

    #[test]
    fn repeated_quit_preserves_pending_import_even_if_project_is_now_clean() {
        let target = app();
        let ctx = egui::Context::default();
        let bytes = std::sync::Arc::new(vec![42; 1024]);
        let id = egui::Id::unique(DECISION_ID);
        ctx.data_mut(|d| d.insert_temp(id, UnsavedDecision {
            action: DeferredAction::Import(bytes.clone()), saving: false, lighting_dirty: false, project_dirty: true,
        }));
        assert!(guard_quit(&target, &ctx));
        let decision = ctx.data(|d| d.get_temp::<UnsavedDecision>(id)).unwrap();
        let DeferredAction::Import(retained) = decision.action else { panic!("import was replaced") };
        assert!(std::sync::Arc::ptr_eq(&bytes, &retained));
    }

    #[test]
    fn failed_deferred_import_reports_error_without_changing_project() {
        let mut target = app();
        let before = export(&target);
        let ctx = egui::Context::default();
        apply_deferred_import(&mut target, &ctx, b"invalid");
        assert_eq!(before, export(&target));
        assert!(ctx.data(|d| d.get_temp::<String>(egui::Id::unique("ak820_local_project_message"))).is_some());
    }
    fn export(app: &EntropyApp) -> Vec<u8> {
        crate::ak820_offline_project::export_project(&app.snapshot_current_ak820_project().unwrap())
            .unwrap()
    }
    #[test]
    fn closing_page_discards_export_confirmation() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("ak820_local_project_path_entry");
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                PathEntry {
                    save: true,
                    path: "old.json".into(),
                    confirm: true,
                    ..Default::default()
                },
            )
        });
        close(&ctx);
        assert!(ctx.data(|d| d.get_temp::<PathEntry>(id)).is_none());
    }

    #[test]
    fn picker_selection_cancel_and_worker_permit() {
        use super::super::file_browser::BrowserResult;
        static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let permit = WorkerPermit::acquire(&BUSY).unwrap();
        assert!(WorkerPermit::acquire(&BUSY).is_none());
        drop(permit);
        assert!(WorkerPermit::acquire(&BUSY).is_some());
        let mut form = PathEntry {
            path: "previous".into(),
            ..Default::default()
        };
        form.select(BrowserResult::Cancelled);
        assert_eq!(form.path, "previous");
        form.select(BrowserResult::Selected("input.json".into()));
        assert_eq!(form.path, "input.json");
        form.save = true;
        form.confirm = true;
        form.select(BrowserResult::Directory("folder".into()));
        assert_eq!(
            std::path::PathBuf::from(&form.path).join("new.json"),
            std::path::PathBuf::from("folder").join("new.json")
        );
        assert!(!form.confirm);
        form.confirm = true;
        form.select(BrowserResult::Selected("new-project.json".into()));
        assert_eq!(form.path, "new-project.json");
        assert!(!form.confirm);
    }

    #[test]
    fn stale_result_is_discarded_and_pending_prevents_close() {
        let mut target = app();
        let before = export(&target);
        let mut source = app();
        source.layout.as_mut().unwrap().layers[5][82] = 4u16.into();
        let imported = export(&source);
        assert_ne!(before, imported);
        let ctx = egui::Context::default();
        open(&ctx);
        let (tx, rx) = std::sync::mpsc::channel();
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("ak820_local_project_dialog"),
                PendingDialog {
                    generation: target.connection_generation.wrapping_add(1),
                    profile: target.ak820_demo_profile,
                    result: std::sync::Arc::new(std::sync::Mutex::new(rx)),
                },
            )
        });
        close(&ctx);
        assert!(is_open(&ctx));
        assert!(tx.send(Ok(FileOutcome::Loaded(imported))).is_ok());
        let _ =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| show(&mut target, ui));
            }));
        assert!(!is_busy(&ctx));
        assert_eq!(export(&target), before);
        assert!(!target.undo_ak820_project_import());
        close(&ctx);
        assert!(!is_open(&ctx));
    }

    #[test]
    fn closed_page_discards_worker_result() {
        let mut target = app();
        let before = export(&target);
        let ctx = egui::Context::default();
        let (tx, rx) = std::sync::mpsc::channel();
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique("ak820_local_project_dialog"),
                PendingDialog {
                    generation: target.connection_generation,
                    profile: target.ak820_demo_profile,
                    result: std::sync::Arc::new(std::sync::Mutex::new(rx)),
                },
            )
        });
        assert!(tx.send(Ok(FileOutcome::Loaded(before.clone()))).is_ok());
        let _ =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| show(&mut target, ui));
            }));
        assert!(!is_busy(&ctx));
        assert_eq!(export(&target), before);
        assert!(!target.undo_ak820_project_import());
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_selection_is_not_lossily_imported() {
        use std::os::unix::ffi::OsStringExt;
        let mut form = PathEntry {
            path: "previous".into(),
            ..Default::default()
        };
        form.select(super::super::file_browser::BrowserResult::Selected(
            std::ffi::OsString::from_vec(vec![0xff]).into(),
        ));
        assert!(form.path.is_empty());
        assert!(form.browser_error);
    }

    #[test]
    fn atomic_file_bytes_and_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.ak820project.json");
        write_project(&path, b"first").unwrap();
        let bytes = export(&app());
        assert!(write_project(&path, &bytes).is_err());
        assert_eq!(read_project(&path).unwrap(), b"first");
        let new_path = dir.path().join("new.ak820project.json");
        write_project(&new_path, &bytes).unwrap();
        assert_eq!(read_project(&new_path).unwrap(), bytes);
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_PROJECT_BYTES + 1).unwrap();
        assert!(read_project(&path).is_err());
    }

    #[test]
    fn read_project_rejects_directories_and_fifos() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_project(dir.path()).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let fifo = dir.path().join("project.fifo");
            let path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
            // SAFETY: path is a valid NUL-terminated filesystem path.
            assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
            // A blocking FIFO open here would hang forever because there is no
            // writer; read_project must fail promptly during file preflight.
            let fifo_for_read = fifo.clone();
            let reader = std::thread::spawn(move || read_project(&fifo_for_read));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !reader.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(reader.is_finished(), "FIFO preflight must not block");
            assert!(reader.join().unwrap().is_err());
        }
    }

    #[test]
    fn worker_outcomes_report_cancel_save_load_errors_and_disconnect() {
        assert!(matches!(
            run_file_operation(false, None, None).unwrap(),
            FileOutcome::Cancelled
        ));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("worker.ak820project.json");
        assert!(matches!(
            run_file_operation(true, Some(path.clone()), Some(b"snapshot".to_vec())).unwrap(),
            FileOutcome::Saved(_)
        ));
        assert!(
            matches!(run_file_operation(false, Some(path), None).unwrap(), FileOutcome::Loaded(bytes) if bytes == b"snapshot")
        );
        let missing = dir.path().join("missing");
        assert!(run_file_operation(false, Some(missing), None).is_err());

        let (tx, rx) = std::sync::mpsc::channel();
        assert!(receive_file_result(rx.try_recv()).is_none());
        drop(tx);
        assert!(receive_file_result(rx.try_recv()).unwrap().is_err());
    }

    #[test]
    fn file_operation_runs_off_caller_thread_and_keeps_export_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snapshot.ak820project.json");
        let snapshot = b"captured at click".to_vec();
        let worker_path = path.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            release_rx.recv().unwrap();
            let result = run_file_operation(true, Some(worker_path), Some(snapshot));
            let _ = tx.send(result);
        });
        // Hold the worker at a deterministic gate while a complete UI frame runs.
        assert!(receive_file_result(rx.try_recv()).is_none());
        let frame_ran = std::cell::Cell::new(false);
        let ctx = egui::Context::default();
        let _ =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |_| frame_ran.set(true));
            }));
        assert!(frame_ran.get());
        assert!(receive_file_result(rx.try_recv()).is_none());
        release_tx.send(()).unwrap();
        let result = rx.recv().unwrap();
        worker.join().unwrap();
        assert!(matches!(result.unwrap(), FileOutcome::Saved(_)));
        assert_eq!(std::fs::read(path).unwrap(), b"captured at click");
    }

    #[test]
    fn show_polls_worker_without_blocking_and_applies_import_once_with_undo() {
        use crate::app::ak820_profile::ProfileId;

        let mut target = app();
        target.configure_ak820_offline_profile(ProfileId::Main);
        assert!(target.rename_ak820_offline_layer(0, "Before"));
        let before = export(&target);
        target.ak820_project_baseline = target.ak820_project_digest().ok();

        let mut source = app();
        source.configure_ak820_offline_profile(ProfileId::Main);
        assert!(source.rename_ak820_offline_layer(0, "Loaded"));
        let loaded = export(&source);

        let ctx = egui::Context::default();
        open(&ctx);
        let (tx, rx) = std::sync::mpsc::channel();
        let pending_id = egui::Id::unique("ak820_local_project_dialog");
        ctx.data_mut(|data| {
            data.insert_temp(
                pending_id,
                PendingDialog {
                    generation: target.connection_generation,
                    profile: target.ak820_demo_profile,
                    result: std::sync::Arc::new(std::sync::Mutex::new(rx)),
                },
            );
        });

        // A pending worker result leaves the dialog operation pending while the
        // production UI frame completes on the GUI thread.
        let _ =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| show(&mut target, ui));
            }));
        assert!(ctx.data(|data| data.get_temp::<PendingDialog>(pending_id).is_some()));
        assert_eq!(export(&target), before);

        assert!(tx.send(Ok(FileOutcome::Loaded(loaded))).is_ok());
        let _ =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| show(&mut target, ui));
            }));
        assert_eq!(target.layer_names[0], "Loaded");
        assert!(ctx.data(|data| data.get_temp::<PendingDialog>(pending_id).is_none()));

        // A further production frame has no pending result to reapply. If it
        // imported twice, the single-step undo would restore the imported state.
        let _ =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| show(&mut target, ui));
            }));
        assert!(target.undo_ak820_project_import());
        assert_eq!(export(&target), before);
    }

    #[test]
    fn show_reports_disconnected_worker_in_local_message() {
        let mut target = app();
        target.app_settings.language = crate::i18n::Language::English;
        let ctx = egui::Context::default();
        open(&ctx);
        let (tx, rx) = std::sync::mpsc::channel::<Result<FileOutcome, String>>();
        drop(tx);
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("ak820_local_project_dialog"),
                PendingDialog {
                    generation: target.connection_generation,
                    profile: target.ak820_demo_profile,
                    result: std::sync::Arc::new(std::sync::Mutex::new(rx)),
                },
            );
        });
        let _ =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| show(&mut target, ui));
            }));
        let message =
            ctx.data(|data| data.get_temp::<String>(egui::Id::unique("ak820_local_project_message")));
        assert_eq!(
            message.as_deref(),
            Some("Could not read or save the project file. Check the path and permissions; saving requires a new file.")
        );
        assert!(!target.undo_ak820_project_import());
    }
}

#[cfg(test)]
mod import_undo_tests {
    use super::*;
    use crate::app::ak820_profile::ProfileId;
    #[test]
    fn same_profile_import_can_restore_complete_previous_project() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.configure_ak820_offline_profile(ProfileId::Main);
        app.rename_ak820_offline_layer(0, "Before");
        let original = crate::ak820_offline_project::export_project(
            &app.snapshot_current_ak820_project().unwrap(),
        )
        .unwrap();
        assert!(app.rename_ak820_offline_layer(0, "Imported"));
        let imported = crate::ak820_offline_project::export_project(
            &app.snapshot_current_ak820_project().unwrap(),
        )
        .unwrap();
        app.import_ak820_project_bytes(&original).unwrap();
        assert_eq!(app.layer_names[0], "Before");
        assert!(app.undo_ak820_project_import());
        assert_eq!(
            crate::ak820_offline_project::export_project(
                &app.snapshot_current_ak820_project().unwrap()
            )
            .unwrap(),
            imported
        );
        assert!(!app.undo_ak820_project_import());
        assert!(app.hid_device.is_none());
    }
}

#[cfg(test)]
mod ak820_local_profile_ui_tests {
    use super::*;
    use egui_kittest::{kittest::Queryable, Harness};

    #[test]
    fn native_confirmation_is_consumed_once_only_for_a_file() {
        use super::super::file_browser::BrowserResult;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("project.ak820project.json");
        for save in [true, false] {
            let mut form = PathEntry {
                save,
                native_started: true,
                ..Default::default()
            };
            assert_eq!(
                form.finish_browser(BrowserResult::Selected(file.clone())),
                Some(save)
            );
            assert_eq!(
                form.finish_browser(BrowserResult::Selected(file.clone())),
                None
            );
            form.native_started = true;
            assert_eq!(form.finish_browser(BrowserResult::Cancelled), None);
            form.native_started = true;
            assert_eq!(
                form.finish_browser(BrowserResult::Directory(dir.path().into())),
                None
            );
            form.native_started = true;
            assert_eq!(
                form.finish_browser(BrowserResult::Selected("relative".into())),
                None
            );
        }
        assert!(!file.exists());
    }

    #[test]
    fn typed_export_requires_confirmation_and_cancel_preserves_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("existing.ak820project.json");
        std::fs::write(&path, b"original").unwrap();
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.app_settings.language = crate::i18n::Language::English;
        let mut harness = Harness::new_ui_state(
            |root_ui, state: &mut (EntropyApp, bool, String)| {
                if !state.1 {
                    open(root_ui.ctx());
                    root_ui.ctx().data_mut(|data| {
                        data.insert_temp(
                            egui::Id::unique("ak820_local_project_path_entry"),
                            PathEntry {
                                save: true,
                                path: state.2.clone(),
                                confirm: false,
                                generation: state.0.connection_generation,
                                profile: state.0.ak820_demo_profile,
                                ..Default::default()
                            },
                        )
                    });
                    state.1 = true;
                }
                egui::CentralPanel::default().show(root_ui, |ui| show(&mut state.0, ui));
            },
            (app, false, path.to_string_lossy().into_owned()),
        );
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        harness.get_by_label("Cancel").click();
        harness.run();
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
    }

    #[test]
    fn path_entry_hides_unrelated_actions_and_cancel_restores_them() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.app_settings.language = crate::i18n::Language::English;
        let original = crate::ak820_offline_project::export_project(
            &app.snapshot_current_ak820_project().unwrap(),
        )
        .unwrap();
        let mut harness = Harness::new_ui_state(
            |root_ui, app| {
                open(root_ui.ctx());
                egui::CentralPanel::default().show(root_ui, |ui| show(app, ui));
            },
            app,
        );
        harness.run();
        assert!(harness.query_by_label("More options").is_none());
        assert!(harness.query_by_label("Key behavior").is_none());
        assert!(harness.query_by_label("Undo import").is_none());
        harness
            .state_mut()
            .import_ak820_project_bytes(&original)
            .unwrap();
        harness.run();
        assert!(harness.query_by_label("Undo import").is_some());
        harness.get_by_label("Save…").click();
        harness.run();
        assert!(harness.query_by_label("More options").is_none());
        assert!(harness.query_by_label("Undo import").is_none());
        assert!(harness.query_by_label("Open…").is_none());
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(harness.query_by_label("Open…").is_some());
        let previous = harness.state().layer_names[0].clone();
        assert!(harness.state_mut().rename_ak820_offline_layer(0, "After import"));
        harness.get_by_label("Undo import").click();
        harness.run();
        assert_eq!(harness.state().layer_names[0], "After import");
        harness.get_by_label("Cancel").click();
        harness.run();
        assert_eq!(harness.state().layer_names[0], "After import");
        harness.get_by_label("Undo import").click();
        harness.run();
        harness.get_by_label("Restore previous project").click();
        harness.run();
        assert_eq!(harness.state().layer_names[0], previous);
        assert!(harness.query_by_label("Undo import").is_none());
        assert!(harness.state().hid_device.is_none());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod demo_lighting_quit_tests {
    use super::*;
    use crate::ak820_rgb_apps::Rules;
    use crate::ak820_rgb_apps::Look;

    #[test]
    fn native_demo_close_and_install_guard_project_and_lighting_independently() {
        for (project, lighting) in [(false, false), (true, false), (false, true), (true, true)] {
            let _root = crate::app::app_storage::ScopedTempConfig::new();
            let ctx = egui::Context::default();
            let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
            if project {
                assert!(app.rename_ak820_offline_layer(0, "Draft"));
            }
            if lighting {
                app.app_settings.ak820_music = Some(Default::default());
            }
            let mut raw = egui::RawInput::default();
            raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap()
                .events.push(egui::ViewportEvent::Close);
            let output = crate::app::discard_texture_deltas(ctx.run_ui(raw, |ui| {
                eframe::App::logic(&mut app, ui.ctx(), &mut eframe::Frame::_new_kittest());
            }));
            let expected = project || lighting;
            let decision = ctx.data(|d| d.get_temp::<UnsavedDecision>(egui::Id::unique(DECISION_ID)));
            assert_eq!(decision.is_some(), expected);
            assert_eq!(app.unsaved_edits_prevent_install(&ctx), expected);
            let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
            assert_eq!(commands.contains(&egui::ViewportCommand::CancelClose), expected);
            assert!(app.hid_device.is_none());
        }
    }

    #[test]
    fn clean_demo_quit_waits_for_settings_picker_and_deferred_import() {
        use crate::app::file_dialog::FileDialogAction;
        for import in [true, false] {
            let root = crate::app::app_storage::ScopedTempConfig::new();
            let ctx = egui::Context::default();
            let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
            let dest = root.path().join("chosen.entsettings");
            if import {
                app.write_entsettings_export(&dest);
                assert!(dest.is_file());
                app.import_report_open = false;
            }
            let (send, receive) = std::sync::mpsc::channel();
            let action = if import {
                FileDialogAction::ImportEntsettings
            } else {
                FileDialogAction::ExportEntsettings
            };
            app.pending_file_dialog = Some((action, app.connection_generation, receive));
            let close = |app: &mut EntropyApp, time: f64| {
                let mut raw = egui::RawInput { time: Some(time), ..Default::default() };
                raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap()
                    .events.push(egui::ViewportEvent::Close);
                let out = crate::app::discard_texture_deltas(ctx.run_ui(raw, |ui| {
                    let mut frame = eframe::Frame::_new_kittest();
                    eframe::App::logic(app, ui.ctx(), &mut frame);
                    eframe::App::ui(app, ui, &mut frame);
                }));
                assert!(out.viewport_output[&egui::ViewportId::ROOT]
                    .commands.contains(&egui::ViewportCommand::CancelClose));
            };
            assert!(!app.ak820_demo_lighting_is_dirty());
            app.request_explicit_quit(&ctx);
            assert!(!app.force_close_requested);
            close(&mut app, 0.1);
            assert!(app.pending_file_dialog.is_some());
            send.send(Some(dest.clone())).unwrap();
            close(&mut app, 0.2);
            assert!(app.pending_file_dialog.is_none());
            assert!(dest.is_file());
            if import {
                assert!(app.import_pending());
                app.request_explicit_quit(&ctx);
                assert!(!app.force_close_requested);
                close(&mut app, 0.3);
                let _ = crate::app::discard_texture_deltas(ctx.run_ui(
                    egui::RawInput { time: Some(0.5), ..Default::default() },
                    |ui| eframe::App::logic(&mut app, ui.ctx(), &mut eframe::Frame::_new_kittest()),
                ));
                assert!(!app.import_pending());
            }
            assert!(app.import_report_open);
            assert!(!app.file_operation_blocks_quit(&ctx));
            assert!(app.hid_device.is_none());
        }
    }

    #[test]
    fn native_demo_existing_picker_defers_quit_export_until_cancelled_or_finished() {
        use egui_kittest::{Harness, kittest::Queryable};
        for finish in [false, true] {
            let root = crate::app::app_storage::ScopedTempConfig::new();
            let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
            app.app_settings.language = crate::i18n::Language::English;
            app.app_settings.ak820_music = Some(Default::default());
            let prior = root.path().join("previous.entsettings");
            crate::app::file_dialog::set_test_dialog_result(finish.then(|| prior.clone()));
            app.export_entsettings_dialog();
            let mut h = Harness::new_ui_state(|ui, app: &mut EntropyApp| {
                if !ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("prompted")).unwrap_or(false)) {
                    assert!(guard_quit(app, ui.ctx()));
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("prompted"), true));
                }
                draw_unsaved_decision(app, ui.ctx());
            }, app);
            h.run();
            h.get_by_label("Finish the open file dialog before continuing.");
            h.get_by_label("Export settings…").click();
            h.run();
            assert!(h.state().pending_file_dialog.is_some());
            let ctx = h.ctx.clone();
            h.state_mut().poll_file_dialog(&ctx);
            assert_eq!(prior.is_file(), finish);
            assert_eq!(h.state().ak820_demo_lighting_is_dirty(), !finish);
            h.state_mut().import_report_open = false;
            h.run();
            assert!(h.query_by_label("Finish the open file dialog before continuing.").is_none());
            let dest = root.path().join("quit.entsettings");
            crate::app::file_dialog::set_test_dialog_result(Some(dest.clone()));
            h.get_by_label("Export settings…").click();
            h.run();
            h.state_mut().poll_file_dialog(&ctx);
            assert!(dest.is_file());
            assert!(!h.state().ak820_demo_lighting_is_dirty());
            assert!(!h.state().force_close_requested);
        }
    }

    #[test]
    fn scene_export_acknowledges_only_scene_and_failed_export_stays_dirty() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
        assert!(!app.ak820_demo_lighting_is_dirty());
        let scene = Look::Game.scene();
        app.app_settings.ak820_lighting = Some(Rules { desktop: Some(scene.encode_preset().unwrap()), ..Default::default() });
        assert!(app.ak820_demo_lighting_is_dirty());
        assert!(guard_quit(&app, &ctx));
        let missing = tempfile::tempdir().unwrap().path().join("missing").join("settings.entsettings");
        app.write_entsettings_export(&missing);
        assert!(app.ak820_demo_lighting_is_dirty());
        app.acknowledge_demo_scene(&scene);
        assert!(!app.ak820_demo_lighting_is_dirty());
        app.app_settings.ak820_music = Some(Default::default());
        app.acknowledge_demo_scene(&scene);
        assert!(app.ak820_demo_lighting_is_dirty());
        app.acknowledge_demo_lighting();
        assert!(!app.ak820_demo_lighting_is_dirty());
    }

    #[test]
    fn project_save_keeps_independent_lighting_dirty() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
        assert!(app.rename_ak820_offline_layer(0, "Changed"));
        app.app_settings.ak820_music = Some(Default::default());
        assert!(guard_quit(&app, &ctx));
        let decision = ctx.data(|d| d.get_temp::<UnsavedDecision>(egui::Id::unique(DECISION_ID))).unwrap();
        assert!(decision.project_dirty && decision.lighting_dirty);
        app.ak820_project_baseline = app.ak820_project_digest().ok();
        ctx.data_mut(|d| d.remove::<UnsavedDecision>(egui::Id::unique(DECISION_ID)));
        assert!(!app.ak820_project_is_dirty());
        assert!(guard_quit(&app, &ctx));
        let decision = ctx.data(|d| d.get_temp::<UnsavedDecision>(egui::Id::unique(DECISION_ID))).unwrap();
        assert!(!decision.project_dirty && decision.lighting_dirty);
        app.ak820_demo = false;
        assert!(!app.ak820_demo_lighting_is_dirty());
    }

    #[test]
    fn dirty_lighting_has_distinct_user_visible_export_and_cancel() {
        use egui_kittest::{kittest::Queryable, Harness};
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
        app.app_settings.language = crate::i18n::Language::English;
        app.app_settings.ak820_music = Some(Default::default());
        let mut harness = Harness::new_ui_state(|ui, app: &mut EntropyApp| {
            if !ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("test_started")).unwrap_or(false)) {
                guard_quit(app, ui.ctx());
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("test_started"), true));
            }
            draw_unsaved_decision(app, ui.ctx());
        }, app);
        harness.run();
        assert!(harness.query_by_label("Export settings…").is_some());
        assert!(harness.query_by_label("Save project…").is_none());
        harness.get_by_label("Keep editing").click();
        harness.run();
        assert!(harness.state().ak820_demo_lighting_is_dirty());
    }
}
