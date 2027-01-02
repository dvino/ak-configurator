use log::{Level, LevelFilter, Log, Metadata, Record};
use std::io::Write;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

const ACTIVE_LOG_FILE: &str = "entropy.log";
const MAX_LOG_BYTES: u64 = 1_000_000;
const ROTATED_LOG_COUNT: usize = 3;

static LOGGER: DiagnosticsLogger = DiagnosticsLogger {
    enabled: AtomicBool::new(false),
    failed: AtomicBool::new(false),
    quiet: AtomicBool::new(false),
    file: Mutex::new(None),
};
static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

struct DiagnosticsLogger {
    enabled: AtomicBool,
    failed: AtomicBool,
    quiet: AtomicBool,
    file: Mutex<Option<std::fs::File>>,
}

impl Log for DiagnosticsLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let diagnostics = self.enabled.load(Ordering::Relaxed);
        metadata.level() <= max_level_for_target(diagnostics, metadata.target())
            && (diagnostics || self.to_terminal(metadata.level()))
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if record.target() == "sctk_adwaita::buttons"
            && should_suppress_external_log(record.target(), &record.args().to_string())
        {
            return;
        }

        let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z");
        let line = format!(
            "{now} {:<5} {}: {}\n",
            record.level(),
            record.target(),
            record.args()
        );

        if self.to_terminal(record.level()) {
            let _ = std::io::stderr().write_all(line.as_bytes());
        }

        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }

        if let Ok(mut slot) = self.file.lock() {
            if slot.as_mut().is_some_and(|file| {
                file.write_all(line.as_bytes())
                    .and_then(|_| file.flush())
                    .is_err()
            }) {
                self.fail(&mut slot);
            }
        }
    }

    fn flush(&self) {
        if let Ok(mut slot) = self.file.lock() {
            if slot.as_mut().is_some_and(|file| file.flush().is_err()) {
                self.fail(&mut slot);
            }
        }
    }
}

pub(crate) fn init(enabled: bool, quiet: bool) {
    LOGGER.quiet.store(quiet, Ordering::Relaxed);
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    install_panic_hook();
    set_enabled(enabled);
    log::info!(
        "AK Configurator v{} starting on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    #[cfg(target_os = "macos")]
    log::info!(
        "macOS runtime architecture: {}",
        crate::hid::macos_runtime_architecture_status()
    );
    if is_enabled() {
        log::info!("Diagnostics log: {}", display_path(&active_log_path()));
        log::info!("Config dir: {}", display_path(&entropy_config_dir()));
    }
}

impl DiagnosticsLogger {
    fn to_terminal(&self, level: Level) -> bool {
        level <= Level::Warn || !self.quiet.load(Ordering::Relaxed)
    }

    fn fail(&self, slot: &mut Option<std::fs::File>) {
        *slot = None;
        self.enabled.store(false, Ordering::SeqCst);
        self.failed.store(true, Ordering::SeqCst);
    }

    fn set_enabled_with(
        &self,
        enabled: bool,
        open: impl FnOnce() -> std::io::Result<std::fs::File>,
    ) -> bool {
        let Ok(mut slot) = self.file.lock() else {
            self.enabled.store(false, Ordering::SeqCst);
            self.failed.store(true, Ordering::SeqCst);
            return false;
        };
        if enabled && slot.is_some() {
            return true;
        }
        if enabled {
            match open() {
                Ok(file) => {
                    *slot = Some(file);
                    self.failed.store(false, Ordering::SeqCst);
                    self.enabled.store(true, Ordering::SeqCst);
                    true
                }
                Err(_) => {
                    self.fail(&mut slot);
                    false
                }
            }
        } else {
            let flushed = slot.as_mut().is_none_or(|file| file.flush().is_ok());
            *slot = None;
            self.enabled.store(false, Ordering::SeqCst);
            self.failed.store(!flushed, Ordering::SeqCst);
            flushed
        }
    }
}

pub(crate) fn is_enabled() -> bool {
    LOGGER.enabled.load(Ordering::SeqCst)
}

pub(crate) fn failed() -> bool {
    LOGGER.failed.load(Ordering::SeqCst)
}

pub(crate) fn set_enabled(enabled: bool) -> bool {
    let success = LOGGER.set_enabled_with(enabled, open_log_file);
    log::set_max_level(if is_enabled() {
        LevelFilter::Debug
    } else {
        LevelFilter::Info
    });
    if success {
        log::info!(
            "Diagnostics mode {}",
            if enabled { "enabled" } else { "disabled" }
        );
    } else {
        let _ = writeln!(std::io::stderr(), "Diagnostics log unavailable");
    }
    success && (!enabled || is_enabled())
}

fn install_panic_hook() {
    if PANIC_HOOK_INSTALLED
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{}", panic_hook_message(info));
        previous_hook(info);
    }));
}

fn panic_hook_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(message) = info.payload().downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = info.payload().downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    };
    let location = info.location().map(|location| {
        format!(
            "{}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        )
    });

    panic_log_message(&payload, location.as_deref())
}

fn panic_log_message(payload: &str, location: Option<&str>) -> String {
    format!(
        "panic at {}: {}",
        location.unwrap_or("unknown location"),
        payload
    )
}

pub(crate) fn settings_file_enabled() -> bool {
    #[derive(serde::Deserialize)]
    struct StartupDiagnosticsSettings {
        #[serde(default)]
        diagnostics_enabled: bool,
    }

    std::fs::read_to_string(entropy_config_dir().join("app_settings.json"))
        .ok()
        .and_then(|data| serde_json::from_str::<StartupDiagnosticsSettings>(&data).ok())
        .map(|settings| settings.diagnostics_enabled)
        .unwrap_or(false)
}

pub(crate) fn active_log_path() -> std::path::PathBuf {
    diagnostics_log_dir().join(ACTIVE_LOG_FILE)
}

pub(crate) fn active_log_path_display() -> String {
    display_path(&active_log_path())
}

fn entropy_config_dir() -> std::path::PathBuf {
    // UI diagnostic captures must share the calling test's isolated storage,
    // not fall back to a global config directory during serial/parallel gates.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    if let Some(root) = crate::app::test_config_root() {
        return root.join(crate::APP_ID);
    }
    crate::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(crate::APP_ID)
}

fn diagnostics_log_dir() -> std::path::PathBuf {
    let dir = entropy_config_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn open_log_file() -> std::io::Result<std::fs::File> {
    rotate_logs_if_needed()?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(active_log_path())
}

fn rotate_logs_if_needed() -> std::io::Result<()> {
    let active = active_log_path();
    if active
        .metadata()
        .map(|metadata| metadata.len() <= MAX_LOG_BYTES)
        .unwrap_or(true)
    {
        return Ok(());
    }

    for idx in (1..=ROTATED_LOG_COUNT).rev() {
        let from = rotated_log_path(idx);
        if !from.exists() {
            continue;
        }
        if idx == ROTATED_LOG_COUNT {
            let _ = std::fs::remove_file(&from);
        } else {
            let _ = std::fs::rename(&from, rotated_log_path(idx + 1));
        }
    }

    std::fs::rename(active, rotated_log_path(1))
}

fn rotated_log_path(index: usize) -> std::path::PathBuf {
    diagnostics_log_dir().join(format!("entropy.{index}.log"))
}

fn max_level_for_target(diagnostics_enabled: bool, target: &str) -> Level {
    if !diagnostics_enabled {
        return Level::Info;
    }

    // Route just the aggregate counts to the log. An ordinary AK module
    // target may include an endpoint, a device path or a user-supplied label.
    if target == crate::device::SCAN_SUMMARY_TARGET {
        Level::Info
    } else if target == "entropy" || target.starts_with("entropy::") {
        Level::Debug
    } else {
        Level::Warn
    }
}

fn should_suppress_external_log(target: &str, message: &str) -> bool {
    target == "sctk_adwaita::buttons"
        && matches!(
            message.trim(),
            "Ignoring unknown button type:" | "No valid buttons found in configuration"
        )
}

fn display_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        let home = home.to_string_lossy();
        if let Some(rest) = raw.strip_prefix(home.as_ref()) {
            return format!("~{rest}");
        }
    }
    raw.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_logger() -> DiagnosticsLogger {
        DiagnosticsLogger {
            enabled: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            quiet: AtomicBool::new(false),
            file: Mutex::new(None),
        }
    }

    #[test]
    fn quiet_keeps_warnings_and_opted_in_file_diagnostics() {
        let logger = test_logger();
        let info = Metadata::builder().level(Level::Info)
            .target(crate::device::SCAN_SUMMARY_TARGET).build();
        assert!(logger.enabled(&info));
        logger.quiet.store(true, Ordering::Relaxed);
        assert!(!logger.enabled(&info));
        for level in [Level::Error, Level::Warn] {
            assert!(logger.to_terminal(level));
            assert!(logger.enabled(&Metadata::builder().level(level).target("app").build()));
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.log");
        assert!(logger.set_enabled_with(true, || std::fs::File::create(&path)));
        assert!(logger.enabled(&info));
        assert!(!logger.to_terminal(Level::Info));
        assert!(!logger.to_terminal(Level::Debug));
        logger.log(&Record::builder().level(Level::Info)
            .target(crate::device::SCAN_SUMMARY_TARGET)
            .args(format_args!("Found 3 Vial device(s)")).build());
        let file = std::fs::read_to_string(path).unwrap();
        assert_eq!(file.matches("Found 3 Vial device(s)").count(), 1);
    }

    #[test]
    fn failed_open_can_be_retried_without_reopening_an_active_log() {
        let logger = test_logger();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("log");
        let open = || {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
        };
        assert!(!logger.set_enabled_with(true, open));
        assert!(!logger.enabled.load(Ordering::SeqCst));
        assert!(logger.failed.load(Ordering::SeqCst));
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        assert!(logger.set_enabled_with(true, open));
        assert!(!logger.failed.load(Ordering::SeqCst));
        assert!(logger.set_enabled_with(true, || panic!("active log reopened")));
        assert!(logger.set_enabled_with(false, || panic!("disabled log opened")));
    }

    #[test]
    fn concurrent_enable_opens_only_once() {
        let logger = test_logger();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        let opens = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    assert!(logger.set_enabled_with(true, || {
                        opens.fetch_add(1, Ordering::SeqCst);
                        std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&path)
                    }))
                });
            }
        });
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        assert!(logger.enabled.load(Ordering::SeqCst));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn write_failure_disables_logger_and_allows_retry() {
        let logger = test_logger();
        assert!(logger.set_enabled_with(true, || std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")));
        logger.log(
            &Record::builder()
                .level(Level::Info)
                .target("entropy")
                .args(format_args!("test"))
                .build(),
        );
        assert!(!logger.enabled.load(Ordering::SeqCst));
        assert!(logger.failed.load(Ordering::SeqCst));
        let dir = tempfile::tempdir().unwrap();
        assert!(logger.set_enabled_with(true, || std::fs::File::create(dir.path().join("log"))));
        assert!(!logger.failed.load(Ordering::SeqCst));
    }

    #[test]
    fn panic_log_message_includes_payload_and_location() {
        let message = panic_log_message(
            "connect failed",
            Some("src/ui/device_connect_apply.rs:42:9"),
        );

        assert_eq!(
            message,
            "panic at src/ui/device_connect_apply.rs:42:9: connect failed"
        );
    }

    #[test]
    fn panic_log_message_handles_missing_location() {
        assert_eq!(
            panic_log_message("connect failed", None),
            "panic at unknown location: connect failed"
        );
    }

    #[test]
    fn suppresses_only_known_empty_wayland_decoration_warnings() {
        assert!(should_suppress_external_log(
            "sctk_adwaita::buttons",
            "Ignoring unknown button type:"
        ));
        assert!(should_suppress_external_log(
            "sctk_adwaita::buttons",
            "No valid buttons found in configuration"
        ));
        assert!(!should_suppress_external_log(
            "sctk_adwaita::buttons",
            "Ignoring unknown button type: shade"
        ));
        assert!(!should_suppress_external_log(
            "zbus::message_stream",
            "Failed to remove match rule"
        ));
    }
}
