use super::*;
use anyhow::Context;
use crate::app::typing_trainer_symbols::TypingTrainerCharacterStatsMap;

const TYPING_TRAINER_SYMBOL_STATS_VERSION: u8 = 1;
pub(super) static APP_SETTINGS_SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// Keep failures visible until an explicit retry. Parallel tests use separate
// preferences directories and must not affect each other's windows.
#[cfg(not(test))]
static SETTINGS_SAVE_FAILURE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
#[cfg(test)]
thread_local! {
    static SETTINGS_SAVE_FAILURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn app_settings_unsaved() -> bool {
    #[cfg(test)]
    return SETTINGS_SAVE_FAILURE.get();
    #[cfg(not(test))]
    { *SETTINGS_SAVE_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn retry_app_settings(settings: &AppSettings) -> anyhow::Result<()> {
    #[cfg(not(test))]
    let mut unsaved = SETTINGS_SAVE_FAILURE.lock().unwrap_or_else(|e| e.into_inner());
    try_save_app_settings(settings)?;
    #[cfg(test)]
    SETTINGS_SAVE_FAILURE.set(false);
    #[cfg(not(test))]
    { *unsaved = false; }
    Ok(())
}

/// Replace a mutable application file with a synced sibling in one rename.
/// Backups and exports have their own no-clobber policy.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn replace_local_file(
    temporary: tempfile::NamedTempFile,
    path: &std::path::Path,
) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        // Unlike tempfile's MoveFileExW, std also tries FileRenameInfoEx
        // when a reader still holds the old file open on modern Windows.
        let source = temporary.into_temp_path().keep().map_err(|e| e.error)?;
        if let Err(error) = std::fs::rename(&source, path) {
            let _ = std::fs::remove_file(source);
            return Err(error);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    temporary.persist(path).map(|_| ()).map_err(|e| e.error)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod local_file_tests {
    use super::replace_local_file;
    use std::fs;
    use std::io::{Read, Write};

    fn new_file(parent: &std::path::Path) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new_in(parent).unwrap();
        file.write_all(b"new").unwrap();
        file.as_file().sync_all().unwrap();
        file
    }

    #[test]
    fn replacement_keeps_the_open_reader_on_its_previous_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings");
        fs::write(&path, b"old").unwrap();
        let mut reader = fs::File::open(&path).unwrap();
        replace_local_file(new_file(dir.path()), &path).unwrap();
        let mut snapshot = Vec::new();
        reader.read_to_end(&mut snapshot).unwrap();
        assert_eq!(snapshot, b"old");
        assert_eq!(fs::read(path).unwrap(), b"new");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn rejected_replacement_preserves_the_destination_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings");
        fs::create_dir(&path).unwrap();
        let keep = path.join("keep");
        fs::write(&keep, b"old").unwrap();
        replace_local_file(new_file(dir.path()), &path).unwrap_err();
        assert_eq!(fs::read(keep).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[cfg(all(test,not(target_arch="wasm32")))]
mod resident_save_regression {
    use super::*;
    include!("app_storage_resident_save_tests.inc");
    include!("host_managed_migration_tests.inc");
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod unsaved_preferences_tests {
    use super::*;

    #[test]
    fn failed_save_keeps_session_value_and_retry_persists_it() {
        let _storage = ScopedTempConfig::new();
        let path = app_settings_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"invalid existing preferences").unwrap();
        let mut settings = AppSettings::default();
        settings.launch_at_startup = true;
        save_app_settings(&settings);
        assert!(app_settings_unsaved());
        assert!(settings.launch_at_startup);
        assert!(retry_app_settings(&settings).is_err());
        assert!(app_settings_unsaved());
        assert_eq!(std::fs::read(&path).unwrap(), b"invalid existing preferences");
        std::fs::remove_file(&path).unwrap();
        retry_app_settings(&settings).unwrap();
        assert!(load_app_settings().launch_at_startup);
        assert!(!app_settings_unsaved());
    }
}

#[cfg(test)]
mod scoped_config_tests {
    use super::*;

    #[test]
    fn unscoped_storage_uses_the_same_isolated_root_on_worker_threads() {
        let root = test_process_config_dir();
        assert!(root.is_absolute());
        assert!(root.is_dir());
        assert_eq!(storage_config_dir(), Some(root.clone()));
        let threads: Vec<_> = (0..4)
            .map(|_| std::thread::spawn(|| (storage_config_dir(), app_settings_path())))
            .collect();
        for thread in threads {
            let (worker_root, settings) = thread.join().unwrap();
            assert_eq!(worker_root, Some(root.clone()));
            assert!(settings.starts_with(&root));
        }
    }

    #[test]
    fn worker_without_an_explicit_scope_remains_isolated_after_guard_drop() {
        let fallback = test_process_config_dir();
        let scoped = ScopedTempConfig::new();
        assert_ne!(scoped.path(), fallback);
        let (resume, waiting) = std::sync::mpsc::channel();
        let (ready, started) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let before = storage_config_dir().unwrap();
            ready.send(()).unwrap();
            waiting.recv().unwrap();
            assert_eq!(storage_config_dir(), Some(before.clone()));
            before
        });
        started.recv().unwrap();
        drop(scoped);
        resume.send(()).unwrap();
        assert_eq!(worker.join().unwrap(), fallback);
        assert_eq!(storage_config_dir(), Some(fallback));
    }

    #[test]
    fn ak820_recovery_receipt_is_durable_and_survives_stale_preference_save() {
        let _guard = ScopedTempConfig::new();
        let stale = AppSettings::default();
        save_app_settings(&stale);
        let path = app_settings_path();
        let first = "a".repeat(64);
        let second = "b".repeat(64);
        record_ak820_recovery_manifest(&path, &first).unwrap();
        record_ak820_recovery_manifest(&path, &second).unwrap();
        save_app_settings(&stale);
        let saved = read_settings_for_save(&path).unwrap().unwrap();
        assert_eq!(
            saved.ak820_recovery_manifests,
            [first, second].into_iter().collect()
        );
        assert!(record_ak820_recovery_manifest(&path, "untrusted format").is_err());
    }

    #[test]
    fn ak820_recovery_receipt_save_failure_leaves_existing_bytes_intact() {
        let _guard = ScopedTempConfig::new();
        let path = app_settings_path();
        std::fs::write(&path, b"corrupt preferences").unwrap();
        assert!(record_ak820_recovery_manifest(&path, &"a".repeat(64)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"corrupt preferences");
        let absent = path
            .parent()
            .unwrap()
            .join("missing-parent")
            .join("settings.json");
        assert!(record_ak820_recovery_manifest(&absent, &"b".repeat(64)).is_err());
        assert!(!absent.exists());
    }

    #[test]
    fn first_headless_update_can_create_the_private_default_without_gui_settings() {
        let _scope = ScopedTempConfig::new();
        let dir = ak820_default_backup_folder().unwrap();
        let parent = dir.parent().unwrap();
        assert!(!parent.exists());
        ensure_ak820_backup_folder(&dir).unwrap();
        assert!(dir.is_dir());
        assert!(!parent.join("app_settings.json").exists());
    }

    #[test]
    fn default_backup_directory_is_lazy_and_private_and_missing_custom_paths_stay_missing() {
        let _scope = ScopedTempConfig::new();
        let base = app_settings_path();
        let dir = ak820_default_backup_folder().unwrap();
        assert_eq!(dir.parent(), base.parent());
        assert!(!dir.exists());
        ensure_ak820_backup_folder(&dir).unwrap();
        ensure_ak820_backup_folder(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        }
        let missing = dir.join("custom");
        assert!(ensure_ak820_backup_folder(&missing).is_err());
        assert!(!missing.exists());
        std::fs::remove_dir(&dir).unwrap();
        std::fs::write(&dir, b"preserve").unwrap();
        assert!(ensure_ak820_backup_folder(&dir).is_err());
        assert_eq!(std::fs::read(&dir).unwrap(), b"preserve");
    }

    #[test]
    fn scoped_storage_restores_nested_roots_and_isolates_parallel_threads() {
        let original = app_settings_path();
        let outer = ScopedTempConfig::new();
        let settings = app_settings_path();
        assert!(settings.starts_with(outer.path()));
        std::fs::write(&settings, b"outer settings").unwrap();
        {
            let inner = ScopedTempConfig::new();
            assert!(app_settings_path().starts_with(inner.path()));
            assert_ne!(app_settings_path(), settings);
            std::fs::write(app_settings_path(), b"inner settings").unwrap();
        }
        assert_eq!(app_settings_path(), settings);
        let threads: Vec<_> = (0..4)
            .map(|i| {
                std::thread::spawn(move || {
                    let _guard = ScopedTempConfig::new();
                    let path = app_settings_path();
                    std::fs::write(&path, i.to_string()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    assert_eq!(std::fs::read_to_string(&path).unwrap(), i.to_string());
                    path
                })
            })
            .collect();
        let mut roots: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        roots.sort();
        roots.dedup();
        assert_eq!(roots.len(), 4);
        assert_eq!(std::fs::read(&settings).unwrap(), b"outer settings");
        let removed = outer.path().to_path_buf();
        drop(outer);
        assert_eq!(app_settings_path(), original);
        assert!(!removed.exists());
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct TypingTrainerSymbolStatsFile {
    version: u8,
    stats: TypingTrainerCharacterStatsMap,
}

// Explicit overrides are thread-local; other calls through this storage module
// use a shared process fallback. Other filesystem paths need separate isolation.
#[cfg(test)]
thread_local! {
    static TEST_CONFIG_DIR: std::cell::RefCell<Option<std::path::PathBuf>> = const {
        std::cell::RefCell::new(None)
    };
}

/// Own the temporary output root until all UI polling/persistence has finished.
/// This guard must stay on the calling thread; workers that need paths must
/// capture resolved paths before spawning to share this scope. Other workers
/// use the isolated process fallback rather than the real user configuration.
#[cfg(test)]
pub(super) struct ScopedTempConfig {
    directory: tempfile::TempDir,
    previous: Option<std::path::PathBuf>,
    _same_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[cfg(test)]
impl ScopedTempConfig {
    pub(super) fn new() -> Self {
        let directory = tempfile::tempdir().expect("create isolated test config");
        let previous =
            TEST_CONFIG_DIR.with(|root| root.replace(Some(directory.path().to_path_buf())));
        Self {
            directory,
            previous,
            _same_thread: std::marker::PhantomData,
        }
    }

    pub(super) fn path(&self) -> &std::path::Path {
        self.directory.path()
    }
}

#[cfg(test)]
impl Drop for ScopedTempConfig {
    fn drop(&mut self) {
        TEST_CONFIG_DIR.with(|root| {
            root.replace(self.previous.take());
        });
    }
}

#[cfg(test)]
fn test_process_config_dir() -> std::path::PathBuf {
    // Keep the directory alive for the entire test process, including worker
    // threads that outlive a scoped guard. Initialization failure must panic:
    // falling back to user configuration or the working directory is unsafe.
    // Static values are not dropped on exit, so this temporary directory remains
    // available for inspection and is left to normal temporary-file cleanup.
    static DIRECTORY: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DIRECTORY
        .get_or_init(|| {
            tempfile::Builder::new()
                .prefix("ak-configurator-tests-")
                .tempdir()
                .expect("create isolated process test config")
        })
        .path()
        .to_path_buf()
}

/// The calling thread's test root, for a worker that keeps the test's
/// isolated configuration with `adopt_test_config_root`.
#[cfg(test)]
pub(crate) fn test_config_root() -> Option<std::path::PathBuf> {
    TEST_CONFIG_DIR.with(|root| root.borrow().clone())
}

#[cfg(test)]
pub(super) fn adopt_test_config_root(root: Option<std::path::PathBuf>) {
    TEST_CONFIG_DIR.with(|current| current.replace(root));
}

#[cfg(test)]
pub(super) fn storage_config_dir() -> Option<std::path::PathBuf> {
    Some(
        TEST_CONFIG_DIR
            .with(|root| root.borrow().clone())
            .unwrap_or_else(test_process_config_dir),
    )
}

#[cfg(not(test))]
pub(super) fn storage_config_dir() -> Option<std::path::PathBuf> {
    crate::config_dir()
}

/// Read the persisted block-only release observation without loading the GUI
/// settings or triggering its migrations. Missing settings mean unknown status;
/// unreadable or malformed existing settings fail closed.
pub(crate) fn read_release_observation(
) -> Result<Option<crate::ak820_release::ReleaseObservation>, String> {
    let path = storage_config_dir()
        .ok_or("Settings directory unavailable")?
        .join(crate::APP_ID)
        .join("app_settings.json");
    read_release_observation_at(&path)
}

fn read_release_observation_at(
    path: &std::path::Path,
) -> Result<Option<crate::ak820_release::ReleaseObservation>, String> {
    let Some(value) = read_desktop_state_at(path)? else {
        return Ok(None);
    };
    let object = value.as_object().ok_or("Invalid settings observation")?;
    match object.get("ak820_release_observation") {
        None => Ok(None),
        Some(value) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(|_| "Invalid settings observation".into()),
    }
}

// Read only this bounded regular file. In particular, a headless maintenance
// request must never run the GUI's migrations or create unrelated settings.
fn read_desktop_state_at(path: &std::path::Path) -> Result<Option<serde_json::Value>, String> {
    use std::io::Read;
    const LIMIT: u64 = 16 * 1024 * 1024;
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Settings observation unavailable".into()),
    };
    if !metadata.file_type().is_file() || metadata.len() > LIMIT {
        return Err("Settings observation is not a bounded regular file".into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Settings observation unavailable".into()),
    };
    let opened = file
        .metadata()
        .map_err(|_| "Settings observation unavailable")?;
    if !opened.is_file() || opened.len() > LIMIT {
        return Err("Settings observation is not a bounded regular file".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if opened.file_attributes() & 0x400 != 0 {
            return Err("Settings observation is a reparse point".into());
        }
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Settings observation unavailable")?;
    if bytes.len() as u64 > LIMIT {
        return Err("Settings observation exceeds limit".into());
    }
    crate::ak820_settings_backup::parse_json(&bytes).map(Some)
}

/// Use the folder chosen in the desktop app. The MCP client cannot supply a
/// path, silently replace an unavailable folder, or learn its location.
#[cfg(feature = "mcp")]
pub(crate) fn ak820_configured_backup_folder() -> Option<std::path::PathBuf> {
    let default = ak820_default_backup_folder()?;
    let path = default.parent()?.join("app_settings.json");
    let Some(settings) = read_desktop_state_at(&path).ok()? else {
        return Some(default);
    };
    match settings.as_object()?.get("ak820_backup_folder") {
        None | Some(serde_json::Value::Null) => Some(default),
        Some(value) => {
            let folder = std::path::PathBuf::from(value.as_str()?);
            folder.is_absolute().then_some(folder)
        }
    }
}

#[cfg(all(test, feature = "mcp"))]
#[test]
fn mcp_prepare_release_observation_read_is_bounded_and_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing").join("settings.json");
    assert!(read_release_observation_at(&path).unwrap().is_none());
    assert!(!path.parent().unwrap().exists());
    let path = dir.path().join("settings.json");
    std::fs::write(&path, br#"{"ak820_release_observation":{"release":"v0.6.0-beta.5","catalog_sha256":"9a033d944db3282120df5b68c0c0c2a3c3a370d103e9482b95c66d673a43882d","published":true,"checked_at":null,"blocked":true,"reason":null}}"#).unwrap();
    let observation = read_release_observation_at(&path).unwrap().unwrap();
    assert!(observation.blocks_selected(crate::ak820_release::InstallerRelease::Beta5));
    std::fs::write(&path, br#"{"ak820_release_observation":{"release":"v0.6.0-beta.3","catalog_sha256":"other","published":false,"checked_at":null,"blocked":false,"reason":null,"blocked_pins":{"v0.6.0-beta.5":"9a033d944db3282120df5b68c0c0c2a3c3a370d103e9482b95c66d673a43882d"}}}"#).unwrap();
    assert!(read_release_observation_at(&path)
        .unwrap()
        .unwrap()
        .blocks_selected(crate::ak820_release::InstallerRelease::Beta5));
    std::fs::write(
        &path,
        br#"{"ak820_release_observation":{},"ak820_release_observation":{}}"#,
    )
    .unwrap();
    assert!(read_release_observation_at(&path).is_err());
    std::fs::write(&path, br#"{"ak820_release_observation":{"unknown":true}}"#).unwrap();
    assert!(read_release_observation_at(&path).is_err());
    assert!(read_release_observation_at(dir.path()).is_err());
}

/// Sanitize a device name into a filesystem-safe slug.
pub(super) fn device_id_slug(device_name: &str) -> String {
    device_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

pub(super) fn layer_names_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_name);
    dir.join(format!("layer_names_{}.json", slug))
}

pub(super) fn single_instance_signal_path() -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    // Only the notifying instance needs to create this directory.
    dir.join("single_instance_signal")
}

pub(super) fn read_single_instance_signal() -> String {
    std::fs::read_to_string(single_instance_signal_path())
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Resolving the default must not create files just because a page was opened.
pub(crate) fn ak820_default_backup_folder() -> Option<std::path::PathBuf> {
    let dir = storage_config_dir()?;
    dir.is_absolute().then(|| dir.join(crate::APP_ID).join("backups"))
}

/// Called from the archive worker. Never create a missing user-selected folder
/// (it may be on a disconnected drive), or chmod an existing one.
pub(crate) fn ensure_ak820_backup_folder(root: &std::path::Path) -> std::io::Result<()> {
    use std::{fs, io};
    if ak820_default_backup_folder().as_deref() == Some(root) {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        // A first headless update can precede GUI startup. Only the resolved
        // default has application-owned parents that we may create here.
        let parent = root
            .parent()
            .ok_or_else(|| io::Error::other("Missing application directory"))?;
        builder.recursive(true).create(parent)?;
        if !fs::symlink_metadata(parent)?.is_dir() {
            return Err(io::Error::other("Invalid application directory"));
        }
        if let Err(error) = builder.recursive(false).create(root) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
    }
    let metadata = fs::symlink_metadata(root)?;
    if !metadata.file_type().is_dir() {
        return Err(io::Error::other("The backup folder is not a directory"));
    }
    Ok(())
}

pub(super) fn app_settings_path() -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    dir.join("app_settings.json")
}

pub(super) fn typing_trainer_symbol_stats_path() -> std::path::PathBuf {
    text_expander_config_dir().join("typing_trainer_symbol_stats.json")
}

fn load_typing_trainer_symbol_stats_from_path(
    path: &std::path::Path,
) -> TypingTrainerCharacterStatsMap {
    let data = match std::fs::read_to_string(path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return TypingTrainerCharacterStatsMap::new();
        }
        Err(error) => {
            log::warn!("load_typing_trainer_symbol_stats failed: {error}");
            return TypingTrainerCharacterStatsMap::new();
        }
    };
    match serde_json::from_str::<TypingTrainerSymbolStatsFile>(&data) {
        Ok(file) if file.version == TYPING_TRAINER_SYMBOL_STATS_VERSION => file.stats,
        Ok(file) => {
            log::warn!(
                "load_typing_trainer_symbol_stats unsupported version: {}",
                file.version
            );
            TypingTrainerCharacterStatsMap::new()
        }
        Err(error) => {
            log::warn!("load_typing_trainer_symbol_stats parse failed: {error}");
            TypingTrainerCharacterStatsMap::new()
        }
    }
}

fn save_typing_trainer_symbol_stats_to_path(
    path: &std::path::Path,
    stats: &TypingTrainerCharacterStatsMap,
) -> Result<(), String> {
    let file = TypingTrainerSymbolStatsFile {
        version: TYPING_TRAINER_SYMBOL_STATS_VERSION,
        stats: stats.clone(),
    };
    let json = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    std::fs::write(path, json).map_err(|error| error.to_string())
}

pub(super) fn load_typing_trainer_symbol_stats() -> TypingTrainerCharacterStatsMap {
    load_typing_trainer_symbol_stats_from_path(&typing_trainer_symbol_stats_path())
}

pub(super) fn save_typing_trainer_symbol_stats(
    stats: &TypingTrainerCharacterStatsMap,
) -> Result<(), String> {
    save_typing_trainer_symbol_stats_to_path(&typing_trainer_symbol_stats_path(), stats)
}

const TEXT_EXPANDER_MAIN_RULES_FILE: &str = "text_expansion_rules.json";

pub(super) fn text_expander_config_dir() -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    dir
}

pub(super) fn text_expander_rules_dir() -> std::path::PathBuf {
    let dir = text_expander_config_dir().join("text_expander_rules");
    std::fs::create_dir_all(&dir).ok();
    dir
}

pub(super) fn legacy_text_expander_rules_path() -> std::path::PathBuf {
    text_expander_config_dir().join(TEXT_EXPANDER_MAIN_RULES_FILE)
}

pub(super) fn text_expander_rules_path() -> std::path::PathBuf {
    text_expander_rules_dir().join(TEXT_EXPANDER_MAIN_RULES_FILE)
}

pub(super) fn migrate_legacy_text_expander_rules_file() {
    let legacy = legacy_text_expander_rules_path();
    let current = text_expander_rules_path();
    if !current.exists() && legacy.exists() {
        if let Err(e) = std::fs::copy(&legacy, &current) {
            log::warn!("migrate_legacy_text_expander_rules_file failed: {e}");
        }
    }
}

pub(super) fn path_modified(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
}

pub(super) fn normalize_text_expander_rules_file_name(raw: &str) -> Option<String> {
    let name = std::path::Path::new(raw)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)?;
    if name.is_empty()
        || name.eq_ignore_ascii_case(TEXT_EXPANDER_MAIN_RULES_FILE)
        || !name.to_ascii_lowercase().ends_with(".json")
    {
        return None;
    }
    Some(name.to_owned())
}

pub(super) fn normalize_text_expander_rule_files(files: &[String]) -> Vec<String> {
    let mut normalized = Vec::new();
    for file in files {
        let Some(name) = normalize_text_expander_rules_file_name(file) else {
            continue;
        };
        if !normalized
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&name))
        {
            normalized.push(name);
        }
    }
    normalized
}

pub(super) fn text_expander_extra_rules_path(file_name: &str) -> std::path::PathBuf {
    text_expander_rules_dir().join(file_name)
}

pub(super) fn text_expander_available_extra_rule_files(selected_files: &[String]) -> Vec<String> {
    let selected = normalize_text_expander_rule_files(selected_files);
    let mut files = std::fs::read_dir(text_expander_rules_dir())
        .ok()
        .into_iter()
        .flat_map(|entries| entries.filter_map(Result::ok))
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let name = path.file_name()?.to_str()?;
            normalize_text_expander_rules_file_name(name)
        })
        .filter(|name| {
            !selected
                .iter()
                .any(|selected_name| selected_name.eq_ignore_ascii_case(name))
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|name| name.to_ascii_lowercase());
    files
}

pub(super) fn text_expander_rules_signature(
    extra_files: &[String],
) -> Vec<(String, Option<std::time::SystemTime>)> {
    let normalized_extra_files = normalize_text_expander_rule_files(extra_files);
    let mut files = Vec::with_capacity(normalized_extra_files.len() + 1);
    let primary = text_expander_rules_path();
    files.push((
        primary.to_string_lossy().to_string(),
        path_modified(&primary),
    ));
    for file in normalized_extra_files {
        let path = text_expander_extra_rules_path(&file);
        files.push((file, path_modified(&path)));
    }
    files
}

pub(super) fn display_preset_restore_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    dir.join(format!(
        "display_preset_restore_{}.txt",
        device_id_slug(device_name)
    ))
}

pub(super) fn parse_text_expansion_rules_json(
    data: &str,
) -> Option<Vec<crate::text_expander::TextExpansionRule>> {
    if let Ok(rules) = serde_json::from_str::<Vec<crate::text_expander::TextExpansionRule>>(data) {
        return Some(rules);
    }

    let value = serde_json::from_str::<serde_json::Value>(data).ok()?;
    for key in ["rules", "text_expansion_rules"] {
        if let Some(rules_value) = value.get(key) {
            if let Ok(rules) = serde_json::from_value::<Vec<crate::text_expander::TextExpansionRule>>(
                rules_value.clone(),
            ) {
                return Some(rules);
            }
        }
    }
    None
}

pub(super) fn load_text_expansion_rules() -> Option<Vec<crate::text_expander::TextExpansionRule>> {
    load_text_expansion_rules_from_path(&text_expander_rules_path())
}

pub(super) fn load_text_expansion_rules_from_path(
    path: &std::path::Path,
) -> Option<Vec<crate::text_expander::TextExpansionRule>> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|data| parse_text_expansion_rules_json(&data))
}

pub(super) fn load_extra_text_expansion_rules(
    files: &[String],
) -> Vec<crate::text_expander::TextExpansionRule> {
    normalize_text_expander_rule_files(files)
        .iter()
        .filter_map(|file| {
            load_text_expansion_rules_from_path(&text_expander_extra_rules_path(file))
        })
        .flatten()
        .collect()
}

pub(super) fn save_text_expansion_rules(rules: &[crate::text_expander::TextExpansionRule]) {
    match serde_json::to_string_pretty(rules) {
        Ok(json) => {
            if let Err(e) = std::fs::write(text_expander_rules_path(), json) {
                log::warn!("save_text_expansion_rules failed: {e}");
            }
        }
        Err(e) => log::warn!("save_text_expansion_rules serialize failed: {e}"),
    }
}

pub(super) fn ensure_text_expander_rules_file(rules: &[crate::text_expander::TextExpansionRule]) {
    let path = text_expander_rules_path();
    if !path.exists() {
        save_text_expansion_rules(rules);
    }
}

pub(super) fn open_path_in_system_editor(path: &std::path::Path) -> bool {
    if crate::isolated_runtime() {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = path;
        false
    }
}

fn parse_app_settings_fields(
    settings_data: Option<&str>,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    settings_data.and_then(|data| {
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(data).ok()
    })
}

pub(super) fn apply_app_settings_migrations(settings: &mut AppSettings, settings_data: Option<&str>) {
    let settings_fields = parse_app_settings_fields(settings_data);
    let has_close_behavior = settings_fields
        .as_ref()
        .is_some_and(|fields| fields.contains_key("close_to_tray_behavior"));
    if !has_close_behavior && settings.minimize_to_tray_on_close {
        settings.close_to_tray_behavior = CloseToTrayBehavior::Tray;
    }
    settings.minimize_to_tray_on_close =
        matches!(settings.close_to_tray_behavior, CloseToTrayBehavior::Tray);

    let has_layout_image_export = settings_fields
        .as_ref()
        .is_some_and(|fields| fields.contains_key("layout_image_export"));
    if !has_layout_image_export {
        settings.layout_image_export.key_legend_layout = settings.key_legend_layout;
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize, serde::Deserialize)]
struct PictogramFile {
    version: u32,
    width: u32,
    height: u32,
    builtin: Vec<SavedPictogram>,
    user: Vec<SavedPictogram>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn pictogram_library_path() -> std::path::PathBuf {
    app_settings_path().with_file_name("pictograms.json")
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn read_pictogram_file(path: &std::path::Path) -> anyhow::Result<Vec<SavedPictogram>> {
    anyhow::ensure!(
        std::fs::metadata(path)?.len() <= 16 * 1024 * 1024,
        "Pictogram file exceeds 16 MB"
    );
    let mut file: PictogramFile = serde_json::from_slice(&std::fs::read(path)?)?;
    anyhow::ensure!(
        (file.version == 1 && file.width == 32 && file.height == 32)
            || (file.version == 2 && file.width == 35 && file.height == 35),
        "Unsupported pictogram format"
    );
    anyhow::ensure!(
        file.user.len() <= 4096 && file.builtin.len() <= 4096,
        "Too many pictograms"
    );
    for p in file.user.iter_mut().chain(file.builtin.iter_mut()) {
        anyhow::ensure!(
            !p.name.trim().is_empty()
                && p.name.chars().count() <= 128
                && p.bitmap.len() == (file.width as usize * file.height as usize).div_ceil(8),
            "Invalid pictogram"
        );
        p.bitmap = normalize_pictogram_bitmap(&p.bitmap)?;
        // Carry proven stock provenance through import renaming and re-export.
        // Unknown/edited records and explicit user authorship are never relabeled.
        if p.origin == PictogramOrigin::Legacy && is_known_migrated_stock_pictogram(p) {
            p.origin = PictogramOrigin::Stock;
        }
    }
    // `builtin` is an exported snapshot of the application's stock catalog.
    // Its bitmaps change between releases, so an unfamiliar bitmap is not a
    // user pictogram. Importing it into `user` filled “My pictograms” with
    // outdated copies of stock icons after every catalog refresh.
    Ok(file.user)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn write_pictogram_file(
    path: &std::path::Path,
    user: &[SavedPictogram],
) -> anyhow::Result<()> {
    save_pictograms(path, user, false)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn export_pictogram_file(
    path: &std::path::Path,
    user: &[SavedPictogram],
) -> anyhow::Result<()> {
    save_pictograms(path, user, true)
}

#[cfg(not(target_arch = "wasm32"))]
fn save_pictograms(
    path: &std::path::Path,
    user: &[SavedPictogram],
    pretty: bool,
) -> anyhow::Result<()> {
    let file = PictogramFile {
        version: 2,
        width: 35,
        height: 35,
        builtin: BUILTIN_PICTOGRAM_KEYS
            .iter()
            .enumerate()
            .map(|(i, key)| SavedPictogram {
                origin: PictogramOrigin::Stock,
                name: crate::i18n::tr_catalog(crate::i18n::Language::English, key).to_owned(),
                color: [84, 189, 191],
                bitmap: builtin_pictogram_bitmap(i).to_vec(),
            })
            .collect(),
        user: user.to_vec(),
    };
    // Indenting every bitmap byte dominates the local library on first launch.
    // Keep the readable formatting for user-requested exports.
    let data = if pretty {
        serde_json::to_vec_pretty(&file)?
    } else {
        serde_json::to_vec(&file)?
    };
    if std::fs::read(path).ok().as_deref() == Some(data.as_slice()) {
        return Ok(());
    }
    let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    std::io::Write::write_all(&mut temp, &data)?;
    temp.as_file().sync_all()?;
    replace_local_file(temp, path)?;
    Ok(())
}

pub(super) fn load_app_settings() -> AppSettings {
    migrate_legacy_text_expander_rules_file();
    let path = app_settings_path();
    let settings_data = std::fs::read_to_string(&path).ok();
    let mut settings = settings_data
        .as_deref()
        .and_then(|data| serde_json::from_str::<AppSettings>(data).ok())
        .unwrap_or_default();

    let embedded_rules = settings.text_expansion_rules.clone();
    match load_text_expansion_rules() {
        Some(rules) if !rules.is_empty() => settings.text_expansion_rules = rules,
        Some(_) if !embedded_rules.is_empty() => {
            settings.text_expansion_rules = embedded_rules;
            save_text_expansion_rules(&settings.text_expansion_rules);
        }
        Some(rules) => settings.text_expansion_rules = rules,
        None => save_text_expansion_rules(&settings.text_expansion_rules),
    }
    settings.text_expander_rule_files =
        normalize_text_expander_rule_files(&settings.text_expander_rule_files);

    #[cfg(not(target_arch = "wasm32"))]
    {
        for icon in &mut settings.saved_pictograms {
            if let Ok(bitmap) = normalize_pictogram_bitmap(&icon.bitmap) {
                icon.bitmap = bitmap;
            }
        }
        let path = pictogram_library_path();
        if path.exists() {
            match read_pictogram_file(&path) {
                Ok(icons) => settings.saved_pictograms = icons,
                Err(error) => log::warn!("Pictogram library not loaded: {error}"),
            }
        } else if let Err(error) = write_pictogram_file(&path, &settings.saved_pictograms) {
            log::warn!("Pictogram migration failed: {error}");
        }
    }
    // Resolve ancillary libraries before migration persistence: the external
    // pictogram file is authoritative and must not be replaced by stale JSON.
    #[cfg(not(target_arch = "wasm32"))]
    if settings.application_layouts.values().any(|s|s.resident_mapping_version==0 && s.layouts.get("default").is_some_and(|p|p.layers.first().is_some_and(|l|l.len()==62))) {
        let original=settings.clone();
        for layouts in settings.application_layouts.values_mut() {layouts.normalize();}
        if let Err(e)=try_save_app_settings(&settings) {log::error!("Resident100 migration blocked: {e:#}");settings=original;}
    }
    apply_app_settings_migrations(&mut settings, settings_data.as_deref());
    // Standby artwork now always uses the aspect-preserving fill algorithm.
    settings.standby_background_scale = StandbyBackgroundScale::Fill;
    settings.typing_trainer = settings.typing_trainer.normalized();
    normalize_typing_trainer_history(&mut settings.typing_trainer_history);

    settings
}

pub(super) fn save_app_settings(settings: &AppSettings) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(error) = try_save_app_settings(settings) {
        #[cfg(test)]
        SETTINGS_SAVE_FAILURE.set(true);
        #[cfg(not(test))]
        { *SETTINGS_SAVE_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = true; }
        log::warn!("save_app_settings failed: {error:#}");
    }
    #[cfg(target_arch = "wasm32")]
    match serde_json::to_string_pretty(settings) {
        Ok(json)=>{if let Err(e)=std::fs::write(app_settings_path(),json){log::warn!("save_app_settings failed: {e}");}},
        Err(e)=>log::warn!("save_app_settings serialize failed: {e}"),
    }
}

#[cfg(test)]
thread_local! { static SETTINGS_SERIALIZATION_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
pub(super) fn take_settings_serialization_count()->usize {
    SETTINGS_SERIALIZATION_COUNT.with(|n|n.replace(0))
}

/// Carry forward only local keys that neither typed version knows. Removed
/// entries stay removed. Array positions are not stable identities, so never
/// attach an older entry's private data to a different or reordered record.
fn keep_local_fields(
    original: serde_json::Value,
    before: &serde_json::Value,
    after: &mut serde_json::Value,
) -> bool {
    use serde_json::Value;
    match (original, before, after) {
        (Value::Object(raw), Value::Object(old), Value::Object(new)) => {
            let mut changed = false;
            for (name, value) in raw {
                match (old.get(&name), new.get_mut(&name)) {
                    (None, None) => {
                        new.insert(name, value);
                        changed = true;
                    }
                    (Some(previous), Some(current)) => {
                        changed |= keep_local_fields(value, previous, current);
                    }
                    _ => {}
                }
            }
            changed
        }
        (Value::Array(raw), Value::Array(old), Value::Array(new)) if old == new && raw != *new => {
            *new = raw;
            true
        }
        _ => false,
    }
}

fn local_settings_bytes(
    settings: &AppSettings,
    previous: Option<&(Vec<u8>, AppSettings)>,
) -> std::io::Result<Vec<u8>> {
    let encoded = serde_json::to_vec_pretty(settings)?;
    let Some((bytes, old)) = previous else {
        return Ok(encoded);
    };
    if encoded == *bytes {
        return Ok(encoded);
    }
    let mut original: serde_json::Value = serde_json::from_slice(bytes)?;
    // The legacy alias has already been consumed by theme_preference.
    if let Some(fields) = original.as_object_mut() {
        fields.remove("dark_mode");
    }
    // Compare the same on-disk number representation on both sides.
    let before = serde_json::from_slice(&serde_json::to_vec(old)?)?;
    let mut after = serde_json::from_slice(&encoded)?;
    if keep_local_fields(original, &before, &mut after) {
        return Ok(serde_json::to_vec_pretty(&after)?);
    }
    Ok(encoded)
}

#[test]
fn keep_local_fields_respects_removed_entries_and_changed_lists() {
    use serde_json::json;
    let original = json!({
        "group": {"keep": {"known": 1, "extra": 7}, "remove": {"extra": 8}},
        "unchanged": [{"key": 1, "extra": 9}],
        "reordered": [{"key": 1, "extra": 10}, {"key": 2}]
    });
    let before = json!({
        "group": {"keep": {"known": 1}, "remove": {}},
        "unchanged": [{"key": 1}],
        "reordered": [{"key": 1}, {"key": 2}]
    });
    let mut after = json!({
        "group": {"keep": {"known": 2}},
        "unchanged": [{"key": 1}],
        "reordered": [{"key": 2}, {"key": 1}]
    });
    assert!(keep_local_fields(original, &before, &mut after));
    assert_eq!(
        after,
        json!({
            "group": {"keep": {"known": 2, "extra": 7}},
            "unchanged": [{"key": 1, "extra": 9}],
            "reordered": [{"key": 2}, {"key": 1}]
        })
    );
}

fn read_local_document(path: &std::path::Path) -> std::io::Result<Option<(Vec<u8>, AppSettings)>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let settings = serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
            Ok(Some((bytes, settings)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn try_save_app_settings(settings: &AppSettings) -> anyhow::Result<()> {
    save_settings_with_commit(settings, &mut |_| {})
}

/// Publish the committed value before any fallible durability checks. The
/// callback runs under the save lock and must not perform another save.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn save_settings_with_commit(
    settings: &AppSettings,
    committed: &mut dyn FnMut(&AppSettings),
) -> anyhow::Result<()> {
    #[cfg(test)]
    SETTINGS_SERIALIZATION_COUNT.with(|n|n.set(n.get()+1));
    let _guard = APP_SETTINGS_SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path=app_settings_path();
    let parent=path.parent().context("settings parent")?;
    // A previous, inactive SM62 library must not leave the saved document in
    // migration version zero and retrigger its backup on every profile change.
    let canonical=if settings.application_layouts.values().any(|s|s.resident_mapping_version==0
        && s.layouts.get("default").is_some_and(|p|p.layers.first().is_some_and(|l|l.len()==62))) {
        let mut value=settings.clone();
        for s in value.application_layouts.values_mut() {
            if s.resident_mapping_version==0 && s.layouts.get("default").is_some_and(|p|p.layers.first().is_some_and(|l|l.len()==62)) {s.normalize();}
        }
        Some(value)
    } else {None};
    let settings=canonical.as_ref().unwrap_or(settings);
    // A worker can record a recovery receipt after the GUI last read preferences.
    let original = read_local_document(&path).context("refuse to overwrite invalid existing settings")?;
    let mut merged;
    let settings = if let Some((_, previous)) = &original {
        merged = settings.clone();
        merged.ak820_recovery_manifests.extend(previous.ak820_recovery_manifests.iter().cloned());
        &merged
    } else {
        settings
    };
    let bytes = local_settings_bytes(settings, original.as_ref())?;
    if let Some((old_bytes, old)) = original {
        if old_bytes==bytes {
            committed(settings);
            std::fs::OpenOptions::new().read(true).write(true).open(&path)?.sync_all()?;
            sync_settings_parent(parent)?;
            let pic=pictogram_library_path();if !pic.exists(){write_pictogram_file(&pic,&settings.saved_pictograms)?;}return Ok(());
        }
        if old.application_layouts.values().any(|s|s.resident_mapping_version==0 && s.layouts.get("default").is_some_and(|p|p.layers.first().is_some_and(|l|l.len()==62))) {
            let mut backup=path.with_extension("resident100-backup.json");
            if backup.exists() && std::fs::read(&backup)?!=old_bytes {
                // Keep a valid earlier migration image intact. The intermediate
                // version-zero document gets its own exact, no-clobber backup.
                let previous=std::fs::read(&backup)?;
                let _:AppSettings=serde_json::from_slice(&previous).context("existing migration backup is invalid; refusing replacement")?;
                use std::hash::{Hash,Hasher};
                let mut hash=std::collections::hash_map::DefaultHasher::new();old_bytes.hash(&mut hash);
                backup=path.with_extension(format!("resident100-backup-{:016x}.json",hash.finish()));
            }
            if backup.exists() {anyhow::ensure!(std::fs::read(&backup)?==old_bytes,"existing migration backup does not match source");}
            else {let mut tmp=tempfile::NamedTempFile::new_in(parent)?;std::io::Write::write_all(&mut tmp,&old_bytes)?;tmp.as_file().sync_all()?;tmp.persist_noclobber(&backup).map_err(|e|e.error)?;sync_settings_parent(parent)?;}
        }
    }
    let mut tmp=tempfile::NamedTempFile::new_in(parent)?;std::io::Write::write_all(&mut tmp,&bytes)?;tmp.as_file().sync_all()?;
    replace_local_file(tmp, &path)?;
    committed(settings);
    sync_settings_parent(parent)?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = pictogram_library_path();
        if !path.exists() || read_pictogram_file(&path).is_ok() {
            if let Err(error) = write_pictogram_file(&path, &settings.saved_pictograms) {
                log::warn!("Pictogram save failed: {error}");
            }
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn sync_settings_parent(parent:&std::path::Path)->anyhow::Result<()> {
    #[cfg(unix)] for ancestor in parent.ancestors() { if !ancestor.as_os_str().is_empty() {std::fs::File::open(ancestor)?.sync_all()?;} }
    #[cfg(not(unix))] let _=parent;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn preserve_resident_recovery(value:&serde_json::Value)->anyhow::Result<std::path::PathBuf> {
    use std::hash::{Hash,Hasher};
    let bytes=serde_json::to_vec_pretty(value)?;let mut hash=std::collections::hash_map::DefaultHasher::new();bytes.hash(&mut hash);
    let dir=app_settings_path().with_file_name("resident100-recovery");std::fs::create_dir_all(&dir)?;
    let path=dir.join(format!("{:016x}.json",hash.finish()));
    if path.exists(){anyhow::ensure!(std::fs::read(&path)?==bytes,"recovery filename collision; refusing overwrite");std::fs::OpenOptions::new().read(true).write(true).open(&path)?.sync_all()?;sync_settings_parent(&dir)?;return Ok(path);}
    let mut tmp=tempfile::NamedTempFile::new_in(&dir)?;std::io::Write::write_all(&mut tmp,&bytes)?;tmp.as_file().sync_all()?;
    tmp.persist_noclobber(&path).map_err(|e|e.error)?;sync_settings_parent(&dir)?;Ok(path)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn migrate_legacy_archive(settings: &mut AppSettings, device_key: &str,
    device: &crate::device::Device, records: &[crate::qmk_hid_host::RecoveredRecord], rule_key: Option<&str>) -> anyhow::Result<Option<std::path::PathBuf>> {
    let archive_key = crate::application_layouts::DeviceApplicationLayouts::legacy_archive_key(device, records)?;
    if settings.application_layouts.get(device_key).is_some_and(|s| s.host_archive_migrations.contains_key(&archive_key)) { return Ok(None); }
    let path = app_settings_path();
    let disk_before = match std::fs::read(&path) { Ok(b) => Some(b), Err(e) if e.kind() == std::io::ErrorKind::NotFound => None, Err(e) => return Err(e.into()) };
    let backup = preserve_resident_recovery(&serde_json::json!({
        "version": 2, "kind": "host-managed-complete-legacy-archive", "archive_key": archive_key,
        "device_library": device_key, "vendor_id": device.vendor_id, "product_id": device.product_id,
        "owner_path": device.path, "owner_serial": device.serial_number,
        "records": records, "previous_host_settings": settings, "previous_settings_file_bytes": disk_before
    }))?;
    let mut adopted = settings.clone();
    let rules = rule_key.and_then(|k| settings.sm62_host_rules.get(k));
    let library = adopted.application_layouts.entry(device_key.to_owned()).or_insert_with(|| {
        let mut library = crate::application_layouts::DeviceApplicationLayouts::default();
        library.layouts.get_mut("default").unwrap().layers = vec![vec![crate::application_layouts::APPLICATION_LAYOUT_UNSET_KEYCODE; 62]; 16];
        library
    });
    library.merge_legacy_archive(records, rules)?;
    library.host_archive_migrations.insert(archive_key, backup.to_string_lossy().into_owned());
    // No normalization or publication may discard a host draft on save failure.
    try_save_app_settings(&adopted)?;
    *settings = adopted;
    Ok(Some(backup))
}

/// Publication of first-capture ownership must be durable before the installer
/// can erase. Resolve the path on the UI thread, including isolated test roots.
pub(super) fn record_ak820_recovery_manifest(
    path: &std::path::Path,
    pin: &str,
) -> Result<(), String> {
    if pin.len() != 64
        || !pin
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("Invalid recovery manifest digest".into());
    }
    let _guard = APP_SETTINGS_SAVE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut settings = read_settings_for_save(path)
        .map_err(|e| format!("Recovery registry could not be read: {e}"))?
        .unwrap_or_default();
    settings.ak820_recovery_manifests.insert(pin.to_owned());
    save_app_settings_durable(path, &settings)
        .map_err(|e| format!("Recovery ownership could not be saved; installation stopped: {e}"))?;
    if !read_settings_for_save(path)
        .map_err(|e| format!("Recovery registry could not be reread: {e}"))?
        .is_some_and(|s| s.ak820_recovery_manifests.contains(pin))
    {
        return Err("Recovery ownership reread differs; installation stopped".into());
    }
    Ok(())
}

pub(super) fn read_settings_for_save(path: &std::path::Path) -> std::io::Result<Option<AppSettings>> {
    Ok(read_local_document(path)?.map(|(_, settings)| settings))
}

/// A stale GUI preferences value must never discard a receipt saved by the
/// installer worker. Atomic replacement also leaves the old settings intact
/// when writing the new temporary file fails.
fn save_app_settings_durable(
    path: &std::path::Path,
    settings: &AppSettings,
) -> std::io::Result<()> {
    let original = read_local_document(path)?;
    let mut merged = settings.clone();
    if let Some((_, previous)) = &original {
        merged
            .ak820_recovery_manifests
            .extend(previous.ak820_recovery_manifests.iter().cloned());
    }
    let data = local_settings_bytes(&merged, original.as_ref())?;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing settings directory"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    std::io::Write::write_all(&mut temp, &data)?;
    temp.as_file().sync_all()?;
    replace_local_file(temp, path)?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

pub(super) fn normalize_text_expander_app_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches(['\'', '"']);
    let name = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_ascii_lowercase();
    (!name.is_empty()).then_some(name)
}

pub(super) fn parse_text_expander_blacklist(raw: &str) -> Vec<String> {
    let mut entries = Vec::new();
    for entry in raw.split([',', ';', '\n']) {
        let Some(name) = normalize_text_expander_app_name(entry) else {
            continue;
        };
        if !entries.iter().any(|existing| existing == &name) {
            entries.push(name);
        }
    }
    entries
}

pub(super) fn format_text_expander_blacklist(entries: &[String]) -> String {
    entries.join(", ")
}

pub(super) fn compact_dropdown_popup_height(
    option_count: usize,
    option_height: f32,
    spacing_y: f32,
) -> f32 {
    let visible = option_count.clamp(1, 5) as f32;
    option_height * visible + spacing_y * (visible - 1.0).max(0.0)
}

pub(super) fn load_saved_layer_names(device_name: &str) -> Option<Vec<String>> {
    let path = layer_names_path(device_name);
    let data = std::fs::read_to_string(&path).ok()?;
    let v = serde_json::from_str::<Vec<String>>(&data).ok()?;
    if v.is_empty() {
        return None;
    }
    Some(v)
}

pub(super) fn load_layer_names(device_name: &str) -> Vec<String> {
    if let Some(v) = load_saved_layer_names(device_name) {
        return v;
    }
    let mut v: Vec<String> = (0..16).map(|i| i.to_string()).collect();
    v[0] = "Main".to_string();
    v
}

pub(super) fn encoder_visibility_id(device_name: &str, keyboard_id: u64) -> String {
    format!("vial_{keyboard_id:016x}_{device_name}")
}

pub(super) fn encoder_visibility_path(device_id: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_id);
    dir.join(format!("encoder_visibility_{}.json", slug))
}

pub(super) fn load_saved_encoder_visibility(device_id: &str, count: usize) -> Option<Vec<bool>> {
    let path = encoder_visibility_path(device_id);
    let data = std::fs::read_to_string(&path).ok()?;
    let mut v = serde_json::from_str::<Vec<bool>>(&data).ok()?;
    v.truncate(count);
    while v.len() < count {
        v.push(true);
    }
    Some(v)
}

pub(super) fn save_encoder_visibility(visibility: &[bool], device_id: &str) {
    let path = encoder_visibility_path(device_id);
    match serde_json::to_string_pretty(visibility) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&path, json) {
                log::warn!("save_encoder_visibility failed: {}", e);
            }
        }
        Err(e) => log::warn!("save_encoder_visibility serialize failed: {}", e),
    }
}

// MCP readers can hold the previous file while the editor publishes a complete
// new snapshot. Never truncate a file a concurrent reader may have open.
fn publish_annotation(path: &std::path::Path, data: impl AsRef<[u8]>) -> std::io::Result<()> {
    #[cfg(target_arch = "wasm32")]
    return std::fs::write(path, data);
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::Write;
        let parent = path.parent().ok_or_else(|| std::io::Error::other("Missing annotation directory"))?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(data.as_ref())?;
        replace_local_file(file, path)
    }
}

pub(super) fn save_layer_names(names: &[String], device_name: &str) {
    if let Ok(data) = serde_json::to_string(names) {
        let path = layer_names_path(device_name);
        if let Err(e) = publish_annotation(&path, &data) {
            log::warn!("save_layer_names failed at {:?}: {e}", path);
        } else {
            log::info!("save_layer_names ok → {:?}", path);
        }
    }
}

pub(super) fn tap_dance_names_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_name);
    dir.join(format!("tap_dance_names_{}.json", slug))
}

pub(super) fn load_tap_dance_names(device_name: &str) -> Vec<String> {
    let path = tap_dance_names_path(device_name);
    if let Ok(data) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Vec<String>>(&data) {
            return v;
        }
    }
    vec![]
}

pub(super) fn save_tap_dance_names(names: &[String], device_name: &str) {
    if let Ok(data) = serde_json::to_string(names) {
        let path = tap_dance_names_path(device_name);
        if let Err(e) = publish_annotation(&path, &data) {
            log::warn!("save_tap_dance_names failed at {:?}: {e}", path);
        } else {
            log::info!("save_tap_dance_names ok → {:?}", path);
        }
    }
}

fn tap_dance_descriptions_path(device_name: &str) -> std::path::PathBuf {
    tap_dance_names_path(device_name).with_file_name(format!(
        "tap_dance_descriptions_{}.json",
        device_id_slug(device_name)
    ))
}

pub(super) fn load_tap_dance_descriptions(device_name: &str) -> Vec<String> {
    std::fs::read(tap_dance_descriptions_path(device_name))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn save_tap_dance_descriptions(descriptions: &[String], device_name: &str) {
    if let Ok(data) = serde_json::to_string(descriptions) {
        if let Err(error) = publish_annotation(&tap_dance_descriptions_path(device_name), data) {
            log::warn!("save_tap_dance_descriptions failed: {error}");
        }
    }
}

pub(super) fn combo_names_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_name);
    dir.join(format!("combo_names_{}.json", slug))
}

pub(super) fn load_combo_names(device_name: &str) -> Vec<String> {
    let path = combo_names_path(device_name);
    if let Ok(data) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Vec<String>>(&data) {
            return v;
        }
    }
    vec![]
}

pub(super) fn save_combo_names(names: &[String], device_name: &str) {
    if let Ok(data) = serde_json::to_string(names) {
        let path = combo_names_path(device_name);
        if let Err(e) = publish_annotation(&path, &data) {
            log::warn!("save_combo_names failed at {:?}: {e}", path);
        } else {
            log::info!("save_combo_names ok → {:?}", path);
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
pub(super) enum RuleMetadataFeature {
    Combo,
    KeyOverride,
    AltRepeat,
}

impl RuleMetadataFeature {
    pub(super) fn action_slot(self, slot: usize) -> crate::action_description::ActionSlot {
        use crate::action_description::ActionSlot;
        match self {
            Self::Combo => ActionSlot::Combo(slot),
            Self::KeyOverride => ActionSlot::KeyOverride(slot),
            Self::AltRepeat => ActionSlot::AltRepeat(slot),
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Combo => "combo",
            Self::KeyOverride => "key_override",
            Self::AltRepeat => "alt_repeat",
        }
    }
}

fn rule_descriptions_path(feature: RuleMetadataFeature, device_name: &str) -> std::path::PathBuf {
    let slug = device_id_slug(device_name);
    // Use the same device scope and directory as the legacy name files, but
    // leave their on-disk format readable by older versions of Entropy.
    layer_names_path(device_name).with_file_name(format!("{}_descriptions_{slug}.json", feature.prefix()))
}

pub(super) fn load_rule_descriptions(feature: RuleMetadataFeature, device_name: &str) -> Vec<String> {
    std::fs::read(rule_descriptions_path(feature, device_name))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

impl EntropyApp {
    pub(super) fn rule_edit_pending(&self, feature: RuleMetadataFeature) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self
            .ak820_dynamic
            .pending_rules
            .iter()
            .any(|(f, _)| *f == feature);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = feature;
            false
        }
    }

    // Undo snapshots contain the whole table. A second edit of any slot in
    // this feature must wait until the deferred snapshot has been committed.
    pub(super) fn rule_input_pending(&self, feature: RuleMetadataFeature) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if feature == RuleMetadataFeature::Combo
            && self.keycode_picker.ak820_profile
            && !self.ak820_demo
            && self.pending_settings_write_value(2).is_some()
        {
            return true;
        }
        self.rule_edit_pending(feature)
    }

    pub(super) fn rule_edits_blocked(&self, feature: RuleMetadataFeature) -> bool {
        self.rule_input_pending(feature) || self.ak820_persistent_edits_blocked()
    }

    // A clear or undo may update persistent local files as well as a device
    // row. Keep its local part on the UI thread until readback has succeeded.
    pub(super) fn commit_rule_edit(
        &mut self,
        feature: RuleMetadataFeature,
        commit: impl FnOnce(&mut Self) + Send + Sync + 'static,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.ak820_rule_needs_write(feature) {
            self.ak820_dynamic
                .pending_rules
                .push((feature, Box::new(commit)));
            return;
        }
        commit(self);
    }

    pub(super) fn rule_metadata_value(
        &self, feature: RuleMetadataFeature, slot: usize, description: bool,
    ) -> &str {
        let values = match (feature, description) {
            (RuleMetadataFeature::Combo, false) => &self.combo_names,
            (RuleMetadataFeature::Combo, true) => &self.combo_descriptions,
            (RuleMetadataFeature::KeyOverride, false) => &self.key_override_names,
            (RuleMetadataFeature::KeyOverride, true) => &self.key_override_descriptions,
            (RuleMetadataFeature::AltRepeat, false) => &self.alt_repeat_names,
            (RuleMetadataFeature::AltRepeat, true) => &self.alt_repeat_descriptions,
        };
        values.get(slot).map(String::as_str).unwrap_or_default()
    }

    pub(super) fn rule_metadata_undo(
        &self, feature: RuleMetadataFeature, slot: usize, whole_slot: bool,
    ) -> RuleMetadataUndo {
        RuleMetadataUndo {
            slot,
            name: self.rule_metadata_value(feature, slot, false).to_owned(),
            description: whole_slot.then(|| self.rule_metadata_value(feature, slot, true).to_owned()),
        }
    }

    pub(super) fn rule_metadata_present(&self, feature: RuleMetadataFeature, slot: usize) -> bool {
        !self.rule_metadata_value(feature, slot, false).is_empty()
            || !self.rule_metadata_value(feature, slot, true).is_empty()
    }

    pub(super) fn clear_rule_metadata(&mut self, feature: RuleMetadataFeature, slot: usize) {
        self.set_rule_metadata(feature, slot, false, String::new());
        self.set_rule_metadata(feature, slot, true, String::new());
    }

    pub(super) fn restore_rule_metadata(&mut self, feature: RuleMetadataFeature, undo: Option<RuleMetadataUndo>) {
        if let Some(undo) = undo {
            self.set_rule_metadata(feature, undo.slot, false, undo.name);
            if let Some(description) = undo.description {
                self.set_rule_metadata(feature, undo.slot, true, description);
            }
        }
    }

    pub(super) fn set_rule_metadata(
        &mut self, feature: RuleMetadataFeature, slot: usize, description: bool, value: String,
    ) {
        if self.rule_metadata_value(feature, slot, description) == value {
            return;
        }
        let values = match (feature, description) {
            (RuleMetadataFeature::Combo, false) => &mut self.combo_names,
            (RuleMetadataFeature::Combo, true) => &mut self.combo_descriptions,
            (RuleMetadataFeature::KeyOverride, false) => &mut self.key_override_names,
            (RuleMetadataFeature::KeyOverride, true) => &mut self.key_override_descriptions,
            (RuleMetadataFeature::AltRepeat, false) => &mut self.alt_repeat_names,
            (RuleMetadataFeature::AltRepeat, true) => &mut self.alt_repeat_descriptions,
        };
        if values.len() <= slot {
            values.resize(slot + 1, String::new());
        }
        values[slot] = value;
        if self.ak820_demo {
            return;
        }
        let device = &self.current_device_name;
        if description {
            let path = rule_descriptions_path(feature, device);
            let saved = serde_json::to_vec(values)
                .map_err(std::io::Error::other)
                .and_then(|data| publish_annotation(&path, data));
            if let Err(error) = saved {
                log::warn!("Saving rule descriptions at {path:?} failed: {error}");
                self.status_msg = error.to_string();
            }
        } else {
            match feature {
                RuleMetadataFeature::Combo => save_combo_names(values, device),
                RuleMetadataFeature::KeyOverride => save_key_override_names(values, device),
                RuleMetadataFeature::AltRepeat => save_alt_repeat_names(values, device),
            }
        }
    }
}

pub(super) fn combo_colors_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_name);
    dir.join(format!("combo_colors_{}.json", slug))
}

pub(super) fn load_combo_colors(device_name: &str) -> Vec<u32> {
    let path = combo_colors_path(device_name);
    if let Ok(data) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Vec<u32>>(&data) {
            return v;
        }
    }
    vec![]
}

pub(super) fn save_combo_colors(colors: &[u32], device_name: &str) {
    if let Ok(data) = serde_json::to_string(colors) {
        let path = combo_colors_path(device_name);
        if let Err(e) = publish_annotation(&path, &data) {
            log::warn!("save_combo_colors failed at {:?}: {e}", path);
        } else {
            log::info!("save_combo_colors ok → {:?}", path);
        }
    }
}

#[cfg(test)]
pub(super) fn combo_display_name(combo_names: &[String], idx: usize) -> String {
    match combo_names.get(idx) {
        Some(name) if !name.trim().is_empty() => name.clone(),
        _ => format!("C{}", idx),
    }
}

pub(super) fn key_override_names_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_name);
    dir.join(format!("key_override_names_{}.json", slug))
}

pub(super) fn load_key_override_names(device_name: &str) -> Vec<String> {
    let path = key_override_names_path(device_name);
    if let Ok(data) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Vec<String>>(&data) {
            return v;
        }
    }
    vec![]
}

pub(super) fn save_key_override_names(names: &[String], device_name: &str) {
    if let Ok(data) = serde_json::to_string(names) {
        let path = key_override_names_path(device_name);
        if let Err(e) = publish_annotation(&path, &data) {
            log::warn!("save_key_override_names failed at {:?}: {e}", path);
        } else {
            log::info!("save_key_override_names ok → {:?}", path);
        }
    }
}

#[cfg(test)]
pub(super) fn key_override_display_name(key_override_names: &[String], idx: usize) -> String {
    match key_override_names.get(idx) {
        Some(name) if !name.trim().is_empty() => name.clone(),
        _ => format!("KO{}", idx),
    }
}

pub(super) fn alt_repeat_names_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_name);
    dir.join(format!("alt_repeat_names_{}.json", slug))
}

pub(super) fn load_alt_repeat_names(device_name: &str) -> Vec<String> {
    let path = alt_repeat_names_path(device_name);
    if let Ok(data) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Vec<String>>(&data) {
            return v;
        }
    }
    vec![]
}

pub(super) fn save_alt_repeat_names(names: &[String], device_name: &str) {
    if let Ok(data) = serde_json::to_string(names) {
        let path = alt_repeat_names_path(device_name);
        if let Err(e) = publish_annotation(&path, &data) {
            log::warn!("save_alt_repeat_names failed at {:?}: {e}", path);
        } else {
            log::info!("save_alt_repeat_names ok → {:?}", path);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub(super) struct MacroMetadata {
    #[serde(default)]
    pub(super) names: Vec<String>,
    #[serde(default)]
    pub(super) descriptions: Vec<String>,
}

impl MacroMetadata {
    pub(super) fn resize(&mut self, slot_count: usize) {
        self.names.resize(slot_count, String::new());
        self.descriptions.resize(slot_count, String::new());
    }
}

pub(super) fn macro_metadata_path(device_name: &str) -> std::path::PathBuf {
    let dir = storage_config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID);
    std::fs::create_dir_all(&dir).ok();
    let slug = device_id_slug(device_name);
    dir.join(format!("macro_metadata_{}.json", slug))
}

fn load_macro_metadata_from_path(path: &std::path::Path) -> MacroMetadata {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}

pub(super) fn load_macro_metadata(device_name: &str) -> MacroMetadata {
    load_macro_metadata_from_path(&macro_metadata_path(device_name))
}

fn save_macro_metadata_to_path(
    path: &std::path::Path,
    metadata: &MacroMetadata,
) -> Result<(), String> {
    let data = serde_json::to_string(metadata).map_err(|error| error.to_string())?;
    publish_annotation(path, data).map_err(|error| error.to_string())
}

pub(super) fn save_macro_metadata(names: &[String], descriptions: &[String], device_name: &str) {
    let path = macro_metadata_path(device_name);
    let metadata = MacroMetadata {
        names: names.to_vec(),
        descriptions: descriptions.to_vec(),
    };
    match save_macro_metadata_to_path(&path, &metadata) {
        Ok(()) => log::info!("save_macro_metadata ok → {:?}", path),
        Err(error) => log::warn!("save_macro_metadata failed at {:?}: {error}", path),
    }
}

pub(super) fn macro_custom_name(macro_names: &[String], idx: usize) -> Option<String> {
    macro_names
        .get(idx)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

pub(super) fn macro_display_name(macro_names: &[String], idx: usize) -> String {
    macro_custom_name(macro_names, idx).unwrap_or_else(|| format!("M{}", idx))
}

pub(super) fn tap_dance_custom_name(tap_dance_names: &[String], idx: usize) -> Option<String> {
    tap_dance_names
        .get(idx)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

pub(super) fn tap_dance_display_name(tap_dance_names: &[String], idx: usize) -> String {
    tap_dance_custom_name(tap_dance_names, idx).unwrap_or_else(|| format!("TD{}", idx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_assignment_display_names_preserve_whitespace_and_zero_based_fallbacks() {
        let names = ["", " \t\n", "  Имя  ", "\u{a0}", "C7"].map(String::from);
        for (index, combo, key_override) in [
            (0, "C0", "KO0"),
            (1, "C1", "KO1"),
            (2, "  Имя  ", "  Имя  "),
            (3, "C3", "KO3"),
            (4, "C7", "C7"),
            (99, "C99", "KO99"),
        ] {
            assert_eq!(combo_display_name(&names, index), combo);
            assert_eq!(key_override_display_name(&names, index), key_override);
        }
        assert_eq!(combo_display_name(&[], 0), "C0");
        assert_eq!(key_override_display_name(&[], 0), "KO0");
    }

    #[test]
    fn resident100_migration_preserves_authoritative_external_pictograms() {
        for stale_embedded in [false, true] {
            let _scope = ScopedTempConfig::new();
            let mut settings = AppSettings::default();
            let mut layouts = crate::application_layouts::DeviceApplicationLayouts::default();
            layouts.layouts.get_mut("default").unwrap().layers = vec![vec![42; 62]; 16];
            layouts.resident_mapping_version = 0;
            settings.application_layouts.insert("sm62".into(), layouts);
            let icon = SavedPictogram {
                origin: PictogramOrigin::Legacy,
                name: "External authoritative artwork".into(),
                color: [11, 22, 33],
                bitmap: vec![0xA5; PICTOGRAM_BYTES],
            };
            if stale_embedded {
                let mut stale = icon.clone();
                stale.name = "Stale embedded artwork".into();
                stale.bitmap.fill(0x81);
                settings.saved_pictograms = vec![stale];
            }
            let original = serde_json::to_vec_pretty(&settings).unwrap();
            std::fs::write(app_settings_path(), &original).unwrap();
            let pictograms = pictogram_library_path();
            write_pictogram_file(&pictograms, &[icon.clone()]).unwrap();
            let external_bytes = std::fs::read(&pictograms).unwrap();
            for _ in 0..2 {
                let loaded = load_app_settings();
                assert_eq!(loaded.saved_pictograms.len(), 1, "external-only artwork lost during migration");
                assert_eq!(loaded.saved_pictograms[0].name, icon.name);
                assert_eq!(loaded.saved_pictograms[0].bitmap, icon.bitmap);
                assert_eq!(std::fs::read(&pictograms).unwrap(), external_bytes);
                assert_eq!(loaded.application_layouts["sm62"].resident_mapping_version, 1);
            }
            assert_eq!(std::fs::read(app_settings_path().with_extension("resident100-backup.json")).unwrap(), original);
        }
    }

    #[test]
    fn legacy_entry_without_layers_survives_preferences_load_and_save() {
        let _scope = ScopedTempConfig::new();
        let mut settings = AppSettings::default();
        settings.application_layouts.insert("older".into(), Default::default());
        let mut doc = serde_json::to_value(&settings).unwrap();
        let device = &mut doc["application_layouts"]["older"];
        device["resident_mapping_version"] = serde_json::json!(0);
        let entry = device["layouts"]["default"].as_object_mut().unwrap();
        assert!(entry.remove("layers").is_some());
        let path = app_settings_path();
        std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        let mut restored = load_app_settings();
        assert!(restored.application_layouts["older"].layouts["default"].layers.is_empty());
        restored.diagnostics_enabled = !restored.diagnostics_enabled;
        try_save_app_settings(&restored).unwrap();
        let saved = read_settings_for_save(&path).unwrap().unwrap();
        assert_eq!(saved.diagnostics_enabled, restored.diagnostics_enabled);
        assert!(saved.application_layouts["older"].layouts["default"].layers.is_empty());
    }

    #[test]
    fn resident100_settings_migration_backup_atomic_reload_and_backup_failure() {
        let _scope=ScopedTempConfig::new();
        let mut settings=AppSettings::default();
        let mut layouts=crate::application_layouts::DeviceApplicationLayouts::default();
        layouts.layouts.get_mut("default").unwrap().layers=vec![vec![42;62];16];
        for i in 0..101 {layouts.create_for_application(&crate::application_layouts::DetectedApplication{executable:format!("persist-{i}"),..Default::default()});}
        let mut value=serde_json::to_value(&layouts).unwrap();value.as_object_mut().unwrap().remove("resident_mapping_version");value.as_object_mut().unwrap().remove("resident_slots");
        settings.application_layouts.insert("sm62".into(),serde_json::from_value(value).unwrap());
        let path=app_settings_path();let original=serde_json::to_vec(&settings).unwrap();std::fs::write(&path,&original).unwrap();
        let migrated=load_app_settings();
        assert_eq!(migrated.application_layouts["sm62"].resident_slots.len(),100,"ordinary load must migrate all applications");
        let backup=path.with_extension("resident100-backup.json");assert_eq!(std::fs::read(&backup).unwrap(),original);
        assert_eq!(load_app_settings().application_layouts,migrated.application_layouts);
        std::fs::remove_file(&backup).unwrap();std::fs::create_dir(&backup).unwrap();std::fs::write(&path,&original).unwrap();
        let blocked=load_app_settings();assert_eq!(blocked.application_layouts["sm62"].resident_mapping_version,0);
        save_app_settings(&migrated);assert_eq!(std::fs::read(&path).unwrap(),original,"backup failure must prevent destructive migration");
    }

    #[cfg(unix)]
    #[test]
    fn resident100_unreadable_existing_settings_refuses_atomic_replacement() {
        use std::os::unix::fs::PermissionsExt;
        let _scope=ScopedTempConfig::new();let settings=AppSettings::default();let path=app_settings_path();
        let original=serde_json::to_vec(&settings).unwrap();std::fs::write(&path,&original).unwrap();
        let original_mode=std::fs::metadata(&path).unwrap().permissions();std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut changed=settings;changed.application_layouts.insert("new".into(),Default::default());save_app_settings(&changed);
        std::fs::set_permissions(&path,original_mode).unwrap();assert_eq!(std::fs::read(path).unwrap(),original,"read failure is not evidence that no old settings exist");
    }

    fn temp_macro_metadata_path(test_name: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "entropy_{test_name}_{}_{}.json",
            std::process::id(),
            nonce
        ))
    }

    use crate::app::typing_trainer_symbols::TypingTrainerCharacterStats;

    #[test]
    fn symbol_stats_file_round_trips_versioned_data() {
        let path = temp_macro_metadata_path("symbol_stats_round_trip");
        let stats = std::collections::BTreeMap::from([(
            '!',
            TypingTrainerCharacterStats {
                attempts: 3,
                errors: 1,
            },
        )]);

        save_typing_trainer_symbol_stats_to_path(&path, &stats).unwrap();

        assert_eq!(load_typing_trainer_symbol_stats_from_path(&path), stats);
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(json.contains("\"version\": 1"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn symbol_stats_save_reports_write_failures() {
        let missing_parent = temp_macro_metadata_path("symbol_stats_missing_parent");
        let path = missing_parent.join("stats.json");

        let error =
            save_typing_trainer_symbol_stats_to_path(&path, &TypingTrainerCharacterStatsMap::new())
                .expect_err("saving below a missing parent directory must fail");

        assert!(!error.is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn invalid_symbol_stats_file_returns_an_empty_map() {
        let path = temp_macro_metadata_path("symbol_stats_invalid");
        assert!(load_typing_trainer_symbol_stats_from_path(&path).is_empty());

        std::fs::write(&path, "not json").unwrap();

        assert!(load_typing_trainer_symbol_stats_from_path(&path).is_empty());

        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn app_settings_migrations_use_top_level_json_keys() {
        let mut settings = AppSettings {
            minimize_to_tray_on_close: true,
            ..AppSettings::default()
        };
        apply_app_settings_migrations(
            &mut settings,
            Some(r#"{"nested":{"close_to_tray_behavior":"ask"}}"#),
        );
        assert_eq!(settings.close_to_tray_behavior, CloseToTrayBehavior::Tray);
        assert!(settings.minimize_to_tray_on_close);

        let mut settings = AppSettings {
            minimize_to_tray_on_close: true,
            ..AppSettings::default()
        };
        apply_app_settings_migrations(&mut settings, Some(r#"{"close_to_tray_behavior":"ask"}"#));
        assert_eq!(settings.close_to_tray_behavior, CloseToTrayBehavior::Ask);
        assert!(!settings.minimize_to_tray_on_close);

        let mut settings = AppSettings {
            key_legend_layout: KeyLegendLayout::Russian,
            ..AppSettings::default()
        };
        apply_app_settings_migrations(
            &mut settings,
            Some(r#"{"text_expansion_rules":[{"replacement":"layout_image_export"}]}"#),
        );
        assert_eq!(
            settings.layout_image_export.key_legend_layout,
            KeyLegendLayout::Russian
        );

        let mut settings = AppSettings {
            key_legend_layout: KeyLegendLayout::Russian,
            ..AppSettings::default()
        };
        apply_app_settings_migrations(&mut settings, Some(r#"{"layout_image_export":{}}"#));
        assert_eq!(
            settings.layout_image_export.key_legend_layout,
            KeyLegendLayout::English
        );

        let mut settings = AppSettings {
            minimize_to_tray_on_close: true,
            key_legend_layout: KeyLegendLayout::Russian,
            ..AppSettings::default()
        };
        apply_app_settings_migrations(&mut settings, Some("not json"));
        assert_eq!(settings.close_to_tray_behavior, CloseToTrayBehavior::Tray);
        assert_eq!(
            settings.layout_image_export.key_legend_layout,
            KeyLegendLayout::Russian
        );
    }

    #[test]
    fn macro_metadata_round_trip_preserves_names_and_descriptions() {
        let path = temp_macro_metadata_path("round_trip");
        let expected = MacroMetadata {
            names: vec!["Copy".into(), "Paste".into()],
            descriptions: vec!["Copy selected text".into(), "Paste clipboard".into()],
        };

        save_macro_metadata_to_path(&path, &expected).unwrap();
        let actual = load_macro_metadata_from_path(&path);

        assert_eq!(actual, expected);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn missing_or_invalid_macro_metadata_loads_empty() {
        let path = temp_macro_metadata_path("invalid");

        assert_eq!(
            load_macro_metadata_from_path(&path),
            MacroMetadata::default()
        );

        std::fs::write(&path, "not json").unwrap();
        assert_eq!(
            load_macro_metadata_from_path(&path),
            MacroMetadata::default()
        );

        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn macro_metadata_resize_matches_available_slots() {
        let mut metadata = MacroMetadata {
            names: vec!["One".into(), "Two".into(), "Three".into()],
            descriptions: vec!["First".into()],
        };

        metadata.resize(2);
        assert_eq!(metadata.names, ["One", "Two"]);
        assert_eq!(metadata.descriptions, ["First", ""]);

        metadata.resize(4);
        assert_eq!(metadata.names, ["One", "Two", "", ""]);
        assert_eq!(metadata.descriptions, ["First", "", "", ""]);
    }

    #[test]
    fn text_expander_rules_json_parses_plain_array() {
        let data = r#"[
            {"enabled": true, "trigger": ":hello", "replacement": "Привет"}
        ]"#;

        let rules = parse_text_expansion_rules_json(data).unwrap();

        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].trigger, ":hello");
        assert_eq!(rules[0].replacement, "Привет");
    }

    #[test]
    fn text_expander_rules_json_parses_wrapped_rules_key() {
        let data = r#"{
            "rules": [
                {"enabled": true, "trigger": ":sig", "replacement": "Best\\n$|$Regards"}
            ]
        }"#;

        let rules = parse_text_expansion_rules_json(data).unwrap();

        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].trigger, ":sig");
        assert_eq!(rules[0].replacement, "Best\\n$|$Regards");
    }

    #[test]
    fn text_expander_rules_json_parses_legacy_settings_key() {
        let data = r#"{
            "text_expansion_rules": [
                {"enabled": false, "trigger": ":off", "replacement": "Off"}
            ]
        }"#;

        let rules = parse_text_expansion_rules_json(data).unwrap();

        assert_eq!(rules.len(), 1);
        assert!(!rules[0].enabled);
        assert_eq!(rules[0].trigger, ":off");
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod pictogram_portability_tests {
    use super::*;
    #[test]
    fn legacy_json_import_preserves_name_and_converts_to_35px() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.json");
        let bitmap = vec![0x81u8; 128];
        let json = serde_json::json!({"version":1,"width":32,"height":32,"builtin":[],"user":[{"name":"My camera","color":[1,2,3],"bitmap":bitmap}]});
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let read = read_pictogram_file(&path).unwrap();
        assert_eq!(read[0].name, "My camera");
        assert_eq!(read[0].bitmap, normalize_pictogram_bitmap(&bitmap).unwrap());
        assert_eq!(read[0].color, [1, 2, 3]);
    }

    #[test]
    fn stock_refresh_does_not_duplicate_old_icons_or_remove_user_copies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v071.json");
        let old = legacy_builtin_pictogram_bitmap(15).to_vec();
        let stock: Vec<_> = (0..BUILTIN_PICTOGRAM_KEYS.len()).map(|n| {
            serde_json::json!({"name":format!("Stock {n}"),"color":[255,255,255],"bitmap":legacy_builtin_pictogram_bitmap(n).to_vec()})
        }).collect();
        let json = serde_json::json!({"version":2,"width":35,"height":35,"builtin":stock,"user":[{"name":"My lock","color":[1,2,3],"bitmap":old}]});
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let imported = read_pictogram_file(&path).unwrap();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].name, "My lock");
        assert_eq!(imported[0].color, [1, 2, 3]);
        assert_eq!(imported[0].bitmap, old);
    }

    #[test]
    fn unfamiliar_builtin_snapshot_is_not_imported_as_a_user_icon() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("older-stock.json");
        let bitmap = vec![0xA5; PICTOGRAM_BYTES];
        let json = serde_json::json!({
            "version": 2, "width": 35, "height": 35,
            "builtin": [{"name":"Previous stock artwork","color":[255,255,255],"bitmap":bitmap}],
            "user": []
        });
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        assert!(read_pictogram_file(&path).unwrap().is_empty());
    }

    #[test]
    fn portable_library_survives_export_import_and_preserves_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("icons.json");
        let icon = SavedPictogram {
            origin: PictogramOrigin::Legacy,
            name: "My icon".into(),
            color: [1, 2, 3],
            bitmap: vec![0xA5; PICTOGRAM_BYTES],
        };
        write_pictogram_file(&path, std::slice::from_ref(&icon)).unwrap();
        let export = dir.path().join("export.json");
        export_pictogram_file(&export, std::slice::from_ref(&icon)).unwrap();
        let local = std::fs::read(&path).unwrap();
        let pretty = std::fs::read(&export).unwrap();
        assert!(local.len() < pretty.len());
        let parsed: PictogramFile = serde_json::from_slice(&local).unwrap();
        assert_eq!(serde_json::to_vec_pretty(&parsed).unwrap(), pretty);
        let read = read_pictogram_file(&path).unwrap();
        assert_eq!(read, read_pictogram_file(&export).unwrap());
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].bitmap, icon.bitmap);
        assert_eq!(read[0].name, icon.name);
        let file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            file["builtin"].as_array().unwrap().len(),
            BUILTIN_PICTOGRAM_KEYS.len()
        );
        write_pictogram_file(&path, &[]).unwrap();
        assert!(read_pictogram_file(&path).unwrap().is_empty());
    }
    #[test]
    fn malformed_or_future_library_is_rejected_without_modifying_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("icons.json");
        write_pictogram_file(&path, &[]).unwrap();
        let mut file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file["version"] = 99.into();
        let original = serde_json::to_vec(&file).unwrap();
        std::fs::write(&path, &original).unwrap();
        assert!(read_pictogram_file(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        file["version"] = 2.into();
        file["builtin"][0]["bitmap"] = serde_json::json!([0]);
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(read_pictogram_file(&path).is_err());
    }
}
