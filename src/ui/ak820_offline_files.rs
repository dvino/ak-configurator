//! Local, demo-only project portability. No device session or backup archive.
use super::{Ak820OfflineProfileProject, EntropyApp};

use std::path::Path;

const MAX_PROJECT_BYTES: u64 = 2 * 1024 * 1024;
const WINDOW_ID: &str = "ak820_local_project_open";

pub(crate) fn open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(WINDOW_ID), true));
}
pub(crate) fn close(ctx: &egui::Context) {
    if is_busy(ctx) {
        return;
    }
    ctx.data_mut(|d| {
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
    pub(crate) fn snapshot_current_ak820_project(
        &self,
    ) -> Result<Ak820OfflineProfileProject, String> {
        if !self.ak820_demo {
            return Err("Offline projects require demo mode".into());
        }
        Ok(Ak820OfflineProfileProject {
            profile: self.ak820_demo_profile.ok_or("Project is unavailable")?,
            layout: self.layout.clone().ok_or("Offline layout is unavailable")?,
            macro_texts: self.keycode_picker.macro_texts.clone(),
            macro_actions: self.keycode_picker.macro_actions.clone(),
            macro_names: self.keycode_picker.macro_names.clone(),
            macro_descriptions: self.keycode_picker.macro_descriptions.clone(),
            combo_entries: self.combo_entries.clone(),
            combo_names: self.combo_names.clone(),
            combo_colors: self.combo_colors.clone(),
            combo_term: self.combo_term,
            layer_names: self.layer_names.clone(),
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
        let current = self.snapshot_current_ak820_project()?;
        let imported = crate::ak820_offline_project::import_project(raw, current.clone())?;
        self.ak820_offline_import_undo = Some(current);
        self.apply_ak820_project(imported);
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
    Saved,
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
        write_project(
            &path,
            exported
                .as_deref()
                .ok_or("Export snapshot is unavailable")?,
        )?;
        Ok(FileOutcome::Saved)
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

pub(crate) fn show(app: &mut EntropyApp, ui: &mut egui::Ui) {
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
        if let Some(pending) = &pending {
            let result = receive_file_result(pending.result.lock().unwrap().try_recv());
            if let Some(result) = result {
                ctx.data_mut(|d| d.remove::<PendingDialog>(pending_id));
                if !is_open(&ctx)
                    || !app.ak820_demo
                    || pending.generation != app.connection_generation
                    || pending.profile != app.ak820_demo_profile
                {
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
                            ctx.data_mut(|d| d.insert_temp(message_id, tr("Could not read or save the project file. Check the path and permissions; saving requires a new file.", "Не удалось прочитать или сохранить файл проекта. Проверьте путь и права доступа; для сохранения нужен новый файл.").to_owned()));
                        }
                        Ok(FileOutcome::Loaded(raw)) => {
                            if app.import_ak820_project_bytes(&raw).is_err() {
                                ctx.data_mut(|d| d.insert_temp(message_id, tr("Could not open this project. Check that the file is a valid AK820 project.", "Не удалось открыть проект. Проверьте, что файл содержит корректный проект AK820.").to_owned()));
                            } else {
                                ctx.data_mut(|d| {
                                    d.insert_temp(
                                        message_id,
                                        tr("Project opened", "Проект открыт").to_owned(),
                                    )
                                });
                            }
                        }
                        Ok(FileOutcome::Saved) => {
                            ctx.data_mut(|d| {
                                d.insert_temp(
                                    message_id,
                                    tr("Project saved", "Проект сохранён").to_owned(),
                                );
                            });
                        }
                        Ok(FileOutcome::Cancelled) => {}
                    }
                }
                ctx.input_mut(|i| i.pointer = egui::PointerState::default());
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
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
        }
        if let Some(save) = action {
            if entry.as_ref().is_none_or(|form| {
                form.generation != app.connection_generation
                    || form.profile != app.ak820_demo_profile
            }) {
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
            FileOutcome::Saved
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
        assert!(matches!(result.unwrap(), FileOutcome::Saved));
        assert_eq!(std::fs::read(path).unwrap(), b"captured at click");
    }

    #[test]
    fn show_polls_worker_without_blocking_and_applies_import_once_with_undo() {
        use crate::app::ak820_profile::ProfileId;

        let mut target = app();
        target.configure_ak820_offline_profile(ProfileId::Main);
        assert!(target.rename_ak820_offline_layer(0, "Before"));
        let before = export(&target);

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
