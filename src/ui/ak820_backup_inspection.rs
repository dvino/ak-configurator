//! Complete local backups and explicitly confirmed, verified settings restore.
use super::ak820_restore_request::{BackupLocation, PreparedRestore, RestoreCompleted};
use crate::ak820_backup_capture::CapturedBackup;
use crate::ak820_backup_files::{self as files, BackupHistory, LoadedBackup};
use crate::app::ak820_profile::ProfileId;
use crate::app::EntropyApp;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

pub(crate) const OPEN_ID: &str = "ak820_backup_inspection_open";
const STATE_ID: &str = "ak820_backup_inspection_state";

pub(super) fn title(lang: crate::i18n::Language, connected: bool) -> &'static str {
    let ru = lang == crate::i18n::Language::Russian;
    if connected {
        tr(ru, "Backups and reset", "Копии и сброс")
    } else {
        tr(ru, "Backups", "Резервные копии")
    }
}

fn on_device(app: &EntropyApp) -> bool {
    !app.ak820_demo && app.selected_device.is_some() && app.layout.is_some()
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn open(app: &mut EntropyApp, ctx: &egui::Context) {
    app.main_menu_tab = super::MainMenuTab::Settings;
    app.settings_tab = super::SettingsTab::Backups;
    let mut state = ctx
        .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
        .unwrap_or_default();
    state.invalidate_target(app.connection_generation);
    state.root = app
        .app_settings
        .ak820_backup_folder
        .clone()
        .or_else(super::ak820_default_backup_folder);
    state.refresh_history = true;
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(OPEN_ID), true);
        d.insert_temp(egui::Id::unique(STATE_ID), state);
    });
    ctx.request_repaint();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadFor {
    Reset,
    Restore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    File,
    Inspection(files::BackupInspectionError),
    Changed,
    Incompatible,
    Restore,
}
fn problem_text(problem: Problem, ru: bool) -> &'static str {
    match (problem, ru) {
        (Problem::Restore, true) => "Восстановление остановлено. Часть настроек могла измениться. Если защитная копия была сохранена, она остаётся в выбранной папке. Прочитайте настройки снова; автоматического повтора или отката нет.",
        (Problem::Restore, false) => "Restore stopped. Some settings may have changed. Any saved safety backup remains in the selected folder. Read settings again; there is no automatic retry or rollback.",
        (Problem::File, true) => "Не удалось проверить или сохранить копию. Нужна доступная папка с полным составом файлов и поддерживаемой прошивкой. Существующие копии не заменяются.",
        (Problem::File, false) => "Could not validate or save the backup. Select an accessible folder with a complete supported backup. Existing backups are never replaced.",
        (Problem::Inspection(cause), ru) => inspection_problem_text(cause, ru),
        (Problem::Changed, true) => "Подключение изменилось. Для сравнения нужна новая копия текущих настроек.",
        (Problem::Changed, false) => "The connection changed. Read a new snapshot of the current settings before comparing.",
        (Problem::Incompatible, true) => "Восстановление в выбранную прошивку недоступно: переход или сохранённые значения не поддерживаются. Настройки не изменены.",
        (Problem::Incompatible, false) => "Restore to the selected firmware is unavailable: the transition or stored values are unsupported. Settings have not changed.",
    }
}
fn inspection_problem_text(cause: files::BackupInspectionError, ru: bool) -> &'static str {
    use files::BackupInspectionError::*;
    match (cause, ru) {
        (Image, false) => "The backup claims an unsupported firmware image; it was not validated.",
        (Image, true) => "В копии указана неподдерживаемая прошивка; копия не проверена.",
        (Version, false) => {
            "The backup claims an unsupported format or settings version; it was not validated."
        }
        (Version, true) => {
            "В копии указан неподдерживаемый формат или версия настроек; копия не проверена."
        }
        (Policy, false) => {
            "The backup's claimed image is denied by compatibility policy; it was not validated."
        }
        (Policy, true) => {
            "Указанная в копии прошивка запрещена правилами совместимости; копия не проверена."
        }
        (Invalid, false) => "The backup is incomplete or failed validation.",
        (Invalid, true) => "Копия неполная или не прошла проверку.",
        (Io, false) => "The backup files could not be read.",
        (Io, true) => "Не удалось прочитать файлы копии.",
        (Changed, false) => "The backup changed while it was being checked.",
        (Changed, true) => "Копия изменилась во время проверки.",
    }
}
fn capture_problem_text(cause: super::vial_hid_task::CaptureFailure, ru: bool) -> &'static str {
    use super::vial_hid_task::CaptureFailure::*;
    match (cause, ru) {
        (OperationBusy, false) => "Another operation is in progress. Wait for it to finish before reading a backup.",
        (OperationBusy, true) => "Выполняется другая операция. Дождитесь её завершения перед чтением копии.",
        (LeaseBusy, false) => "Another AK Configurator process is using this keyboard. Close it before reading a backup.",
        (LeaseBusy, true) => "Клавиатура занята другим процессом AK Configurator. Закройте его перед чтением копии.",
        (Disconnected, false) => "The device is unavailable. Reconnect it and read settings again.",
        (Disconnected, true) => "Устройство недоступно. Подключите его снова и прочитайте настройки.",
        (Cancelled, false) => "Backup reading was cancelled. No new backup was saved.",
        (Cancelled, true) => "Чтение копии отменено. Новая копия не сохранена.",
        (Storage, false) => "Backup reading stopped because the storage status was invalid or changed. Read settings again.",
        (Storage, true) => "Чтение копии остановлено: состояние памяти недопустимо или изменилось. Прочитайте настройки снова.",
        (Reconciliation, false) => "Backup reading stopped because a device value differed from saved settings. Read settings again.",
        (Reconciliation, true) => "Чтение копии остановлено: значение устройства отличается от сохранённых настроек. Прочитайте настройки снова.",
        (Failed, false) => "Backup reading failed. No new backup was saved; read settings again.",
        (Failed, true) => "Не удалось прочитать копию. Новая копия не сохранена; прочитайте настройки снова.",
    }
}
fn tr<'a>(ru: bool, en: &'a str, russian: &'a str) -> &'a str {
    if ru {
        russian
    } else {
        en
    }
}
fn profile_label(profile: Option<ProfileId>, ru: bool) -> String {
    if profile == Some(ProfileId::Main) {
        crate::ak820_current::RELEASE.into()
    } else {
        tr(ru, "Unsupported version", "Неподдерживаемая версия").into()
    }
}
// Folder names and manifest timestamps are untrusted local text. Do not render
// control characters or unbounded strings, and never display full private paths.
fn short_text(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).take(96).collect()
}

#[derive(Clone)]
struct TargetSnapshot {
    data: Arc<CapturedBackup>,
    generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Preview {
    changed: bool,
}

#[derive(Clone)]
enum FilePayload {
    Deleted {
        path: PathBuf,
    },
    History {
        root: PathBuf,
        history: BackupHistory,
    },
    Source {
        path: PathBuf,
        source: LoadedBackup,
        compare_generation: Option<u64>,
    },
    Saved {
        name: String,
        source: LoadedBackup,
        path: PathBuf,
    },
}
#[derive(Clone)]
struct FileMessage {
    id: u64,
    result: Result<Option<FilePayload>, Problem>,
}
#[derive(Clone)]
struct PendingFile {
    id: u64,
    receiver: Arc<Mutex<mpsc::Receiver<FileMessage>>>,
}
#[derive(Clone, Default)]
struct WindowState {
    next_id: u64,
    root: Option<PathBuf>,
    path_entry: String,
    choosing_path: Option<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    browser: Option<Arc<Mutex<super::file_browser::FileBrowser>>>,
    history: Option<Arc<BackupHistory>>,
    pending: Option<PendingFile>,
    file_in_flight: Arc<AtomicBool>,
    capture_pending: Option<(u64, u64)>,
    #[cfg(not(target_arch = "wasm32"))]
    waiting_for_indicator: Option<super::ak820_os_indicator::WaitingForIndicator>,
    save_after_capture: bool,
    read_for: Option<ReadFor>,
    resume_confirm: bool,
    refresh_history: bool,
    capture_after_folder: bool,
    folder_generation: Option<u64>,
    source: Option<LoadedBackup>,
    source_path: Option<PathBuf>,
    preview_plan: Option<Arc<crate::ak820_restore_plan::RestorePlan>>,
    restore_pending: Option<(u64, u64)>,
    undo_backup: Option<BackupLocation>,
    restore_verified: bool,
    macro_repair: bool,
    cancelled_before_write: bool,
    reset_preview: bool,
    delete_confirm: bool,
    target: Option<TargetSnapshot>,
    preview: Option<Preview>,
    saved_name: Option<String>,
    error: Option<Problem>,
    capture_error: Option<super::vial_hid_task::CaptureFailure>,
    target_stale: bool,
}
impl WindowState {
    fn prepare_preview(&mut self, reason: ReadFor) {
        let Some(target) = self.target.as_ref() else {
            return;
        };
        let source = match reason {
            ReadFor::Restore => {
                let Some(source) = self.source.as_ref() else {
                    self.error = Some(Problem::Changed);
                    return;
                };
                Some(source)
            }
            ReadFor::Reset => None,
        };
        match crate::ak820_restore_plan::plan_for_capture(&target.data, source) {
            Ok(plan) => {
                self.preview = Some(Preview {
                    changed: !plan.steps().is_empty(),
                });
                self.preview_plan = Some(Arc::new(plan));
                self.reset_preview = reason == ReadFor::Reset;
                self.error = None;
            }
            Err(_) => self.error = Some(Problem::Incompatible),
        }
    }

    fn can_confirm(&self, busy: bool, can_capture: bool) -> bool {
        !busy
            && can_capture
            && self.target.is_some()
            && !self.target_stale
            && self.preview.as_ref().is_some_and(|p| p.changed)
            && self.preview_plan.is_some()
            && (self.reset_preview || (self.source.is_some() && self.source_path.is_some()))
            && self.root.is_some()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_request(&self, generation: u64) -> Result<PreparedRestore, Problem> {
        let target = self
            .target
            .as_ref()
            .filter(|target| target.generation == generation && !self.target_stale)
            .ok_or(Problem::Changed)?;
        let plan = self.preview_plan.clone().ok_or(Problem::Changed)?;
        let root = self.root.as_deref().ok_or(Problem::File)?;
        if self.reset_preview {
            PreparedRestore::factory_defaults(plan, target.data.profile(), root)
        } else {
            let source = self.source.clone().ok_or(Problem::Changed)?;
            let path = self.source_path.clone().ok_or(Problem::Changed)?;
            PreparedRestore::new(plan, source, path, root)
        }
        .map_err(|_| Problem::Incompatible)
    }
    fn id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }
    fn file_busy(&self) -> bool {
        self.pending.is_some() || self.file_in_flight.load(Ordering::Acquire)
    }
    fn accept(&mut self, message: FileMessage) -> bool {
        if self.pending.as_ref().map(|p| p.id) != Some(message.id) {
            return false;
        }
        self.pending = None;
        match message.result {
            Ok(Some(FilePayload::Deleted { path })) => {
                if self
                    .undo_backup
                    .as_ref()
                    .is_some_and(|location| location.path == path)
                {
                    self.undo_backup = None;
                }
                self.source = None;
                self.source_path = None;
                self.preview = None;
                self.preview_plan = None;
                self.reset_preview = false;
                self.delete_confirm = false;
                self.history = None;
                self.refresh_history = true;
                self.saved_name = None;
            }
            Ok(Some(FilePayload::History { root, history })) => {
                self.root = Some(root);
                self.history = Some(Arc::new(history));
            }
            Ok(Some(FilePayload::Source { path, source, .. })) => {
                self.cancelled_before_write = false;
                self.reset_preview = false;
                self.delete_confirm = false;
                self.source_path = Some(path);
                self.source = Some(source);
                self.preview_plan = None;
                self.restore_verified = false;
                self.preview = None;
            }
            Ok(Some(FilePayload::Saved { name, source, path })) => {
                self.source_path = Some(path);
                self.preview_plan = None;
                self.saved_name = Some(name);
                self.source = Some(source);
                self.preview = None;
                self.history = None;
                self.refresh_history = true;
            }
            Ok(None) => {}
            Err(error) => self.error = Some(error),
        }
        true
    }
    fn invalidate_target(&mut self, generation: u64) {
        if (!self.target_stale
            && self
                .target
                .as_ref()
                .is_some_and(|t| t.generation != generation))
            || self.capture_pending.is_some_and(|(_, g)| g != generation)
            || self.restore_pending.is_some_and(|(_, g)| g != generation)
        {
            self.capture_pending = None;
            self.save_after_capture = false;
            self.capture_after_folder = false;
            self.read_for = None;
            self.resume_confirm = false;
            // Keep the request token until its worker reports a safety copy.
            self.preview_plan = None;
            self.preview = None;
            self.target_stale = true;
            self.error = Some(Problem::Changed);
        }
    }
    fn close(&mut self) {
        self.delete_confirm = false;
        self.choosing_path = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.browser = None;
            self.waiting_for_indicator = None;
        }
        self.path_entry.clear();
        self.id();
        self.pending = None;
        self.capture_pending = None;
        self.save_after_capture = false;
        self.capture_after_folder = false;
        self.read_for = None;
        self.resume_confirm = false;
        // Keep the comparison for this generation. A fresh click and
        // physical confirmation are still required after reopening.
        // A cancelled restore may already have saved a safety copy. Keep its
        // token until the worker reports the final outcome.
        self.error = None;
    }
}

/// Vial workers already fence connection generations. The window token also
/// rejects completion after cancel, close/reopen or a replacement request.
pub(super) fn capture_finished(
    ctx: &egui::Context,
    id: u64,
    generation: u64,
    result: Result<CapturedBackup, super::vial_hid_task::CaptureFailure>,
) {
    ctx.data_mut(|d| {
        if !d
            .get_temp::<bool>(egui::Id::unique(OPEN_ID))
            .unwrap_or(false)
        {
            return;
        }
        let Some(mut state) = d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)) else {
            return;
        };
        if state.capture_pending != Some((id, generation)) {
            return;
        }
        state.capture_pending = None;
        match result {
            Ok(snapshot) => {
                state.preview = None;
                state.preview_plan = None;
                state.target_stale = false;
                state.capture_error = None;
                state.target = Some(TargetSnapshot {
                    data: Arc::new(snapshot),
                    generation,
                });
                state.saved_name = None;
                state.error = None;
            }
            Err(cause) => {
                state.save_after_capture = false;
                state.read_for = None;
                state.capture_error = Some(cause);
            }
        }
        d.insert_temp(egui::Id::unique(STATE_ID), state);
    });
    ctx.request_repaint();
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn test_reset_preview(ctx: &egui::Context, generation: u64) {
    ctx.data_mut(|d| {
        let id = egui::Id::unique(STATE_ID);
        let mut state = d.get_temp::<WindowState>(id).unwrap_or_default();
        state.refresh_history = false;
        state.reset_preview = true;
        state.target = Some(TargetSnapshot {
            data: Arc::new(CapturedBackup::untrusted_ui_fixture()),
            generation,
        });
        state.preview_plan = Some(Arc::new(
            crate::ak820_restore_plan::RestorePlan::untrusted_ui_fixture(),
        ));
        state.preview = Some(Preview { changed: true });
        d.insert_temp(id, state);
    });
}

#[cfg(test)]
pub(super) fn test_capture_pending(ctx: &egui::Context, id: u64, generation: u64) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(OPEN_ID), true);
        d.insert_temp(
            egui::Id::unique(STATE_ID),
            WindowState {
                capture_pending: Some((id, generation)),
                ..Default::default()
            },
        );
    });
}

#[cfg(test)]
pub(super) type TestFrameState = (Option<(u64, u64)>, Option<bool>, String);

#[cfg(test)]
pub(super) fn test_frame_state(ctx: &egui::Context) -> Option<TestFrameState> {
    ctx.data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
        .map(|state| (state.capture_pending, state.choosing_path, state.path_entry))
}

#[cfg(test)]
pub(super) fn test_set_frame_state(ctx: &egui::Context, generation: u64) {
    test_capture_pending(ctx, 42, generation);
    ctx.data_mut(|d| {
        let mut state = d
            .get_temp::<WindowState>(egui::Id::unique(STATE_ID))
            .unwrap();
        state.choosing_path = Some(false);
        state.path_entry = "synthetic inspection".into();
        d.insert_temp(egui::Id::unique(STATE_ID), state);
    });
}

#[cfg(test)]
pub(super) fn test_capture_failure(
    ctx: &egui::Context,
) -> Option<super::vial_hid_task::CaptureFailure> {
    ctx.data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
        .and_then(|state| state.capture_error)
}

pub(super) enum RestoreOutcome {
    Verified(RestoreCompleted),
    Cancelled,
    Failed,
}

/// The worker has already checked the complete result. The editor reloads via
/// its normal read-only connection path; stale UI values are never reused.
pub(super) fn restore_finished(
    ctx: &egui::Context,
    id: u64,
    generation: u64,
    result: RestoreOutcome,
) {
    ctx.data_mut(|d| {
        let Some(mut state) = d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)) else {
            return;
        };
        if state.restore_pending != Some((id, generation)) {
            return;
        }
        state.restore_pending = None;
        state.target = None;
        state.preview = None;
        state.preview_plan = None;
        state.history = None;
        state.saved_name = None;
        state.cancelled_before_write = matches!(result, RestoreOutcome::Cancelled);
        match result {
            RestoreOutcome::Verified(completed) => {
                // Keep only the file reference after verified success, not a
                // potentially stale target snapshot across the editor reload.
                let _verified_profile = completed.snapshot.profile();
                state.undo_backup = completed.safety;
                state.source = None;
                state.source_path = None;
                state.refresh_history = true;
                state.restore_verified = true;
                state.error = None;
            }
            RestoreOutcome::Cancelled => {
                state.target_stale = false;
                state.restore_verified = false;
                state.refresh_history = true;
                state.error = None;
            }
            RestoreOutcome::Failed => {
                state.restore_verified = false;
                state.error = Some(Problem::Restore);
            }
        }
        d.insert_temp(egui::Id::unique(STATE_ID), state);
    });
    ctx.request_repaint();
}

pub(super) fn restore_failed(
    ctx: &egui::Context,
    id: u64,
    generation: u64,
    safety: Option<BackupLocation>,
) {
    ctx.data_mut(|d| {
        let Some(mut state) = d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)) else {
            return;
        };
        if state.restore_pending != Some((id, generation)) {
            return;
        }
        if safety.is_some() {
            state.undo_backup = safety;
        }
        d.insert_temp(egui::Id::unique(STATE_ID), state);
    });
    restore_finished(ctx, id, generation, RestoreOutcome::Failed);
}

fn backup_directory_from_manifest(path: &std::path::Path) -> Result<PathBuf, Problem> {
    if path.file_name() != Some(std::ffi::OsStr::new("manifest.json")) {
        return Err(Problem::File);
    }
    let parent = path.parent().ok_or(Problem::File)?;
    Ok(if parent.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        parent.to_path_buf()
    })
}

enum FileAction {
    OpenManifest(PathBuf),
    Delete {
        path: PathBuf,
        manifest_sha256: String,
    },
    Open(PathBuf, Option<String>),
    Undo(BackupLocation, u64),
    History(PathBuf),
    Scan(PathBuf),
    Save {
        root: PathBuf,
        snapshot: Arc<CapturedBackup>,
    },
}
#[cfg(not(target_arch = "wasm32"))]
struct FilePermit(Arc<AtomicBool>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for FilePermit {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn start_file(ctx: &egui::Context, state: &mut WindowState, action: FileAction) {
    if state.file_busy() || state.capture_pending.is_some() || state.restore_pending.is_some() {
        return;
    }
    let id = state.id();
    state.error = None;
    state.choosing_path = None;
    state.browser = None;
    if matches!(action, FileAction::History(_)) {
        state.history = None;
    }
    start_file_worker(ctx, state, id, move || {
        (|| -> Result<Option<FilePayload>, Problem> {
            match action {
                FileAction::Delete {
                    path,
                    manifest_sha256,
                } => {
                    files::delete_validated_archive(&path, &manifest_sha256)
                        .map_err(|_| Problem::File)?;
                    Ok(Some(FilePayload::Deleted { path }))
                }
                FileAction::OpenManifest(manifest) => {
                    let path = backup_directory_from_manifest(&manifest)?;
                    files::read_backup_inspection(&path, None)
                        .map(|source| {
                            Some(FilePayload::Source {
                                path,
                                source,
                                compare_generation: None,
                            })
                        })
                        .map_err(Problem::Inspection)
                }
                FileAction::Open(path, pin) => files::read_backup_inspection(&path, pin.as_deref())
                    .map(|source| {
                        Some(FilePayload::Source {
                            path,
                            source,
                            compare_generation: None,
                        })
                    })
                    .map_err(Problem::Inspection),
                FileAction::Undo(location, generation) => {
                    files::read_backup_inspection(&location.path, Some(&location.manifest_sha256))
                        .map(|source| {
                            Some(FilePayload::Source {
                                path: location.path,
                                source,
                                compare_generation: Some(generation),
                            })
                        })
                        .map_err(Problem::Inspection)
                }
                FileAction::Scan(root) => {
                    let history = if root.try_exists().map_err(|_| Problem::File)? {
                        files::scan_backup_history(&root).map_err(|_| Problem::File)?
                    } else {
                        BackupHistory {
                            entries: Vec::new(),
                            invalid_skipped: 0,
                        }
                    };
                    Ok(Some(FilePayload::History { root, history }))
                }
                FileAction::History(root) => {
                    super::ensure_ak820_backup_folder(&root).map_err(|_| Problem::File)?;
                    let history = files::scan_backup_history(&root).map_err(|_| Problem::File)?;
                    // Confirm the selected directory can create a new entry before remembering it.
                    let probe = root.join(format!(
                        ".ak820-folder-check-{}-{}",
                        std::process::id(),
                        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
                    ));
                    std::fs::create_dir(&probe).map_err(|_| Problem::File)?;
                    std::fs::remove_dir(&probe).map_err(|_| Problem::File)?;
                    Ok(Some(FilePayload::History { root, history }))
                }
                FileAction::Save { root, snapshot } => {
                    super::ensure_ak820_backup_folder(&root).map_err(|_| Problem::File)?;
                    let name = format!(
                        "ak820-{}-{}",
                        snapshot.profile().as_str(),
                        chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
                    );
                    let path = root.join(&name);
                    let archive = files::publish_validated_archive(
                        &path,
                        snapshot.profile(),
                        snapshot.files(),
                    )
                    .map_err(|_| Problem::File)?;
                    // Reopen the published destination and pin its exact manifest.
                    let source = files::read_backup_auto(&path, Some(&archive.manifest_sha256))
                        .map_err(|_| Problem::File)?;
                    Ok(Some(FilePayload::Saved { name, source, path }))
                }
            }
        })()
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn start_file_worker(
    ctx: &egui::Context,
    state: &mut WindowState,
    id: u64,
    work: impl FnOnce() -> Result<Option<FilePayload>, Problem> + Send + 'static,
) {
    if state
        .file_in_flight
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let permit = FilePermit(state.file_in_flight.clone());
    let (tx, rx) = mpsc::channel();
    state.pending = Some(PendingFile {
        id,
        receiver: Arc::new(Mutex::new(rx)),
    });
    let repaint = ctx.clone();
    if std::thread::Builder::new()
        .spawn(move || {
            let _permit = permit;
            let result = work();
            let _ = tx.send(FileMessage { id, result });
            repaint.request_repaint();
        })
        .is_err()
    {
        state.pending = None;
        state.error = Some(Problem::File);
    }
}

fn draw_source(ui: &mut egui::Ui, source: &LoadedBackup, ru: bool) {
    let archive = source.archive();
    ui.strong(tr(ru, "Validated backup", "Проверенная резервная копия"));
    ui.label(format!(
        "{} · {}",
        profile_label(source.source_profile(), ru),
        short_text(archive.manifest["created_utc"].as_str().unwrap_or(""))
    ));
    ui.label(tr(
        ru,
        "6 layers · 83 keys · 12 encoder assignments · 16 macros",
        "6 слоёв · 83 клавиши · 12 назначений энкодера · 16 макросов",
    ));
    ui.label(tr(ru, "Includes durable Combo, QMK Settings and typed storage, including inactive values. Direct colors and host scenes are separate local presets.", "Содержит сохранённые Combo, QMK Settings и таблицы модулей, включая неактивные значения. Цвета Direct и сцены компьютера — отдельные локальные пресеты."));
    ui.collapsing(
        tr(ru, "Image and integrity", "Прошивка и целостность"),
        |ui| {
            ui.label(format!(
                "{}: {}",
                tr(ru, "Schema", "Схема"),
                archive.source.schema
            ));
            ui.label(format!("IHX SHA-256: {}", archive.source.ihx_sha256));
            ui.label(format!("CODE SHA-256: {}", archive.source.code_sha256));
            ui.label(format!(
                "{} SHA-256: {}",
                tr(ru, "Manifest", "Манифест"),
                archive.manifest_sha256
            ));
        },
    );
    draw_raw_manifest(ui, source.manifest_raw(), &archive.manifest_sha256, ru);
}

fn draw_raw_manifest(
    ui: &mut egui::Ui,
    raw: &[u8],
    manifest_sha256: &str,
    ru: bool,
) -> egui::collapsing_header::CollapsingResponse<()> {
    egui::CollapsingHeader::new(tr(
        ru,
        "Original validated manifest",
        "Исходный проверенный манифест",
    ))
    .id_salt(("ak820_original_manifest", manifest_sha256))
    .show(ui, |ui| {
        ui.label(tr(
            ru,
            "Local read-only view; may contain private metadata. Nothing is exported or logged.",
            "Локальный просмотр без изменений; возможны личные метаданные. Экспорт и запись в журнал не выполняются.",
        ));
        match std::str::from_utf8(raw) {
            Ok(text) => {
                egui::ScrollArea::vertical()
                    .id_salt(("ak820_original_manifest_scroll", manifest_sha256))
                    .max_height(240.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(text).monospace())
                                .selectable(false)
                                .wrap(),
                        );
                    });
            }
            Err(_) => {
                // Validation normally rejects non-UTF-8 JSON. Never display a
                // lossy substitute as the original bytes, even defensively.
                ui.label(tr(
                    ru,
                    "Original manifest is not valid UTF-8; exact text preview is unavailable.",
                    "Исходный манифест не является UTF-8; точный текстовый просмотр недоступен.",
                ));
            }
        }
    })
}

fn backup_date(utc: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(utc)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%d.%m.%Y · %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| short_text(utc))
}

fn changed_sections(plan: &crate::ak820_restore_plan::RestorePlan, ru: bool) -> String {
    use crate::ak820_restore_plan::SettingsSection::*;
    let sections = plan
        .changed_sections()
        .into_iter()
        .map(|section| match section {
            Keys => tr(ru, "key assignments", "назначения клавиш"),
            Encoder => tr(ru, "encoder", "энкодер"),
            Layout => tr(ru, "layout", "раскладка"),
            Macros => tr(ru, "macros", "макросы"),
            Combos => tr(ru, "combos", "комбинации"),
            Settings => tr(ru, "key behavior", "поведение клавиш"),
            TapDance => "Tap Dance",
            KeyOverrides => "Key Overrides",
            AltRepeat => "Alternate Repeat",
            Lighting => tr(ru, "saved lighting", "сохранённая подсветка"),
            LightingPreview => tr(ru, "lighting preview", "предпросмотр подсветки"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{}: {sections}", tr(ru, "Changes", "Изменения"))
}

fn draw_preview(
    ui: &mut egui::Ui,
    value: &Preview,
    plan: Option<&crate::ak820_restore_plan::RestorePlan>,
    reset: bool,
    ru: bool,
) {
    if !value.changed {
        ui.strong(tr(
            ru,
            "The keyboard already matches this backup.",
            "Настройки клавиатуры уже совпадают с копией.",
        ));
        return;
    }
    ui.strong(if reset {
        tr(
            ru,
            "Reset the keyboard to factory settings?",
            "Вернуть заводские настройки?",
        )
    } else {
        tr(
            ru,
            "Restore this backup?",
            "Восстановить настройки из копии?",
        )
    });
    ui.add_space(6.0);
    if reset {
        ui.label(tr(ru,
            "Keys, encoder, behavior and lighting will return to their defaults. Macros will be cleared. The firmware version stays the same.",
            "Назначения и поведение клавиш, энкодер и подсветка вернутся к заводским настройкам. Все макросы будут удалены. Версия прошивки останется прежней."));
    } else if let Some(plan) = plan {
        ui.label(changed_sections(plan, ru));
    }
    ui.add_space(6.0);
    ui.label(tr(ru,
        "The app saves a copy of your current settings first. When prompted, hold Esc and left Ctrl for 3 seconds.",
        "Сначала приложение сохранит текущие настройки. Когда появится подсказка, удерживайте Esc и левый Ctrl 3 секунды."));
}

/// Invalidate stale snapshots even while the page is closed. Restore completion
/// is delivered separately by the HID worker, including after cancellation.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn invalidate_closed(ctx: &egui::Context, generation: u64) {
    ctx.data_mut(|d| {
        if let Some(mut state) = d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)) {
            state.invalidate_target(generation);
            d.insert_temp(egui::Id::unique(STATE_ID), state);
        }
    });
}

pub(super) fn close_page(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        if let Some(mut state) = d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)) {
            state.close();
            d.insert_temp(egui::Id::unique(STATE_ID), state);
        }
    });
}

pub(super) fn page_busy(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
        .is_some_and(|state| {
            state.file_busy() || state.capture_pending.is_some() || state.restore_pending.is_some()
        })
}

fn draw_history_warning(ui: &mut egui::Ui, invalid_skipped: usize, ru: bool) {
    if invalid_skipped > 0 {
        ui.label(format!(
            "{}: {}",
            tr(
                ru,
                "Folders skipped because validation failed",
                "Папок не прошли проверку",
            ),
            invalid_skipped
        ));
    }
}

pub(crate) fn show_page(app: &mut EntropyApp, ui: &mut egui::Ui, rect: egui::Rect) {
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    super::settings_page(
        ui,
        rect,
        title(app.app_settings.language, on_device(app)),
        tr(
            ru,
            "Keep a copy of the keyboard settings on this computer.",
            "Копии настроек клавиатуры хранятся на этом компьютере.",
        ),
        |ui| show(app, ui),
    );
}

#[derive(Clone, Copy)]
struct BackupView {
    ru: bool,
    busy: bool,
    connected: bool,
    can_capture: bool,
    metrics: crate::ui_style::ResponsiveMetrics,
}

#[derive(Default)]
struct BackupActions {
    file: Option<FileAction>,
    read: Option<ReadFor>,
    restore: bool,
    repair: bool,
    capture: bool,
    cancel: bool,
}

fn draw_picker(
    ui: &mut egui::Ui,
    app: &mut EntropyApp,
    state: &mut WindowState,
    view: BackupView,
    history: bool,
    output: &mut BackupActions,
) {
    let BackupView {
        ru, busy, metrics, ..
    } = view;
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    let path_label = ui.label(if history {
        tr(
            ru,
            "Select or enter the backup folder path",
            "Выберите папку копий или введите путь к ней",
        )
    } else {
        tr(
            ru,
            "Select or enter the backup manifest.json file",
            "Выберите файл manifest.json резервной копии или введите путь к нему",
        )
    });
    let path_response = crate::ui_style::modern_text_field_sized(
        ui,
        egui::Id::unique("ak820_backup_path"),
        &mut state.path_entry,
        egui::vec2(ui.available_width(), metrics.settings_control_height()),
        "",
        4096,
        egui::Align::Min,
    )
    .labelled_by(path_label.id);
    let submit = path_response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let escape = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if escape {
        path_response.surrender_focus();
        state.choosing_path = None;
        state.capture_after_folder = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            state.browser = None;
        }
    }
    ui.horizontal_wrapped(|ui| {
        if (crate::ui_style::action_button(
            ui,
            tr(ru, "Open", "Открыть"),
            !busy && !state.path_entry.trim().is_empty(),
        )
        .clicked()
            || submit)
            && !escape
            && !busy
            && !state.path_entry.trim().is_empty()
        {
            let path = PathBuf::from(&state.path_entry);
            output.file = Some(if history {
                FileAction::History(path)
            } else {
                FileAction::OpenManifest(path)
            });
            state.choosing_path = None;
        }
        if crate::ui_style::action_button(ui, tr(ru, "Cancel", "Отмена"), true).clicked() {
            state.choosing_path = None;
            state.capture_after_folder = false;
            #[cfg(not(target_arch = "wasm32"))]
            {
                state.browser = None;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if crate::ui_style::action_button(ui, tr(ru, "Browse…", "Обзор…"), !busy).clicked()
        {
            let mode = if history {
                super::file_browser::BrowserMode::Directory
            } else {
                super::file_browser::BrowserMode::File
            };
            let start = if history && !state.path_entry.trim().is_empty() {
                PathBuf::from(&state.path_entry)
            } else {
                dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
            };
            state.browser = Some(Arc::new(Mutex::new(
                super::file_browser::FileBrowser::pick(app, start, mode, ctx),
            )));
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    if !busy {
        let result = state.browser.as_ref().and_then(|browser| {
            browser
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .show(ui, ru)
        });
        if let Some(result) = result {
            state.browser = None;
            match result {
                super::file_browser::BrowserResult::Selected(path) => {
                    output.file = Some(FileAction::OpenManifest(path));
                    state.choosing_path = None;
                }
                super::file_browser::BrowserResult::Cancelled => {
                    state.choosing_path = None;
                    state.capture_after_folder = false;
                }
                super::file_browser::BrowserResult::Directory(path) => {
                    if history {
                        output.file = Some(FileAction::History(path));
                        state.choosing_path = None;
                    }
                }
            }
        }
    }
}

fn draw_controls(
    ui: &mut egui::Ui,
    app: &mut EntropyApp,
    state: &mut WindowState,
    view: BackupView,
    output: &mut BackupActions,
) {
    let BackupView {
        ru,
        busy,
        metrics,
        connected,
        can_capture,
    } = view;
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    let row_width = ui.available_width();
    let control_width = metrics.value(190.0).min(row_width * 0.5);
    let control_size = egui::vec2(control_width, metrics.settings_control_height());
    let mut select = None;
    #[cfg(not(target_arch = "wasm32"))]
    if app.interrupted_macro_plan().is_some() {
        ui.strong(tr(
            ru,
            "Macro upload interrupted",
            "Запись макросов прервалась",
        ));
        ui.label(tr(ru,
            "The keyboard has disabled all 16 macros. Clear them to reopen the editor. Keys, lighting and other settings will stay as they are.",
            "Клавиатура отключила все 16 макросов. Очистите их, чтобы открыть редактор. Раскладка, подсветка и остальные настройки сохранятся.",
        ));
        ui.label(tr(ru,
            "A memory copy will be saved first. To get your macros back you need an earlier settings backup.",
            "Сначала сохранится снимок памяти. Чтобы вернуть макросы, понадобится более ранняя копия настроек.",
        ));
        if crate::ui_style::action_button(
            ui,
            tr(ru, "Clear macros…", "Очистить макросы…"),
            !busy && state.root.is_some(),
        )
        .clicked()
        {
            output.repair = true;
        }
        ui.add_space(metrics.value(12.0));
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    if connected {
        crate::ui_style::settings_list_row(
            ui,
            row_width,
            metrics.value(45.0),
            tr(ru, "Factory settings", "Заводские настройки"),
            true,
            control_width,
            |ui| {
                if crate::ui_style::modern_button(
                    ui,
                    tr(ru, "Reset keyboard…", "Сбросить настройки…"),
                    control_size,
                    !busy && can_capture && state.root.is_some(),
                )
                .clicked()
                {
                    output.read = Some(ReadFor::Reset);
                }
            },
        );
    }
    crate::ui_style::settings_list_row(
        ui,
        row_width,
        metrics.value(45.0),
        tr(ru, "From a file", "Из файла"),
        true,
        control_width,
        |ui| {
            if crate::ui_style::icon_button(
                ui,
                crate::ui_icons::Icon::FolderOpen,
                tr(ru, "Open backup…", "Открыть копию…"),
                control_size,
                !busy,
            )
            .clicked()
            {
                select = Some(false);
            }
        },
    );
    crate::ui_style::settings_list_row(
        ui,
        row_width,
        metrics.value(45.0),
        tr(ru, "Save location", "Где хранить копии"),
        true,
        control_width,
        |ui| {
            if crate::ui_style::icon_button(
                ui,
                crate::ui_icons::Icon::FolderOpen,
                tr(ru, "Choose backup folder…", "Папка для копий…"),
                control_size,
                !busy,
            )
            .clicked()
            {
                select = Some(true);
            }
        },
    );
    if let Some(history) = select {
        state.capture_after_folder = false;
        state.folder_generation = None;
        state.choosing_path = Some(history);
        state.path_entry.clear();
        #[cfg(not(target_arch = "wasm32"))]
        {
            use super::file_browser::{BrowserMode, FileBrowser};
            state.browser = None;
            if FileBrowser::native_available(app) {
                let mode = if history {
                    BrowserMode::Directory
                } else {
                    BrowserMode::File
                };
                let directory = state
                    .root
                    .clone()
                    .or_else(dirs::home_dir)
                    .unwrap_or_default();
                let browser = FileBrowser::pick(app, directory, mode, ctx);
                state.browser = Some(Arc::new(Mutex::new(browser)));
            }
        }
    }
    ui.spacing_mut().item_spacing.y = metrics.value(4.0);
    ui.add_space(metrics.value(6.0));
    if let Some(root) = &state.root {
        let name = root.file_name().unwrap_or_else(|| root.as_os_str());
        let folder = format!(
            "{} · {}",
            tr(ru, "Folder", "Папка"),
            short_text(&name.to_string_lossy())
        );
        let path = root
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>();
        ui.add(
            egui::Label::new(
                egui::RichText::new(folder)
                    .size(metrics.value(12.0))
                    .color(crate::ui_style::muted_text(ui.visuals().dark_mode)),
            )
            .truncate(),
        )
        .on_hover_text(path);
    } else {
        ui.label(tr(
            ru,
            "Choose a folder for new backups.",
            "Выберите папку для новых копий.",
        ));
    }
    if app.ak820_demo {
        ui.label(tr(
            ru,
            "Connect a supported keyboard to save its settings.",
            "Подключите поддерживаемую клавиатуру, чтобы сохранить её настройки.",
        ));
    } else if !connected {
        ui.label(tr(
            ru,
            "Connect the AK820 via USB to save or restore settings.",
            "Чтобы сохранить или вернуть настройки, подключите AK820 по USB.",
        ));
    } else if !can_capture && state.capture_pending.is_none() {
        #[cfg(not(target_arch = "wasm32"))]
        if let super::vial_hid_task::CaptureAvailability::Unavailable(cause) =
            app.capture_availability()
        {
            if cause == super::vial_hid_task::CaptureFailure::Disconnected
                && app.selected_device.is_none()
            {
                ui.label(tr(
                    ru,
                    "Connect the AK820 via USB to save its settings.",
                    "Для сохранения настроек подключите AK820 по USB.",
                ));
            } else {
                ui.label(capture_problem_text(cause, ru));
            }
        }
    }
    if state.cancelled_before_write {
        ui.label(tr(
            ru,
            "Cancelled. Keyboard settings are unchanged.",
            "Отменено. Настройки клавиатуры не изменились.",
        ));
    }
    if state.restore_verified {
        ui.label(if state.macro_repair {
            tr(
                ru,
                "Macros cleared. Other settings are unchanged.",
                "Макросы очищены. Остальные настройки не изменились.",
            )
        } else if state.reset_preview {
            tr(
                ru,
                "Factory settings restored and verified.",
                "Заводские настройки восстановлены и проверены.",
            )
        } else {
            tr(
                ru,
                "Settings restored and verified.",
                "Настройки восстановлены и проверены.",
            )
        });
    }
}

fn draw_selected(
    ui: &mut egui::Ui,
    app: &EntropyApp,
    state: &mut WindowState,
    view: BackupView,
    output: &mut BackupActions,
) {
    let BackupView {
        ru,
        busy,
        connected,
        can_capture,
        ..
    } = view;
    if let Some(location) = state.undo_backup.as_ref().filter(|_| connected) {
        if crate::ui_style::action_button(
            ui,
            tr(
                ru,
                "Restore previous settings…",
                "Вернуть прежние настройки…",
            ),
            !busy && can_capture && state.root.is_some(),
        )
        .clicked()
        {
            #[cfg(not(target_arch = "wasm32"))]
            {
                output.file = Some(FileAction::Undo(
                    location.clone(),
                    app.connection_generation,
                ));
            }
        }
    }
    if state.target_stale {
        ui.label(tr(
            ru,
            "The connection changed. Read the keyboard again.",
            "Подключение изменилось. Снова прочитайте настройки клавиатуры.",
        ));
    }
    if state.saved_name.is_some() {
        ui.label(tr(
            ru,
            "Backup saved and verified.",
            "Копия сохранена и проверена.",
        ));
    }
    if let Some(source) = &state.source {
        ui.separator();
        ui.strong(backup_date(
            source.archive().manifest["created_utc"]
                .as_str()
                .unwrap_or(""),
        ));
        ui.horizontal_wrapped(|ui| {
            if connected
                && crate::ui_style::action_button(
                    ui,
                    tr(ru, "Restore backup…", "Восстановить копию…"),
                    !busy && can_capture && state.source_path.is_some() && state.root.is_some(),
                )
                .clicked()
            {
                output.read = Some(ReadFor::Restore);
            }
            if crate::ui_style::action_button(
                ui,
                tr(ru, "Delete…", "Удалить…"),
                !busy && state.source_path.is_some(),
            )
            .clicked()
            {
                state.delete_confirm = true;
            }
        });
        ui.collapsing(tr(ru, "Details", "Подробности"), |ui| {
            draw_source(ui, source, ru)
        });
        if state.delete_confirm {
            let name = state
                .source_path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|p| p.to_string_lossy())
                .unwrap_or_default();
            ui.label(format!(
                "{}: {}",
                tr(
                    ru,
                    "Permanently delete all files of this validated backup",
                    "Безвозвратно удалить все файлы этой проверенной копии"
                ),
                short_text(&name)
            ));
            ui.horizontal_wrapped(|ui| {
                if crate::ui_style::action_button(
                    ui,
                    tr(ru, "Delete permanently", "Удалить безвозвратно"),
                    !busy,
                )
                .clicked()
                {
                    if let Some(path) = &state.source_path {
                        output.file = Some(FileAction::Delete {
                            path: path.clone(),
                            manifest_sha256: source.archive().manifest_sha256.clone(),
                        });
                    }
                    state.delete_confirm = false;
                }
                if crate::ui_style::action_button(
                    ui,
                    tr(ru, "Keep backup", "Сохранить копию"),
                    true,
                )
                .clicked()
                {
                    state.delete_confirm = false;
                }
            });
        }
    }
}

fn draw_history(
    ui: &mut egui::Ui,
    state: &WindowState,
    view: BackupView,
    output: &mut BackupActions,
) {
    let BackupView { ru, busy, .. } = view;
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong(tr(ru, "Saved backups", "Сохранённые копии"));
        if crate::ui_style::action_button(
            ui,
            tr(ru, "Refresh list", "Обновить список"),
            !busy && state.root.is_some(),
        )
        .clicked()
        {
            output.file = state.root.clone().map(FileAction::Scan);
        }
    });
    if let Some(history) = &state.history {
        if history.entries.is_empty() {
            ui.label(tr(
                ru,
                "No backups in this folder yet.",
                "В этой папке пока нет копий.",
            ));
        }
        let mut entries = history.entries.iter().collect::<Vec<_>>();
        entries.sort_by(|a, b| b.created_utc.cmp(&a.created_utc));
        for entry in entries {
            let Some(id) = &entry.settings_id else {
                ui.label(format!(
                    "{} · {}",
                    backup_date(&entry.created_utc),
                    if entry.interrupted_macros {
                        tr(
                            ru,
                            "Interrupted macro upload · memory copy only",
                            "Запись макросов прервалась · только снимок памяти",
                        )
                    } else {
                        tr(
                            ru,
                            "Before update · memory copy, cannot restore settings",
                            "До обновления · копия памяти, из неё нельзя перенести настройки",
                        )
                    }
                ));
                continue;
            };
            let suffix = if entry.name.starts_with("ak820-before-reset-") {
                tr(ru, " · Before reset", " · До сброса")
            } else if entry.name.starts_with("ak820-before-restore-") {
                tr(ru, " · Before restore", " · До восстановления")
            } else {
                ""
            };
            let selected = state.source_path.as_ref() == Some(&entry.path);
            let label = format!("{}{}", backup_date(&entry.created_utc), suffix);
            if ui
                .add_enabled(!busy, egui::Button::selectable(selected, label).wrap())
                .on_hover_text(short_text(&entry.name))
                .clicked()
            {
                output.file = Some(FileAction::Open(entry.path.clone(), Some(id.clone())));
            }
        }
        draw_history_warning(ui, history.invalid_skipped, ru);
    }
}

fn draw_operation(
    ui: &mut egui::Ui,
    app: &EntropyApp,
    state: &mut WindowState,
    view: BackupView,
    output: &mut BackupActions,
) {
    let BackupView {
        ru,
        busy,
        can_capture,
        metrics,
        ..
    } = view;
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    if let Some((id, _)) = state.capture_pending {
        #[cfg(not(target_arch = "wasm32"))]
        let progress = app.ak820_backup_capture_progress(id).unwrap_or(0.0);
        #[cfg(target_arch = "wasm32")]
        let progress = 0.0;
        ui.label(tr(
            ru,
            "Reading keyboard settings…",
            "Чтение настроек клавиатуры…",
        ));
        ui.add(egui::ProgressBar::new(progress).show_percentage());
        if crate::ui_style::action_button(ui, tr(ru, "Cancel", "Отмена"), true).clicked() {
            output.cancel = true;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    if state.restore_pending.is_none() {
        if let Some(value) = &state.preview {
            draw_preview(
                ui,
                value,
                state.preview_plan.as_deref(),
                state.reset_preview,
                ru,
            );
            if !state.reset_preview {
                if let Some(source) = &state.source {
                    ui.label(backup_date(
                        source.archive().manifest["created_utc"]
                            .as_str()
                            .unwrap_or(""),
                    ));
                }
            }
            let needed = value.changed;
            ui.add_space(metrics.value(12.0));
            ui.horizontal_wrapped(|ui| {
                if needed {
                    let label = if state.reset_preview {
                        tr(ru, "Reset", "Сбросить")
                    } else {
                        tr(ru, "Restore", "Восстановить")
                    };
                    if crate::ui_style::action_button(
                        ui,
                        label,
                        state.can_confirm(busy, can_capture) && !app.ak820_read_only_for_display(),
                    )
                    .clicked()
                    {
                        output.restore = true;
                    }
                }
                let back = if needed {
                    tr(ru, "Cancel", "Отмена")
                } else {
                    tr(ru, "Back", "Назад")
                };
                if crate::ui_style::action_button(ui, back, !busy).clicked() {
                    state.preview = None;
                    state.preview_plan = None;
                    state.target = None;
                }
            });
        }
    }
    if let Some((id, _)) = state.restore_pending {
        #[cfg(not(target_arch = "wasm32"))]
        let progress = app.ak820_restore_progress(id).unwrap_or(0);
        #[cfg(target_arch = "wasm32")]
        let progress = 0;
        let label = match progress {
            0..=9 => tr(ru, "Checking the keyboard…", "Проверка клавиатуры…"),
            10..=19 => tr(
                ru,
                "Saving and checking a backup…",
                "Сохранение и проверка копии…",
            ),
            20 => tr(
                ru,
                "Release the keys, then hold Esc and left Ctrl for 3 seconds.",
                "Отпустите клавиши, затем удерживайте Esc и левый Ctrl 3 секунды.",
            ),
            21..=29 => tr(ru, "Checking settings…", "Проверка настроек…"),
            30..=94 if state.macro_repair => tr(ru, "Clearing macros…", "Очистка макросов…"),
            30..=94 if state.reset_preview => tr(
                ru,
                "Restoring factory settings…",
                "Возврат к заводским настройкам…",
            ),
            30..=94 => tr(ru, "Restoring settings…", "Восстановление настроек…"),
            _ => tr(ru, "Verifying the result…", "Проверка результата…"),
        };
        ui.label(label);
        if progress == 20 {
            #[cfg(not(target_arch = "wasm32"))]
            let ms = app.ak820_restore_hold_ms(id).unwrap_or(3000);
            #[cfg(target_arch = "wasm32")]
            let ms = 3000u16;
            let seconds = ms / 1000;
            let fraction = ms % 1000 / 100;
            let text = if ru {
                format!("Осталось {seconds},{fraction} с")
            } else {
                format!("{seconds}.{fraction} s left")
            };
            ui.add(egui::ProgressBar::new(1.0 - f32::from(ms) / 3000.0).text(text));
        } else {
            ui.add(egui::ProgressBar::new(progress as f32 / 100.0).show_percentage());
        }
        if crate::ui_style::action_button(ui, tr(ru, "Stop", "Остановить"), true).clicked()
        {
            output.cancel = true;
        }
        if progress >= 30 && state.macro_repair {
            ui.label(tr(
                ru,
                "Stopping cannot undo a macro clear.",
                "Остановка не вернёт очищенные макросы.",
            ));
        } else if progress >= 30 {
            ui.label(tr(ru, "Stopping keeps any changes already written. The previous settings are in your backup.", "Записанные изменения сохранятся. Прежние настройки можно вернуть из копии."));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn report_problem(state: &WindowState) -> Option<crate::ak820_report::Operation> {
    use super::vial_hid_task::CaptureFailure;
    use crate::ak820_report::Operation;
    if let Some(cause) = state.capture_error {
        let reason = match cause {
            CaptureFailure::OperationBusy => "operation_busy",
            CaptureFailure::LeaseBusy => "device_busy",
            CaptureFailure::Disconnected => "disconnected",
            CaptureFailure::Cancelled => return None,
            CaptureFailure::Storage => "storage_unverified",
            CaptureFailure::Reconciliation => "reconciliation_failed",
            CaptureFailure::Failed => "capture_failed",
        };
        return Some(Operation::failed("backing_up", reason));
    }
    let reason = match state.error? {
        Problem::Restore => return Some(Operation::failed("restoring", "readback_unconfirmed")),
        Problem::File => "file_unavailable",
        Problem::Inspection(cause) => match cause {
            files::BackupInspectionError::Image => "unsupported_image",
            files::BackupInspectionError::Version => "unsupported_format",
            files::BackupInspectionError::Policy => "policy_denied",
            files::BackupInspectionError::Invalid => "invalid_backup",
            files::BackupInspectionError::Io => "read_failed",
            files::BackupInspectionError::Changed => "files_changed",
        },
        Problem::Changed => "connection_changed",
        Problem::Incompatible => "incompatible",
    };
    Some(Operation::failed("backup", reason))
}

fn draw_status(ui: &mut egui::Ui, state: &WindowState, ru: bool) {
    if let Some(cause) = state.capture_error {
        ui.colored_label(egui::Color32::LIGHT_RED, capture_problem_text(cause, ru));
    }
    if let Some(error) = state.error {
        ui.colored_label(egui::Color32::LIGHT_RED, problem_text(error, ru));
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(action) = report_problem(state) {
        super::ak820_report_ui::link(ui, ru, action);
    }
    if state.file_busy() {
        ui.spinner();
        ui.label(tr(
            ru,
            "Checking local files…",
            "Проверка локальных файлов…",
        ));
    }
}

fn draw_save(
    ui: &mut egui::Ui,
    app: &EntropyApp,
    state: &mut WindowState,
    view: BackupView,
    output: &mut BackupActions,
) {
    let BackupView {
        ru,
        busy,
        can_capture,
        metrics,
        ..
    } = view;
    if crate::ui_style::icon_button(
        ui,
        crate::ui_icons::Icon::DatabaseBackup,
        tr(ru, "Save backup", "Сохранить копию"),
        metrics.size(168.0, 32.0),
        !busy && can_capture,
    )
    .clicked()
    {
        state.saved_name = None;
        state.restore_verified = false;
        state.read_for = None;
        state.target = None;
        output.file = None;
        if state.root.is_some() {
            output.capture = true;
            state.save_after_capture = true;
        } else {
            state.capture_after_folder = true;
            #[cfg(not(target_arch = "wasm32"))]
            {
                state.folder_generation = Some(app.connection_generation);
            }
            state.choosing_path = Some(true);
            state.path_entry.clear();
        }
    }
}

pub(crate) fn show(app: &mut EntropyApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    if !ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::unique(OPEN_ID))
            .unwrap_or(false)
    }) {
        return;
    }
    let ru = app.app_settings.language == crate::i18n::Language::Russian;
    let mut state = ctx
        .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
        .unwrap_or_default();
    #[cfg(not(target_arch = "wasm32"))]
    state.invalidate_target(app.connection_generation);
    if state.root.is_none() {
        state.root = app.app_settings.ak820_backup_folder.clone();
        #[cfg(not(target_arch = "wasm32"))]
        if state.root.is_none() {
            state.root = super::ak820_default_backup_folder();
        }
    }
    let mut start_read = None;
    if let Some(pending) = &state.pending {
        let outcome = pending
            .receiver
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .try_recv();
        match outcome {
            Ok(message) => {
                let selected = matches!(&message.result, Ok(Some(FilePayload::History { root, .. })) if Some(root) != state.root.as_ref());
                let compare = match &message.result {
                    Ok(Some(FilePayload::Source {
                        compare_generation, ..
                    })) => *compare_generation,
                    _ => None,
                };
                let accepted = state.accept(message);
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(generation) = compare.filter(|_| accepted) {
                    if generation == app.connection_generation {
                        start_read = Some(ReadFor::Restore);
                    } else {
                        state.error = Some(Problem::Changed);
                    }
                }
                if accepted && selected {
                    app.app_settings.ak820_backup_folder = state.root.clone();
                    super::save_app_settings(&app.app_settings);
                } else if state.error.is_some() {
                    state.capture_after_folder = false;
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                state.pending = None;
                state.error = Some(Problem::File);
            }
        }
    }
    let mut capture = false;
    let mut restore = false;
    #[cfg(not(target_arch = "wasm32"))]
    let waiting = if let Some(token) = state.waiting_for_indicator.take() {
        if app.ak820_os_indicator_owns_hid() && token.same_selection(app) {
            state.waiting_for_indicator = Some(token);
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
            true
        } else {
            let confirm = std::mem::take(&mut state.resume_confirm);
            if token.returned(app) {
                restore = confirm && !state.target_stale;
                capture = !confirm;
            } else {
                state.read_for = None;
                state.save_after_capture = false;
                state.error = Some(Problem::Changed);
            }
            false
        }
    } else {
        false
    };
    #[cfg(target_arch = "wasm32")]
    let waiting = false;
    let busy = waiting
        || restore
        || capture
        || state.file_busy()
        || state.capture_pending.is_some()
        || state.restore_pending.is_some();
    #[cfg(not(target_arch = "wasm32"))]
    let can_capture = app.capture_availability()
        == super::vial_hid_task::CaptureAvailability::Ready
        || app.wait_for_indicator().is_some();
    #[cfg(target_arch = "wasm32")]
    let can_capture = false;
    if !busy && !state.target_stale && state.target.is_some() {
        if let Some(reason) = state.read_for.take() {
            state.prepare_preview(reason);
        }
    }
    if state.file_in_flight.load(Ordering::Acquire) {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    let mut file_action = None;
    if state.refresh_history && !busy && state.choosing_path.is_none() {
        state.refresh_history = false;
        file_action = state.root.clone().map(FileAction::Scan);
    }
    if state.capture_after_folder && state.root.is_some() && !busy {
        state.capture_after_folder = false;
        #[cfg(not(target_arch = "wasm32"))]
        let same_generation = state.folder_generation == Some(app.connection_generation);
        #[cfg(target_arch = "wasm32")]
        let same_generation = false;
        state.folder_generation = None;
        if can_capture && same_generation {
            state.target = None;
            capture = true;
            state.save_after_capture = true;
        } else if !same_generation {
            state.error = Some(Problem::Changed);
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            if let super::vial_hid_task::CaptureAvailability::Unavailable(cause) =
                app.capture_availability()
            {
                state.capture_error = Some(cause);
            }
        }
    }
    if state.save_after_capture && state.capture_pending.is_none() && !busy && !capture {
        state.save_after_capture = false;
        if !state.target_stale {
            if let (Some(root), Some(target)) = (&state.root, &state.target) {
                file_action = Some(FileAction::Save {
                    root: root.clone(),
                    snapshot: target.data.clone(),
                });
            }
        }
    }
    let metrics = crate::ui_style::ResponsiveMetrics::from_ctx(ctx);
    let width = crate::ui_style::settings_page_list_width(ui);
    let choosing = state.choosing_path.is_some();
    let normal = !choosing
        && start_read.is_none()
        && state.preview.is_none()
        && state.restore_pending.is_none()
        && state.capture_pending.is_none();
    let connected = on_device(app);
    let reserve = if normal && connected {
        metrics.value(56.0)
    } else {
        0.0
    };
    let scroll_height = (ui.available_height() - reserve).max(metrics.value(80.0));

    let view = BackupView {
        ru,
        // The worker starts after drawing. Reserve this frame too, so a
        // history scan cannot swallow a click on a newly enabled action.
        busy: busy || file_action.is_some(),
        connected,
        can_capture,
        metrics,
    };
    let mut output = BackupActions {
        file: file_action,
        read: start_read,
        restore,
        capture,
        ..Default::default()
    };
    ui.vertical_centered(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(width, scroll_height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("ak820_backup_inspection_page", choosing))
                    .max_height(scroll_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if let Some(history) = state.choosing_path {
                            draw_picker(ui, app, &mut state, view, history, &mut output);
                            return;
                        }
                        if normal {
                            draw_controls(ui, app, &mut state, view, &mut output);
                            draw_selected(ui, app, &mut state, view, &mut output);
                            draw_history(ui, &state, view, &mut output);
                        }
                        draw_operation(ui, app, &mut state, view, &mut output);
                        draw_status(ui, &state, ru);
                    });
            },
        );
        if normal && connected {
            ui.add_space(metrics.value(8.0));
            draw_save(ui, app, &mut state, view, &mut output);
        }
    });
    let BackupActions {
        file: mut file_action,
        read: start_read,
        mut capture,
        mut restore,
        repair,
        cancel,
    } = output;
    if let Some(reason) = start_read {
        state.read_for = Some(reason);
        state.target = None;
        state.preview_plan = None;
        state.preview = None;
        state.saved_name = None;
        state.restore_verified = false;
        state.delete_confirm = false;
        state.error = None;
        state.save_after_capture = false;
        file_action = None;
        capture = true;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if capture {
        state.cancelled_before_write = false;
        state.choosing_path = None;
        state.browser = None;
        state.capture_error = None;
        if let Some(token) = app.wait_for_indicator() {
            state.waiting_for_indicator = Some(token);
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
        } else {
            let id = state.id();
            match app.start_ak820_backup_capture(ctx, id) {
                Ok(()) => state.capture_pending = Some((id, app.connection_generation)),
                Err(cause) => {
                    state.save_after_capture = false;
                    state.read_for = None;
                    state.capture_error = Some(cause);
                }
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if restore {
        if let Some(token) = app.wait_for_indicator() {
            state.waiting_for_indicator = Some(token);
            state.resume_confirm = true;
            ctx.request_repaint_after(std::time::Duration::from_millis(20));
            restore = false;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if restore || repair {
        state.choosing_path = None;
        state.browser = None;
        let prepared = if repair {
            app.interrupted_macro_plan()
                .zip(state.root.as_deref())
                .map(|(plan, root)| PreparedRestore::interrupted_macros(plan, root))
                .ok_or(Problem::Changed)
        } else {
            state.prepare_request(app.connection_generation)
        };
        match prepared {
            Ok(request) => {
                let id = state.id();
                if app.start_ak820_restore(ctx, id, Arc::new(request))
                    == super::vial_hid_task::VialHidTaskStart::Started
                {
                    state.restore_pending = Some((id, app.connection_generation));
                    state.macro_repair = repair;
                    state.cancelled_before_write = false;
                    state.error = None;
                    state.restore_verified = false;
                } else {
                    state.error = Some(Problem::Changed);
                }
            }
            Err(error) => state.error = Some(error),
        }
    }
    if cancel {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((id, _)) = state.capture_pending {
            app.cancel_ak820_backup_capture(id);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((id, _)) = state.restore_pending {
            app.cancel_ak820_restore(id);
            state.target_stale = true;
            state.preview_plan = None;
        }
        // Keep the restore request token until the worker reports the actual
        // outcome. Close discards it only after signalling cancellation.
        state.save_after_capture = false;
        state.capture_after_folder = false;
        state.read_for = None;
        state.resume_confirm = false;
        state.waiting_for_indicator = None;
        if state.capture_pending.take().is_some() {
            state.capture_error = Some(super::vial_hid_task::CaptureFailure::Cancelled);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(action) = file_action {
        start_file(ctx, &mut state, action);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (file_action, capture, restore);
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_change_cancels_pending_automatic_save() {
        let mut state = WindowState {
            capture_pending: Some((7, 11)),
            save_after_capture: true,
            capture_after_folder: true,
            ..Default::default()
        };
        state.invalidate_target(12);
        assert!(state.capture_pending.is_none());
        assert!(!state.save_after_capture);
        assert!(!state.capture_after_folder);
        assert!(state.target_stale);
        assert_eq!(state.error, Some(Problem::Changed));
    }

    #[test]
    fn history_warning_uses_only_the_canonical_count_in_both_languages() {
        for (ru, prefix) in [
            (false, "Folders skipped because validation failed"),
            (true, "Папок не прошли проверку"),
        ] {
            for count in [0, 1, 2, 128] {
                let ctx = egui::Context::default();
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(900.0, 700.0),
                        )),
                        ..Default::default()
                    },
                    |root| {
                        egui::CentralPanel::default().show(root, |ui| {
                            draw_history_warning(ui, count, ru);
                        });
                    },
                );
                output.textures_delta.clear();
                assert!(output.platform_output.commands.is_empty());
                let labels: Vec<_> = output
                    .shapes
                    .into_iter()
                    .filter_map(|shape| match shape.shape {
                        egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                        _ => None,
                    })
                    .collect();
                if count == 0 {
                    assert!(labels.is_empty());
                } else {
                    assert_eq!(labels, vec![format!("{prefix}: {count}")]);
                }
            }
        }
    }

    // Presentation-only bytes, not an admitted backup/image fixture.
    fn raw_manifest_labels(raw: &[u8], expanded: bool, ru: bool) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let mut output = None;
        for _ in 0..2 {
            output = Some(ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        let response = draw_raw_manifest(ui, raw, "presentation-only", ru);
                        if expanded {
                            let mut state =
                                egui::collapsing_header::CollapsingState::load_with_default_open(
                                    ui.ctx(),
                                    response.header_response.id,
                                    false,
                                );
                            state.set_open(true);
                            state.store(ui.ctx());
                        }
                    });
                },
            ));
            output.as_mut().unwrap().textures_delta.clear();
            assert!(output.as_ref().unwrap().platform_output.commands.is_empty());
        }
        output
            .unwrap()
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn raw_manifest_is_collapsed_by_default_without_exposing_private_text() {
        let raw = br#"{ "private_metadata": "presentation-only" }"#;
        for ru in [false, true] {
            let labels = raw_manifest_labels(raw, false, ru);
            assert!(labels.iter().any(|label| label
                == tr(
                    ru,
                    "Original validated manifest",
                    "Исходный проверенный манифест",
                )));
            assert!(!labels
                .iter()
                .any(|label| label.contains("private_metadata")));
        }
    }

    #[test]
    fn expanded_raw_manifest_preserves_original_whitespace_and_unicode() {
        let raw = "  {\r\n  \"note\": \"Пример\", \"value\": 1  }\n".as_bytes();
        let before = raw.to_vec();
        for ru in [false, true] {
            let labels = raw_manifest_labels(raw, true, ru);
            assert!(labels.iter().any(|label| label.as_bytes() == raw));
            assert_eq!(raw, before);
        }
    }

    #[test]
    fn raw_manifest_preview_never_substitutes_lossy_utf8() {
        for ru in [false, true] {
            let labels = raw_manifest_labels(b"\xffprivate_metadata", true, ru);
            assert!(labels.iter().any(|label| label
                == tr(
                    ru,
                    "Original manifest is not valid UTF-8; exact text preview is unavailable.",
                    "Исходный манифест не является UTF-8; точный текстовый просмотр недоступен.",
                )));
            assert!(!labels
                .iter()
                .any(|label| label.contains("private_metadata") || label.contains('\u{fffd}')));
        }
    }

    fn pending(state: &mut WindowState) -> mpsc::Sender<FileMessage> {
        let id = state.id();
        let (tx, rx) = mpsc::channel();
        state.pending = Some(PendingFile {
            id,
            receiver: Arc::new(Mutex::new(rx)),
        });
        tx
    }
    #[test]
    fn only_manifest_selection_maps_to_an_archive_directory() {
        assert_eq!(
            backup_directory_from_manifest(std::path::Path::new("backup/manifest.json")),
            Ok(PathBuf::from("backup"))
        );
        assert_eq!(
            backup_directory_from_manifest(std::path::Path::new("manifest.json")),
            Ok(PathBuf::from("."))
        );
        for path in ["backup", "backup/saved-nvm.bin", "backup/MANIFEST.JSON", ""] {
            assert!(backup_directory_from_manifest(std::path::Path::new(path)).is_err());
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn selected_manifest_still_requires_complete_archive_validation() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("manifest.json"), b"{}").unwrap();
        let ctx = egui::Context::default();
        let mut state = WindowState::default();
        start_file(
            &ctx,
            &mut state,
            FileAction::OpenManifest(temp.path().join("manifest.json")),
        );
        let message = state
            .pending
            .as_ref()
            .unwrap()
            .receiver
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(state.accept(message));
        assert_eq!(
            state.error,
            Some(Problem::Inspection(files::BackupInspectionError::Io))
        );
        assert!(state.source.is_none());
        assert!(state.source_path.is_none());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn file_action_cannot_replace_a_pending_operation() {
        let ctx = egui::Context::default();
        let mut state = WindowState::default();
        let tx = pending(&mut state);
        let id = state.pending.as_ref().unwrap().id;
        start_file(
            &ctx,
            &mut state,
            FileAction::History(PathBuf::from("unused")),
        );
        assert_eq!(state.pending.as_ref().unwrap().id, id);
        assert!(tx
            .send(FileMessage {
                id,
                result: Ok(None)
            })
            .is_ok());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn held_file_worker_remains_bounded_across_close_and_reopen() {
        let ctx = egui::Context::default();
        let mut state = WindowState::default();
        let (release, held) = mpsc::channel();
        let (started, entered) = mpsc::channel();
        let id = state.id();
        start_file_worker(&ctx, &mut state, id, move || {
            started.send(()).unwrap();
            held.recv().unwrap();
            Ok(None)
        });
        entered
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        state.close();
        assert!(state.pending.is_none());
        for _ in 0..3 {
            start_file(
                &ctx,
                &mut state,
                FileAction::History(PathBuf::from("unused")),
            );
            assert!(state.pending.is_none());
            assert!(state.file_busy());
            state.close();
        }
        assert!(!state.accept(FileMessage {
            id,
            result: Err(Problem::File)
        }));
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.file_busy() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!state.file_busy());
        start_file(
            &ctx,
            &mut state,
            FileAction::History(PathBuf::from("unused")),
        );
        let message = state
            .pending
            .as_ref()
            .unwrap()
            .receiver
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(state.accept(message));
    }

    #[test]
    fn leaving_page_clears_destructive_confirmation_and_path_entry() {
        let ctx = egui::Context::default();
        let state = WindowState {
            delete_confirm: true,
            choosing_path: Some(false),
            path_entry: "private path".into(),
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
        close_page(&ctx);
        let state = ctx.data(|d| {
            d.get_temp::<WindowState>(egui::Id::unique(STATE_ID))
                .unwrap()
        });
        assert!(!state.delete_confirm);
        assert!(state.choosing_path.is_none());
        assert!(state.path_entry.is_empty());
    }

    #[test]
    fn stale_file_completion_and_closed_window_cannot_replace_current_state() {
        let mut state = WindowState::default();
        let tx = pending(&mut state);
        assert!(!state.accept(FileMessage {
            id: 0,
            result: Err(Problem::File)
        }));
        assert!(state.error.is_none());
        state.close();
        assert!(tx
            .send(FileMessage {
                id: 1,
                result: Err(Problem::File)
            })
            .is_err());
        assert!(!state.accept(FileMessage {
            id: 1,
            result: Err(Problem::File)
        }));
        let _new = pending(&mut state);
        assert!(state.accept(FileMessage {
            id: 3,
            result: Ok(None)
        }));
        assert!(state.pending.is_none());
        assert!(state.error.is_none());
    }
    #[test]
    fn capture_results_require_open_window_request_and_connection_generation() {
        let ctx = egui::Context::default();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique(OPEN_ID), true);
            d.insert_temp(
                egui::Id::unique(STATE_ID),
                WindowState {
                    capture_pending: Some((7, 5)),
                    ..Default::default()
                },
            );
        });
        for (id, generation) in [(6, 5), (7, 4)] {
            capture_finished(
                &ctx,
                id,
                generation,
                Err(crate::app::vial_hid_task::CaptureFailure::Failed),
            );
        }
        let state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert_eq!(state.capture_pending, Some((7, 5)));
        assert!(state.error.is_none());
        capture_finished(
            &ctx,
            7,
            5,
            Err(crate::app::vial_hid_task::CaptureFailure::Failed),
        );
        let state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert_eq!(
            state.capture_error,
            Some(crate::app::vial_hid_task::CaptureFailure::Failed)
        );
        assert!(state.capture_pending.is_none());
    }
    #[test]
    fn navigation_and_failed_capture_preserve_the_previous_preview() {
        use crate::app::vial_hid_task::CaptureFailure;
        let ctx = egui::Context::default();
        let previous = Preview { changed: true };
        let mut state = WindowState {
            preview: Some(previous.clone()),
            capture_pending: Some((3, 7)),
            ..Default::default()
        };
        state.close();
        assert_eq!(state.preview, Some(previous.clone()));
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique(OPEN_ID), true);
            d.insert_temp(egui::Id::unique(STATE_ID), state);
        });
        capture_finished(&ctx, 3, 7, Err(CaptureFailure::Failed));
        let mut state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert_eq!(state.preview, Some(previous.clone()));
        assert!(state.capture_error.is_none());
        state.capture_pending = Some((4, 7));
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
        capture_finished(&ctx, 3, 7, Err(CaptureFailure::Failed));
        capture_finished(&ctx, 4, 7, Err(CaptureFailure::OperationBusy));
        let state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert_eq!(state.preview, Some(previous));
        assert_eq!(state.capture_error, Some(CaptureFailure::OperationBusy));
    }

    #[test]
    fn untrusted_ui_fixture_preserves_bound_objects_until_generation_changes() {
        use crate::app::vial_hid_task::CaptureFailure;
        let ctx = egui::Context::default();
        let plan = Arc::new(crate::ak820_restore_plan::RestorePlan::untrusted_ui_fixture());
        let target = Arc::new(CapturedBackup::untrusted_ui_fixture());
        let state = WindowState {
            source: Some(LoadedBackup::untrusted_ui_fixture()),
            source_path: Some(PathBuf::from("fixture")),
            target: Some(TargetSnapshot {
                data: target.clone(),
                generation: 7,
            }),
            preview_plan: Some(plan.clone()),
            preview: Some(Preview { changed: true }),
            capture_pending: Some((3, 7)),
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
        crate::app::ak820_status::leave_service_pages(&ctx);
        let mut state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert!(Arc::ptr_eq(&state.target.as_ref().unwrap().data, &target));
        assert!(Arc::ptr_eq(state.preview_plan.as_ref().unwrap(), &plan));
        assert!(state.source.is_some());
        let _sender = pending(&mut state);
        let file_id = state.pending.as_ref().unwrap().id;
        assert!(state.accept(FileMessage {
            id: file_id,
            result: Err(Problem::Inspection(files::BackupInspectionError::Image))
        }));
        assert!(state.source.is_some());
        assert!(Arc::ptr_eq(state.preview_plan.as_ref().unwrap(), &plan));
        state.capture_pending = Some((4, 7));
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique(OPEN_ID), true);
            d.insert_temp(egui::Id::unique(STATE_ID), state);
        });
        capture_finished(&ctx, 3, 7, Err(CaptureFailure::Failed));
        capture_finished(&ctx, 4, 7, Err(CaptureFailure::Cancelled));
        let mut state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert_eq!(state.capture_error, Some(CaptureFailure::Cancelled));
        assert!(Arc::ptr_eq(state.preview_plan.as_ref().unwrap(), &plan));
        state.invalidate_target(8);
        assert!(state.target_stale);
        assert!(state.preview.is_none());
        assert!(state.preview_plan.is_none());
        assert!(Arc::ptr_eq(&state.target.as_ref().unwrap().data, &target));
        state.capture_pending = Some((5, 8));
        state.invalidate_target(8);
        assert_eq!(state.capture_pending, Some((5, 8)));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_failed_open_and_close_keep_bound_preview() {
        for close in [false, true] {
            let ctx = egui::Context::default();
            let plan = Arc::new(crate::ak820_restore_plan::RestorePlan::untrusted_ui_fixture());
            let target = Arc::new(CapturedBackup::untrusted_ui_fixture());
            let mut state = WindowState {
                source: Some(LoadedBackup::untrusted_ui_fixture()),
                source_path: Some(PathBuf::from("old-fixture")),
                target: Some(TargetSnapshot {
                    data: target.clone(),
                    generation: 7,
                }),
                preview_plan: Some(plan.clone()),
                preview: Some(Preview { changed: true }),
                ..Default::default()
            };
            let temp = tempfile::tempdir().unwrap();
            let missing = temp.path().join("missing");
            start_file(&ctx, &mut state, FileAction::Open(missing, None));
            assert!(state.source.is_some());
            assert!(Arc::ptr_eq(state.preview_plan.as_ref().unwrap(), &plan));
            assert!(Arc::ptr_eq(&state.target.as_ref().unwrap().data, &target));
            let pending = state.pending.clone().unwrap();
            if close {
                state.close();
                assert!(state.pending.is_none());
            }
            let message = pending
                .receiver
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            if close {
                assert!(!state.accept(message));
            } else {
                assert!(state.accept(message));
                assert_eq!(
                    state.error,
                    Some(Problem::Inspection(files::BackupInspectionError::Io))
                );
            }
            assert!(state.source.is_some());
            assert!(state.preview.is_some());
            assert!(Arc::ptr_eq(state.preview_plan.as_ref().unwrap(), &plan));
        }
    }

    #[test]
    fn action_predicates_deny_stale_bound_snapshot() {
        let mut state = WindowState {
            source: Some(LoadedBackup::untrusted_ui_fixture()),
            source_path: Some(PathBuf::from("fixture")),
            root: Some(PathBuf::from("fixture")),
            target: Some(TargetSnapshot {
                data: Arc::new(CapturedBackup::untrusted_ui_fixture()),
                generation: 7,
            }),
            preview_plan: Some(Arc::new(
                crate::ak820_restore_plan::RestorePlan::untrusted_ui_fixture(),
            )),
            preview: Some(Preview { changed: true }),
            ..Default::default()
        };
        assert!(state.can_confirm(false, true));
        assert!(!state.can_confirm(true, true));
        assert!(!state.can_confirm(false, false));
        state.invalidate_target(8);
        assert!(!state.can_confirm(false, true));
    }

    #[test]
    fn capture_causes_are_rendered_in_both_languages() {
        use crate::app::vial_hid_task::CaptureFailure;
        use egui_kittest::{kittest::Queryable, Harness};
        for (language, ru) in [
            (crate::i18n::Language::English, false),
            (crate::i18n::Language::Russian, true),
        ] {
            for cause in [
                CaptureFailure::OperationBusy,
                CaptureFailure::LeaseBusy,
                CaptureFailure::Disconnected,
                CaptureFailure::Cancelled,
                CaptureFailure::Storage,
                CaptureFailure::Reconciliation,
                CaptureFailure::Failed,
            ] {
                let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
                let mut app = EntropyApp::new_ak820_demo(&cc);
                app.app_settings.language = language;
                let mut harness = Harness::builder()
                    .with_size(egui::vec2(800.0, 900.0))
                    .build_ui_state(
                        move |ui, app: &mut EntropyApp| {
                            ui.ctx().data_mut(|d| {
                                if d.get_temp::<WindowState>(egui::Id::unique(STATE_ID))
                                    .is_none()
                                {
                                    d.insert_temp(egui::Id::unique(OPEN_ID), true);
                                    d.insert_temp(
                                        egui::Id::unique(STATE_ID),
                                        WindowState {
                                            capture_error: Some(cause),
                                            ..Default::default()
                                        },
                                    );
                                }
                            });
                            show(app, ui);
                        },
                        app,
                    );
                harness.run();
                assert!(harness
                    .query_by_label(capture_problem_text(cause, ru))
                    .is_some());
            }
        }
    }
    #[test]
    fn stale_snapshot_is_visible_but_no_restore_is_offered_offline() {
        use egui_kittest::{kittest::Queryable, Harness};
        for (language, ru) in [
            (crate::i18n::Language::English, false),
            (crate::i18n::Language::Russian, true),
        ] {
            let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
            let mut app = EntropyApp::new_ak820_demo(&cc);
            app.app_settings.language = language;
            let mut harness = Harness::builder().with_size(egui::vec2(900.0, 1200.0)).build_ui_state(|ui, app: &mut EntropyApp| {
                ui.ctx().data_mut(|d| {
                    if d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)).is_none() {
                        d.insert_temp(egui::Id::unique(OPEN_ID), true);
                        d.insert_temp(egui::Id::unique(STATE_ID), WindowState {
                            source: Some(LoadedBackup::untrusted_ui_fixture()),
                            target: Some(TargetSnapshot { data: Arc::new(CapturedBackup::untrusted_ui_fixture()), generation: u64::MAX }),
                            preview_plan: Some(Arc::new(crate::ak820_restore_plan::RestorePlan::untrusted_ui_fixture())),
                            ..Default::default()
                        });
                    }
                });
                show(app, ui);
            }, app);
            harness.run();
            assert!(harness
                .query_by_label(tr(
                    ru,
                    "The connection changed. Read the keyboard again.",
                    "Подключение изменилось. Снова прочитайте настройки клавиатуры."
                ))
                .is_some());
            assert!(harness
                .query_by_label(tr(ru, "Restore backup…", "Восстановить копию…"))
                .is_none());
        }
    }
    #[test]
    fn restore_failure_keeps_only_the_matching_operations_safety_backup() {
        let ctx = egui::Context::default();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::unique(OPEN_ID), true);
            d.insert_temp(
                egui::Id::unique(STATE_ID),
                WindowState {
                    restore_pending: Some((10, 4)),
                    ..Default::default()
                },
            );
        });
        let location = BackupLocation {
            path: PathBuf::from("private-test-folder/before-restore"),
            manifest_sha256: "a".repeat(64),
        };
        restore_failed(&ctx, 10, 3, Some(location.clone()));
        let state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert!(state.undo_backup.is_none());
        assert_eq!(state.restore_pending, Some((10, 4)));
        restore_failed(&ctx, 10, 4, Some(location.clone()));
        let mut state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert_eq!(
            state.undo_backup.as_ref().unwrap().manifest_sha256,
            location.manifest_sha256
        );
        assert_eq!(state.error, Some(Problem::Restore));
        assert!(state.restore_pending.is_none());
        state.close();
        assert!(
            state.undo_backup.is_some(),
            "closing must not discard the undo reference"
        );
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
        restore_failed(&ctx, 10, 4, None);
        let state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert!(
            state.error.is_none(),
            "late results cannot reopen an ended operation"
        );
    }

    #[test]
    fn closed_page_keeps_restore_token_for_safety_result() {
        let ctx = egui::Context::default();
        let mut state = WindowState {
            restore_pending: Some((12, 4)),
            ..Default::default()
        };
        state.close();
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
        let safety = BackupLocation {
            path: PathBuf::from("private-test-folder/safety"),
            manifest_sha256: "c".repeat(64),
        };
        restore_failed(&ctx, 12, 4, Some(safety));
        let state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert!(state.restore_pending.is_none());
        assert!(state.undo_backup.is_some());
        assert_eq!(state.error, Some(Problem::Restore));
    }

    #[test]
    fn stale_restore_result_retains_safety_after_reconnect_without_overriding_new_token() {
        let ctx = egui::Context::default();
        let mut state = WindowState {
            restore_pending: Some((12, 4)),
            ..Default::default()
        };
        state.close();
        state.invalidate_target(5);
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
        let safety = BackupLocation {
            path: PathBuf::from("private-test-folder/safety"),
            manifest_sha256: "d".repeat(64),
        };
        restore_failed(&ctx, 12, 4, Some(safety.clone()));
        let mut state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert!(state.undo_backup.is_some());
        assert!(state.restore_pending.is_none());
        assert!(!state.restore_verified);
        state.restore_pending = Some((13, 5));
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STATE_ID), state));
        restore_failed(&ctx, 12, 4, Some(safety));
        let state = ctx
            .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
            .unwrap();
        assert_eq!(state.restore_pending, Some((13, 5)));
        assert!(!state.restore_verified);
    }

    #[test]
    fn reconnect_invalidates_pending_restore_without_losing_existing_safety_copy() {
        let mut state = WindowState {
            restore_pending: Some((11, 4)),
            undo_backup: Some(BackupLocation {
                path: PathBuf::from("private-test-folder/safety"),
                manifest_sha256: "b".repeat(64),
            }),
            ..Default::default()
        };
        state.invalidate_target(5);
        assert_eq!(state.restore_pending, Some((11, 4)));
        assert!(state.preview_plan.is_none());
        assert!(state.undo_backup.is_some());
        assert_eq!(state.error, Some(Problem::Changed));
    }
    #[test]
    fn reconnect_invalidates_inflight_capture_and_restore_preview() {
        let mut state = WindowState {
            capture_pending: Some((9, 3)),
            preview: Some(Preview { changed: false }),
            ..Default::default()
        };
        state.invalidate_target(4);
        assert!(state.capture_pending.is_none());
        assert!(state.preview.is_none());
        assert!(state.target_stale);
        assert_eq!(state.error, Some(Problem::Changed));
    }
    #[test]
    fn local_errors_and_folder_labels_do_not_echo_private_diagnostics() {
        for p in [
            Problem::File,
            Problem::Inspection(files::BackupInspectionError::Invalid),
            Problem::Changed,
            Problem::Incompatible,
            Problem::Restore,
        ] {
            assert_ne!(problem_text(p, true), problem_text(p, false));
            assert!(!problem_text(p, true).contains("/home/"));
        }
        assert_eq!(short_text("a\n\t\u{0}b"), "ab");
        assert_eq!(short_text(&"x".repeat(10000)).len(), 96);
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn backup_folder_can_be_selected_through_inline_browser() {
        use egui_kittest::{kittest::Queryable, Harness};
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.app_settings.language = crate::i18n::Language::English;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(800.0, 700.0))
            .build_ui_state(
                |ui, state: &mut (EntropyApp, bool, Option<PathBuf>)| {
                    if !state.1 {
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(egui::Id::unique(OPEN_ID), true));
                        state.1 = true;
                    }
                    let rect = ui.available_rect_before_wrap();
                    show_page(&mut state.0, ui, rect);
                    state.2 = ui
                        .ctx()
                        .data(|d| d.get_temp::<WindowState>(egui::Id::unique(STATE_ID)))
                        .and_then(|s| s.root);
                },
                (app, false, None),
            );
        harness.run();
        harness.get_by_label("Choose backup folder…").click();
        harness.run();
        // The probe creates and removes a directory. Never probe the
        // checkout or rely on it being writable under a sandbox.
        let root = tempfile::tempdir().unwrap();
        let selected = root.path().canonicalize().unwrap();
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .click();
        harness.run();
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .type_text(selected.to_str().unwrap());
        harness.run();
        harness.get_by_label("Browse…").click();
        harness.run();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while harness.query_by_label("Select this directory").is_none()
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
            harness.run();
        }
        harness.get_by_label("Select this directory").click();
        harness.step();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while harness.state().2.as_deref() != Some(selected.as_path())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
            harness.step();
        }
        assert_eq!(harness.state().2.as_deref(), Some(selected.as_path()));
        assert!(harness.state().0.hid_device.is_none());
    }

    #[test]
    fn isolated_demo_does_not_open_private_backup_management() {
        use egui_kittest::{kittest::Queryable, Harness};
        for (language, layout, backups, _, _, open, choose) in [
            (
                crate::i18n::Language::English,
                "Layout",
                "Backups",
                "Backups",
                "Folder: b09-fixture-folder",
                "Open backup…",
                "Choose backup folder…",
            ),
            (
                crate::i18n::Language::Russian,
                "Раскладка",
                "Резервные копии",
                "Резервные копии",
                "Папка: b09-fixture-folder",
                "Открыть копию…",
                "Папка для копий…",
            ),
        ] {
            let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
            let mut app = EntropyApp::new_ak820_demo(&cc);
            app.app_settings.language = language;
            let frame = eframe::Frame::_new_kittest();
            let mut harness = Harness::builder()
                .with_context_setup(crate::install_editor_fonts)
                .with_size(egui::vec2(1400.0, 900.0))
                .build_ui_state(
                    |ui, state: &mut (EntropyApp, eframe::Frame, Option<egui::Context>)| {
                        state.2 = Some(ui.ctx().clone());
                        eframe::App::ui(&mut state.0, ui, &mut state.1);
                    },
                    (app, frame, None),
                );
            harness.run();
            let ctx = harness.state().2.as_ref().unwrap().clone();
            assert_eq!(ctx.viewport_id(), egui::ViewportId::ROOT);
            harness.get_by_label(layout).hover();
            harness.run();
            for caption in [backups, open, choose] {
                assert!(harness.query_by_label(caption).is_none());
            }
            assert!(harness.state().0.hid_device.is_none());
            assert!(harness
                .output()
                .viewport_output
                .keys()
                .all(|id| *id == egui::ViewportId::ROOT));
        }
    }

    #[test]
    fn backup_page_controls_fit_small_viewport_in_both_languages() {
        use egui_kittest::{kittest::Queryable, Harness};
        for (language, folder, open, cancel, guidance) in [
            (
                crate::i18n::Language::Russian,
                "Папка для копий…",
                "Открыть копию…",
                "Отмена",
                "Подключите поддерживаемую клавиатуру, чтобы сохранить её настройки.",
            ),
            (
                crate::i18n::Language::English,
                "Choose backup folder…",
                "Open backup…",
                "Cancel",
                "Connect a supported keyboard to save its settings.",
            ),
        ] {
            let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
            let mut app = EntropyApp::new_ak820_demo(&cc);
            app.app_settings.language = language;
            let mut harness = Harness::builder()
                .with_size(egui::vec2(800.0, 500.0))
                .build_ui_state(
                    |ui, state: &mut (EntropyApp, bool)| {
                        if !state.1 {
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(egui::Id::unique(OPEN_ID), true));
                            state.1 = true;
                        }
                        let rect = ui.available_rect_before_wrap();
                        show_page(&mut state.0, ui, rect);
                    },
                    (app, false),
                );
            harness.run();
            for label in [folder, open, guidance] {
                let rect = harness.get_by_label(label).rect();
                assert!(
                    rect.min.x >= 0.0
                        && rect.min.y >= 0.0
                        && rect.max.x <= 800.0
                        && rect.max.y <= 500.0,
                    "{label}: {rect:?}"
                );
            }
            assert!(harness.query_by_label("Close").is_none());
            assert!(harness.query_by_label("Закрыть").is_none());
            harness.get_by_label(open).click();
            harness.run();
            let cancel_rect = harness.get_by_label(cancel).rect();
            assert!(
                cancel_rect.bottom() <= 424.0,
                "picker action below footer: {cancel_rect:?}"
            );
            assert!(harness.query_by_label(folder).is_none());
            harness.key_press(egui::Key::Escape);
            harness.run();
            assert!(harness.query_by_label(cancel).is_none());
            assert!(harness.state().0.hid_device.is_none());
        }
    }
}
