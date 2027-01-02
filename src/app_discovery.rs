use crate::application_layouts::DetectedApplication;
#[cfg(target_os = "linux")]
mod kwin_windows;
#[cfg(target_os = "linux")]
use std::process::Command;
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use std::collections::HashSet;
#[cfg(target_os = "linux")]
use std::ffi::{CStr, CString};
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinuxForegroundBackend {
    X11,
    GnomeWayland,
    KdeWayland,
    Hyprland,
    Sway,
    UnsupportedWayland,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ForegroundState {
    Focused(DetectedApplication),
    #[cfg_attr(
        target_os = "windows",
        expect(
            dead_code,
            reason = "Shared foreground model; Windows currently reports no focused window when identity is unavailable"
        )
    )]
    UnidentifiedWindow(String),
    NoFocusedWindow,
    BackendUnavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForegroundStatus {
    pub(crate) backend: String,
    pub(crate) state: ForegroundState,
}

impl Default for ForegroundStatus {
    fn default() -> Self {
        Self {
            backend: "starting".to_owned(),
            state: ForegroundState::BackendUnavailable("Foreground monitor is starting".to_owned()),
        }
    }
}

impl ForegroundStatus {
    fn focused(&self) -> Option<&DetectedApplication> {
        match &self.state {
            ForegroundState::Focused(application) => Some(application),
            ForegroundState::UnidentifiedWindow(_)
            | ForegroundState::NoFocusedWindow
            | ForegroundState::BackendUnavailable(_) => None,
        }
    }

    fn with_focused(mut self, application: DetectedApplication) -> Self {
        self.state = ForegroundState::Focused(application);
        self
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ApplicationDiscoverySnapshot {
    pub(crate) foreground: Option<DetectedApplication>,
    pub(crate) foreground_status: ForegroundStatus,
    pub(crate) available: Vec<DetectedApplication>,
    #[cfg(target_os = "linux")]
    pub(crate) gnome_exclusion_keys: Option<Vec<String>>,
    #[cfg(target_os = "macos")]
    pub(crate) text_expander_names: Vec<String>,
}

#[derive(Default)]
struct ApplicationScan {
    available: Vec<DetectedApplication>,
    #[cfg(target_os = "linux")]
    gnome_exclusion_keys: Option<Vec<String>>,
    #[cfg(target_os = "linux")]
    scan_error: Option<&'static str>,
    #[cfg(target_os = "macos")]
    text_expander_names: Vec<String>,
}

struct DiscoveryState {
    receiver: Option<mpsc::Receiver<ApplicationScan>>,
    available: Vec<DetectedApplication>,
    #[cfg(target_os = "linux")]
    gnome_exclusion_keys: Option<Vec<String>>,
    #[cfg(target_os = "macos")]
    text_expander_names: Vec<String>,
    next_scan: Instant,
    force_refresh: bool,
}

const APPLICATION_RESCAN_INTERVAL: Duration = Duration::from_secs(1);

static DISCOVERY: OnceLock<Mutex<DiscoveryState>> = OnceLock::new();
static FOREGROUND_MONITOR: OnceLock<Mutex<ForegroundStatus>> = OnceLock::new();
static FOREGROUND_MONITOR_STARTED: OnceLock<()> = OnceLock::new();

// Subscriptions follow the native runtime, not whichever application has focus.
// Wake only the UI; profile publication still runs through the normal owner gates.
static FOREGROUND_REPAINTS: Mutex<Vec<(std::sync::Weak<()>, egui::Context)>> =
    Mutex::new(Vec::new());
pub(crate) struct ForegroundRepaintSubscription {
    keepalive: std::sync::Arc<()>,
}
impl Drop for ForegroundRepaintSubscription {
    fn drop(&mut self) {
        let identity = std::sync::Arc::downgrade(&self.keepalive);
        if let Ok(mut listeners) = FOREGROUND_REPAINTS.lock() {
            listeners.retain(|(token, _)| !token.ptr_eq(&identity));
        }
    }
}
pub(crate) fn subscribe_foreground_repaint(ctx: &egui::Context) -> ForegroundRepaintSubscription {
    let keepalive = std::sync::Arc::new(());
    FOREGROUND_REPAINTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((std::sync::Arc::downgrade(&keepalive), ctx.clone()));
    ForegroundRepaintSubscription { keepalive }
}
fn wake_foreground_runtime() {
    let contexts: Vec<_> = {
        let mut listeners = FOREGROUND_REPAINTS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        listeners.retain(|(token, _)| token.strong_count() != 0);
        listeners.iter().map(|(_, ctx)| ctx.clone()).collect()
    };
    // An egui callback may synchronously consume discovery or drop a subscription.
    // Never call it while holding either publication or listener locks.
    for ctx in contexts {
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Debug)]
pub(crate) struct MacosTextExpanderForeground {
    pub(crate) pid: u32,
    pub(crate) generation: u64,
    pub(crate) process_name: String,
    pub(crate) picker_name: Option<String>,
}

#[cfg(target_os = "macos")]
static TEXT_EXPANDER_FOREGROUND: Mutex<MacosForegroundCache> = Mutex::new(MacosForegroundCache {
    generation: 0,
    foreground: None,
    session_active: true,
});

#[cfg(target_os = "macos")]
struct MacosForegroundCache {
    generation: u64,
    foreground: Option<MacosTextExpanderForeground>,
    session_active: bool,
}

#[cfg(target_os = "macos")]
impl MacosForegroundCache {
    fn replace(&mut self, foreground: Option<MacosTextExpanderForeground>) {
        self.generation = self.generation.wrapping_add(1);
        self.foreground = foreground.filter(|_| self.session_active).map(|mut app| {
            app.generation = self.generation;
            app
        });
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn start_macos_foreground_monitor() {
    static STARTED: OnceLock<()> = OnceLock::new();
    // App initialization calls this on the main thread, before starting the tap.
    // NSWorkspace notifications are delivered by AppKit's main run loop.
    STARTED.get_or_init(|| {
        if !macos_register_foreground_observer() {
            log::warn!("Cannot register native Text Expander foreground observer");
        }
    });
}

#[cfg(target_os = "macos")]
pub(crate) fn macos_text_expander_foreground() -> Option<MacosTextExpanderForeground> {
    // Called by the event tap: never start a worker, query the OS, or wait for
    // a writer here. The snapshot stays valid until a native focus/session event,
    // so background timer throttling cannot expire an otherwise active app.
    let guard = TEXT_EXPANDER_FOREGROUND.try_lock().ok()?;
    guard.foreground.clone()
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn set_macos_text_expander_foreground_for_test(
    foreground: Option<MacosTextExpanderForeground>,
) {
    TEXT_EXPANDER_FOREGROUND.lock().unwrap().replace(foreground);
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn with_macos_foreground_lock_for_test(action: impl FnOnce()) {
    let _guard = TEXT_EXPANDER_FOREGROUND.lock().unwrap();
    action();
}

/// Only the foreground identity is needed during playback. Do not rescan
/// installed applications or expose the title to a lighting source.
pub(crate) fn lighting_foreground() -> Option<DetectedApplication> {
    #[cfg(test)]
    let status = TEST_DISCOVERY_SNAPSHOT
        .with(|slot| slot.borrow().as_ref().map(|s| s.foreground_status.clone()))
        .unwrap_or_else(foreground_monitor_snapshot);
    #[cfg(not(test))]
    let status = foreground_monitor_snapshot();
    let ForegroundState::Focused(mut app) = status.state else {
        return None;
    };
    app.window_title.clear();
    Some(app)
}

fn foreground_monitor_snapshot() -> ForegroundStatus {
    if crate::isolated_runtime() {
        return ForegroundStatus {
            backend: "isolated runtime".to_owned(),
            state: ForegroundState::BackendUnavailable(
                "Host foreground monitoring is disabled in isolated runtime".to_owned(),
            ),
        };
    }
    let state = FOREGROUND_MONITOR.get_or_init(|| Mutex::new(ForegroundStatus::default()));
    FOREGROUND_MONITOR_STARTED.get_or_init(|| {
        if let Err(error) = std::thread::Builder::new()
            .name("foreground-monitor".to_owned())
            .spawn(move || foreground_monitor_loop(state))
        {
            if let Ok(mut status) = state.lock() {
                *status = ForegroundStatus {
                    backend: "unavailable".to_owned(),
                    state: ForegroundState::BackendUnavailable(format!(
                        "Cannot start foreground monitor: {error}"
                    )),
                };
            }
        }
    });
    state
        .lock()
        .map(|status| status.clone())
        .unwrap_or_else(|_| ForegroundStatus {
            backend: "unavailable".to_owned(),
            state: ForegroundState::BackendUnavailable(
                "Foreground monitor state is poisoned".to_owned(),
            ),
        })
}

fn publish_foreground_status(state: &Mutex<ForegroundStatus>, current: ForegroundStatus) {
    let Ok(mut status) = state.lock() else {
        return;
    };
    if *status == current {
        return;
    }
    // Window titles and application identities do not belong in diagnostics.
    if status.backend != current.backend {
        log::info!(
            "Application layouts: foreground backend={}",
            current.backend
        );
    }
    *status = current;
    drop(status);
    wake_foreground_runtime();
}

#[cfg(test)]
pub(crate) fn test_publish_foreground_status(current: ForegroundStatus) {
    let state = FOREGROUND_MONITOR.get_or_init(|| Mutex::new(ForegroundStatus::default()));
    publish_foreground_status(state, current);
}

#[cfg(test)]
pub(crate) fn test_foreground_status_snapshot() -> ForegroundStatus {
    FOREGROUND_MONITOR
        .get_or_init(|| Mutex::new(ForegroundStatus::default()))
        .lock()
        .unwrap()
        .clone()
}

#[cfg(test)]
mod foreground_repaint_tests {
    use super::*;
    #[test]
    fn foreground_repaint_subscription_is_removed_on_drop() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<ForegroundRepaintSubscription>();
        let subscription = subscribe_foreground_repaint(&egui::Context::default());
        let identity = std::sync::Arc::downgrade(&subscription.keepalive);
        assert!(FOREGROUND_REPAINTS
            .lock()
            .unwrap()
            .iter()
            .any(|(token, _)| token.ptr_eq(&identity)));
        drop(subscription);
        assert!(identity.upgrade().is_none());
        assert!(!FOREGROUND_REPAINTS
            .lock()
            .unwrap()
            .iter()
            .any(|(token, _)| token.ptr_eq(&identity)));
    }
}

fn polling_foreground_monitor_loop(state: &'static Mutex<ForegroundStatus>) -> ! {
    loop {
        let current = platform_foreground_status();
        let unavailable = matches!(current.state, ForegroundState::BackendUnavailable(_));
        publish_foreground_status(state, current);
        std::thread::sleep(if unavailable {
            Duration::from_secs(1)
        } else {
            Duration::from_millis(200)
        });
    }
}

#[cfg(target_os = "linux")]
fn foreground_monitor_loop(state: &'static Mutex<ForegroundStatus>) {
    match linux_foreground_backend() {
        LinuxForegroundBackend::GnomeWayland => linux_gnome_wayland_monitor_loop(state),
        LinuxForegroundBackend::KdeWayland => linux_kde_wayland_monitor_loop(state),
        LinuxForegroundBackend::X11 => {}
        LinuxForegroundBackend::Hyprland
        | LinuxForegroundBackend::Sway
        | LinuxForegroundBackend::UnsupportedWayland
        | LinuxForegroundBackend::Unavailable => polling_foreground_monitor_loop(state),
    }

    loop {
        let Some(reader) = LinuxX11Applications::open() else {
            publish_foreground_status(
                state,
                ForegroundStatus {
                    backend: "Linux X11".to_owned(),
                    state: ForegroundState::BackendUnavailable(
                        "Cannot open the X11 display; check DISPLAY and Xauthority".to_owned(),
                    ),
                },
            );
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };

        let result = reader.monitor_foreground(|foreground| {
            publish_foreground_status(
                state,
                ForegroundStatus {
                    backend: "Linux X11 (events)".to_owned(),
                    state: foreground,
                },
            );
        });
        let error = match result {
            Ok(()) => "X11 foreground monitor stopped unexpectedly".to_owned(),
            Err(error) => error,
        };
        publish_foreground_status(
            state,
            ForegroundStatus {
                backend: "Linux X11 (events)".to_owned(),
                state: ForegroundState::BackendUnavailable(error),
            },
        );
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(not(target_os = "linux"))]
fn foreground_monitor_loop(state: &'static Mutex<ForegroundStatus>) {
    polling_foreground_monitor_loop(state);
}

#[cfg(test)]
thread_local! {
    static TEST_DISCOVERY_SNAPSHOT: std::cell::RefCell<Option<ApplicationDiscoverySnapshot>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_test_application_discovery<R>(
    snapshot: ApplicationDiscoverySnapshot,
    run: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<ApplicationDiscoverySnapshot>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_DISCOVERY_SNAPSHOT.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(TEST_DISCOVERY_SNAPSHOT.with(|slot| slot.replace(Some(snapshot))));
    run()
}

// Synthetic lifecycle ticks may inherit an explicit foreground fixture, but must
// never fall through to the real desktop when the fixture supplies none.
#[cfg(test)]
pub(crate) fn with_test_application_discovery_or_default<R>(run: impl FnOnce() -> R) -> R {
    let snapshot = TEST_DISCOVERY_SNAPSHOT.with(|slot| slot.borrow().clone().unwrap_or_default());
    with_test_application_discovery(snapshot, run)
}

pub(crate) fn application_discovery_snapshot() -> ApplicationDiscoverySnapshot {
    #[cfg(test)]
    if let Some(snapshot) = TEST_DISCOVERY_SNAPSHOT.with(|slot| slot.borrow().clone()) {
        return snapshot;
    }
    if crate::isolated_runtime() {
        return ApplicationDiscoverySnapshot::default();
    }
    let state = DISCOVERY.get_or_init(|| {
        Mutex::new(DiscoveryState {
            receiver: None,
            available: Vec::new(),
            #[cfg(target_os = "linux")]
            gnome_exclusion_keys: None,
            #[cfg(target_os = "macos")]
            text_expander_names: Vec::new(),
            next_scan: Instant::now(),
            force_refresh: false,
        })
    });
    let Ok(mut state) = state.lock() else {
        return ApplicationDiscoverySnapshot::default();
    };
    if let Some(receiver) = state.receiver.take() {
        match receiver.try_recv() {
            Ok(mut scan) => {
                scan.available.retain(platform_application_is_user_facing);
                state.available = scan.available;
                #[cfg(target_os = "linux")]
                {
                    state.gnome_exclusion_keys = scan.gnome_exclusion_keys;
                }
                #[cfg(target_os = "macos")]
                {
                    state.text_expander_names = scan.text_expander_names;
                }
                state.next_scan = Instant::now() + APPLICATION_RESCAN_INTERVAL;
            }
            Err(mpsc::TryRecvError::Empty) => state.receiver = Some(receiver),
            Err(mpsc::TryRecvError::Disconnected) => {
                state.next_scan = Instant::now() + Duration::from_secs(1);
            }
        }
    }
    if state.receiver.is_none() && (state.force_refresh || Instant::now() >= state.next_scan) {
        state.force_refresh = false;
        let (sender, receiver) = mpsc::channel();
        if std::thread::Builder::new()
            .name("application-discovery".to_owned())
            .spawn(move || {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                let scan = platform_available_apps();
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                let scan = ApplicationScan {
                    available: platform_available_apps(),
                };
                let _ = sender.send(scan);
            })
            .is_ok()
        {
            state.receiver = Some(receiver);
        } else {
            state.next_scan = Instant::now() + Duration::from_secs(1);
        }
    }
    let mut status = foreground_monitor_snapshot();
    if let Some(mut application) = status.focused().cloned() {
        enrich_application_from_platform_catalog(&mut application);
        enrich_application_from_catalog(&mut application, &state.available);
        status = status.with_focused(application.clone());
        if platform_application_is_user_facing(&application) {
            merge_applications(&mut state.available, [application]);
        }
    }
    ApplicationDiscoverySnapshot {
        foreground: status.focused().cloned(),
        foreground_status: status,
        available: state.available.clone(),
        #[cfg(target_os = "linux")]
        gnome_exclusion_keys: state.gnome_exclusion_keys.clone(),
        #[cfg(target_os = "macos")]
        text_expander_names: state.text_expander_names.clone(),
    }
}

#[cfg(target_os = "linux")]
fn enrich_application_from_platform_catalog(application: &mut DetectedApplication) {
    if let Some(catalog) = LINUX_APPLICATION_CATALOG.get() {
        enrich_application_from_catalog(application, &catalog.visible);
    }
}

#[cfg(not(target_os = "linux"))]
fn enrich_application_from_platform_catalog(_application: &mut DetectedApplication) {}

pub(crate) fn running_application_choices(
    applications: &[DetectedApplication],
) -> Vec<DetectedApplication> {
    let mut choices = Vec::<DetectedApplication>::new();
    for application in applications {
        if application.executable.trim().is_empty() {
            continue;
        }
        let mut application = application.clone();
        application.window_title.clear();
        if let Some(existing) = choices
            .iter_mut()
            .find(|existing| strict_application_identity(existing, &application))
        {
            if existing.display_name.trim().is_empty()
                || existing.display_name == existing.executable
            {
                existing.display_name = application.display_name;
            }
        } else {
            choices.push(application);
        }
    }
    choices.sort_by_cached_key(|application| {
        (
            application.display_name.to_ascii_lowercase(),
            application.executable.to_ascii_lowercase(),
        )
    });
    choices
}

// Aliases are useful for matching rules, but do not establish that two
// independently enumerated windows belong to the same executable.
fn strict_application_identity(a: &DetectedApplication, b: &DetectedApplication) -> bool {
    let executable_matches = if cfg!(target_os = "windows") {
        a.executable.eq_ignore_ascii_case(&b.executable)
    } else {
        a.executable == b.executable
    };
    if cfg!(target_os = "linux") && a.executable.starts_with('/') {
        return executable_matches && a.identities == b.identities;
    }
    executable_matches
        && crate::application_layouts::normalized_identity_values(
            a.identities.iter().map(String::as_str),
        ) == crate::application_layouts::normalized_identity_values(
            b.identities.iter().map(String::as_str),
        )
}

/// A single, explicitly requested scan; unlike the UI snapshot this starts no
/// recurring refresh or foreground monitor.
pub(crate) fn lighting_application_choices() -> Result<Vec<DetectedApplication>, &'static str> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    if crate::isolated_runtime() {
        return Err("Application discovery unavailable");
    }
    if BUSY
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("Application discovery unavailable");
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .name("mcp-app-discovery".into())
        .spawn(move || {
            struct Release;
            impl Drop for Release {
                fn drop(&mut self) {
                    BUSY.store(false, Ordering::Release);
                }
            }
            let _release = Release;
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let scan = platform_available_apps();
            #[cfg(target_os = "linux")]
            let result = match scan.scan_error {
                Some(error) => Err(error),
                None => Ok(scan.available),
            };
            #[cfg(target_os = "macos")]
            let result = Ok(scan.available);
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            let result = Ok(platform_available_apps());
            let result = result.map(|mut available: Vec<DetectedApplication>| {
                available.retain(platform_application_is_user_facing);
                running_application_choices(&available)
            });
            let _ = sender.send(result);
        })
        .is_err()
    {
        BUSY.store(false, Ordering::Release);
        return Err("Application discovery unavailable");
    }
    match receiver.recv_timeout(Duration::from_secs(3)) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => Err("Application discovery timed out"),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("Application discovery unavailable"),
    }
}

#[cfg(target_os = "linux")]
fn platform_application_is_user_facing(application: &DetectedApplication) -> bool {
    linux_application_is_user_facing_with_catalog(application, linux_application_catalog())
}

#[cfg(not(target_os = "linux"))]
fn platform_application_is_user_facing(_application: &DetectedApplication) -> bool {
    true
}

/// A presentation-only lookup: the saved GNOME key remains authoritative for
/// IBus. Prefer the same running choices as Autolayer, then installed metadata
/// for a saved exclusion whose window has closed.
#[cfg(target_os = "linux")]
pub(crate) fn gnome_exclusion_display_name<'a>(
    key: &str,
    running_choices: &'a [DetectedApplication],
) -> Option<&'a str> {
    let identity = key.strip_prefix("gnome:")?;
    application_name_for_identity(identity, running_choices).or_else(|| {
        let catalog = LINUX_APPLICATION_CATALOG.get()?;
        application_name_for_identity(identity, &catalog.visible)
    })
}

#[cfg(target_os = "linux")]
fn application_name_for_identity<'a>(
    identity: &str,
    applications: &'a [DetectedApplication],
) -> Option<&'a str> {
    let mut best_score = 0;
    let mut name = None;
    for application in applications {
        let score = crate::application_layouts::application_identity_match_score(
            [identity],
            std::iter::once(application.executable.as_str())
                .chain(application.identities.iter().map(String::as_str)),
        );
        if score > best_score {
            best_score = score;
            name = Some(application.name());
        } else if score != 0 && score == best_score && name != Some(application.name()) {
            // Ambiguous aliases should not put another application's name here.
            name = None;
        }
    }
    name
}

pub(crate) fn refresh_application_discovery() {
    if let Some(state) = DISCOVERY.get() {
        if let Ok(mut state) = state.lock() {
            state.force_refresh = true;
        }
    }
}

fn enrich_application_from_catalog(
    application: &mut DetectedApplication,
    catalog: &[DetectedApplication],
) {
    let score = |candidate: &DetectedApplication| {
        crate::application_layouts::application_identity_match_score(
            std::iter::once(application.executable.as_str())
                .chain(application.identities.iter().map(String::as_str)),
            std::iter::once(candidate.executable.as_str())
                .chain(candidate.identities.iter().map(String::as_str)),
        )
    };
    let Some(best_score) = catalog.iter().map(score).max().filter(|score| *score > 0) else {
        return;
    };
    let mut best = catalog
        .iter()
        .filter(|candidate| score(candidate) == best_score);
    let Some(best_candidate) = best.next() else {
        return;
    };
    if best.next().is_some() {
        return;
    }
    let best = best_candidate;
    // A launcher for a shared runtime may belong to a different window.
    // Keep the original class and app ID for a resolved Linux process.
    if !cfg!(target_os = "linux") || !application.executable.starts_with('/') {
        application.identities = crate::application_layouts::normalized_identity_values(
            std::iter::once(application.executable.as_str())
                .chain(application.identities.iter().map(String::as_str))
                .chain(std::iter::once(best.executable.as_str()))
                .chain(best.identities.iter().map(String::as_str)),
        );
    }
    if application.display_name.trim().is_empty()
        || application.display_name == application.executable
    {
        application.display_name = best.display_name.clone();
    }
}

fn merge_applications(
    applications: &mut Vec<DetectedApplication>,
    additional: impl IntoIterator<Item = DetectedApplication>,
) {
    for application in additional {
        if application.executable.trim().is_empty() {
            continue;
        }
        if let Some(existing) = applications.iter_mut().find(|existing| {
            strict_application_identity(existing, &application)
                && existing.window_title == application.window_title
        }) {
            if existing.display_name.is_empty() {
                existing.display_name = application.display_name;
            }
        } else {
            applications.push(application);
        }
    }
    applications.sort_by_cached_key(|application| {
        (
            application.display_name.to_ascii_lowercase(),
            application.executable.to_ascii_lowercase(),
            application.window_title.to_ascii_lowercase(),
        )
    });
    // Installed desktop catalogs can legitimately contain more than 128
    // launchers. Keep enough entries so applications late in the alphabet
    // (for example Telegram or VS Code) are not discarded before search.
    applications.truncate(512);
}

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
fn status_from_application(
    backend: impl Into<String>,
    application: Option<DetectedApplication>,
) -> ForegroundStatus {
    ForegroundStatus {
        backend: backend.into(),
        state: application
            .map(ForegroundState::Focused)
            .unwrap_or(ForegroundState::NoFocusedWindow),
    }
}

#[cfg(target_os = "linux")]
fn platform_foreground_status() -> ForegroundStatus {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase();
    match linux_foreground_backend() {
        LinuxForegroundBackend::Hyprland => linux_hyprland_status(),
        LinuxForegroundBackend::Sway => linux_sway_status(),
        LinuxForegroundBackend::GnomeWayland => linux_gnome_wayland_status(),
        // While the KWin script runs, it pushes focus changes to the monitor.
        LinuxForegroundBackend::KdeWayland
            if KWIN_FOREGROUND_SCRIPT
                .lock()
                .is_ok_and(|script| script.is_some()) =>
        {
            FOREGROUND_MONITOR
                .get()
                .and_then(|state| state.lock().ok().map(|status| status.clone()))
                .unwrap_or_default()
        }
        LinuxForegroundBackend::KdeWayland => linux_kde_wayland_status(),
        LinuxForegroundBackend::UnsupportedWayland => ForegroundStatus {
            backend: "Wayland".to_owned(),
            state: ForegroundState::BackendUnavailable(format!(
                "No foreground-window adapter is available for desktop environment '{desktop}'"
            )),
        },
        LinuxForegroundBackend::X11 => match LinuxX11Applications::open() {
            Some(reader) => ForegroundStatus {
                backend: "Linux X11".to_owned(),
                state: reader.active_status(),
            },
            None => ForegroundStatus {
                backend: "Linux X11".to_owned(),
                state: ForegroundState::BackendUnavailable(
                    "Cannot open the X11 display; check DISPLAY and Xauthority".to_owned(),
                ),
            },
        },
        LinuxForegroundBackend::Unavailable => ForegroundStatus {
            backend: "Linux".to_owned(),
            state: ForegroundState::BackendUnavailable(
                "Cannot determine the display server from XDG_SESSION_TYPE, DISPLAY or WAYLAND_DISPLAY"
                    .to_owned(),
            ),
        },
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn linux_foreground_backend() -> LinuxForegroundBackend {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| std::env::var("XDG_SESSION_DESKTOP").ok())
        .unwrap_or_default();
    linux_foreground_backend_for(
        &desktop,
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
        std::env::var_os("SWAYSOCK").is_some(),
        std::env::var_os("WAYLAND_DISPLAY").is_some(),
        std::env::var_os("DISPLAY").is_some(),
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
    )
}

#[cfg(target_os = "linux")]
fn linux_foreground_backend_for(
    desktop: &str,
    hyprland: bool,
    sway: bool,
    wayland_display: bool,
    x11_display: bool,
    session_type: Option<&str>,
) -> LinuxForegroundBackend {
    let explicit_session = session_type
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if explicit_session.is_some_and(|value| value.eq_ignore_ascii_case("x11")) {
        return LinuxForegroundBackend::X11;
    }

    let wayland = explicit_session.is_some_and(|value| value.eq_ignore_ascii_case("wayland"))
        || (explicit_session.is_none() && (wayland_display || hyprland || sway));
    if wayland {
        // Login managers and nested sessions can leave sockets or signatures
        // from the previous desktop. Never choose between two live IPC
        // servers based on the order of environment-variable checks.
        let has = |wanted: &str| {
            desktop
                .split(':')
                .any(|name| name.trim().eq_ignore_ascii_case(wanted))
        };
        let kde = has("kde") || has("plasma") || has("plasmawayland");
        let gnome = has("gnome")
            || has("ubuntu")
            || desktop.split(':').any(|name| {
                name.trim()
                    .get(..6)
                    .is_some_and(|s| s.eq_ignore_ascii_case("gnome-"))
            });
        let explicit_sway = has("sway") || has("swayfx");
        let explicit_hyprland = has("hyprland");
        if explicit_sway || explicit_hyprland {
            return match (explicit_sway, explicit_hyprland, kde || gnome) {
                (true, false, false) => LinuxForegroundBackend::Sway,
                (false, true, false) => LinuxForegroundBackend::Hyprland,
                _ => LinuxForegroundBackend::UnsupportedWayland,
            };
        }
        // Some Plasma sessions also inherit a secondary GNOME marker.
        if kde {
            return LinuxForegroundBackend::KdeWayland;
        }
        if gnome {
            return LinuxForegroundBackend::GnomeWayland;
        }
        return match (hyprland, sway) {
            (true, false) => LinuxForegroundBackend::Hyprland,
            (false, true) => LinuxForegroundBackend::Sway,
            _ => LinuxForegroundBackend::UnsupportedWayland,
        };
    }

    if x11_display {
        LinuxForegroundBackend::X11
    } else {
        LinuxForegroundBackend::Unavailable
    }
}

#[cfg(target_os = "windows")]
fn platform_foreground_status() -> ForegroundStatus {
    windows_foreground_status()
}

#[cfg(target_os = "macos")]
fn platform_foreground_status() -> ForegroundStatus {
    macos_foreground_status()
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn platform_foreground_status() -> ForegroundStatus {
    ForegroundStatus {
        backend: std::env::consts::OS.to_owned(),
        state: ForegroundState::BackendUnavailable(
            "Foreground monitoring is not implemented on this operating system".to_owned(),
        ),
    }
}

#[cfg(target_os = "linux")]
fn linux_gnome_wayland_session(desktop: &str) -> bool {
    linux_foreground_backend_for(
        desktop,
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
        std::env::var_os("SWAYSOCK").is_some(),
        std::env::var_os("WAYLAND_DISPLAY").is_some(),
        std::env::var_os("DISPLAY").is_some(),
        std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
    ) == LinuxForegroundBackend::GnomeWayland
}

#[cfg(all(test, target_os = "linux"))]
fn linux_gnome_wayland_session_for(
    desktop: &str,
    wayland_display: bool,
    session_type: Option<&str>,
) -> bool {
    linux_foreground_backend_for(
        desktop,
        false,
        false,
        wayland_display,
        !wayland_display,
        session_type,
    ) == LinuxForegroundBackend::GnomeWayland
}

#[cfg(target_os = "linux")]
pub(crate) const GNOME_FOCUS_BACKEND: &str = "GNOME Wayland / Entropy Shell";
#[cfg(target_os = "linux")]
const GNOME_EXTENSION_UUID: &str = "entropy-foreground@ergohaven.com";
#[cfg(target_os = "linux")]
const GNOME_EXTENSION_BUS: &str = "org.ergohaven.Entropy.Foreground1";
#[cfg(target_os = "linux")]
const GNOME_EXTENSION_PATH: &str = "/org/ergohaven/Entropy/Foreground1";
#[cfg(target_os = "linux")]
const GNOME_EXTENSION_INTERFACE: &str = "org.ergohaven.Entropy.Foreground1";
#[cfg(target_os = "linux")]
const GNOME_EXTENSION_PROTOCOL_VERSION: u32 = 4;
// The keyed methods extend v4 without changing the existing methods or signals.
#[cfg(target_os = "linux")]
const GNOME_EXTENSION_PACKAGE_VERSION: u32 = 5;
#[cfg(target_os = "linux")]
static GNOME_SHELL_CONNECTION: OnceLock<zbus::blocking::Connection> = OnceLock::new();

#[cfg(target_os = "linux")]
fn gnome_shell_status_from_payload(
    payload: (bool, String, String, String, u32),
) -> ForegroundStatus {
    let (focused, app_id, wm_class, title, pid) = payload;
    ForegroundStatus {
        backend: "GNOME Wayland / Entropy Shell (events)".to_owned(),
        state: if focused {
            gnome_shell_application(app_id, wm_class, title, pid)
        } else {
            ForegroundState::NoFocusedWindow
        },
    }
}

#[cfg(target_os = "linux")]
fn gnome_focus_unavailable(state: &Mutex<ForegroundStatus>) {
    publish_foreground_status(
        state,
        ForegroundStatus {
            backend: GNOME_FOCUS_BACKEND.to_owned(),
            state: ForegroundState::BackendUnavailable(
                "Install or enable the Entropy GNOME integration".to_owned(),
            ),
        },
    );
}

#[cfg(target_os = "linux")]
async fn watch_gnome_focus(
    connection: &zbus::Connection,
    state: &Mutex<ForegroundStatus>,
) -> Result<(), String> {
    use futures_lite::{future, StreamExt};
    let proxy = zbus::Proxy::new(
        connection,
        GNOME_EXTENSION_BUS,
        GNOME_EXTENSION_PATH,
        GNOME_EXTENSION_INTERFACE,
    )
    .await
    .map_err(|error| format!("Cannot connect to GNOME integration: {error}"))?;
    let bus = zbus::fdo::DBusProxy::new(connection)
        .await
        .map_err(|error| format!("Cannot open the session bus: {error}"))?;
    // Subscribe before checking ownership. Enabling or disabling the extension
    // can happen in another process and does not send a final focus signal.
    let mut owners = proxy
        .receive_owner_changed()
        .await
        .map_err(|error| format!("Cannot subscribe to GNOME availability: {error}"))?;
    loop {
        let session = async {
            if !bus
                .name_has_owner(proxy.destination().clone())
                .await
                .map_err(|error| format!("Cannot check GNOME availability: {error}"))?
            {
                gnome_focus_unavailable(state);
                return std::future::pending().await;
            }
            let protocol_version = proxy
                .call::<_, _, u32>("GetProtocolVersion", &())
                .await
                .map_err(|_| "GNOME integration must be updated".to_owned())?;
            if protocol_version != GNOME_EXTENSION_PROTOCOL_VERSION {
                return Err(format!(
                    "Unsupported GNOME integration protocol {protocol_version}"
                ));
            }
            // Subscribe before the snapshot to include changes during the call.
            let mut signals = proxy
                .receive_signal("ActiveWindowChanged")
                .await
                .map_err(|error| format!("Cannot subscribe to GNOME focus events: {error}"))?;
            let initial = proxy
                .call::<_, _, (bool, String, String, String, u32)>("GetActiveWindow", &())
                .await
                .map_err(|error| format!("Cannot read the focused GNOME window: {error}"))?;
            publish_foreground_status(state, gnome_shell_status_from_payload(initial));

            while let Some(message) = signals.next().await {
                let payload = message
                    .body()
                    .deserialize::<(bool, String, String, String, u32)>()
                    .map_err(|error| format!("Invalid GNOME focus event: {error}"))?;
                publish_foreground_status(state, gnome_shell_status_from_payload(payload));
            }
            Err("GNOME focus event stream stopped".to_owned())
        };
        let changed = async {
            owners
                .next()
                .await
                .map(|_| ())
                .ok_or_else(|| "GNOME availability stream stopped".to_owned())
        };
        // Drop the previous owner's subscription before reading the new one.
        future::or(changed, session).await?;
    }
}

#[cfg(target_os = "linux")]
fn linux_gnome_wayland_monitor_loop(state: &'static Mutex<ForegroundStatus>) -> ! {
    loop {
        let result = futures_lite::future::block_on(async {
            let connection = zbus::Connection::session()
                .await
                .map_err(|error| format!("Cannot connect to the session bus: {error}"))?;
            watch_gnome_focus(&connection, state).await
        });
        gnome_focus_unavailable(state);
        log::debug!("Application layouts: GNOME focus monitor stopped: {result:?}");
        // Only a bus or protocol failure reaches this path. Ordinary activation
        // and deactivation are driven by name changes without a retry timer.
        std::thread::sleep(Duration::from_secs(3));
    }
}

#[cfg(target_os = "linux")]
fn linux_gnome_wayland_status() -> ForegroundStatus {
    let connection = match GNOME_SHELL_CONNECTION.get() {
        Some(connection) => connection,
        None => match zbus::blocking::Connection::session() {
            Ok(connection) => GNOME_SHELL_CONNECTION.get_or_init(|| connection),
            Err(error) => {
                return ForegroundStatus {
                    backend: GNOME_FOCUS_BACKEND.to_owned(),
                    state: ForegroundState::BackendUnavailable(format!(
                        "Cannot connect to the session bus: {error}"
                    )),
                };
            }
        },
    };
    let result = zbus::blocking::Proxy::new(
        connection,
        GNOME_EXTENSION_BUS,
        GNOME_EXTENSION_PATH,
        GNOME_EXTENSION_INTERFACE,
    )
    .and_then(|proxy| {
        proxy.call::<_, _, (bool, String, String, String, u32)>("GetActiveWindow", &())
    });

    let state = match result {
        Ok(payload) => return gnome_shell_status_from_payload(payload),
        Err(error) => {
            log::debug!("Application layouts: GNOME Shell integration unavailable: {error}");
            ForegroundState::BackendUnavailable(
                "Install or enable the Entropy GNOME integration".to_owned(),
            )
        }
    };
    ForegroundStatus {
        backend: GNOME_FOCUS_BACKEND.to_owned(),
        state,
    }
}

#[cfg(target_os = "linux")]
fn gnome_shell_application(
    app_id: String,
    wm_class: String,
    title: String,
    pid: u32,
) -> ForegroundState {
    // GNOME assigns window:<number> to windows without a desktop file.
    // These are per-window handles, not reusable application identities.
    let app_id = if app_id.starts_with("window:") {
        String::new()
    } else {
        app_id
    };
    let mut application = (pid != 0)
        .then(|| linux_app_from_pid(pid, &title))
        .flatten()
        .or_else(|| {
            let executable = if app_id.trim().is_empty() {
                wm_class.trim()
            } else {
                app_id.trim()
            };
            linux_window_id(executable).then(|| DetectedApplication {
                executable: executable.to_owned(),
                identities: Vec::new(),
                display_name: if wm_class.trim().is_empty() {
                    executable.to_owned()
                } else {
                    wm_class.trim().to_owned()
                },
                window_title: title.trim().to_owned(),
            })
        });
    let Some(application) = application.as_mut() else {
        return ForegroundState::UnidentifiedWindow(title);
    };
    add_window_identities(application, [app_id.as_str(), wm_class.as_str()]);
    ForegroundState::Focused(application.clone())
}

#[cfg(target_os = "linux")]
type GnomeWindow = (String, String, String, u32);

#[cfg(target_os = "linux")]
fn linux_gnome_wayland_windows() -> Result<(Vec<GnomeWindow>, Option<Vec<String>>), &'static str> {
    let Ok(connection) = kwin_connection(
        zbus::blocking::connection::Builder::session(),
        Duration::from_secs(1),
    ) else {
        return Err("Application discovery unavailable");
    };
    let Ok(proxy) = zbus::blocking::Proxy::new(
        &connection,
        GNOME_EXTENSION_BUS,
        GNOME_EXTENSION_PATH,
        GNOME_EXTENSION_INTERFACE,
    ) else {
        return Err("Application discovery unavailable");
    };
    match proxy
        .call::<_, _, Vec<(String, String, String, u32, String)>>("GetOpenWindowsWithKeys", &())
    {
        Ok(rows) => {
            let mut keys: Vec<_> = rows
                .iter()
                .filter(|(_, _, _, pid, key)| *pid != std::process::id() && !key.is_empty())
                .map(|(_, _, _, _, key)| key.clone())
                .collect();
            keys.sort_unstable();
            keys.dedup();
            let windows = rows
                .into_iter()
                .map(|(id, class, title, pid, _)| (id, class, title, pid))
                .collect();
            Ok((windows, Some(keys)))
        }
        Err(zbus::Error::MethodError(name, _, _))
            if name.as_str() == "org.freedesktop.DBus.Error.UnknownMethod" =>
        {
            // Older integrations can still supply the Autolayer list. Do not
            // reconstruct Text Expander keys from the old payload.
            proxy
                .call("GetOpenWindows", &())
                .map(|windows| (windows, None))
                .map_err(|_| "Application discovery unavailable")
        }
        Err(_) => Err("Application discovery unavailable"),
    }
}

#[cfg(target_os = "linux")]
fn gnome_shell_applications_from_payload(
    windows: Vec<(String, String, String, u32)>,
) -> Vec<DetectedApplication> {
    windows
        .into_iter()
        .filter_map(|(app_id, wm_class, title, pid)| {
            match gnome_shell_application(app_id, wm_class, title, pid) {
                ForegroundState::Focused(application) => Some(application),
                ForegroundState::UnidentifiedWindow(_)
                | ForegroundState::NoFocusedWindow
                | ForegroundState::BackendUnavailable(_) => None,
            }
        })
        .collect()
}

#[cfg(target_os = "linux")]
pub(crate) fn gnome_shell_integration_needed() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase();
    linux_gnome_wayland_session(&desktop)
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GnomeIntegrationInstallReport {
    pub(crate) message: String,
    pub(crate) enabled: bool,
    pub(crate) active: bool,
    pub(crate) restart_required: bool,
}

#[cfg(target_os = "linux")]
pub(crate) struct GnomeIntegrationInstallTask {
    receiver: mpsc::Receiver<Result<GnomeIntegrationInstallReport, String>>,
}

#[cfg(target_os = "linux")]
impl GnomeIntegrationInstallTask {
    pub(crate) fn try_recv(
        &self,
    ) -> Result<Result<GnomeIntegrationInstallReport, String>, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn start_gnome_shell_integration_install() -> Result<GnomeIntegrationInstallTask, String>
{
    if crate::isolated_runtime() {
        return Err("GNOME integration installation is disabled in isolated runtime".to_owned());
    }
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("gnome-integration-install".to_owned())
        .spawn(move || {
            let result = install_gnome_shell_integration_detailed();
            let _ = sender.send(result);
        })
        .map_err(|error| format!("Cannot start GNOME integration installer: {error}"))?;
    Ok(GnomeIntegrationInstallTask { receiver })
}

#[cfg(all(test, not(target_os = "linux")))]
pub(crate) fn gnome_shell_integration_needed() -> bool {
    false
}

#[cfg(all(test, not(target_os = "linux")))]
#[test]
fn gnome_shell_integration_is_not_needed_outside_linux() {
    assert!(!gnome_shell_integration_needed());
}

/// A control request runs on the existing MCP worker. Never expose the
/// foreground identity, extension paths, settings output or desktop errors.
#[cfg(all(feature = "mcp", target_os = "linux"))]
pub(crate) fn gnome_focus_for_mcp(install: bool) -> Result<Option<(bool, bool)>, String> {
    if crate::isolated_runtime() || !gnome_shell_integration_needed() {
        return Ok(None);
    }
    if install {
        let report = install_gnome_shell_integration_detailed().map_err(|error| {
            if error == GNOME_FILES_CONFLICT || error == GNOME_EXTENSIONS_DISABLED {
                error
            } else {
                "Could not enable window detection. Check GNOME Extensions.".to_string()
            }
        })?;
        Ok(Some((report.enabled, report.active)))
    } else {
        let enabled = gnome_extension_is_enabled()
            .map_err(|_| "Cannot read GNOME extension settings".to_string())?;
        Ok(Some((enabled, gnome_extension_protocol_available())))
    }
}

#[cfg(target_os = "linux")]
fn install_gnome_shell_integration_detailed() -> Result<GnomeIntegrationInstallReport, String> {
    // A login cannot override this switch. Leave the user's shell settings and
    // extension directory untouched when the session disallows user extensions.
    if !gnome_user_extensions_allowed()? {
        return Err(GNOME_EXTENSIONS_DISABLED.to_owned());
    }
    let shell_version = Command::new("gnome-shell")
        .arg("--version")
        .output()
        .map_err(|error| format!("Cannot query GNOME Shell version: {error}"))?;
    if !shell_version.status.success() {
        return Err("Cannot query GNOME Shell version".to_owned());
    }
    let version_text = String::from_utf8_lossy(&shell_version.stdout);
    let major = version_text
        .split_whitespace()
        .find_map(|part| part.split('.').next()?.parse::<u32>().ok())
        .ok_or_else(|| format!("Cannot parse GNOME Shell version: {version_text}"))?;
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or_else(|| "HOME and XDG_DATA_HOME are unavailable".to_owned())?;
    let directory = data_home
        .join("gnome-shell/extensions")
        .join(GNOME_EXTENSION_UUID);
    prepare_gnome_integration_files(&directory, major)?;

    let enabled_by_command = Command::new("gnome-extensions")
        .args(["enable", GNOME_EXTENSION_UUID])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if !enabled_by_command {
        enable_gnome_extension_after_login()?;
    }
    let enabled = gnome_extension_is_enabled()?;
    if !enabled {
        return Err(
            "GNOME integration was installed but is not present in enabled-extensions".to_owned(),
        );
    }
    let active = gnome_extension_protocol_available();
    let restart_required = !active;
    let message = if active {
        "GNOME integration installed, enabled, and running".to_owned()
    } else {
        "GNOME integration installed and enabled; sign out of your desktop session and sign back in once"
            .to_owned()
    };
    Ok(GnomeIntegrationInstallReport {
        message,
        enabled,
        active,
        restart_required,
    })
}

#[cfg(target_os = "linux")]
fn gnome_extension_metadata(major: u32) -> serde_json::Value {
    serde_json::json!({
        "uuid": GNOME_EXTENSION_UUID,
        "name": "Entropy application focus",
        "description": "Reports the focused GNOME window to Entropy without accessibility access",
        "version": GNOME_EXTENSION_PACKAGE_VERSION,
        "shell-version": [major.to_string()]
    })
}

#[cfg(target_os = "linux")]
pub(crate) const GNOME_FILES_CONFLICT: &str =
    "A different GNOME extension is already installed. Check it in Extensions.";

#[cfg(target_os = "linux")]
fn prepare_gnome_integration_files(directory: &Path, major: u32) -> Result<(), String> {
    use std::fs;
    use std::io::ErrorKind;

    let entry = if major >= 45 {
        include_str!("../assets/gnome-shell-extension/extension-modern.js")
    } else {
        include_str!("../assets/gnome-shell-extension/extension-legacy.js")
    };
    let key = include_str!("../assets/gnome-shell-extension/application-key.js");
    let script = format!("{entry}\n{key}");
    let metadata = serde_json::to_vec_pretty(&gnome_extension_metadata(major))
        .map_err(|error| format!("Cannot build GNOME integration metadata: {error}"))?;
    let files = [
        ("extension.js", script.as_bytes()),
        ("metadata.json", metadata.as_slice()),
    ];
    let io = |error| format!("Could not prepare the GNOME extension: {error}");

    // Entropy and AK Configurator share this UUID. Never disable a working
    // extension or overwrite another installation, including a symlink.
    match fs::symlink_metadata(directory) {
        Ok(info) if !info.is_dir() => return Err(GNOME_FILES_CONFLICT.to_string()),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let parent = directory
                .parent()
                .ok_or("Missing GNOME extensions directory")?;
            fs::create_dir_all(parent).map_err(io)?;
            let stage = tempfile::tempdir_in(parent).map_err(io)?;
            for (file, contents) in files {
                fs::write(stage.path().join(file), contents).map_err(io)?;
            }
            // Publish the two complete files together. A concurrent non-empty
            // installation causes rename to fail without replacing its files.
            fs::rename(stage.path(), directory).map_err(io)?;
        }
        Err(error) => return Err(io(error)),
    }
    // Only migrate metadata emitted by this package for an older Shell.
    // The program must still match exactly, including the legacy/modern split.
    let script_path = directory.join("extension.js");
    let metadata_path = directory.join("metadata.json");
    let matches_file = |path: &Path, expected: &[u8]| {
        fs::symlink_metadata(path)
            .is_ok_and(|info| info.is_file() && info.len() == expected.len() as u64)
            && fs::read(path).is_ok_and(|bytes| bytes == expected)
    };
    if !matches_file(&script_path, script.as_bytes()) {
        return Err(GNOME_FILES_CONFLICT.into());
    }
    if matches_file(&metadata_path, &metadata) {
        return Ok(());
    }
    if !fs::symlink_metadata(&metadata_path).is_ok_and(|info| info.is_file() && info.len() <= 4096)
    {
        return Err(GNOME_FILES_CONFLICT.into());
    }
    let previous = fs::read(&metadata_path).map_err(io)?;
    let older = serde_json::from_slice::<serde_json::Value>(&previous)
        .ok()
        .and_then(|object| object["shell-version"][0].as_str()?.parse::<u32>().ok())
        .filter(|&version| version > 0 && version < major && (version >= 45) == (major >= 45))
        .ok_or(GNOME_FILES_CONFLICT)?;
    if serde_json::to_vec_pretty(&gnome_extension_metadata(older))
        .ok()
        .as_deref()
        != Some(previous.as_slice())
    {
        return Err(GNOME_FILES_CONFLICT.into());
    }
    let mut staged = tempfile::NamedTempFile::new_in(directory).map_err(io)?;
    std::io::Write::write_all(&mut staged, &metadata).map_err(io)?;
    staged.as_file().sync_all().map_err(io)?;
    if !matches_file(&script_path, script.as_bytes()) || !matches_file(&metadata_path, &previous) {
        return Err(GNOME_FILES_CONFLICT.into());
    }
    staged
        .persist(&metadata_path)
        .map_err(|error| io(error.error))?;
    if !matches_file(&script_path, script.as_bytes()) || !matches_file(&metadata_path, &metadata) {
        return Err(GNOME_FILES_CONFLICT.into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn with_gnome_integration_enabled(current: &str) -> Result<Option<String>, String> {
    // Preserve the serialized GVariant values. Rebuilding the list with a
    // partial quote parser can discard unrelated extensions.
    let raw = current.trim();
    let values = raw
        .strip_prefix("@as ")
        .unwrap_or(raw)
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .ok_or("Cannot read enabled GNOME extensions")?
        .trim();
    if parse_gsettings_string_array(raw)
        .iter()
        .any(|id| id == GNOME_EXTENSION_UUID)
    {
        return Ok(None);
    }
    let comma = if values.is_empty() { "" } else { ", " };
    Ok(Some(format!("[{values}{comma}'{GNOME_EXTENSION_UUID}']")))
}

#[cfg(target_os = "linux")]
pub(crate) const GNOME_EXTENSIONS_DISABLED: &str =
    "User extensions are turned off. Check GNOME Extensions.";

#[cfg(target_os = "linux")]
fn gnome_shell_setting(key: &str) -> Result<String, String> {
    let output = Command::new("gsettings")
        .args(["get", "org.gnome.shell", key])
        .output()
        .map_err(|_| "Cannot read GNOME extension settings")?;
    if !output.status.success() {
        return Err("Cannot read GNOME extension settings".into());
    }
    String::from_utf8(output.stdout).map_err(|_| "Invalid GNOME extension settings".into())
}

#[cfg(target_os = "linux")]
fn gnome_user_extensions_allowed() -> Result<bool, String> {
    match gnome_shell_setting("disable-user-extensions")?.trim() {
        "true" => Ok(false),
        "false" => Ok(true),
        _ => Err("Invalid GNOME extension switch".into()),
    }
}

#[cfg(target_os = "linux")]
fn gnome_extension_is_enabled() -> Result<bool, String> {
    let listed = |key| -> Result<bool, String> {
        Ok(parse_gsettings_string_array(&gnome_shell_setting(key)?)
            .iter()
            .any(|id| id == GNOME_EXTENSION_UUID))
    };
    Ok(gnome_user_extensions_allowed()?
        && listed("enabled-extensions")?
        && !listed("disabled-extensions")?)
}

#[cfg(target_os = "linux")]
fn gnome_extension_protocol_available() -> bool {
    let Ok(connection) = zbus::blocking::Connection::session() else {
        return false;
    };
    let Ok(proxy) = zbus::blocking::Proxy::new(
        &connection,
        GNOME_EXTENSION_BUS,
        GNOME_EXTENSION_PATH,
        GNOME_EXTENSION_INTERFACE,
    ) else {
        return false;
    };
    proxy
        .call::<_, _, u32>("GetProtocolVersion", &())
        .is_ok_and(|version| version == GNOME_EXTENSION_PROTOCOL_VERSION)
        && proxy
            .call::<_, _, String>("GetActiveApplicationKey", &())
            .is_ok()
}

#[cfg(target_os = "linux")]
fn enable_gnome_extension_after_login() -> Result<(), String> {
    let current = gnome_shell_setting("enabled-extensions")?;
    let Some(value) = with_gnome_integration_enabled(&current)? else {
        return Ok(());
    };
    let status = Command::new("gsettings")
        .args([
            "set",
            "org.gnome.shell",
            "enabled-extensions",
            value.as_str(),
        ])
        .status()
        .map_err(|error| format!("Cannot enable GNOME integration: {error}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "Cannot enable GNOME integration".to_owned())
}

#[cfg(target_os = "linux")]
fn parse_gsettings_string_array(value: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    for character in value.chars() {
        if escaped {
            current.push(character);
            escaped = false;
        } else if quote.is_some() && character == '\\' {
            escaped = true;
        } else if quote == Some(character) {
            values.push(std::mem::take(&mut current));
            quote = None;
        } else if quote.is_some() {
            current.push(character);
        } else if matches!(character, '\'' | '"') {
            quote = Some(character);
        }
    }
    values
}

#[cfg(target_os = "linux")]
fn platform_available_apps() -> ApplicationScan {
    // Only applications with visible windows belong in the picker. The
    // installed desktop catalog is kept as metadata so runtime process IDs
    // still receive friendly names and stable identities without exposing
    // control panels and helper launchers to the user.
    let mut applications = Vec::new();
    let mut gnome_exclusion_keys = None;
    let mut scan_error = None;
    // Each window-list tool only answers inside its own session. Running the
    // others on every scan just spawns processes that fail.
    let backend = linux_foreground_backend();
    match backend {
        LinuxForegroundBackend::GnomeWayland => match linux_gnome_wayland_windows() {
            Ok((windows, keys)) => {
                gnome_exclusion_keys = keys;
                merge_applications(
                    &mut applications,
                    gnome_shell_applications_from_payload(windows),
                );
            }
            Err(error) => scan_error = Some(error),
        },
        LinuxForegroundBackend::Hyprland => match command_stdout("hyprctl", &["-j", "clients"]) {
            Ok(output) => match parse_hyprland_clients(&output) {
                Ok(windows) => merge_applications(&mut applications, windows),
                Err(error) => scan_error = Some(error),
            },
            Err(error) => scan_error = Some(error),
        },
        LinuxForegroundBackend::Sway => {
            match command_stdout("swaymsg", &["-t", "get_tree", "-r"]) {
                Ok(output) => match parse_sway_apps(&output) {
                    Ok(windows) => merge_applications(&mut applications, windows),
                    Err(error) => scan_error = Some(error),
                },
                Err(error) => scan_error = Some(error),
            }
        }
        LinuxForegroundBackend::X11 => match command_stdout("wmctrl", &["-lp"]) {
            Ok(output) => merge_applications(&mut applications, parse_wmctrl_apps(&output)),
            Err(error) => scan_error = Some(error),
        },
        LinuxForegroundBackend::KdeWayland => match kwin_windows::scan() {
            Ok(output) => merge_applications(&mut applications, output),
            Err(error) => scan_error = Some(error),
        },
        LinuxForegroundBackend::UnsupportedWayland | LinuxForegroundBackend::Unavailable => {
            scan_error = Some("Application discovery unavailable");
        }
    }
    // Xlib is a complete fallback on X11, including when wmctrl is absent.
    // On Wayland retain XWayland windows as well as native clients.
    if let Some(reader) = LinuxX11Applications::open() {
        let windows = reader.applications();
        if backend == LinuxForegroundBackend::X11 {
            scan_error = None;
        }
        merge_x11_windows(
            &mut applications,
            windows,
            backend == LinuxForegroundBackend::X11,
        );
    }
    let catalog = linux_installed_apps();
    for application in &mut applications {
        enrich_application_from_catalog(application, &catalog);
    }
    ApplicationScan {
        available: applications,
        gnome_exclusion_keys,
        scan_error,
    }
}

#[cfg(target_os = "linux")]
fn merge_x11_windows(
    primary: &mut Vec<DetectedApplication>,
    mut windows: Vec<DetectedApplication>,
    native_x11: bool,
) {
    if native_x11 {
        // wmctrl -lp has no WM_CLASS. Prefer the Xlib record.
        primary.retain(|entry| {
            !windows
                .iter()
                .any(|window| window.executable == entry.executable)
        });
    } else {
        // Prefer the same identity the compositor reports on focus. An
        // XWayland client is also visible to Xlib, sometimes without a PID
        // or with only a subset of the compositor's identifiers.
        windows.retain(|window| {
            let class = &window.display_name;
            !primary.iter().any(|entry| {
                strict_application_identity(entry, window)
                    || (!class.is_empty()
                        && (entry.executable == *class
                            || ((entry.executable == window.executable
                                || window.executable == *class)
                                && entry.identities.contains(class))))
            })
        });
    }
    merge_applications(primary, windows);
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LinuxApplicationCatalog {
    visible: Vec<DetectedApplication>,
    hidden: Vec<DetectedApplication>,
}

#[cfg(target_os = "linux")]
static LINUX_APPLICATION_CATALOG: OnceLock<LinuxApplicationCatalog> = OnceLock::new();

#[cfg(target_os = "linux")]
fn linux_application_catalog() -> &'static LinuxApplicationCatalog {
    LINUX_APPLICATION_CATALOG.get_or_init(scan_linux_desktop_entries)
}

#[cfg(target_os = "linux")]
fn linux_installed_apps() -> Vec<DetectedApplication> {
    linux_application_catalog().visible.clone()
}

#[cfg(target_os = "linux")]
fn linux_application_is_user_facing_with_catalog(
    application: &DetectedApplication,
    catalog: &LinuxApplicationCatalog,
) -> bool {
    let matches = |candidate: &DetectedApplication| {
        let running = application.executable.as_str();
        let launcher = candidate.executable.as_str();
        // Exec= often uses a bare command while /proc supplies an absolute
        // path. Never reduce two different installation paths to basenames.
        running == launcher
            || (!launcher.contains('/')
                && running.starts_with('/')
                && running.rsplit('/').next() == Some(launcher))
            || (!running.contains('/')
                && launcher.starts_with('/')
                && launcher.rsplit('/').next() == Some(running))
    };

    // A visible launcher wins over a hidden helper entry from the same package.
    // Unknown applications remain visible so portable binaries and AppImages
    // with a real window are not accidentally discarded.
    catalog.visible.iter().any(matches) || !catalog.hidden.iter().any(matches)
}

#[cfg(target_os = "linux")]
fn scan_linux_desktop_entries() -> LinuxApplicationCatalog {
    let mut data_roots = Vec::<PathBuf>::new();
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        data_roots.push(PathBuf::from(data_home));
    } else if let Some(home) = std::env::var_os("HOME") {
        data_roots.push(PathBuf::from(home).join(".local/share"));
    }
    let system_roots =
        std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    data_roots.extend(std::env::split_paths(&system_roots));

    let mut catalog = LinuxApplicationCatalog::default();
    for root in data_roots {
        collect_desktop_entries(&root.join("applications"), 0, &mut catalog);
    }
    let mut visible = Vec::new();
    merge_applications(&mut visible, catalog.visible);
    let mut hidden = Vec::new();
    merge_applications(&mut hidden, catalog.hidden);
    LinuxApplicationCatalog { visible, hidden }
}

#[cfg(target_os = "linux")]
fn collect_desktop_entries(directory: &Path, depth: usize, catalog: &mut LinuxApplicationCatalog) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_desktop_entries(&path, depth + 1, catalog);
        } else if path.extension().and_then(|value| value.to_str()) == Some("desktop") {
            if let Ok(contents) = std::fs::read_to_string(&path) {
                let desktop_id = path.file_stem().and_then(|value| value.to_str());
                if let Some((application, visible)) =
                    parse_desktop_entry_metadata_with_id(&contents, desktop_id)
                {
                    if visible {
                        catalog.visible.push(application);
                    } else {
                        catalog.hidden.push(application);
                    }
                }
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
fn parse_desktop_entry(contents: &str) -> Option<DetectedApplication> {
    parse_desktop_entry_with_id(contents, None)
}

#[cfg(all(test, target_os = "linux"))]
fn parse_desktop_entry_with_id(
    contents: &str,
    desktop_id: Option<&str>,
) -> Option<DetectedApplication> {
    parse_desktop_entry_metadata_with_id(contents, desktop_id)
        .and_then(|(application, visible)| visible.then_some(application))
}

#[cfg(target_os = "linux")]
fn parse_desktop_entry_metadata_with_id(
    contents: &str,
    desktop_id: Option<&str>,
) -> Option<(DetectedApplication, bool)> {
    let mut in_desktop_entry = false;
    let mut name = String::new();
    let mut executable = String::new();
    let mut try_exec = String::new();
    let mut startup_class = String::new();
    let mut application_type = String::new();
    let mut hidden = false;
    let mut no_display = false;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if in_desktop_entry {
                break;
            }
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Name" => name = value.to_owned(),
            "Exec" => executable = desktop_exec_executable(value).unwrap_or_default(),
            "TryExec" => try_exec = desktop_exec_executable(value).unwrap_or_default(),
            "StartupWMClass" => startup_class = value.to_owned(),
            "Type" => application_type = value.to_owned(),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if application_type != "Application" || name.trim().is_empty() {
        return None;
    }
    let primary_executable = [
        executable.as_str(),
        try_exec.as_str(),
        startup_class.as_str(),
    ]
    .into_iter()
    .find(|value| !value.trim().is_empty())?
    .to_owned();
    let identities = crate::application_layouts::normalized_identity_values(
        [
            Some(primary_executable.as_str()),
            Some(executable.as_str()),
            Some(try_exec.as_str()),
            Some(startup_class.as_str()),
            desktop_id,
        ]
        .into_iter()
        .flatten()
        .filter(|value| !value.trim().is_empty()),
    );
    Some((
        DetectedApplication {
            executable: primary_executable,
            identities,
            display_name: name,
            window_title: String::new(),
        },
        !hidden && !no_display,
    ))
}

#[cfg(target_os = "linux")]
fn desktop_exec_executable(command: &str) -> Option<String> {
    let tokens = split_desktop_exec(command);
    let mut index = 0usize;
    if tokens.first().is_some_and(|token| {
        Path::new(token)
            .file_name()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value == "env")
    }) {
        index += 1;
        while tokens.get(index).is_some_and(|token| {
            token.starts_with('-')
                || token
                    .split_once('=')
                    .is_some_and(|(name, _)| !name.is_empty())
        }) {
            index += 1;
        }
    }
    let command = tokens.get(index)?.trim();
    let command_name = Path::new(command)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(command);
    if command_name == "flatpak" && tokens.get(index + 1).is_some_and(|value| value == "run") {
        return tokens[index + 2..]
            .iter()
            .find(|value| !value.starts_with('-') && !value.starts_with('%'))
            .cloned();
    }
    if command_name == "snap" && tokens.get(index + 1).is_some_and(|value| value == "run") {
        return tokens.get(index + 2).cloned();
    }
    (!command_name.is_empty() && !command_name.starts_with('%')).then(|| command_name.to_owned())
}

#[cfg(target_os = "linux")]
fn split_desktop_exec(command: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quote = None;
    let mut escaped = false;
    for character in command.chars() {
        if escaped {
            token.push(character);
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if let Some(expected) = quote {
            if character == expected {
                quote = None;
            } else {
                token.push(character);
            }
            continue;
        }
        if character == '\'' || character == '"' {
            quote = Some(character);
        } else if character.is_whitespace() {
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
        } else {
            token.push(character);
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

#[cfg(target_os = "linux")]
struct LinuxX11Applications {
    xlib: x11_dl::xlib::Xlib,
    display: *mut x11_dl::xlib::Display,
}

#[cfg(target_os = "linux")]
const LINUX_X11_USER_WINDOW_TYPES: &[&str] = &[
    "_NET_WM_WINDOW_TYPE_NORMAL",
    "_NET_WM_WINDOW_TYPE_DIALOG",
    "_NET_WM_WINDOW_TYPE_UTILITY",
];

#[cfg(target_os = "linux")]
static LINUX_X11_DISCOVERY_DISPLAYS: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();

#[cfg(target_os = "linux")]
fn linux_x11_discovery_displays() -> &'static Mutex<HashSet<usize>> {
    LINUX_X11_DISCOVERY_DISPLAYS.get_or_init(|| {
        // Window ids may become stale between reading _NET_CLIENT_LIST and
        // querying their properties. Handle errors only for our private Xlib
        // connection; winit retains normal handling for its own connection.
        winit::platform::x11::register_xlib_error_hook(Box::new(|display, _error| {
            LINUX_X11_DISCOVERY_DISPLAYS
                .get()
                .and_then(|displays| displays.lock().ok())
                .is_some_and(|displays| displays.contains(&(display as usize)))
        }));
        Mutex::new(HashSet::new())
    })
}

#[cfg(target_os = "linux")]
impl LinuxX11Applications {
    fn open() -> Option<Self> {
        unsafe {
            let xlib = x11_dl::xlib::Xlib::open().ok()?;
            let tracked_displays = linux_x11_discovery_displays();
            let display = (xlib.XOpenDisplay)(std::ptr::null());
            if display.is_null() {
                return None;
            }
            tracked_displays.lock().ok()?.insert(display as usize);
            Some(Self { xlib, display })
        }
    }

    fn atom(&self, name: &str) -> Option<x11_dl::xlib::Atom> {
        let name = CString::new(name).ok()?;
        let atom = unsafe { (self.xlib.XInternAtom)(self.display, name.as_ptr(), 1) };
        (atom != 0).then_some(atom)
    }

    fn property_u32(&self, window: x11_dl::xlib::Window, name: &str) -> Vec<u32> {
        let Some(property) = self.atom(name) else {
            return Vec::new();
        };
        unsafe {
            let mut actual_type = 0;
            let mut actual_format = 0;
            let mut item_count = 0;
            let mut bytes_after = 0;
            let mut data = std::ptr::null_mut();
            let status = (self.xlib.XGetWindowProperty)(
                self.display,
                window,
                property,
                0,
                4096,
                x11_dl::xlib::False,
                x11_dl::xlib::AnyPropertyType as x11_dl::xlib::Atom,
                &mut actual_type,
                &mut actual_format,
                &mut item_count,
                &mut bytes_after,
                &mut data,
            );
            if status != 0 || data.is_null() || actual_format != 32 {
                if !data.is_null() {
                    (self.xlib.XFree)(data.cast());
                }
                return Vec::new();
            }
            let values = std::slice::from_raw_parts(
                data.cast::<std::os::raw::c_ulong>(),
                item_count as usize,
            )
            .iter()
            .map(|value| *value as u32)
            .collect();
            (self.xlib.XFree)(data.cast());
            values
        }
    }

    fn property_text(&self, window: x11_dl::xlib::Window, name: &str) -> Option<String> {
        let property = self.atom(name)?;
        unsafe {
            let mut actual_type = 0;
            let mut actual_format = 0;
            let mut item_count = 0;
            let mut bytes_after = 0;
            let mut data = std::ptr::null_mut();
            let status = (self.xlib.XGetWindowProperty)(
                self.display,
                window,
                property,
                0,
                4096,
                x11_dl::xlib::False,
                x11_dl::xlib::AnyPropertyType as x11_dl::xlib::Atom,
                &mut actual_type,
                &mut actual_format,
                &mut item_count,
                &mut bytes_after,
                &mut data,
            );
            if status != 0 || data.is_null() || actual_format != 8 {
                if !data.is_null() {
                    (self.xlib.XFree)(data.cast());
                }
                return None;
            }
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), item_count as usize);
            let value = String::from_utf8_lossy(bytes)
                .trim_matches('\0')
                .trim()
                .to_owned();
            (self.xlib.XFree)(data.cast());
            (!value.is_empty()).then_some(value)
        }
    }

    fn window_classes(&self, window: x11_dl::xlib::Window) -> Vec<String> {
        unsafe {
            let mut hint: x11_dl::xlib::XClassHint = std::mem::zeroed();
            if (self.xlib.XGetClassHint)(self.display, window, &mut hint) == 0 {
                return Vec::new();
            }
            let class = if hint.res_class.is_null() {
                String::new()
            } else {
                CStr::from_ptr(hint.res_class)
                    .to_string_lossy()
                    .into_owned()
            };
            let name = if hint.res_name.is_null() {
                String::new()
            } else {
                CStr::from_ptr(hint.res_name).to_string_lossy().into_owned()
            };
            if !hint.res_class.is_null() {
                (self.xlib.XFree)(hint.res_class.cast());
            }
            if !hint.res_name.is_null() {
                (self.xlib.XFree)(hint.res_name.cast());
            }
            [class, name]
                .into_iter()
                .filter(|value| !value.trim().is_empty())
                .collect()
        }
    }

    fn window_is_viewable(&self, window: x11_dl::xlib::Window) -> bool {
        if window == 0 {
            return false;
        }
        unsafe {
            let mut attributes: x11_dl::xlib::XWindowAttributes = std::mem::zeroed();
            (self.xlib.XGetWindowAttributes)(self.display, window, &mut attributes) != 0
                && attributes.map_state == x11_dl::xlib::IsViewable
        }
    }

    fn window_is_user_facing(&self, window: x11_dl::xlib::Window) -> bool {
        let window_types = self.property_u32(window, "_NET_WM_WINDOW_TYPE");
        if window_types.is_empty() {
            // Older applications may not publish EWMH type metadata. They are
            // still valid ICCCM clients, so keep them instead of hiding them.
            return true;
        }
        LINUX_X11_USER_WINDOW_TYPES
            .iter()
            .filter_map(|name| self.atom(name))
            .any(|allowed| window_types.contains(&(allowed as u32)))
    }

    fn child_windows(&self, window: x11_dl::xlib::Window) -> Vec<x11_dl::xlib::Window> {
        unsafe {
            let mut returned_root = 0;
            let mut parent = 0;
            let mut children = std::ptr::null_mut();
            let mut child_count = 0;
            let status = (self.xlib.XQueryTree)(
                self.display,
                window,
                &mut returned_root,
                &mut parent,
                &mut children,
                &mut child_count,
            );
            if status == 0 || children.is_null() {
                if !children.is_null() {
                    (self.xlib.XFree)(children.cast());
                }
                return Vec::new();
            }
            let result = std::slice::from_raw_parts(children, child_count as usize).to_vec();
            (self.xlib.XFree)(children.cast());
            result
        }
    }

    fn is_icccm_client(&self, window: x11_dl::xlib::Window) -> bool {
        !self.property_u32(window, "WM_STATE").is_empty()
    }

    fn client_descendant(
        &self,
        window: x11_dl::xlib::Window,
        depth: usize,
    ) -> Option<x11_dl::xlib::Window> {
        if self.is_icccm_client(window) {
            return Some(window);
        }
        if depth == 0 {
            return None;
        }
        self.child_windows(window)
            .into_iter()
            .find_map(|child| self.client_descendant(child, depth - 1))
    }

    fn client_window_for_focus(&self, mut window: x11_dl::xlib::Window) -> x11_dl::xlib::Window {
        let root = unsafe { (self.xlib.XDefaultRootWindow)(self.display) };
        if window == 0 || window == root {
            return window;
        }
        if let Some(client) = self.client_descendant(window, 4) {
            return client;
        }
        let fallback = window;
        loop {
            if self.is_icccm_client(window) {
                return window;
            }
            unsafe {
                let mut returned_root = 0;
                let mut parent = 0;
                let mut children = std::ptr::null_mut();
                let mut child_count = 0;
                let status = (self.xlib.XQueryTree)(
                    self.display,
                    window,
                    &mut returned_root,
                    &mut parent,
                    &mut children,
                    &mut child_count,
                );
                if !children.is_null() {
                    (self.xlib.XFree)(children.cast());
                }
                if status == 0 || parent == 0 || parent == root {
                    return fallback;
                }
                window = parent;
            }
        }
    }

    fn active_window(&self) -> Option<x11_dl::xlib::Window> {
        let root = unsafe { (self.xlib.XDefaultRootWindow)(self.display) };
        if let Some(window) = self
            .property_u32(root, "_NET_ACTIVE_WINDOW")
            .first()
            .copied()
            .map(x11_dl::xlib::Window::from)
            .filter(|window| *window != 0 && self.window_is_viewable(*window))
        {
            return Some(window);
        }

        unsafe {
            let mut focused = 0;
            let mut revert_to = 0;
            (self.xlib.XGetInputFocus)(self.display, &mut focused, &mut revert_to);
            if focused == 0
                || focused == root
                || focused == x11_dl::xlib::PointerRoot as x11_dl::xlib::Window
            {
                return None;
            }
            let focused = self.client_window_for_focus(focused);
            self.window_is_viewable(focused).then_some(focused)
        }
    }

    fn application_for_window(&self, window: x11_dl::xlib::Window) -> Option<DetectedApplication> {
        if window == 0 || !self.window_is_user_facing(window) {
            return None;
        }
        let title = self
            .property_text(window, "_NET_WM_NAME")
            .or_else(|| self.property_text(window, "WM_NAME"))
            .unwrap_or_default();
        let process = self
            .property_u32(window, "_NET_WM_PID")
            .first()
            .copied()
            .and_then(|pid| linux_app_from_pid(pid, &title));
        x11_application(process, &self.window_classes(window), title)
    }

    fn active_status(&self) -> ForegroundState {
        let Some(window) = self.active_window() else {
            return ForegroundState::NoFocusedWindow;
        };
        if let Some(application) = self.application_for_window(window) {
            return ForegroundState::Focused(application);
        }
        let title = self
            .property_text(window, "_NET_WM_NAME")
            .or_else(|| self.property_text(window, "WM_NAME"))
            .unwrap_or_default();
        ForegroundState::UnidentifiedWindow(title)
    }

    fn subscribe_foreground_events(&self) -> Result<(), String> {
        let root = unsafe { (self.xlib.XDefaultRootWindow)(self.display) };
        if root == 0 {
            return Err("X11 did not provide a root window".to_owned());
        }

        unsafe {
            // _NET_ACTIVE_WINDOW is a property of the root window. The event
            // mask belongs only to this private X11 connection and does not
            // modify winit's connection or the window manager's subscriptions.
            (self.xlib.XSelectInput)(
                self.display,
                root,
                x11_dl::xlib::PropertyChangeMask | x11_dl::xlib::FocusChangeMask,
            );
            (self.xlib.XSync)(self.display, x11_dl::xlib::False);
        }
        Ok(())
    }

    fn wait_for_foreground_event(&self, timeout_ms: i32) -> Result<bool, String> {
        let connection = unsafe { (self.xlib.XConnectionNumber)(self.display) };
        if connection < 0 {
            return Err("X11 did not provide a connection descriptor".to_owned());
        }
        if unsafe { (self.xlib.XPending)(self.display) } == 0 {
            let mut descriptor = libc::pollfd {
                fd: connection,
                events: libc::POLLIN,
                revents: 0,
            };
            let result = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
            if result < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::Interrupted {
                    return Ok(false);
                }
                return Err(format!("X11 event wait failed: {error}"));
            }
            if descriptor.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                return Err(format!(
                    "X11 connection closed (poll flags: 0x{:x})",
                    descriptor.revents
                ));
            }
            if result == 0 {
                return Ok(false);
            }
        }

        let mut received_event = false;
        unsafe {
            while (self.xlib.XPending)(self.display) > 0 {
                let mut event: x11_dl::xlib::XEvent = std::mem::zeroed();
                (self.xlib.XNextEvent)(self.display, &mut event);
                received_event = true;
            }
        }
        Ok(received_event)
    }

    fn monitor_foreground(&self, mut publish: impl FnMut(ForegroundState)) -> Result<(), String> {
        self.subscribe_foreground_events()?;
        publish(self.active_status());
        loop {
            // Non-EWMH window managers may not update _NET_ACTIVE_WINDOW.
            // A one-second timeout validates XGetInputFocus as a compatibility
            // fallback; normal GNOME X11 switches arrive as root events.
            let _received_event = self.wait_for_foreground_event(1_000)?;
            publish(self.active_status());
        }
    }

    fn applications(&self) -> Vec<DetectedApplication> {
        let root = unsafe { (self.xlib.XDefaultRootWindow)(self.display) };
        let windows = {
            let stacking = self.property_u32(root, "_NET_CLIENT_LIST_STACKING");
            if stacking.is_empty() {
                self.property_u32(root, "_NET_CLIENT_LIST")
            } else {
                stacking
            }
        };
        windows
            .into_iter()
            .filter(|window| *window != 0)
            .filter_map(|window| self.application_for_window(window.into()))
            .collect()
    }
}

#[cfg(target_os = "linux")]
impl Drop for LinuxX11Applications {
    fn drop(&mut self) {
        unsafe {
            (self.xlib.XCloseDisplay)(self.display);
        }
        if let Ok(mut displays) = linux_x11_discovery_displays().lock() {
            displays.remove(&(self.display as usize));
        }
    }
}

#[cfg(target_os = "linux")]
const KDOTOOL_FOREGROUND_BACKEND: &str = "KDE Wayland / KWin";
#[cfg(target_os = "linux")]
const KWIN_FOREGROUND_BACKEND: &str = "KDE Wayland / KWin (events)";
#[cfg(target_os = "linux")]
const KWIN_FOREGROUND_SCRIPT_PREFIX: &str = "entropy-kwin-foreground-";
#[cfg(target_os = "linux")]
const KWIN_FOREGROUND_PATH: &str = "/org/ergohaven/Entropy/KWinForeground1";
#[cfg(target_os = "linux")]
const KWIN_FOREGROUND_INTERFACE: &str = "org.ergohaven.Entropy.KWinForeground1";
#[cfg(target_os = "linux")]
const KWIN_FIRST_EVENT_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(target_os = "linux")]
const KWIN_SCRIPT_CHECK_INTERVAL: Duration = Duration::from_secs(10);
#[cfg(target_os = "linux")]
const KWIN_RECONNECT_DELAY: Duration = Duration::from_secs(10);
// kdotool gives KWin as long for the same scripting calls.
#[cfg(target_os = "linux")]
const KWIN_CALL_TIMEOUT: Duration = Duration::from_secs(5);
// Set while the script runs. Application exit unloads the script through this
// proxy, on the monitor's own connection.
#[cfg(target_os = "linux")]
static KWIN_FOREGROUND_SCRIPT: Mutex<Option<zbus::blocking::Proxy<'static>>> = Mutex::new(None);

#[cfg(target_os = "linux")]
fn linux_kde_wayland_status() -> ForegroundStatus {
    match kdotool::get_active_window_info() {
        Ok(info) => kwin_window_status(
            KDOTOOL_FOREGROUND_BACKEND,
            &info.title,
            &info.class_name,
            info.pid,
        ),
        Err(error) => ForegroundStatus {
            backend: KDOTOOL_FOREGROUND_BACKEND.to_owned(),
            state: ForegroundState::BackendUnavailable(error.to_string()),
        },
    }
}

#[cfg(target_os = "linux")]
fn kwin_window_status(backend: &str, title: &str, class: &str, pid: u32) -> ForegroundStatus {
    let title = title.trim().to_owned();
    let class = class.trim().to_owned();
    let application = linux_app_from_pid(pid, title.clone()).or_else(|| {
        linux_window_id(&class).then(|| DetectedApplication {
            executable: class.clone(),
            identities: vec![class.clone()],
            display_name: class.clone(),
            window_title: title.clone(),
        })
    });
    let Some(mut application) = application else {
        return ForegroundStatus {
            backend: backend.to_owned(),
            state: ForegroundState::UnidentifiedWindow(title),
        };
    };
    if !class.is_empty() {
        add_window_identities(&mut application, [class.as_str()]);
    }
    ForegroundStatus {
        backend: backend.to_owned(),
        state: ForegroundState::Focused(application),
    }
}

#[cfg(target_os = "linux")]
struct KwinForegroundReceiver {
    events: mpsc::Sender<String>,
    kwin: zbus::names::OwnedUniqueName,
}

#[cfg(target_os = "linux")]
#[zbus::interface(name = "org.ergohaven.Entropy.KWinForeground1")]
impl KwinForegroundReceiver {
    fn active_window(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        payload: String,
    ) -> zbus::fdo::Result<()> {
        // Any client on the session bus can call this method.
        if header.sender().map(|sender| sender.as_str()) != Some(self.kwin.as_str()) {
            return Err(zbus::fdo::Error::AccessDenied(
                "Only KWin reports the focused window".to_owned(),
            ));
        }
        let _ = self.events.send(payload);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct KwinActiveWindow {
    caption: String,
    resource_class: String,
    pid: u32,
}

#[cfg(target_os = "linux")]
fn kwin_status_from_payload(payload: &str) -> Result<ForegroundStatus, String> {
    let invalid = |error: serde_json::Error| format!("Invalid KWin focus event: {error}");
    // KWin can hand the JSON text over as an escaped string literal.
    let value = match serde_json::from_str::<serde_json::Value>(payload).map_err(invalid)? {
        serde_json::Value::String(inner) => serde_json::from_str(&inner).map_err(invalid)?,
        value => value,
    };
    Ok(
        match serde_json::from_value::<Option<KwinActiveWindow>>(value).map_err(invalid)? {
            Some(window) => kwin_window_status(
                KWIN_FOREGROUND_BACKEND,
                &window.caption,
                &window.resource_class,
                window.pid,
            ),
            None => ForegroundStatus {
                backend: KWIN_FOREGROUND_BACKEND.to_owned(),
                state: ForegroundState::NoFocusedWindow,
            },
        },
    )
}

#[cfg(target_os = "linux")]
fn kwin_foreground_script_source(bus_name: &str) -> String {
    include_str!("../assets/kwin-script/foreground.js").replace("@ENTROPY_BUS_NAME@", bus_name)
}

#[cfg(target_os = "linux")]
fn kwin_scripting_proxy(
    connection: &zbus::blocking::Connection,
) -> zbus::Result<zbus::blocking::Proxy<'static>> {
    zbus::blocking::Proxy::new(
        connection,
        "org.kde.KWin",
        "/Scripting",
        "org.kde.kwin.Scripting",
    )
}

/// Builds a connection whose method calls give up after `timeout`. zbus
/// applies no reply timeout of its own, so a KWin that is stalled but still
/// connected would hold the monitor and its kdotool fallback for good.
#[cfg(target_os = "linux")]
fn kwin_connection(
    builder: zbus::Result<zbus::blocking::connection::Builder<'_>>,
    timeout: Duration,
) -> zbus::Result<zbus::blocking::Connection> {
    builder?.method_timeout(timeout).build()
}

// Nothing waits for the answer: unloading is best effort, and application
// exit must not depend on KWin replying.
#[cfg(target_os = "linux")]
fn unload_kwin_script(scripting: &zbus::blocking::Proxy<'_>, script: &str) {
    let _ = scripting.call_noreply("unloadScript", &(script,));
}

#[cfg(target_os = "linux")]
fn kwin_foreground_script_name(pid: u32) -> String {
    format!("{KWIN_FOREGROUND_SCRIPT_PREFIX}{pid}")
}

#[cfg(target_os = "linux")]
fn kwin_foreground_script_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

// KWin cannot list loaded scripts by name, so every loaded script keeps its
// source file in the runtime directory until it is unloaded. A file whose
// process is gone belongs to a script that a crashed Entropy left running;
// the file of this process belongs to its own previous attempt.
#[cfg(target_os = "linux")]
fn stale_kwin_foreground_scripts(dir: &Path, own_pid: u32) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry
                .file_name()
                .to_str()?
                .strip_prefix(KWIN_FOREGROUND_SCRIPT_PREFIX)?
                .strip_suffix(".js")?
                .parse::<u32>()
                .ok()?;
            (pid == own_pid || !Path::new("/proc").join(pid.to_string()).exists())
                .then(|| kwin_foreground_script_name(pid))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn write_kwin_foreground_script(path: &Path, bus_name: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(kwin_foreground_script_source(bus_name).as_bytes()))
        .map_err(|error| format!("Cannot write the KWin foreground script: {error}"))
}

// Plasma 6 pushes focus changes through a KWin script. Plasma 5, and any
// session where that script cannot be started, keeps polling kdotool.
#[cfg(target_os = "linux")]
fn linux_kde_wayland_monitor_loop(state: &'static Mutex<ForegroundStatus>) -> ! {
    let reason = run_kwin_foreground_events(
        std::env::var("KDE_SESSION_VERSION").ok().as_deref(),
        || KwinForegroundMonitor::start(state),
        |monitor| monitor.run(state),
        |duration| {
            let deadline = Instant::now() + duration;
            while Instant::now() < deadline {
                publish_foreground_status(state, linux_kde_wayland_status());
                std::thread::sleep(Duration::from_millis(200));
            }
        },
    );
    log::info!("Application layouts: {reason}; polling kdotool instead");
    polling_foreground_monitor_loop(state)
}

/// Runs KWin focus events for as long as they can be started and returns the
/// reason once they cannot. KWin drops scripts when it restarts, so a script
/// that stops after it ran is covered by kdotool for a while, then reloaded.
#[cfg(target_os = "linux")]
fn run_kwin_foreground_events<M>(
    session_version: Option<&str>,
    mut start: impl FnMut() -> Result<M, String>,
    mut run: impl FnMut(M) -> String,
    mut poll_kdotool: impl FnMut(Duration),
) -> String {
    if session_version != Some("6") {
        return "KWin focus events require KDE Plasma 6".to_owned();
    }
    loop {
        let monitor = match start() {
            Ok(monitor) => monitor,
            Err(error) => return error,
        };
        let error = run(monitor);
        log::debug!("Application layouts: {error}; polling kdotool for {KWIN_RECONNECT_DELAY:?}");
        poll_kdotool(KWIN_RECONNECT_DELAY);
    }
}

// The script calls this process back on every focus or title change, so the
// thread sleeps until something happens. Loading a script per query made KWin
// compile JavaScript and the bus set up two connections five times a second.
#[cfg(target_os = "linux")]
struct KwinForegroundMonitor {
    scripting: zbus::blocking::Proxy<'static>,
    script: String,
    path: PathBuf,
    received: mpsc::Receiver<String>,
}

#[cfg(target_os = "linux")]
impl KwinForegroundMonitor {
    fn start(state: &'static Mutex<ForegroundStatus>) -> Result<Self, String> {
        let connection = kwin_connection(
            zbus::blocking::connection::Builder::session(),
            KWIN_CALL_TIMEOUT,
        )
        .map_err(|error| format!("Cannot connect to the session bus: {error}"))?;
        let bus_name = connection
            .unique_name()
            .map(|name| name.to_string())
            .ok_or_else(|| "The session bus did not assign a connection name".to_owned())?;
        // The name is pasted into JavaScript source.
        if !bus_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b":._-".contains(&byte))
        {
            return Err(format!("Unexpected session bus name {bus_name:?}"));
        }
        let kwin = zbus::blocking::Proxy::new(
            &connection,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )
        .and_then(|bus| bus.call("GetNameOwner", &("org.kde.KWin",)))
        .map_err(|error| format!("KWin is not on the session bus: {error}"))?;
        let (events, received) = mpsc::channel();
        connection
            .object_server()
            .at(
                KWIN_FOREGROUND_PATH,
                KwinForegroundReceiver { events, kwin },
            )
            .map_err(|error| format!("Cannot serve the KWin focus receiver: {error}"))?;
        let scripting = kwin_scripting_proxy(&connection)
            .map_err(|error| format!("Cannot reach KWin scripting: {error}"))?;
        let dir = kwin_foreground_script_dir();
        for script in stale_kwin_foreground_scripts(&dir, std::process::id()) {
            unload_kwin_script(&scripting, &script);
            let _ = std::fs::remove_file(dir.join(format!("{script}.js")));
        }

        let script = kwin_foreground_script_name(std::process::id());
        let path = dir.join(format!("{script}.js"));
        write_kwin_foreground_script(&path, &bus_name)?;
        // From here on, dropping the monitor unloads the script and removes its file.
        let monitor = Self {
            scripting,
            script,
            path,
            received,
        };
        let id = monitor
            .scripting
            .call::<_, _, i32>(
                "loadScript",
                &(&*monitor.path.to_string_lossy(), &monitor.script),
            )
            .map_err(|error| format!("KWin cannot load the foreground script: {error}"))?;
        if id < 0 {
            return Err("KWin refused the Entropy foreground script".to_owned());
        }
        if let Ok(mut loaded) = KWIN_FOREGROUND_SCRIPT.lock() {
            *loaded = Some(monitor.scripting.clone());
        }
        zbus::blocking::Proxy::new(
            &connection,
            "org.kde.KWin",
            format!("/Scripting/Script{id}"),
            "org.kde.kwin.Script",
        )
        .and_then(|script| script.call::<_, _, ()>("run", &()))
        .map_err(|error| format!("KWin cannot run the foreground script: {error}"))?;
        let payload = monitor
            .received
            .recv_timeout(KWIN_FIRST_EVENT_TIMEOUT)
            .map_err(|_| "KWin did not report the focused window".to_owned())?;
        publish_foreground_status(state, kwin_status_from_payload(&payload)?);
        Ok(monitor)
    }

    fn run(self, state: &'static Mutex<ForegroundStatus>) -> String {
        loop {
            match self.received.recv_timeout(KWIN_SCRIPT_CHECK_INTERVAL) {
                Ok(payload) => match kwin_status_from_payload(&payload) {
                    Ok(status) => publish_foreground_status(state, status),
                    Err(error) => log::warn!("Application layouts: {error}"),
                },
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(reason) = self.lost_script() {
                        return reason;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return "The KWin focus receiver stopped".to_owned();
                }
            }
        }
    }

    // A KWin that no longer answers counts as one that dropped the script.
    fn lost_script(&self) -> Option<String> {
        match self
            .scripting
            .call::<_, _, bool>("isScriptLoaded", &(&self.script,))
        {
            Ok(true) => None,
            Ok(false) => Some("KWin unloaded the Entropy foreground script".to_owned()),
            Err(error) => Some(format!("Cannot reach KWin scripting: {error}")),
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for KwinForegroundMonitor {
    fn drop(&mut self) {
        if let Ok(mut loaded) = KWIN_FOREGROUND_SCRIPT.lock() {
            *loaded = None;
        }
        unload_kwin_script(&self.scripting, &self.script);
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn unload_kwin_foreground_script() {
    let Some(scripting) = KWIN_FOREGROUND_SCRIPT
        .lock()
        .ok()
        .and_then(|mut loaded| loaded.take())
    else {
        return;
    };
    let script = kwin_foreground_script_name(std::process::id());
    unload_kwin_script(&scripting, &script);
    let _ = std::fs::remove_file(kwin_foreground_script_dir().join(format!("{script}.js")));
}

#[cfg(target_os = "linux")]
fn linux_hyprland_status() -> ForegroundStatus {
    let backend = "Hyprland IPC";
    let output = match command_stdout("hyprctl", &["-j", "activewindow"]) {
        Ok(output) => output,
        Err(reason) => {
            return ForegroundStatus {
                backend: backend.to_owned(),
                state: ForegroundState::BackendUnavailable(reason.to_owned()),
            };
        }
    };
    let value = match serde_json::from_str::<serde_json::Value>(&output) {
        Ok(value) => value,
        Err(error) => {
            return ForegroundStatus {
                backend: backend.to_owned(),
                state: ForegroundState::BackendUnavailable(format!(
                    "hyprctl returned invalid JSON: {error}"
                )),
            };
        }
    };
    let state = if value.as_object().is_some_and(serde_json::Map::is_empty) {
        ForegroundState::NoFocusedWindow
    } else if let Some(application) = parse_hyprland_window(&value) {
        ForegroundState::Focused(application)
    } else {
        ForegroundState::UnidentifiedWindow(
            value
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        )
    };
    ForegroundStatus {
        backend: backend.to_owned(),
        state,
    }
}

#[cfg(target_os = "linux")]
fn linux_sway_status() -> ForegroundStatus {
    let backend = "Sway IPC";
    let output = match command_stdout("swaymsg", &["-t", "get_tree", "-r"]) {
        Ok(output) => output,
        Err(reason) => {
            return ForegroundStatus {
                backend: backend.to_owned(),
                state: ForegroundState::BackendUnavailable(reason.to_owned()),
            };
        }
    };
    let value = match serde_json::from_str::<serde_json::Value>(&output) {
        Ok(value) => value,
        Err(error) => {
            return ForegroundStatus {
                backend: backend.to_owned(),
                state: ForegroundState::BackendUnavailable(format!(
                    "swaymsg returned invalid JSON: {error}"
                )),
            };
        }
    };
    let state = find_focused_sway_node(&value)
        .and_then(parse_sway_node)
        .map(ForegroundState::Focused)
        .unwrap_or(ForegroundState::NoFocusedWindow);
    ForegroundStatus {
        backend: backend.to_owned(),
        state,
    }
}

/// Preserve process-independent identifiers verbatim for a shared runtime.
/// Launcher matching can derive aliases later, but it cannot reconstruct a
/// compositor ID once its punctuation or non-ASCII characters have been lost.
#[cfg(target_os = "linux")]
fn add_window_identities<'a>(
    app: &mut DetectedApplication,
    ids: impl IntoIterator<Item = &'a str>,
) {
    app.identities.extend(
        ids.into_iter()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    );
    if app.executable.starts_with('/') {
        app.identities.sort();
        app.identities.dedup();
    } else {
        app.identities = crate::application_layouts::normalized_identity_values(
            std::iter::once(app.executable.as_str())
                .chain(app.identities.iter().map(String::as_str)),
        );
    }
}

#[cfg(target_os = "linux")]
fn linux_window_id(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('/') && !id.chars().any(char::is_control)
}

#[cfg(target_os = "linux")]
fn x11_application(
    process: Option<DetectedApplication>,
    classes: &[String],
    title: String,
) -> Option<DetectedApplication> {
    // WM_CLASS supplies a class and an instance name. Sway, KWin and
    // Hyprland identify this window by class. The instance can vary per
    // launch, so use it only if the class is absent.
    let class = classes
        .iter()
        .map(|value| value.trim())
        .find(|s| !s.is_empty());
    let mut application = process.or_else(|| {
        Some(DetectedApplication {
            executable: class.filter(|id| linux_window_id(id))?.to_owned(),
            window_title: title,
            ..Default::default()
        })
    })?;
    if let Some(class) = class {
        application.display_name = class.to_owned();
        add_window_identities(&mut application, [class]);
    }
    Some(application)
}

#[cfg(target_os = "linux")]
fn linux_app_from_pid(pid: u32, title: impl Into<String>) -> Option<DetectedApplication> {
    // Only the kernel link can establish an executable path. In particular
    // argv[0], comm and compositor window labels may name a different file.
    // Fall back to the window ID at the call site when the link is unavailable.
    let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let executable = path.to_str()?.to_owned();
    if !path.is_absolute() {
        return None;
    }
    let name = Path::new(&executable)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&executable)
        .to_owned();
    (!executable.is_empty()).then(|| DetectedApplication {
        display_name: name.clone(),
        identities: vec![name],
        executable,
        window_title: title.into().trim().to_owned(),
    })
}

#[cfg(target_os = "linux")]
fn parse_hyprland_window(value: &serde_json::Value) -> Option<DetectedApplication> {
    let title = value
        .get("title")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if let Some(mut application) = value
        .get("pid")
        .and_then(serde_json::Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok())
        .and_then(|pid| linux_app_from_pid(pid, title))
    {
        if let Some(class) = value.get("class").and_then(serde_json::Value::as_str) {
            add_window_identities(&mut application, [class]);
        }
        return Some(application);
    }
    let executable = value
        .get("class")
        .and_then(serde_json::Value::as_str)?
        .trim();
    linux_window_id(executable).then(|| DetectedApplication {
        executable: executable.to_owned(),
        identities: vec![executable.to_owned()],
        display_name: executable.to_owned(),
        window_title: title.trim().to_owned(),
    })
}

#[cfg(target_os = "linux")]
fn parse_hyprland_clients(output: &str) -> Result<Vec<DetectedApplication>, &'static str> {
    let value: serde_json::Value =
        serde_json::from_str(output).map_err(|_| "Invalid Hyprland application list")?;
    let clients = value
        .as_array()
        .ok_or("Invalid Hyprland application list")?;
    if clients.iter().any(|client| {
        !client.is_object()
            || !client
                .get("class")
                .is_some_and(serde_json::Value::is_string)
            || !client.get("pid").is_some_and(serde_json::Value::is_u64)
    }) {
        return Err("Invalid Hyprland application list");
    }
    Ok(clients.iter().filter_map(parse_hyprland_window).collect())
}

#[cfg(target_os = "linux")]
fn find_focused_sway_node(value: &serde_json::Value) -> Option<&serde_json::Value> {
    if value
        .get("focused")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
    {
        return Some(value);
    }
    ["nodes", "floating_nodes"]
        .into_iter()
        .filter_map(|key| value.get(key).and_then(serde_json::Value::as_array))
        .flat_map(|nodes| nodes.iter())
        .find_map(find_focused_sway_node)
}

#[cfg(target_os = "linux")]
fn parse_sway_node(value: &serde_json::Value) -> Option<DetectedApplication> {
    let title = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let app_id = [
        value.get("app_id"),
        value.pointer("/window_properties/class"),
        value.pointer("/window_properties/instance"),
    ]
    .into_iter()
    .flatten()
    .filter_map(serde_json::Value::as_str)
    .map(str::trim)
    .find(|id| !id.is_empty());
    if let Some(mut application) = value
        .get("pid")
        .and_then(serde_json::Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok())
        .and_then(|pid| linux_app_from_pid(pid, title))
    {
        if let Some(app_id) = app_id {
            add_window_identities(&mut application, [app_id]);
        }
        return Some(application);
    }
    let executable = app_id.filter(|id| linux_window_id(id))?;
    Some(DetectedApplication {
        executable: executable.to_owned(),
        identities: vec![executable.to_owned()],
        display_name: executable.to_owned(),
        window_title: title.trim().to_owned(),
    })
}

#[cfg(target_os = "linux")]
fn collect_sway_apps(value: &serde_json::Value, applications: &mut Vec<DetectedApplication>) {
    if let Some(application) = parse_sway_node(value) {
        applications.push(application);
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(nodes) = value.get(key).and_then(serde_json::Value::as_array) {
            for node in nodes {
                collect_sway_apps(node, applications);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn parse_sway_apps(output: &str) -> Result<Vec<DetectedApplication>, &'static str> {
    fn valid_tree(value: &serde_json::Value) -> bool {
        let Some(object) = value.as_object() else {
            return false;
        };
        let nullable_string = |value: &serde_json::Value| value.is_null() || value.is_string();
        if !["name", "app_id"]
            .into_iter()
            .all(|key| object.get(key).is_none_or(nullable_string))
            || !object.get("type").is_none_or(serde_json::Value::is_string)
            || !object.get("pid").is_none_or(|pid| {
                pid.is_null() || pid.as_u64().is_some_and(|pid| u32::try_from(pid).is_ok())
            })
            || !object.get("window_properties").is_none_or(|properties| {
                properties.is_null()
                    || properties.as_object().is_some_and(|fields| {
                        fields.get("class").is_none_or(nullable_string)
                            && fields.get("instance").is_none_or(nullable_string)
                    })
            })
        {
            return false;
        }
        let has_identifier =
            |v: &serde_json::Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
        // A container always has nodes, even if it is currently empty.
        // Window-only replies may omit them and identify a client directly.
        if !object.contains_key("nodes")
            && !object.get("app_id").is_some_and(has_identifier)
            && !value
                .pointer("/window_properties/class")
                .is_some_and(has_identifier)
            && !value
                .pointer("/window_properties/instance")
                .is_some_and(has_identifier)
            && !object
                .get("pid")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|pid| pid != 0)
        {
            return false;
        }
        ["nodes", "floating_nodes"].into_iter().all(|key| {
            object.get(key).is_none_or(|nodes| {
                nodes
                    .as_array()
                    .is_some_and(|nodes| nodes.iter().all(valid_tree))
            })
        })
    }
    let value: serde_json::Value =
        serde_json::from_str(output).map_err(|_| "Invalid Sway application tree")?;
    if !value.get("nodes").is_some_and(serde_json::Value::is_array) || !valid_tree(&value) {
        return Err("Invalid Sway application tree");
    }
    let mut applications = Vec::new();
    collect_sway_apps(&value, &mut applications);
    Ok(applications)
}

#[cfg(target_os = "linux")]
fn parse_wmctrl_apps(output: &str) -> Vec<DetectedApplication> {
    parse_wmctrl_apps_with(output, linux_app_from_pid)
}

#[cfg(target_os = "linux")]
fn parse_wmctrl_apps_with(
    output: &str,
    resolve: impl Fn(u32, String) -> Option<DetectedApplication>,
) -> Vec<DetectedApplication> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let _window = fields.next()?;
            let _desktop = fields.next()?;
            let pid = fields.next()?.parse::<u32>().ok()?;
            let _host = fields.next()?;
            let title = fields.collect::<Vec<_>>().join(" ");
            resolve(pid, title)
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn windows_foreground_status() -> ForegroundStatus {
    let Some(candidate) = crate::smart_input::native_foreground_app_candidate() else {
        return ForegroundStatus {
            backend: "Windows Win32".to_owned(),
            state: ForegroundState::NoFocusedWindow,
        };
    };
    let executable = candidate.exe;
    ForegroundStatus {
        backend: "Windows Win32".to_owned(),
        state: ForegroundState::Focused(DetectedApplication {
            display_name: executable.clone(),
            identities: vec![executable.clone()],
            executable,
            window_title: candidate.title,
        }),
    }
}

#[cfg(target_os = "windows")]
fn platform_available_apps() -> Vec<DetectedApplication> {
    crate::smart_input::native_open_window_app_candidates()
        .into_iter()
        .map(|candidate| DetectedApplication {
            display_name: candidate.exe.clone(),
            identities: vec![candidate.exe.clone()],
            executable: candidate.exe,
            window_title: candidate.title,
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn macos_ns_string(value: *mut objc::runtime::Object) -> Option<String> {
    use objc::{msg_send, sel, sel_impl};

    if value.is_null() {
        return None;
    }
    unsafe {
        let utf8: *const std::os::raw::c_char = msg_send![value, UTF8String];
        if utf8.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr(utf8)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

#[cfg(target_os = "macos")]
fn macos_app_is_pickable(activation_policy: isize, include_accessory: bool) -> bool {
    activation_policy == 0 || (include_accessory && activation_policy == 1)
}

#[cfg(target_os = "macos")]
fn macos_detected_application(
    application: *mut objc::runtime::Object,
    include_accessory: bool,
) -> Option<DetectedApplication> {
    use objc::{msg_send, sel, sel_impl};

    unsafe {
        if application.is_null() {
            return None;
        }
        // Layouts only use regular GUI apps. Text expansion also offers
        // accessory/menu-bar apps, but never prohibited/background processes.
        let activation_policy: isize = msg_send![application, activationPolicy];
        if !macos_app_is_pickable(activation_policy, include_accessory) {
            return None;
        }
        let name: *mut objc::runtime::Object = msg_send![application, localizedName];
        let bundle: *mut objc::runtime::Object = msg_send![application, bundleIdentifier];
        let url: *mut objc::runtime::Object = msg_send![application, executableURL];
        let path: *mut objc::runtime::Object = if url.is_null() {
            std::ptr::null_mut()
        } else {
            msg_send![url, path]
        };
        let display_name = macos_ns_string(name).unwrap_or_default();
        let bundle_id = macos_ns_string(bundle).unwrap_or_default();
        let executable_path = macos_ns_string(path).unwrap_or_default();
        let executable = if !bundle_id.is_empty() {
            bundle_id.clone()
        } else if !executable_path.is_empty() {
            executable_path.clone()
        } else {
            display_name.clone()
        };
        (!executable.is_empty()).then(|| DetectedApplication {
            executable: executable.clone(),
            identities: crate::application_layouts::normalized_identity_values(
                [
                    executable.as_str(),
                    bundle_id.as_str(),
                    executable_path.as_str(),
                    display_name.as_str(),
                ]
                .into_iter()
                .filter(|value| !value.is_empty()),
            ),
            display_name,
            window_title: String::new(),
        })
    }
}

#[cfg(target_os = "macos")]
fn macos_foreground_status() -> ForegroundStatus {
    use objc::{msg_send, sel, sel_impl};

    unsafe {
        let Some(pool_class) = objc::runtime::Class::get("NSAutoreleasePool") else {
            return ForegroundStatus {
                backend: "macOS NSWorkspace".to_owned(),
                state: ForegroundState::BackendUnavailable(
                    "NSAutoreleasePool is unavailable".to_owned(),
                ),
            };
        };
        let pool: *mut objc::runtime::Object = msg_send![pool_class, new];
        let result = (|| {
            let workspace_class = objc::runtime::Class::get("NSWorkspace")?;
            let workspace: *mut objc::runtime::Object = msg_send![workspace_class, sharedWorkspace];
            if workspace.is_null() {
                return None;
            }
            let application: *mut objc::runtime::Object =
                msg_send![workspace, frontmostApplication];
            if application.is_null() {
                return None;
            }
            macos_detected_application(application, false)
        })();
        if !pool.is_null() {
            let _: () = msg_send![pool, drain];
        }
        status_from_application("macOS NSWorkspace", result)
    }
}

#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSWorkspaceApplicationKey: *mut objc::runtime::Object;
    static NSWorkspaceDidActivateApplicationNotification: *mut objc::runtime::Object;
    static NSWorkspaceDidDeactivateApplicationNotification: *mut objc::runtime::Object;
    static NSWorkspaceDidTerminateApplicationNotification: *mut objc::runtime::Object;
    static NSWorkspaceSessionDidResignActiveNotification: *mut objc::runtime::Object;
    static NSWorkspaceSessionDidBecomeActiveNotification: *mut objc::runtime::Object;
}

#[cfg(target_os = "macos")]
fn macos_publish_foreground(application: *mut objc::runtime::Object) {
    use objc::{msg_send, sel, sel_impl};

    // Clear first: a key arriving during native identity lookup fails closed.
    if let Ok(mut cache) = TEXT_EXPANDER_FOREGROUND.lock() {
        cache.replace(None);
    }
    let foreground = unsafe {
        if application.is_null() {
            None
        } else {
            let terminated: objc::runtime::BOOL = msg_send![application, isTerminated];
            if terminated != objc::runtime::NO {
                None
            } else {
                let pid: i32 = msg_send![application, processIdentifier];
                let name: *mut objc::runtime::Object = msg_send![application, localizedName];
                macos_text_expander_identity(pid, macos_process_name(pid), macos_ns_string(name))
            }
        }
    };
    let recent = if let Ok(mut cache) = TEXT_EXPANDER_FOREGROUND.lock() {
        cache.replace(foreground);
        cache
            .foreground
            .as_ref()
            .filter(|app| app.pid != std::process::id())
            .map(|app| {
                crate::smart_input::TextExpanderAppCandidate {
                    exe: app.process_name.clone(),
                    // The macOS blacklist doesn't use window titles.
                    title: String::new(),
                }
            })
    } else {
        None
    };
    if let Some(recent) = recent {
        crate::smart_input::remember_foreground_app(recent);
    }
}

#[cfg(target_os = "macos")]
unsafe fn macos_notification_application(
    notification: *mut objc::runtime::Object,
) -> *mut objc::runtime::Object {
    use objc::{msg_send, sel, sel_impl};
    if notification.is_null() {
        return std::ptr::null_mut();
    }
    let info: *mut objc::runtime::Object = msg_send![notification, userInfo];
    if info.is_null() {
        return std::ptr::null_mut();
    }
    msg_send![info, objectForKey: NSWorkspaceApplicationKey]
}

#[cfg(target_os = "macos")]
extern "C" fn macos_app_activated(
    _observer: &objc::runtime::Object,
    _selector: objc::runtime::Sel,
    notification: *mut objc::runtime::Object,
) {
    macos_publish_foreground(unsafe { macos_notification_application(notification) });
}

#[cfg(target_os = "macos")]
extern "C" fn macos_app_deactivated(
    _observer: &objc::runtime::Object,
    _selector: objc::runtime::Sel,
    notification: *mut objc::runtime::Object,
) {
    use objc::{msg_send, sel, sel_impl};
    let application = unsafe { macos_notification_application(notification) };
    let pid: i32 = if application.is_null() {
        0
    } else {
        unsafe { msg_send![application, processIdentifier] }
    };
    if let Ok(mut cache) = TEXT_EXPANDER_FOREGROUND.lock() {
        // A late deactivation/termination of a different app must not clear
        // the app that has already become active.
        if pid <= 0
            || cache
                .foreground
                .as_ref()
                .is_some_and(|app| app.pid == pid as u32)
        {
            cache.replace(None);
        }
    }
}

#[cfg(target_os = "macos")]
extern "C" fn macos_session_changed(
    _observer: &objc::runtime::Object,
    _selector: objc::runtime::Sel,
    notification: *mut objc::runtime::Object,
) {
    use objc::{msg_send, sel, sel_impl};
    let active = unsafe {
        let name: *mut objc::runtime::Object = msg_send![notification, name];
        let active: objc::runtime::BOOL =
            msg_send![name, isEqual: NSWorkspaceSessionDidBecomeActiveNotification];
        active != objc::runtime::NO
    };
    if let Ok(mut cache) = TEXT_EXPANDER_FOREGROUND.lock() {
        cache.session_active = active;
        cache.replace(None);
    }
    if active {
        unsafe {
            if let Some(class) = objc::runtime::Class::get("NSWorkspace") {
                let workspace: *mut objc::runtime::Object = msg_send![class, sharedWorkspace];
                let application: *mut objc::runtime::Object =
                    msg_send![workspace, frontmostApplication];
                macos_publish_foreground(application);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn macos_register_foreground_observer() -> bool {
    use objc::runtime::{Class, Object, Sel};
    use objc::{declare::ClassDecl, msg_send, sel, sel_impl};

    unsafe {
        let Some(workspace_class) = Class::get("NSWorkspace") else {
            return false;
        };
        let Some(base_class) = Class::get("NSObject") else {
            return false;
        };
        let workspace: *mut Object = msg_send![workspace_class, sharedWorkspace];
        let center: *mut Object = msg_send![workspace, notificationCenter];
        if center.is_null() {
            return false;
        }
        let Some(mut declaration) =
            ClassDecl::new("EntropyTextExpanderForegroundObserver", base_class)
        else {
            return false;
        };
        declaration.add_method(
            sel!(appActivated:),
            macos_app_activated as extern "C" fn(&Object, Sel, *mut Object),
        );
        declaration.add_method(
            sel!(appDeactivated:),
            macos_app_deactivated as extern "C" fn(&Object, Sel, *mut Object),
        );
        declaration.add_method(
            sel!(sessionChanged:),
            macos_session_changed as extern "C" fn(&Object, Sel, *mut Object),
        );
        let observer: *mut Object = msg_send![declaration.register(), new];
        if observer.is_null() {
            return false;
        }
        // Intentional process-lifetime +1 ownership. The monitor starts once,
        // and selector observers must remain alive while registered.
        for (name, selector) in [
            (
                NSWorkspaceDidActivateApplicationNotification,
                sel!(appActivated:),
            ),
            (
                NSWorkspaceDidDeactivateApplicationNotification,
                sel!(appDeactivated:),
            ),
            (
                NSWorkspaceDidTerminateApplicationNotification,
                sel!(appDeactivated:),
            ),
            (
                NSWorkspaceSessionDidResignActiveNotification,
                sel!(sessionChanged:),
            ),
            (
                NSWorkspaceSessionDidBecomeActiveNotification,
                sel!(sessionChanged:),
            ),
        ] {
            let _: () = msg_send![center, addObserver: observer selector: selector name: name object: std::ptr::null_mut::<Object>()];
        }
        // Register before seeding; all production writers run on the main
        // thread. The layout monitor never overwrites this event-driven cache.
        let application: *mut Object = msg_send![workspace, frontmostApplication];
        macos_publish_foreground(application);
        true
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn exercise_macos_foreground_notifications_for_test() {
    use objc::runtime::{Class, Object, Sel};
    use objc::{declare::ClassDecl, msg_send, sel, sel_impl};

    extern "C" fn pid(_app: &Object, _selector: Sel) -> i32 {
        std::process::id() as i32
    }
    extern "C" fn terminated(_app: &Object, _selector: Sel) -> objc::runtime::BOOL {
        objc::runtime::NO
    }
    extern "C" fn name(_app: &Object, _selector: Sel) -> *mut Object {
        unsafe {
            msg_send![Class::get("NSString").unwrap(), stringWithUTF8String: c"Notification Fixture".as_ptr()]
        }
    }

    // Called only in the isolated callback-test child. Exercise the actual
    // notification-center registration and selector dispatch without changing
    // desktop focus or posting keyboard events.
    unsafe {
        let pool: *mut Object = msg_send![Class::get("NSAutoreleasePool").unwrap(), new];
        start_macos_foreground_monitor();
        let workspace: *mut Object = msg_send![Class::get("NSWorkspace").unwrap(), sharedWorkspace];
        let center: *mut Object = msg_send![workspace, notificationCenter];
        // Unbundled test hosts have no valid NSRunningApplication identity.
        // Supply native selectors with the test PID; libproc still runs for real.
        let mut fixture = ClassDecl::new(
            "EntropyForegroundNotificationFixture",
            Class::get("NSObject").unwrap(),
        )
        .unwrap();
        fixture.add_method(
            sel!(processIdentifier),
            pid as extern "C" fn(&Object, Sel) -> i32,
        );
        fixture.add_method(
            sel!(isTerminated),
            terminated as extern "C" fn(&Object, Sel) -> objc::runtime::BOOL,
        );
        fixture.add_method(
            sel!(localizedName),
            name as extern "C" fn(&Object, Sel) -> *mut Object,
        );
        let app: *mut Object = msg_send![fixture.register(), new];
        TEXT_EXPANDER_FOREGROUND.lock().unwrap().replace(None);
        let info: *mut Object = msg_send![Class::get("NSDictionary").unwrap(), dictionaryWithObject: app forKey: NSWorkspaceApplicationKey];
        let post = |name: *mut Object| {
            let _: () =
                msg_send![center, postNotificationName: name object: workspace userInfo: info];
        };
        post(NSWorkspaceDidActivateApplicationNotification);
        let activated =
            macos_text_expander_foreground().expect("registered observer must publish activation");
        assert_eq!(activated.pid, std::process::id());
        assert_eq!(
            activated.picker_name.as_deref(),
            Some("notification fixture")
        );
        assert_eq!(
            activated.process_name,
            macos_process_name(activated.pid as i32)
                .unwrap()
                .to_ascii_lowercase()
        );
        let mut different_app = activated.clone();
        different_app.pid = activated.pid + 1;
        set_macos_text_expander_foreground_for_test(Some(different_app));
        post(NSWorkspaceDidDeactivateApplicationNotification);
        assert_eq!(
            macos_text_expander_foreground().unwrap().pid,
            activated.pid + 1,
            "late deactivation of another app must not clear the active app"
        );
        post(NSWorkspaceDidActivateApplicationNotification);
        post(NSWorkspaceDidDeactivateApplicationNotification);
        assert!(macos_text_expander_foreground().is_none());
        post(NSWorkspaceDidActivateApplicationNotification);
        assert_ne!(
            macos_text_expander_foreground().unwrap().generation,
            activated.generation
        );
        post(NSWorkspaceDidTerminateApplicationNotification);
        assert!(macos_text_expander_foreground().is_none());
        post(NSWorkspaceSessionDidResignActiveNotification);
        post(NSWorkspaceDidActivateApplicationNotification);
        assert!(
            macos_text_expander_foreground().is_none(),
            "inactive session must remain suppressed"
        );
        post(NSWorkspaceSessionDidBecomeActiveNotification);
        post(NSWorkspaceDidActivateApplicationNotification);
        assert_eq!(
            macos_text_expander_foreground().unwrap().pid,
            std::process::id()
        );
        let _: () = msg_send![app, release];
        let _: () = msg_send![pool, drain];
    }
}

#[cfg(target_os = "macos")]
fn platform_available_apps() -> ApplicationScan {
    use objc::{msg_send, sel, sel_impl};

    unsafe {
        let Some(pool_class) = objc::runtime::Class::get("NSAutoreleasePool") else {
            return ApplicationScan::default();
        };
        let pool: *mut objc::runtime::Object = msg_send![pool_class, new];
        let applications = (|| {
            let workspace_class = objc::runtime::Class::get("NSWorkspace")?;
            let workspace: *mut objc::runtime::Object = msg_send![workspace_class, sharedWorkspace];
            if workspace.is_null() {
                return None;
            }
            let running: *mut objc::runtime::Object = msg_send![workspace, runningApplications];
            if running.is_null() {
                return None;
            }
            let count: usize = msg_send![running, count];
            let mut applications = ApplicationScan::default();
            for index in 0..count {
                let application: *mut objc::runtime::Object =
                    msg_send![running, objectAtIndex: index];
                let policy: isize = msg_send![application, activationPolicy];
                let pid: i32 = msg_send![application, processIdentifier];
                if let Some(detected) = macos_detected_application(application, true) {
                    // Menu-bar apps remain pickable for text expansion, without
                    // adding them to the application-layout catalog.
                    if pid as u32 != std::process::id() {
                        applications
                            .text_expander_names
                            .push(detected.display_name.clone());
                    }
                    if macos_app_is_pickable(policy, false) {
                        applications.available.push(detected);
                    }
                }
            }
            Some(applications)
        })()
        .unwrap_or_default();
        if !pool.is_null() {
            let _: () = msg_send![pool, drain];
        }
        applications
    }
}

#[cfg(target_os = "macos")]
fn macos_process_name(pid: i32) -> Option<String> {
    #[link(name = "proc")]
    extern "C" {
        fn proc_name(pid: i32, buffer: *mut std::ffi::c_void, size: u32) -> i32;
    }
    let mut buffer = [0u8; 1024];
    let length = unsafe { proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
    Some(String::from_utf8_lossy(&buffer[..length.min(buffer.len())]).into_owned())
}

#[cfg(target_os = "macos")]
fn macos_text_expander_identity(
    pid: i32,
    process_name: Option<String>,
    picker_name: Option<String>,
) -> Option<MacosTextExpanderForeground> {
    let normalize = |name: String| {
        let name = name.trim_matches(char::from(0)).trim().to_ascii_lowercase();
        (!name.is_empty()).then_some(name)
    };
    let pid = u32::try_from(pid).ok().filter(|pid| *pid > 0)?;
    let process_name = process_name.and_then(normalize)?;
    Some(MacosTextExpanderForeground {
        pid,
        generation: 0,
        process_name,
        picker_name: picker_name.and_then(normalize),
    })
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn platform_available_apps() -> Vec<DetectedApplication> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn command_stdout(program: &str, args: &[&str]) -> Result<String, &'static str> {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    const LIMIT: usize = 1024 * 1024;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| "Application discovery unavailable")?;
    let mut output = child.stdout.take().expect("piped stdout");
    let fd = output.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.wait();
        return Err("Application discovery unavailable");
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    let result = loop {
        if Instant::now() >= deadline {
            break Err("Application discovery timed out");
        }
        match output.read(&mut buf) {
            Ok(0) => match child.try_wait() {
                Ok(Some(status)) => {
                    return if status.success() {
                        String::from_utf8(bytes).map_err(|_| "Application discovery unavailable")
                    } else {
                        Err("Application discovery unavailable")
                    }
                }
                Ok(None) => {}
                Err(_) => return Err("Application discovery unavailable"),
            },
            Ok(n) => {
                if bytes.len() + n > LIMIT {
                    break Err("Application discovery output too large");
                }
                bytes.extend_from_slice(&buf[..n]);
                continue;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break Err("Application discovery unavailable"),
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    // A descendant can outlive the leader while holding stdout. Reap only
    // after EOF or after stopping the group, so its ID cannot be reused.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.wait();
    result
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::*;

    #[test]
    fn text_expander_identity_preserves_process_and_picker_names() {
        let app = macos_text_expander_identity(
            42,
            Some(" Editor \0".to_owned()),
            Some(" Localized Editor ".to_owned()),
        )
        .unwrap();
        assert_eq!(app.pid, 42);
        assert_eq!(app.process_name, "editor");
        assert_eq!(app.picker_name.as_deref(), Some("localized editor"));
        assert!(macos_text_expander_identity(0, Some("editor".to_owned()), None).is_none());
        assert!(macos_text_expander_identity(-1, Some("editor".to_owned()), None).is_none());
        assert!(macos_text_expander_identity(42, None, Some("editor".to_owned())).is_none());
        assert!(macos_text_expander_identity(42, Some(" \0".to_owned()), None).is_none());
        assert!(
            macos_text_expander_identity(42, Some("editor".to_owned()), None)
                .unwrap()
                .picker_name
                .is_none()
        );
    }

    #[test]
    fn native_process_name_is_available_for_current_pid() {
        assert!(!macos_process_name(std::process::id() as i32)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn text_expander_includes_accessory_apps_without_changing_layout_picker() {
        assert!(macos_app_is_pickable(0, true));
        assert!(macos_app_is_pickable(1, true));
        assert!(!macos_app_is_pickable(2, true));
        assert!(macos_app_is_pickable(0, false));
        assert!(!macos_app_is_pickable(1, false));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn kwin_focus_event_identifies_the_window_process() {
        let pid = std::process::id();
        let payload =
            format!(r#"{{"caption":" Draft ","resourceClass":"org.kde.kate","pid":{pid}}}"#);
        let status = kwin_status_from_payload(&payload).unwrap();
        assert_eq!(status.backend, KWIN_FOREGROUND_BACKEND);
        let ForegroundState::Focused(application) = status.state else {
            panic!("expected a focused application: {:?}", status.state);
        };
        assert_eq!(application.window_title, "Draft");
        assert!(application
            .identities
            .iter()
            .any(|identity| identity.contains("kate")));
    }

    #[test]
    fn kwin_focus_event_falls_back_to_the_window_class() {
        // PID 0 has no /proc entry, as for windows KWin cannot attribute.
        let status =
            kwin_status_from_payload(r#"{"caption":"Notes","resourceClass":"obsidian","pid":0}"#)
                .unwrap();
        let ForegroundState::Focused(application) = status.state else {
            panic!("expected a focused application: {:?}", status.state);
        };
        assert_eq!(application.executable, "obsidian");
        assert_eq!(application.window_title, "Notes");

        assert_eq!(
            kwin_status_from_payload(r#"{"caption":"Popup","resourceClass":"","pid":0}"#)
                .unwrap()
                .state,
            ForegroundState::UnidentifiedWindow("Popup".to_owned())
        );
    }

    #[test]
    fn kwin_focus_event_accepts_no_window_and_escaped_json() {
        assert_eq!(
            kwin_status_from_payload("null").unwrap().state,
            ForegroundState::NoFocusedWindow
        );
        assert_eq!(
            kwin_status_from_payload(
                r#""{\"caption\":\"Popup\",\"resourceClass\":\"\",\"pid\":0}""#
            )
            .unwrap()
            .state,
            ForegroundState::UnidentifiedWindow("Popup".to_owned())
        );
        assert!(kwin_status_from_payload("{").is_err());
    }

    #[test]
    fn kwin_script_reports_to_the_receiver_object() {
        let source = kwin_foreground_script_source(":1.42");
        assert!(source.contains(r#"const SERVICE = ":1.42";"#));
        assert!(!source.contains("@ENTROPY_BUS_NAME@"));
        assert!(source.contains(KWIN_FOREGROUND_PATH));
        assert!(source.contains(KWIN_FOREGROUND_INTERFACE));
        assert!(source.contains(r#""ActiveWindow""#));
        assert_eq!(
            <KwinForegroundReceiver as zbus::object_server::Interface>::name().as_str(),
            KWIN_FOREGROUND_INTERFACE
        );
    }

    // Runs the shipped script against stand-ins for the KWin objects it uses
    // and returns what it reported at each step.
    const KWIN_SCRIPT_HARNESS: &str = r#"
        const source = require("fs").readFileSync(0, "utf8");
        function signal() {
            const slots = [];
            return {
                connect: (slot) => slots.push(slot),
                disconnect(slot) {
                    const index = slots.indexOf(slot);
                    if (index < 0) throw new Error("not connected");
                    slots.splice(index, 1);
                },
                emit: (...args) => slots.slice().forEach((slot) => slot(...args)),
            };
        }
        const window = (caption, resourceClass) => ({
            caption, resourceClass, pid: 0,
            captionChanged: signal(), windowClassChanged: signal(),
        });
        const editor = window("Draft", "org.kde.kate");
        const browser = window("Docs", "firefox");
        const workspace = { activeWindow: editor, windowActivated: signal() };
        const focus = (window) => {
            workspace.activeWindow = window;
            workspace.windowActivated.emit(window);
        };
        const calls = [];
        const steps = {};
        const step = (name, action) => {
            const before = calls.length;
            action();
            steps[name] = calls.slice(before);
        };
        step("load", () => new Function("workspace", "callDBus", source)(
            workspace, (...args) => calls.push(args)));
        step("class", () => {
            editor.resourceClass = "org.kde.kwrite";
            editor.windowClassChanged.emit();
        });
        step("caption", () => {
            editor.caption = "Notes";
            editor.captionChanged.emit();
        });
        step("focus", () => focus(browser));
        step("unfocused", () => {
            editor.caption = "Old";
            editor.captionChanged.emit();
            editor.resourceClass = "old";
            editor.windowClassChanged.emit();
        });
        step("no window", () => focus(null));
        step("after no window", () => {
            browser.captionChanged.emit();
            browser.windowClassChanged.emit();
        });
        process.stdout.write(JSON.stringify(steps));
    "#;

    #[test]
    fn kwin_script_reports_title_and_class_changes_of_the_focused_window() {
        use std::io::Write;
        use std::process::Stdio;

        let node = Command::new("node")
            .args(["-e", KWIN_SCRIPT_HARNESS])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut node = match node {
            Ok(node) => node,
            // CI always runs the script; a local checkout may lack Node.js.
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && std::env::var_os("CI").is_none() =>
            {
                eprintln!("Skipping the KWin script run: Node.js is not installed");
                return;
            }
            Err(error) => panic!("Cannot run Node.js: {error}"),
        };
        node.stdin
            .take()
            .unwrap()
            .write_all(kwin_foreground_script_source(":1.42").as_bytes())
            .unwrap();
        let output = node.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let steps: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let reports = |step: &str| -> Vec<serde_json::Value> {
            steps[step]
                .as_array()
                .unwrap()
                .iter()
                .map(|call| {
                    let call: Vec<&str> = call
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|arg| arg.as_str().unwrap())
                        .collect();
                    assert_eq!(
                        call[..4],
                        [
                            ":1.42",
                            KWIN_FOREGROUND_PATH,
                            KWIN_FOREGROUND_INTERFACE,
                            "ActiveWindow"
                        ]
                    );
                    serde_json::from_str(call[4]).unwrap()
                })
                .collect()
        };
        let window = |caption: &str, class: &str| serde_json::json!({ "caption": caption, "resourceClass": class, "pid": 0 });

        assert_eq!(reports("load"), [window("Draft", "org.kde.kate")]);
        // The class changes while the title and the focus stay.
        let class_change = reports("class");
        assert_eq!(class_change, [window("Draft", "org.kde.kwrite")]);
        let ForegroundState::Focused(application) =
            kwin_status_from_payload(&class_change[0].to_string())
                .unwrap()
                .state
        else {
            panic!("expected a focused application");
        };
        assert!(application
            .identities
            .iter()
            .any(|identity| identity.contains("kwrite")));
        assert!(!application
            .identities
            .iter()
            .any(|identity| identity.contains("kate")));
        assert_eq!(reports("caption"), [window("Notes", "org.kde.kwrite")]);
        assert_eq!(reports("focus"), [window("Docs", "firefox")]);
        // A window that lost the focus no longer reports its changes.
        assert!(reports("unfocused").is_empty());
        assert_eq!(reports("no window"), [serde_json::Value::Null]);
        assert!(reports("after no window").is_empty());
    }

    #[test]
    fn kwin_receiver_accepts_only_the_kwin_connection() {
        let (events, received) = mpsc::channel();
        let receiver = KwinForegroundReceiver {
            events,
            kwin: zbus::names::OwnedUniqueName::try_from(":1.10").unwrap(),
        };
        let call = |sender: &str| {
            zbus::message::Message::method_call(KWIN_FOREGROUND_PATH, "ActiveWindow")
                .and_then(|builder| builder.sender(sender))
                .and_then(|builder| builder.build(&("null",)))
                .unwrap()
        };

        // Another client, or a KWin that restarted under a new connection name.
        let other = call(":1.11");
        assert!(matches!(
            receiver.active_window(other.header(), "null".to_owned()),
            Err(zbus::fdo::Error::AccessDenied(_))
        ));
        assert!(received.try_recv().is_err());

        let kwin = call(":1.10");
        receiver
            .active_window(kwin.header(), "null".to_owned())
            .unwrap();
        assert_eq!(received.try_recv().unwrap(), "null");
    }

    #[test]
    fn kwin_calls_do_not_wait_on_a_stalled_kwin() {
        let (client, server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let guid = zbus::Guid::generate();
        let server = std::thread::spawn(move || {
            zbus::blocking::connection::Builder::async_io_unix_stream(server)
                .server(guid)
                .expect("server guid")
                .p2p()
                .build()
        });
        let timeout = Duration::from_millis(500);
        let connection = kwin_connection(
            Ok(zbus::blocking::connection::Builder::async_io_unix_stream(client).p2p()),
            timeout,
        )
        .expect("client connection");
        let kwin = server
            .join()
            .expect("server thread")
            .expect("server connection");

        // A KWin that is still connected but answers only long after the
        // deadline, so a call without one fails the test instead of hanging it.
        let (calls_tx, calls) = mpsc::channel();
        let messages = zbus::blocking::MessageIterator::from(&kwin);
        std::thread::spawn(move || {
            for message in messages {
                let Ok(message) = message else {
                    break;
                };
                let member = message.header().member().map(|member| member.to_string());
                let script = message.body().deserialize::<String>().ok();
                let no_reply = message
                    .primary_header()
                    .flags()
                    .contains(zbus::message::Flags::NoReplyExpected);
                let _ = calls_tx.send((member, script, no_reply));
                if !no_reply {
                    let kwin = kwin.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(timeout * 10);
                        let _ = kwin.reply(&message.header(), &true);
                    });
                }
            }
        });
        let script = kwin_foreground_script_name(std::process::id());
        let monitor = KwinForegroundMonitor {
            scripting: kwin_scripting_proxy(&connection).expect("scripting proxy"),
            script: script.clone(),
            path: std::env::temp_dir().join(format!("{script}-stalled.js")),
            received: mpsc::channel().1,
        };
        let next_call = || calls.recv_timeout(timeout * 4).expect("a KWin call");
        let call =
            |member: &str, no_reply| (Some(member.to_owned()), Some(script.clone()), no_reply);

        // The periodic check gives up and the monitor falls back to kdotool.
        let reason = monitor
            .lost_script()
            .expect("a KWin that does not answer counts as lost");
        assert!(reason.contains("timed out"), "{reason}");
        assert_eq!(next_call(), call("isScriptLoaded", false));

        // Application exit only sends the unload request.
        *KWIN_FOREGROUND_SCRIPT.lock().unwrap() = Some(monitor.scripting.clone());
        let started = Instant::now();
        unload_kwin_foreground_script();
        assert!(started.elapsed() < timeout, "{:?}", started.elapsed());
        assert_eq!(next_call(), call("unloadScript", true));
        assert!(KWIN_FOREGROUND_SCRIPT.lock().unwrap().is_none());

        // So does the monitor when it stops.
        let started = Instant::now();
        drop(monitor);
        assert!(started.elapsed() < timeout, "{:?}", started.elapsed());
        assert_eq!(next_call(), call("unloadScript", true));
    }

    #[test]
    fn kde_foreground_polls_kdotool_unless_kwin_events_start() {
        for version in [None, Some("5")] {
            let reason = run_kwin_foreground_events(
                version,
                || -> Result<(), String> { panic!("Plasma {version:?} has no KWin focus events") },
                |_| unreachable!(),
                |_| unreachable!(),
            );
            assert!(reason.contains("Plasma 6"), "{reason}");
        }

        let reason = run_kwin_foreground_events(
            Some("6"),
            || Err::<(), _>("KWin refused the Entropy foreground script".to_owned()),
            |_| unreachable!(),
            |_| unreachable!(),
        );
        assert_eq!(reason, "KWin refused the Entropy foreground script");

        // A KWin restart drops the script: kdotool covers the gap until the
        // script is back, and kdotool takes over once it cannot be loaded.
        let mut starts = 0;
        let mut runs = Vec::new();
        let mut polls = Vec::new();
        let reason = run_kwin_foreground_events(
            Some("6"),
            || {
                starts += 1;
                if starts < 3 {
                    Ok(starts)
                } else {
                    Err("KWin is not on the session bus".to_owned())
                }
            },
            |monitor| {
                runs.push(monitor);
                "KWin unloaded the Entropy foreground script".to_owned()
            },
            |duration| polls.push(duration),
        );
        assert_eq!(reason, "KWin is not on the session bus");
        assert_eq!(starts, 3);
        assert_eq!(runs, [1, 2]);
        assert_eq!(polls, [KWIN_RECONNECT_DELAY; 2]);
    }

    #[test]
    fn stale_kwin_scripts_are_the_own_and_those_of_gone_processes() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "entropy-kwin-scripts-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let own = std::process::id();
        // PID 1 is always running; PIDs never reach u32::MAX.
        let gone = u32::MAX;
        for name in [
            format!("{}.js", kwin_foreground_script_name(own)),
            format!("{}.js", kwin_foreground_script_name(1)),
            format!("{}.js", kwin_foreground_script_name(gone)),
            format!("{KWIN_FOREGROUND_SCRIPT_PREFIX}draft.js"),
            format!("{}.txt", kwin_foreground_script_name(gone)),
            "unrelated.js".to_owned(),
        ] {
            std::fs::write(dir.join(name), "").unwrap();
        }

        let mut stale = stale_kwin_foreground_scripts(&dir, own);
        stale.sort();
        let mut expected = vec![
            kwin_foreground_script_name(own),
            kwin_foreground_script_name(gone),
        ];
        expected.sort();
        assert_eq!(stale, expected);
        assert!(stale_kwin_foreground_scripts(&dir.join("missing"), own).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "needs a KDE Plasma 6 Wayland session"]
    fn kwin_foreground_monitor_reports_live_focus() {
        let state: &'static Mutex<ForegroundStatus> =
            Box::leak(Box::new(Mutex::new(ForegroundStatus::default())));
        std::thread::spawn(move || linux_kde_wayland_monitor_loop(state));
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            let status = state.lock().unwrap().clone();
            if status.backend == KWIN_FOREGROUND_BACKEND || Instant::now() > deadline {
                break status;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        unload_kwin_foreground_script();
        assert_eq!(status.backend, KWIN_FOREGROUND_BACKEND, "{status:?}");
        assert!(
            !matches!(status.state, ForegroundState::BackendUnavailable(_)),
            "{status:?}"
        );
        assert!(!kwin_foreground_script_dir()
            .join(format!(
                "{}.js",
                kwin_foreground_script_name(std::process::id())
            ))
            .exists());
    }

    #[test]
    fn parses_hyprland_clients() {
        let applications = parse_hyprland_clients(
            r#"[{"pid":0,"class":"com.figma.Desktop","title":"Draft — Figma"}]"#,
        )
        .unwrap();
        assert_eq!(applications[0].executable, "com.figma.Desktop");
        assert_eq!(applications[0].window_title, "Draft — Figma");
    }

    #[test]
    fn parses_nested_sway_applications() {
        let applications = parse_sway_apps(
            r#"{"nodes":[{"nodes":[{"pid":0,"app_id":"code","name":"main.rs"}]}]}"#,
        )
        .unwrap();
        assert!(applications
            .iter()
            .any(|application| application.executable == "code"));
    }

    #[test]
    fn parses_wmctrl_process_and_title() {
        let output = "0x01 0 42 host Entropy test window";
        let applications = parse_wmctrl_apps_with(output, |pid, title| {
            assert_eq!(pid, 42);
            Some(DetectedApplication {
                executable: "fixture-editor".into(),
                display_name: "Fixture Editor".into(),
                identities: vec!["fixture-editor".into()],
                window_title: title,
            })
        });
        assert_eq!(applications.len(), 1);
        assert_eq!(applications[0].window_title, "Entropy test window");
    }

    #[test]
    fn parses_visible_desktop_application() {
        let application = parse_desktop_entry(
            "[Desktop Entry]\nType=Application\nName=Visual Studio Code\nExec=/usr/share/code/code --unity-launch %F\n",
        )
        .unwrap();
        assert_eq!(application.display_name, "Visual Studio Code");
        assert_eq!(application.executable, "code");
    }

    #[test]
    fn installed_catalog_matches_presets_without_running_windows() {
        let audacity = parse_desktop_entry_with_id(
            "[Desktop Entry]\nType=Application\nName=Audacity\nExec=/usr/bin/audacity %F\n",
            Some("org.audacityteam.Audacity.desktop"),
        )
        .unwrap();
        let found = match_builtin_presets_from_catalog(&[audacity]);
        assert!(found.contains("audacity"));
        assert!(!found.contains("visual_studio_code"));
        assert!(!found.contains("figma"));
    }

    #[test]
    fn desktop_metadata_supplies_generic_runtime_identities() {
        let application = parse_desktop_entry_with_id(
            "[Desktop Entry]\nType=Application\nName=Example Paint\nExec=/opt/example/bin/example-paint %F\nTryExec=example-paint\nStartupWMClass=ExamplePaint\n",
            Some("com.example.Paint.desktop"),
        )
        .unwrap();

        assert!(application
            .identities
            .iter()
            .any(|value| value == "examplepaint"));
        assert!(crate::application_layouts::application_identities_match(
            std::iter::once(application.executable.as_str())
                .chain(application.identities.iter().map(String::as_str)),
            ["ExamplePaint"],
        ));
    }

    #[test]
    fn parses_official_snap_ticktick_desktop_entry() {
        let application = parse_desktop_entry_with_id(
            "[Desktop Entry]\nName=TickTick\nExec=ticktick %U\nTerminal=false\nType=Application\nStartupWMClass=TickTick\nCategories=Office;\n",
            Some("ticktick_ticktick.desktop"),
        )
        .expect("official TickTick desktop entry must be visible");

        assert_eq!(application.executable, "ticktick");
        assert!(crate::application_layouts::application_identities_match(
            std::iter::once(application.executable.as_str())
                .chain(application.identities.iter().map(String::as_str)),
            ["ticktick_ticktick.desktop", "TickTick"],
        ));
    }

    #[test]
    fn foreground_process_is_enriched_from_installed_launcher_metadata() {
        let mut foreground = DetectedApplication {
            executable: "gnome-terminal-server".to_owned(),
            identities: vec!["gnome-terminal-server".to_owned()],
            display_name: "gnome-terminal-server".to_owned(),
            window_title: "Terminal".to_owned(),
        };
        let catalog = [DetectedApplication {
            executable: "gnome-terminal".to_owned(),
            identities: vec![
                "org.gnome.Terminal.desktop".to_owned(),
                "Gnome-terminal".to_owned(),
            ],
            display_name: "Terminal".to_owned(),
            window_title: String::new(),
        }];

        enrich_application_from_catalog(&mut foreground, &catalog);

        assert_eq!(foreground.display_name, "Terminal");
        assert!(crate::application_layouts::application_identities_match(
            foreground.identities.iter().map(String::as_str),
            ["org.gnome.Terminal"]
        ));
    }

    #[test]
    fn running_choices_merge_windows_and_hide_window_titles() {
        let choices = running_application_choices(&[
            DetectedApplication {
                executable: "telegram-desktop".to_owned(),
                identities: vec!["org.telegram.desktop".to_owned()],
                display_name: "Telegram".to_owned(),
                window_title: "General".to_owned(),
            },
            DetectedApplication {
                executable: "telegram-desktop".to_owned(),
                identities: vec!["org.telegram.desktop".to_owned()],
                display_name: "Telegram".to_owned(),
                window_title: "Ergohaven".to_owned(),
            },
            DetectedApplication {
                executable: "blender".to_owned(),
                identities: vec!["blender".to_owned()],
                display_name: "Blender".to_owned(),
                window_title: "Scene".to_owned(),
            },
        ]);

        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].display_name, "Blender");
        assert_eq!(choices[1].display_name, "Telegram");
        assert!(choices
            .iter()
            .all(|application| application.window_title.is_empty()));
    }

    #[test]
    fn strict_choices_keep_overlapping_executables_and_aliases() {
        let app = |executable: &str, alias: &str, title: &str| DetectedApplication {
            executable: executable.to_owned(),
            identities: vec![alias.to_owned()],
            display_name: executable.to_owned(),
            window_title: title.to_owned(),
        };
        let entries = vec![
            app("/one/editor", "shared", "one"),
            app("/two/editor", "shared", "two"),
            app("/one/editor", "shared", "another"),
            app("/one/editor", "different", "another"),
        ];
        let mut merged = Vec::new();
        merge_applications(&mut merged, entries);
        let choices = running_application_choices(&merged);
        assert_eq!(choices.len(), 3);
        assert!(choices.iter().any(|a| a.executable == "/two/editor"));
        assert!(choices
            .iter()
            .filter(|a| a.executable == "/one/editor")
            .all(|a| a.identities.len() == 1));
    }

    #[test]
    fn shared_runtimes_keep_their_own_window_ids_after_catalog_lookup() {
        let mut writer = DetectedApplication {
            executable: "/usr/bin/electron".into(),
            identities: vec!["electron".into()],
            ..Default::default()
        };
        let mut editor = writer.clone();
        add_window_identities(&mut writer, ["org.Writer-2", "electron", "Writer"]);
        add_window_identities(&mut editor, ["org.Writer2", "electron", "Writer"]);
        let original = writer.clone();
        enrich_application_from_catalog(&mut writer, &[editor.clone()]);
        assert_eq!(writer.identities, original.identities);
        assert!(!strict_application_identity(&writer, &editor));
        assert_eq!(running_application_choices(&[writer, editor]).len(), 2);
    }

    #[test]
    fn window_labels_cannot_supply_a_missing_executable_path() {
        let path = "/usr/bin/editor";
        assert!(linux_app_from_pid(0, "private").is_none());
        assert!(parse_sway_node(&serde_json::json!({"pid":0,"app_id":path})).is_none());
        assert!(parse_hyprland_window(&serde_json::json!({"pid":0,"class":path})).is_none());
        assert!(x11_application(None, &[path.into()], String::new()).is_none());
        assert!(matches!(
            kwin_window_status("kwin", "", path, 0).state,
            ForegroundState::UnidentifiedWindow(_)
        ));
        assert!(matches!(
            gnome_shell_application(path.into(), "editor".into(), String::new(), 0),
            ForegroundState::UnidentifiedWindow(_)
        ));
        let window = parse_sway_node(&serde_json::json!({"pid":0,"app_id":"editor"})).unwrap();
        assert_eq!(window.executable, "editor");
    }

    #[test]
    fn xwayland_window_class_matches_sway_without_the_instance_or_title() {
        use crate::ak820_rgb_apps::{Look, Rules, Target};
        let process = linux_app_from_pid(std::process::id(), "private").unwrap();
        let x11 = x11_application(
            Some(process.clone()),
            &["org.test.Writer".into(), "private-instance".into()],
            "private".into(),
        )
        .unwrap();
        let sway = |class: &str| {
            parse_sway_node(&serde_json::json!({
                "pid":std::process::id(), "name":"private",
                "app_id":null, "window_properties":{"class":class,"instance":"private-instance"}
            }))
            .unwrap()
        };
        let writer = sway("org.test.Writer");
        let editor = sway("org.test.Editor");
        assert!(strict_application_identity(&x11, &writer));
        assert!(!strict_application_identity(&x11, &editor));
        let mut scan = vec![writer.clone(), editor.clone()];
        merge_x11_windows(&mut scan, vec![x11.clone()], false);
        assert_eq!(scan.len(), 2);
        let mut xorg = vec![process];
        merge_x11_windows(&mut xorg, vec![x11.clone()], true);
        assert_eq!(xorg.len(), 1);
        assert_eq!(xorg[0].identities, writer.identities);
        let choices = Target::choices(&running_application_choices(&scan));
        assert_eq!(choices.len(), 2);
        let mut rules = Rules::default();
        for target in &choices {
            assert!(!target.display_label().contains("private"));
            rules
                .bind(target.clone(), Some(Look::Game), &Look::Aurora.scene())
                .unwrap();
        }
        let playback = rules.compile().unwrap();
        let active = playback.resolve(Some(&writer));
        assert!(active.is_some());
        assert_eq!(playback.resolve(Some(&x11)), active);
        assert_ne!(playback.resolve(Some(&editor)), active);
        let mut gnome = writer;
        add_window_identities(&mut gnome, ["org.test.Writer.desktop"]);
        let mut windows = vec![gnome.clone()];
        merge_x11_windows(&mut windows, vec![x11], false);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].identities, gnome.identities);
    }

    #[test]
    fn rejects_invalid_compositor_application_lists() {
        assert!(parse_hyprland_clients("[]").unwrap().is_empty());
        assert!(parse_sway_apps(r#"{"nodes":[]}"#).unwrap().is_empty());
        let windows = parse_sway_apps(
            r#"{"nodes":[{"type":"workspace","name":null,"nodes":[],"floating_nodes":[{"app_id":null,"window_properties":{"class":"editor"},"pid":null}]}]}"#,
        ).unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].executable, "editor");
        for input in ["not json", "{}", "[1]"] {
            assert!(parse_hyprland_clients(input).is_err());
        }
        for input in [
            "not json",
            "[]",
            "{}",
            r#"{"nodes":[1]}"#,
            r#"{"nodes":[{}]}"#,
            r#"{"nodes":[{"nodes":[],"floating_nodes":[{}]}]}"#,
            r#"{"nodes":[{"app_id":3,"nodes":[]}]}"#,
            r#"{"nodes":[{"app_id":"ok","pid":"not-a-pid"}]}"#,
            r#"{"nodes":[{"pid":4294967296,"nodes":[]}]}"#,
            r#"{"nodes":[{"pid":0,"window_properties":"wrong"}]}"#,
            r#"{"nodes":[{"window_properties":{"class":[]}}]}"#,
            r#"{"nodes":[{"app_id":null,"name":"empty"}]}"#,
            r#"{"nodes":[],"floating_nodes":{}}"#,
        ] {
            assert!(parse_sway_apps(input).is_err());
        }
    }

    #[test]
    fn running_choices_include_entropy_itself() {
        let current = "Entropy-linux-x86_64".to_owned();
        let choices = running_application_choices(&[DetectedApplication {
            executable: current.clone(),
            identities: vec![current],
            display_name: "Entropy".to_owned(),
            window_title: "Entropy".to_owned(),
        }]);

        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].display_name, "Entropy");
        assert!(choices[0].window_title.is_empty());
    }

    #[test]
    fn skips_hidden_desktop_application() {
        assert!(parse_desktop_entry(
            "[Desktop Entry]\nType=Application\nName=Hidden helper\nExec=helper\nNoDisplay=true\n",
        )
        .is_none());
    }

    #[test]
    fn linux_picker_hides_helpers_but_keeps_visible_and_portable_apps() {
        let helper = parse_desktop_entry_metadata_with_id(
            "[Desktop Entry]\nType=Application\nName=Background helper\nExec=example-app\nNoDisplay=true\n",
            Some("com.example.App.Helper.desktop"),
        )
        .expect("hidden helper metadata must still be classified")
        .0;
        let visible = parse_desktop_entry_metadata_with_id(
            "[Desktop Entry]\nType=Application\nName=Example App\nExec=example-app\nStartupWMClass=ExampleApp\n",
            Some("com.example.App.desktop"),
        )
        .expect("visible launcher metadata must be classified")
        .0;
        let running = DetectedApplication {
            executable: "example-app".to_owned(),
            identities: vec!["ExampleApp".to_owned()],
            display_name: "Example App".to_owned(),
            window_title: "Document".to_owned(),
        };

        let mut resolved = running.clone();
        resolved.executable = "/usr/bin/example-app".into();
        let mut catalog = LinuxApplicationCatalog {
            hidden: vec![helper.clone()],
            ..Default::default()
        };
        assert!(!linux_application_is_user_facing_with_catalog(
            &resolved, &catalog
        ));
        catalog.visible.push(visible.clone());
        assert!(linux_application_is_user_facing_with_catalog(
            &resolved, &catalog
        ));
        catalog.visible.clear();
        catalog.hidden[0].executable = "/opt/tools/example-app".into();
        assert!(linux_application_is_user_facing_with_catalog(
            &resolved, &catalog
        ));
        assert!(!linux_application_is_user_facing_with_catalog(
            &running, &catalog
        ));
        catalog.hidden[0].executable = "Example-App".into();
        assert!(linux_application_is_user_facing_with_catalog(
            &resolved, &catalog
        ));
        assert!(!linux_application_is_user_facing_with_catalog(
            &running,
            &LinuxApplicationCatalog {
                visible: Vec::new(),
                hidden: vec![helper.clone()],
            },
        ));
        assert!(linux_application_is_user_facing_with_catalog(
            &running,
            &LinuxApplicationCatalog {
                visible: vec![visible],
                hidden: vec![helper],
            },
        ));
        assert!(linux_application_is_user_facing_with_catalog(
            &DetectedApplication {
                executable: "Entropy-linux-x86_64".to_owned(),
                identities: vec!["Entropy-linux-x86_64".to_owned()],
                display_name: "Entropy".to_owned(),
                window_title: "Entropy".to_owned(),
            },
            &LinuxApplicationCatalog::default(),
        ));
    }

    #[test]
    fn x11_picker_accepts_app_windows_not_shell_surfaces() {
        assert!(LINUX_X11_USER_WINDOW_TYPES.contains(&"_NET_WM_WINDOW_TYPE_NORMAL"));
        assert!(LINUX_X11_USER_WINDOW_TYPES.contains(&"_NET_WM_WINDOW_TYPE_DIALOG"));
        for system_surface in [
            "_NET_WM_WINDOW_TYPE_DESKTOP",
            "_NET_WM_WINDOW_TYPE_DOCK",
            "_NET_WM_WINDOW_TYPE_MENU",
            "_NET_WM_WINDOW_TYPE_NOTIFICATION",
            "_NET_WM_WINDOW_TYPE_TOOLTIP",
        ] {
            assert!(!LINUX_X11_USER_WINDOW_TYPES.contains(&system_surface));
        }
    }

    #[test]
    fn parses_flatpak_and_quoted_desktop_commands() {
        assert_eq!(
            desktop_exec_executable("flatpak run --branch=stable org.telegram.desktop %u")
                .as_deref(),
            Some("org.telegram.desktop")
        );
        assert_eq!(
            desktop_exec_executable("\"/opt/arduino ide/arduino-ide\" %F").as_deref(),
            Some("arduino-ide")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn recognizes_ubuntu_gnome_wayland_without_mistaking_x11_or_kde() {
        assert!(linux_gnome_wayland_session_for(
            "ubuntu:GNOME",
            true,
            Some("wayland")
        ));
        assert!(linux_gnome_wayland_session_for(
            "GNOME",
            false,
            Some("Wayland")
        ));
        assert!(!linux_gnome_wayland_session_for(
            "ubuntu:GNOME",
            true,
            Some("x11")
        ));
        assert!(!linux_gnome_wayland_session_for(
            "KDE",
            true,
            Some("wayland")
        ));
        assert!(!linux_gnome_wayland_session_for(
            "KDE:GNOME",
            true,
            Some("wayland")
        ));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn bundled_gnome_metadata_matches_the_bridge_protocol() {
        let metadata = gnome_extension_metadata(46);
        assert_eq!(
            metadata.get("version").and_then(serde_json::Value::as_u64),
            Some(u64::from(GNOME_EXTENSION_PACKAGE_VERSION))
        );
        assert_eq!(
            metadata
                .get("shell-version")
                .and_then(serde_json::Value::as_array)
                .and_then(|versions| versions.first())
                .and_then(serde_json::Value::as_str),
            Some("46")
        );
    }

    #[test]
    fn explicit_session_type_wins_over_stale_display_variables() {
        assert_eq!(
            linux_foreground_backend_for("ubuntu:GNOME", false, false, true, true, Some("x11")),
            LinuxForegroundBackend::X11
        );
        assert_eq!(
            linux_foreground_backend_for("ubuntu:GNOME", false, false, true, true, Some("wayland")),
            LinuxForegroundBackend::GnomeWayland
        );
        assert_eq!(
            linux_foreground_backend_for("ubuntu:GNOME", true, true, true, true, Some("x11")),
            LinuxForegroundBackend::X11
        );
    }

    #[test]
    fn infers_session_only_when_xdg_session_type_is_absent() {
        assert_eq!(
            linux_foreground_backend_for("GNOME", false, false, true, true, None),
            LinuxForegroundBackend::GnomeWayland
        );
        assert_eq!(
            linux_foreground_backend_for("GNOME", false, false, false, true, None),
            LinuxForegroundBackend::X11
        );
        assert_eq!(
            linux_foreground_backend_for("KDE", false, false, true, false, None),
            LinuxForegroundBackend::KdeWayland
        );
    }

    #[test]
    fn session_identity_wins_over_stale_compositor_sockets() {
        use LinuxForegroundBackend::*;
        for (desktop, expected) in [
            ("sway", Sway),
            ("Hyprland", Hyprland),
            ("KDE", KdeWayland),
            ("ubuntu:GNOME", GnomeWayland),
            ("GNOME-Classic", GnomeWayland),
            ("sway:Hyprland", UnsupportedWayland),
            ("", UnsupportedWayland),
        ] {
            assert_eq!(
                linux_foreground_backend_for(desktop, true, true, true, true, Some("wayland")),
                expected
            );
        }
    }

    #[test]
    fn gnome_window_handles_are_never_saved_as_application_ids() {
        let focused = |id: &str| {
            gnome_shell_application(
                id.into(),
                "org.test.Editor".into(),
                "private".into(),
                std::process::id(),
            )
        };
        let one = focused("window:1");
        let two = focused("window:999");
        let (ForegroundState::Focused(a), ForegroundState::Focused(b)) = (one, two) else {
            panic!("expected both windows to be identified")
        };
        assert!(strict_application_identity(&a, &b));
        assert!(a.identities.iter().all(|id| !id.starts_with("window:")));
    }

    #[test]
    fn selects_compositor_adapter_only_inside_wayland_session() {
        assert_eq!(
            linux_foreground_backend_for("", true, false, true, false, Some("wayland")),
            LinuxForegroundBackend::Hyprland
        );
        assert_eq!(
            linux_foreground_backend_for("", false, true, true, false, Some("wayland")),
            LinuxForegroundBackend::Sway
        );
        assert_eq!(
            linux_foreground_backend_for("unknown", false, false, true, false, Some("wayland")),
            LinuxForegroundBackend::UnsupportedWayland
        );
        assert_eq!(
            linux_foreground_backend_for("", false, false, false, false, None),
            LinuxForegroundBackend::Unavailable
        );
    }

    #[test]
    fn legacy_x11_selection_cases_remain_supported() {
        assert_eq!(
            linux_foreground_backend_for("", false, false, false, true, Some("x11")),
            LinuxForegroundBackend::X11
        );
        assert_ne!(
            linux_foreground_backend_for("", false, false, true, false, Some("wayland")),
            LinuxForegroundBackend::X11
        );
        assert_eq!(
            linux_foreground_backend_for("", true, false, false, true, Some("x11")),
            LinuxForegroundBackend::X11
        );
        assert_eq!(
            linux_foreground_backend_for("", false, true, false, true, Some("x11")),
            LinuxForegroundBackend::X11
        );
    }

    #[test]
    fn detector_states_do_not_conflate_no_window_with_backend_failure() {
        let no_window = status_from_application("test backend", None);
        assert_eq!(no_window.backend, "test backend");
        assert!(matches!(no_window.state, ForegroundState::NoFocusedWindow));

        let unavailable = ForegroundStatus {
            backend: "test backend".to_owned(),
            state: ForegroundState::BackendUnavailable("offline".to_owned()),
        };
        assert_ne!(no_window, unavailable);

        let application = DetectedApplication {
            executable: "fixture-editor".into(),
            display_name: "Fixture Editor".into(),
            identities: vec!["fixture-editor".into(), "org.example.Editor".into()],
            window_title: "Draft — поиск".into(),
        };
        let focused = status_from_application(
            String::from("owned test backend"),
            Some(application.clone()),
        );
        assert_eq!(focused.backend, "owned test backend");
        assert_eq!(focused.state, ForegroundState::Focused(application));
        assert_ne!(focused, no_window);
        assert_ne!(focused, unavailable);
    }

    #[cfg(target_os = "linux")]
    struct FocusService(&'static str);

    #[zbus::interface(name = "org.ergohaven.Entropy.Foreground1")]
    impl FocusService {
        fn get_protocol_version(&self) -> u32 {
            GNOME_EXTENSION_PROTOCOL_VERSION
        }

        fn get_active_window(&self) -> (bool, String, String, String, u32) {
            (true, "app".into(), "app".into(), self.0.into(), 0)
        }
    }

    #[test]
    #[ignore = "requires scripts/test_ak820_layout_dbus.py and an isolated session bus"]
    fn gnome_focus_follows_activation_loss_and_a_new_owner() {
        use std::{sync::Arc, thread};
        use zbus::blocking::connection::Builder;
        let socket = std::env::var("AK820_PRIVATE_LAYOUT_BUS").unwrap();
        assert!(socket.starts_with("/tmp/ak820-layout-") && socket.ends_with("/bus"));
        let address = format!("unix:path={socket}");
        let client = Builder::address(address.as_str()).unwrap().build().unwrap();
        let state = Arc::new(Mutex::new(ForegroundStatus::default()));
        let (stop, stopped) = async_channel::bounded::<()>(1);
        let monitor = thread::spawn({
            let state = state.clone();
            move || {
                futures_lite::future::block_on(futures_lite::future::or(
                    async {
                        let _ = stopped.recv().await;
                        Ok(())
                    },
                    watch_gnome_focus(client.inner(), &state),
                ))
            }
        });
        let wait_for = |expected: &str| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let snapshot = state.lock().unwrap().clone();
                let actual = match &snapshot.state {
                    ForegroundState::Focused(app) => app.window_title.as_str(),
                    ForegroundState::NoFocusedWindow => "desktop",
                    ForegroundState::BackendUnavailable(_)
                        if snapshot.backend == GNOME_FOCUS_BACKEND =>
                    {
                        "absent"
                    }
                    _ => "starting",
                };
                if actual == expected {
                    return;
                }
                assert!(
                    Instant::now() < deadline,
                    "Expected {expected}, got {snapshot:?}"
                );
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait_for("absent");
        for title in ["first", "replacement"] {
            let shell = Builder::address(address.as_str())
                .unwrap()
                .serve_at(GNOME_EXTENSION_PATH, FocusService(title))
                .unwrap()
                .build()
                .unwrap();
            shell.request_name(GNOME_EXTENSION_BUS).unwrap();
            wait_for(title);
            for (focused, name) in [(false, "desktop"), (true, "second window")] {
                shell
                    .emit_signal(
                        None::<&str>,
                        GNOME_EXTENSION_PATH,
                        GNOME_EXTENSION_INTERFACE,
                        "ActiveWindowChanged",
                        &(focused, "app", "app", name, 0u32),
                    )
                    .unwrap();
                wait_for(name);
            }
            // GNOME drops the bus name without emitting an empty focus event.
            assert!(shell.release_name(GNOME_EXTENSION_BUS).unwrap());
            wait_for("absent");
        }
        drop(stop);
        monitor.join().unwrap().unwrap();
    }

    #[test]
    fn gnome_shell_bridge_preserves_stable_window_identities() {
        let state = gnome_shell_application(
            "org.telegram.desktop".to_owned(),
            "TelegramDesktop".to_owned(),
            "Telegram".to_owned(),
            0,
        );
        let ForegroundState::Focused(application) = state else {
            panic!("GNOME Shell bridge did not return a focused application");
        };
        assert_eq!(application.window_title, "Telegram");
        assert!(crate::application_layouts::application_identities_match(
            application.identities.iter().map(String::as_str),
            ["org.telegram.desktop", "TelegramDesktop"]
        ));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn gnome_shell_open_windows_include_apps_that_are_not_focused() {
        let applications = gnome_shell_applications_from_payload(vec![
            (
                "org.telegram.desktop".to_owned(),
                "TelegramDesktop".to_owned(),
                "Telegram".to_owned(),
                0,
            ),
            (
                "org.gnome.Nautilus".to_owned(),
                "org.gnome.Nautilus".to_owned(),
                "Downloads".to_owned(),
                0,
            ),
        ]);
        assert_eq!(applications.len(), 2);
        assert!(applications.iter().any(|application| {
            crate::application_layouts::application_identities_match(
                application.identities.iter().map(String::as_str),
                ["org.telegram.desktop", "TelegramDesktop"],
            )
        }));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn bundled_gnome_extensions_use_shell_focus_not_accessibility() {
        for source in [
            include_str!("../assets/gnome-shell-extension/extension-modern.js"),
            include_str!("../assets/gnome-shell-extension/extension-legacy.js"),
        ] {
            assert!(source.contains("global.display.focus_window"));
            assert!(source.contains("GetActiveWindow"));
            assert!(source.contains("GetProtocolVersion"));
            assert!(source.contains("GetOpenWindows"));
            assert!(source.contains("GetOpenWindowsWithKeys"));
            assert!(source.contains("GetActiveApplicationKey"));
            assert!(source.contains("ActiveApplicationKeyChanged"));
            assert!(source.contains("global.get_window_actors()"));
            assert!(source.contains("ActiveWindowChanged"));
            assert!(source.contains("notify::focus-window"));
            assert!(source.contains("notify::focus-app"));
            assert!(source.contains("GLib.idle_add"));
            assert!(source.contains("notify::title"));
            assert!(source.contains("return 4"));
            assert!(!source.to_ascii_lowercase().contains("at-spi"));
            assert!(!source.to_ascii_lowercase().contains("accessible"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_gsettings_enabled_extension_arrays() {
        assert_eq!(
            parse_gsettings_string_array("['first@example.com', 'second@example.com']"),
            ["first@example.com", "second@example.com"]
        );
        assert!(parse_gsettings_string_array("@as []").is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn gnome_setup_is_blocked_in_isolated_processes() {
        assert!(start_gnome_shell_integration_install().is_err());
    }

    #[test]
    fn gnome_upgrade_only_refreshes_an_unmodified_compatible_package() {
        use std::{fs, os::unix::fs::symlink};
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("extension");
        prepare_gnome_integration_files(&directory, 47).unwrap();
        let script = directory.join("extension.js");
        let metadata = directory.join("metadata.json");
        let original = fs::read(&script).unwrap();
        let old = fs::read(&metadata).unwrap();
        let reject = |version| {
            assert_eq!(
                prepare_gnome_integration_files(&directory, version).unwrap_err(),
                GNOME_FILES_CONFLICT,
            )
        };
        fs::write(&script, "modified").unwrap();
        reject(48);
        assert_eq!(fs::read(&metadata).unwrap(), old);
        fs::write(&script, &original).unwrap();
        let custom = [old.as_slice(), b"\n"].concat();
        fs::write(&metadata, &custom).unwrap();
        reject(48);
        assert_eq!(fs::read(&metadata).unwrap(), custom);
        let other = temp.path().join("original.json");
        fs::write(&other, &old).unwrap();
        fs::remove_file(&metadata).unwrap();
        symlink(&other, &metadata).unwrap();
        reject(48);
        assert_eq!(fs::read(&other).unwrap(), old);
        fs::remove_file(&metadata).unwrap();
        fs::write(&metadata, &old).unwrap();
        prepare_gnome_integration_files(&directory, 48).unwrap();
        assert_eq!(fs::read(&script).unwrap(), original);
        let expected = serde_json::to_vec_pretty(&gnome_extension_metadata(48)).unwrap();
        assert_eq!(fs::read(&metadata).unwrap(), expected);
        reject(47);
        assert_eq!(fs::read(&metadata).unwrap(), expected);
        let legacy = temp.path().join("legacy");
        prepare_gnome_integration_files(&legacy, 44).unwrap();
        assert_eq!(
            prepare_gnome_integration_files(&legacy, 45).unwrap_err(),
            GNOME_FILES_CONFLICT
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn gnome_setup_preserves_files_and_existing_shell_preferences() {
        use std::{fs, os::unix::fs::symlink};
        let temp = tempfile::tempdir().unwrap();
        let extension = temp.path().join("extensions").join(GNOME_EXTENSION_UUID);
        prepare_gnome_integration_files(&extension, 48).unwrap();
        prepare_gnome_integration_files(&extension, 48).unwrap();
        let script = extension.join("extension.js");
        let metadata = extension.join("metadata.json");
        let original = fs::read(&script).unwrap();
        assert!(original.starts_with(include_bytes!(
            "../assets/gnome-shell-extension/extension-modern.js"
        )));
        let before = fs::read(&metadata).unwrap();
        assert_eq!(
            prepare_gnome_integration_files(&extension, 44).unwrap_err(),
            GNOME_FILES_CONFLICT
        );
        assert_eq!(fs::read(&script).unwrap(), original);
        assert_eq!(fs::read(&metadata).unwrap(), before);
        fs::write(&script, "local edits").unwrap();
        assert_eq!(
            prepare_gnome_integration_files(&extension, 48).unwrap_err(),
            GNOME_FILES_CONFLICT
        );
        assert_eq!(fs::read(&script).unwrap(), b"local edits");
        fs::remove_file(&script).unwrap();
        let other = temp.path().join("other.js");
        fs::write(&other, &original).unwrap();
        symlink(&other, &script).unwrap();
        assert_eq!(
            prepare_gnome_integration_files(&extension, 48).unwrap_err(),
            GNOME_FILES_CONFLICT
        );
        assert_eq!(fs::read(other).unwrap(), original);
        let alias = temp.path().join("alias");
        symlink(&extension, &alias).unwrap();
        assert_eq!(
            prepare_gnome_integration_files(&alias, 48).unwrap_err(),
            GNOME_FILES_CONFLICT
        );

        let one = format!("['{GNOME_EXTENSION_UUID}']");
        assert_eq!(
            with_gnome_integration_enabled("@as []\n").unwrap(),
            Some(one.clone())
        );
        assert!(with_gnome_integration_enabled(&one).unwrap().is_none());
        let installed = r#"'first@example.com', "user's@other.com""#;
        assert_eq!(
            with_gnome_integration_enabled(&format!("[{installed}]\n")).unwrap(),
            Some(format!("[{installed}, '{GNOME_EXTENSION_UUID}']"))
        );
        assert!(with_gnome_integration_enabled("unavailable").is_err());
    }

    #[test]
    #[ignore = "isolated Xvfb with two disposable application windows"]
    fn lighting_follows_x11_focus_and_returns_to_the_same_desktop_scene() {
        use crate::ak820_rgb_apps::{Look, Rules, Target};
        use crate::ak820_rgb_source::Input;
        let reader = LinuxX11Applications::open().expect("display");
        let game = std::env::var("AK820_XVFB_GAME").unwrap();
        let other = std::env::var("AK820_XVFB_EDITOR").unwrap();
        let desktop = Look::Aurora.scene();
        let mut rules = Rules::default();
        rules
            .bind(
                Target::named("GameExample").unwrap(),
                Some(Look::Game),
                &desktop,
            )
            .unwrap();
        let mut source = Input::Applications {
            feeds: None,
            rules: rules.compile().unwrap(),
            demo: false,
            active: None,
        };
        for (elapsed, window, in_game) in [
            (0, &other, false),
            (100, &game, true),
            (200, &other, false),
            (300, &game, true),
            (400, &other, false),
        ] {
            assert!(Command::new("xdotool")
                .args(["windowfocus", window])
                .status()
                .unwrap()
                .success());
            let state = reader.active_status();
            let ForegroundState::Focused(app) = &state else {
                panic!("no focused application")
            };
            assert_eq!(
                app.executable,
                if in_game {
                    "GameExample"
                } else {
                    "DeskExample"
                }
            );
            assert!(!app.window_title.is_empty());
            let snapshot = ApplicationDiscoverySnapshot {
                foreground_status: ForegroundStatus {
                    backend: "X11".into(),
                    state,
                },
                ..Default::default()
            };
            with_test_application_discovery(snapshot, || {
                assert!(lighting_foreground().unwrap().window_title.is_empty());
                let frame = source.frame(&desktop, elapsed, 600).unwrap().unwrap();
                let expected = if in_game {
                    Look::Game.scene()
                } else {
                    desktop.clone()
                };
                assert_eq!(frame, expected.render(elapsed, 600).unwrap());
            });
        }
    }

    #[test]
    #[ignore = "requires a live X11 desktop"]
    fn live_x11_backend_opens_without_external_window_tools() {
        if std::env::var_os("DISPLAY").is_none() {
            return;
        }
        let status = match LinuxX11Applications::open() {
            Some(reader) => ForegroundStatus {
                backend: "Linux X11".to_owned(),
                state: reader.active_status(),
            },
            None => panic!("could not open DISPLAY"),
        };
        eprintln!("live X11 status: {status:?}");
        assert!(!matches!(
            status.state,
            ForegroundState::BackendUnavailable(_)
        ));
    }

    #[test]
    #[ignore = "requires an isolated live X11 display"]
    fn live_x11_backend_receives_root_property_events() {
        if std::env::var_os("DISPLAY").is_none() {
            return;
        }
        let reader = LinuxX11Applications::open().expect("could not open reader DISPLAY");
        let writer = LinuxX11Applications::open().expect("could not open writer DISPLAY");
        reader
            .subscribe_foreground_events()
            .expect("could not subscribe to root events");

        let root = unsafe { (writer.xlib.XDefaultRootWindow)(writer.display) };
        let property_name = CString::new("_ENTROPY_FOREGROUND_MONITOR_TEST").unwrap();
        let property = unsafe {
            (writer.xlib.XInternAtom)(writer.display, property_name.as_ptr(), x11_dl::xlib::False)
        };
        assert_ne!(property, 0, "could not intern test atom");
        let value: std::os::raw::c_ulong = 1;
        unsafe {
            (writer.xlib.XChangeProperty)(
                writer.display,
                root,
                property,
                x11_dl::xlib::XA_CARDINAL,
                32,
                x11_dl::xlib::PropModeReplace,
                (&value as *const std::os::raw::c_ulong).cast(),
                1,
            );
            (writer.xlib.XFlush)(writer.display);
        }

        assert!(reader
            .wait_for_foreground_event(1_000)
            .expect("X11 event wait failed"));
        unsafe {
            (writer.xlib.XDeleteProperty)(writer.display, root, property);
            (writer.xlib.XFlush)(writer.display);
        }
    }
}

/// System installation scan, separate from the running-window picker. An error
/// means detection unavailable, never "not installed".
pub(crate) fn installed_builtin_presets() -> Result<std::collections::BTreeSet<String>, String> {
    static INSTALLED: OnceLock<Result<std::collections::BTreeSet<String>, String>> =
        OnceLock::new();
    INSTALLED
        .get_or_init(scan_installed_builtin_presets)
        .clone()
}

#[cfg(target_os = "linux")]
fn scan_installed_builtin_presets() -> Result<std::collections::BTreeSet<String>, String> {
    let mut roots = Vec::new();
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        roots.push(PathBuf::from(data_home));
    } else if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/share"));
    }
    roots.extend(std::env::split_paths(
        &std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
    ));
    if !roots
        .iter()
        .any(|root| std::fs::read_dir(root.join("applications")).is_ok())
    {
        return Err("No readable desktop application catalog".to_owned());
    }
    Ok(match_builtin_presets_from_catalog(&linux_installed_apps()))
}

#[cfg(target_os = "linux")]
fn match_builtin_presets_from_catalog(
    catalog: &[DetectedApplication],
) -> std::collections::BTreeSet<String> {
    let mut found = std::collections::BTreeSet::new();
    for preset in crate::application_layouts::builtin_application_layout_presets() {
        let matches = catalog.iter().any(|application| {
            crate::application_layouts::executables_match(
                preset.executable,
                &application.executable,
            ) || crate::application_layouts::application_identities_match(
                std::iter::once(preset.executable).chain(preset.identities.iter().copied()),
                std::iter::once(application.executable.as_str())
                    .chain(application.identities.iter().map(String::as_str)),
            )
        });
        if matches {
            found.insert(preset.id.to_owned());
        }
    }
    found
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn scan_installed_builtin_presets() -> Result<std::collections::BTreeSet<String>, String> {
    use std::path::{Path, PathBuf};
    let mut roots: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(root) = std::env::var_os(key) {
                roots.push(PathBuf::from(root));
            }
        }
        if let Some(root) = std::env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(root).join("Programs"));
        }
        for key in ["APPDATA", "PROGRAMDATA"] {
            if let Some(root) = std::env::var_os(key) {
                roots.push(PathBuf::from(root).join("Microsoft/Windows/Start Menu/Programs"));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        roots.push(PathBuf::from("/Applications"));
        roots.push(PathBuf::from("/System/Applications"));
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join("Applications"));
        }
    }
    let mut names = std::collections::BTreeSet::new();
    let mut readable = false;
    fn collect(
        dir: &Path,
        depth: usize,
        names: &mut std::collections::BTreeSet<String>,
        readable: &mut bool,
    ) {
        if depth > 5 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        *readable = true;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let stem = Path::new(&name)
                .file_stem()
                .and_then(|part| part.to_str())
                .unwrap_or("");
            let ext = path
                .extension()
                .and_then(|part| part.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "exe" | "lnk" | "app") {
                names.insert(
                    stem.chars()
                        .filter(|ch| ch.is_ascii_alphanumeric())
                        .collect(),
                );
            }
            if path.is_dir() && ext != "app" {
                collect(&path, depth + 1, names, readable);
            }
        }
    }
    for root in roots {
        collect(&root, 0, &mut names, &mut readable);
    }
    if !readable {
        return Err("No readable system application directories".to_owned());
    }
    let mut found = std::collections::BTreeSet::new();
    for preset in crate::application_layouts::builtin_application_layout_presets() {
        let aliases: &[&str] = match preset.id {
            "obs_studio" => &["obs", "obs64", "obsstudio"],
            "visual_studio_code" => &["code", "visualstudiocode"],
            "blender" => &["blender"],
            "figma" => &["figma"],
            "adobe_photoshop" => &["photoshop", "adobephotoshop"],
            "audacity" => &["audacity"],
            "firefox" => &["firefox", "mozillafirefox"],
            "google_chrome" => &["chrome", "googlechrome"],
            "adobe_premiere_pro" => &["adobepremierepro", "premierepro"],
            "adobe_illustrator" => &["illustrator", "adobeillustrator"],
            "visual_studio" => &["devenv", "microsoftvisualstudio"],
            "intellij_idea" => &["idea64", "intellijidea"],
            "pycharm" => &["pycharm64", "pycharm"],
            "discord" => &["discord"],
            "streamlabs_desktop" => &["streamlabsdesktop", "streamlabsobs", "slobs"],
            _ => &[],
        };
        let versioned_name = match preset.id {
            "adobe_photoshop" => Some("adobephotoshop"),
            "adobe_premiere_pro" => Some("adobepremierepro"),
            "adobe_illustrator" => Some("adobeillustrator"),
            "visual_studio" => Some("microsoftvisualstudio"),
            "intellij_idea" => Some("intellijidea"),
            "pycharm" => Some("pycharm"),
            _ => None,
        };
        if aliases.iter().any(|alias| names.contains(*alias))
            || versioned_name.is_some_and(|prefix| {
                names.iter().any(|name| {
                    name.starts_with(prefix)
                        && name[prefix.len()..].chars().all(|ch| ch.is_ascii_digit())
                })
            })
        {
            found.insert(preset.id.to_owned());
        }
    }
    Ok(found)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn scan_installed_builtin_presets() -> Result<std::collections::BTreeSet<String>, String> {
    Err("System application catalog unsupported on this platform".to_owned())
}

#[cfg(all(test, target_os = "linux"))]
mod bounded_discovery_tests {
    use super::*;

    #[test]
    fn commands_bound_time_and_inherited_stdout() {
        let started = Instant::now();
        let result = command_stdout("sh", &["-c", "sleep 30 & exit 0"]);
        assert_eq!(result.unwrap_err(), "Application discovery timed out");
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn commands_bound_output_and_report_failure() {
        assert_eq!(
            command_stdout("sh", &["-c", "head -c 1100000 /dev/zero"]).unwrap_err(),
            "Application discovery output too large"
        );
        assert_eq!(
            command_stdout("sh", &["-c", "exit 1"]).unwrap_err(),
            "Application discovery unavailable"
        );
        assert_eq!(command_stdout("sh", &["-c", "printf ok"]).unwrap(), "ok");
    }
}
