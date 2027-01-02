#![cfg_attr(target_os = "macos", allow(unexpected_cfgs))]

use super::*;

// Pinned tray-icon/muda handlers are stored in OnceCell and cannot be
// replaced or cleared. Their process-lifetime closures therefore own no GUI.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
struct TrayGui {
    #[cfg(any(target_os = "linux", not(test)))]
    context: egui::Context,
    #[cfg(all(target_os = "windows", not(test)))]
    windows_hwnd: Option<isize>,
}
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
static TRAY_GUI: std::sync::Mutex<Option<TrayGui>> = std::sync::Mutex::new(None);
#[cfg(all(any(target_os = "windows", target_os = "macos"), not(test)))]
static TRAY_HANDLERS: std::sync::Once = std::sync::Once::new();

#[cfg(any(target_os = "windows", test))]
const AUTOSTART_WINDOWS_VALUE: &str = "AK Configurator";
#[cfg(any(target_os = "linux", test))]
const AUTOSTART_LINUX_FILE: &str = "ak-configurator.desktop";
#[cfg(any(target_os = "macos", test))]
const AUTOSTART_MACOS_FILE: &str = "com.dvino.ak-configurator.plist";
const AUTOSTART_MACOS_LABEL: &str = "com.dvino.ak-configurator";

#[cfg(target_os = "macos")]
use objc::{msg_send, sel, sel_impl};

fn should_keep_vial_unlock_visible(unlock_open: bool, unlock_polling: bool) -> bool {
    unlock_open || unlock_polling
}

fn should_handoff_close_to_helper(
    enabled: bool,
    allowed: bool,
    explicit_quit: bool,
    faulted: bool,
) -> bool {
    enabled && allowed && !explicit_quit && !faulted
}

#[cfg(target_os = "linux")]
fn linux_can_hide_window(display: Option<raw_window_handle::RawDisplayHandle>) -> bool {
    matches!(
        display,
        Some(
            raw_window_handle::RawDisplayHandle::Xlib(_)
                | raw_window_handle::RawDisplayHandle::Xcb(_)
        )
    )
}

/// Closing asks whether to keep running when something needs Entropy in the
/// background, or when a tray icon can bring the window back. Only Linux tells
/// about the tray: elsewhere only Text Expander does, as before.
fn close_to_tray_prompt_needed(text_expander_enabled: bool, tray_shows_icon: bool) -> bool {
    text_expander_enabled || tray_shows_icon
}

#[cfg(target_os = "linux")]
const LINUX_BACKGROUND_INPUT_GRACE_SECS: f64 = 1.0;

impl EntropyApp {
    #[cfg(target_os = "linux")]
    pub(crate) fn with_start_minimized_on_linux(mut self) -> Self {
        self.linux_start_minimized_pending = true;
        self
    }

    #[cfg(target_os = "linux")]
    pub(super) fn handle_linux_start_minimized(&mut self, ctx: &egui::Context) {
        if !self.linux_start_minimized_pending {
            return;
        }
        self.linux_start_minimized_pending = false;
        if linux_can_hide_window(self.parent_display_handle) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        } else {
            self.linux_hide_unavailable_status();
        }
    }

    #[cfg(target_os = "linux")]
    fn linux_hide_unavailable_status(&mut self) {
        self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
            "Сворачивание в трей недоступно в этом оконном окружении; окно остаётся открытым."
                .into()
        } else {
            "Hiding to the tray is unavailable on this window backend; the window remains open."
                .into()
        };
    }
    #[cfg(target_os = "windows")]
    pub(crate) fn with_start_hidden_to_tray(mut self) -> Self {
        self.windows_start_hidden_to_tray_pending = true;
        self
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn with_start_in_background(mut self) -> Self {
        self.linux_start_hidden_to_tray_pending = true;
        self
    }

    /// `--minimized` starts in the tray, or minimized without a panel to show
    /// the icon. On the first pass eframe has painted nothing yet, so a window
    /// that goes to the tray never shows.
    #[cfg(target_os = "linux")]
    pub(super) fn handle_linux_start_hidden_to_tray(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.linux_start_hidden_to_tray_pending) {
            self.hide_window_to_linux_tray(ctx);
        }
    }

    #[cfg(target_os = "linux")]
    fn hide_window_to_linux_tray(&mut self, ctx: &egui::Context) {
        self.minimize_window_to_tray(ctx);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn sync_linux_tray(&mut self, ctx: &egui::Context) {
        if self.linux_window_hidden_to_tray && !linux_tray_available() {
            self.restore_from_tray(ctx);
        }
    }

    // Wayland compositors do not tell clients that a window is minimized, so
    // eframe keeps running the whole UI at the visible cadence. Minimizing
    // moves keyboard focus away; getting it back, or direct input after a
    // grace period on compositors that ignore minimize, means the window is
    // in front of the user again.
    #[cfg(target_os = "linux")]
    pub(super) fn track_linux_background_window(&mut self, ctx: &egui::Context) {
        let Some(since) = self.linux_background_since else {
            return;
        };
        let (focused, user_input, now) = ctx.input(|i| {
            let user_input = i.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::PointerMoved(_)
                        | egui::Event::MouseWheel { .. }
                )
            });
            (i.focused, user_input, i.time)
        });
        if !focused {
            self.linux_background_focus_left = true;
        }
        if (focused && self.linux_background_focus_left)
            || (user_input && now - since >= LINUX_BACKGROUND_INPUT_GRACE_SECS)
        {
            self.linux_background_since = None;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn deferred_exit_has_pending_hid_writes(&self) -> bool {
        // Macros over the keyboard's memory stay dirty but will not be
        // written until edited, so they must not hold the window open.
        (self.keycode_picker.macros_dirty
            && !self
                .macro_memory_use()
                .is_some_and(|(used, capacity)| used > capacity))
            || self.combo_dirty
            || self.combo_term_dirty
            || self.keycode_picker.tap_dance_dirty
            || self.key_override_dirty
            || !self.pending_tap_hold_numeric_writes.is_empty()
            || self.qmk_settings_write_pending()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn defer_exit_until_hid_write_returns(&mut self, ctx: &egui::Context) -> bool {
        self.commit_pending_application_layout_edits();
        if self.rgb_exit_pending && self.rgb_exit_ready {
            return false;
        }
        if self.ak820_install_runtime.blocks_exit() {
            self.exit_after_hid_write = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
                "Дождитесь завершения обновления или отмените его.".into()
            } else {
                "Wait for the update to finish or cancel it.".into()
            };
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
            return true;
        }
        if !self.begin_rgb_exit() {
            self.flush_pending_qmk_setting_writes();
        }
        if !self.rgb_exit_pending
            && !self.hid_write_lifecycle_busy()
            && !self.deferred_exit_has_pending_hid_writes()
        {
            return false;
        }

        self.exit_after_hid_write = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn finish_deferred_exit_after_hid_write(&mut self, ctx: &egui::Context) {
        if !self.exit_after_hid_write {
            return;
        }

        if self.rgb_exit_pending {
            if self.vial_hid_task_active() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
                return;
            }
            // Keep the exit-only gate set until the process closes. The next
            // viewport Close event must pass through without starting work.
            self.exit_after_hid_write = false;
            self.rgb_exit_ready = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        self.flush_pending_qmk_setting_writes();
        if self.hid_write_lifecycle_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return;
        }

        // Keep unsaved state and its failure status for a later retry, but do
        // not block close forever when no transport remains to drain it.
        if self.hid_device.is_none() {
            self.exit_after_hid_write = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        self.flush_pending_tap_hold_numeric_writes();
        if self.hid_write_lifecycle_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return;
        }
        self.fallback_entropy_display_presets_before_exit();

        if self.deferred_exit_has_pending_hid_writes() {
            // Nothing writes it while the window is hidden: the edit waits for
            // the window (an open picker, an unlock), so bring it back.
            #[cfg(target_os = "linux")]
            if self.linux_hidden_to_tray {
                self.restore_from_tray(ctx);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return;
        }

        self.exit_after_hid_write = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn keep_vial_unlock_visible(&mut self, ctx: &egui::Context) {
        self.restore_from_tray(ctx);
        self.status_msg = crate::i18n::tr_catalog(
            self.app_settings.language,
            "status_messages.finish_unlock_before_closing",
        )
        .into();
        ctx.request_repaint();
    }

    pub(super) fn remember_main_window_size(&mut self, ctx: &egui::Context) {
        let viewport = ctx.input(|i| i.viewport().clone());
        if viewport.minimized == Some(true)
            || viewport.maximized == Some(true)
            || viewport.fullscreen == Some(true)
        {
            return;
        }

        let Some(size) = viewport.inner_rect.map(|rect| rect.size()) else {
            return;
        };
        if size.x < 800.0 || size.y < 500.0 || !size.x.is_finite() || !size.y.is_finite() {
            return;
        }

        let next = [size.x.round(), size.y.round()];
        let changed = self.app_settings.window_size.is_none_or(|current| {
            (current[0] - next[0]).abs() > 0.5 || (current[1] - next[1]).abs() > 0.5
        });
        if changed {
            self.app_settings.window_size = Some(next);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn poll_single_instance_signal(&mut self, ctx: &egui::Context) {
        // The signal persists on disk. Avoid reopening it at animation frame rate.
        let now = self.app_clock_now();
        if now < self.next_instance_signal_check {
            return;
        }
        self.next_instance_signal_check = now + 0.1;
        let signal = read_single_instance_signal();
        if signal.is_empty() || signal == self.last_single_instance_signal {
            return;
        }
        self.last_single_instance_signal = signal;
        self.status_msg = "AK Configurator reopened".into();
        self.restore_from_tray(ctx);
        if self.hid_device.is_none() && !matches!(self.connect_state, ConnectState::Loading { .. })
        {
            self.start_device_scan();
        }
        ctx.request_repaint();
    }

    pub(super) fn restore_from_tray(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "linux")]
        {
            self.linux_window_hidden_to_tray = false;
        }
        #[cfg(target_os = "windows")]
        {
            self.windows_window_hidden_to_tray = false;
        }
        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.windows_hwnd {
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
                };
                let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
        #[cfg(target_os = "macos")]
        {
            restore_macos_app_window(self.macos_ns_window);
            self.macos_window_hidden_to_menu_bar = false;
            self.macos_hidden_to_menu_bar_at = None;
            self.macos_app_was_hidden = false;
        }
        #[cfg(target_os = "linux")]
        {
            self.linux_background_since = None;
            self.linux_hidden_to_tray = false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    #[cfg(target_os = "windows")]
    pub(super) fn cache_windows_hwnd(&mut self, frame: &eframe::Frame, ctx: &egui::Context) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if self.windows_hwnd.is_some() {
            return;
        }
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                self.windows_hwnd = Some(win32.hwnd.get());
                if self.tray_icon.is_some() {
                    self.ensure_tray_icon(ctx);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    pub(super) fn handle_windows_start_hidden_to_tray(&mut self, ctx: &egui::Context) {
        if !self.windows_start_hidden_to_tray_pending || self.windows_hwnd.is_none() {
            return;
        }

        self.windows_start_hidden_to_tray_pending = false;
        self.minimize_window_to_tray(ctx);
    }

    #[cfg(target_os = "macos")]
    pub(super) fn cache_macos_ns_window(&mut self, frame: &eframe::Frame) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if self.macos_ns_window.is_some() {
            return;
        }
        if let Ok(handle) = frame.window_handle() {
            if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
                self.macos_ns_window = macos_ns_window_from_view(appkit.ns_view.as_ptr());
            }
        }
    }

    pub(super) fn file_operation_blocks_quit(&self, ctx: &egui::Context) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.pending_file_dialog.is_some() || self.import_pending() {
            return true;
        }
        super::ak820_offline_files::is_busy(ctx)
    }

    /// Explicit Quit from the menu/shortcut respects pending work, but never
    /// turns into a tray hide or a new background-helper handoff.
    pub(super) fn request_explicit_quit(&mut self, ctx: &egui::Context) {
        if self.file_operation_blocks_quit(ctx) {
            self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
                "Дождитесь завершения работы с файлом перед выходом"
            } else {
                "Wait for the file operation to finish before quitting"
            }
            .into();
            return;
        }
        if should_keep_vial_unlock_visible(self.unlock_open, self.vial_unlock_polling) {
            self.keep_vial_unlock_visible(ctx);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.ak820_install_runtime.blocks_exit() {
            self.defer_exit_until_hid_write_returns(ctx);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.guard_unsaved_scene_quit(ctx) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if super::ak820_offline_files::guard_quit(self, ctx) {
            return;
        }
        crate::cancel_background_helper_request();
        self.close_to_tray_prompt_open = false;
        self.force_close_requested = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.defer_exit_until_hid_write_returns(ctx) {
                return;
            }
        }
        save_app_settings(&self.app_settings);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn close_to_tray_prompt_needed(&self) -> bool {
        #[cfg(target_os = "linux")]
        let tray_shows_icon = self
            .linux_tray
            .as_ref()
            .map_or_else(crate::linux_tray::host_running, |tray| tray.online());
        #[cfg(not(target_os = "linux"))]
        let tray_shows_icon = false;
        close_to_tray_prompt_needed(self.app_settings.text_expander_enabled, tray_shows_icon)
    }

    pub(super) fn handle_close_to_tray(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.rgb_exit_pending && self.rgb_exit_ready {
            return;
        }
        if self.file_operation_blocks_quit(ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
                "Дождитесь завершения работы с файлом перед выходом"
            } else {
                "Wait for the file operation to finish before quitting"
            }
            .into();
            return;
        }

        if should_keep_vial_unlock_visible(self.unlock_open, self.vial_unlock_polling) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.keep_vial_unlock_visible(ctx);
            return;
        }

        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if self.consume_tray_quit_request() {
            if self.file_operation_blocks_quit(ctx) || self.guard_unsaved_scene_quit(ctx) {
                self.force_close_requested = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.restore_from_tray(ctx);
                return;
            }
            if super::ak820_offline_files::guard_quit(self, ctx) {
                self.force_close_requested = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.restore_from_tray(ctx);
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if self.defer_exit_until_hid_write_returns(ctx) {
                return;
            }
            return;
        }

        if self.force_close_requested {
            #[cfg(not(target_arch = "wasm32"))]
            if self.defer_exit_until_hid_write_returns(ctx) {
                return;
            }
            return;
        }

        if self.app_settings.minimize_to_tray_on_close
            || matches!(
                self.app_settings.close_to_tray_behavior,
                CloseToTrayBehavior::Tray
            )
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.minimize_window_to_tray(ctx);
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        if self.guard_unsaved_scene_quit(ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if super::ak820_offline_files::guard_quit(self, ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        if should_handoff_close_to_helper(
            crate::app::background_helper_enabled(),
            crate::background_helper_allowed(),
            self.force_close_requested,
            !self.ak820_os_indicator_handoff_allowed(),
        ) {
            if self.defer_exit_until_hid_write_returns(ctx) {
                return;
            }
            crate::request_background_helper();
            return;
        }

        match self.app_settings.close_to_tray_behavior {
            CloseToTrayBehavior::Ask if self.close_to_tray_prompt_needed() => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_to_tray_prompt_open = true;
                self.close_to_tray_prompt_remember = false;
                ctx.request_repaint();
            }
            CloseToTrayBehavior::Ask | CloseToTrayBehavior::Close | CloseToTrayBehavior::Tray => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.defer_exit_until_hid_write_returns(ctx);
                }
            }
        }
    }

    pub(super) fn minimize_window_to_tray(&mut self, ctx: &egui::Context) {
        if should_keep_vial_unlock_visible(self.unlock_open, self.vial_unlock_polling) {
            self.keep_vial_unlock_visible(ctx);
            return;
        }

        #[cfg(target_os = "linux")]
        let background_status = "AK Configurator is running in background";
        #[cfg(target_os = "macos")]
        let background_status = "AK Configurator is running in the menu bar";
        #[cfg(all(not(target_os = "linux"), not(target_os = "macos")))]
        let background_status = "AK Configurator is running in the tray";

        #[cfg(any(target_os = "windows", target_os = "macos"))]
        self.ensure_tray_icon(ctx);

        #[cfg(target_os = "windows")]
        {
            if self.tray_icon.is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                return;
            }
            if let Some(hwnd) = self.windows_hwnd {
                unsafe {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
                    ShowWindow(hwnd as windows_sys::Win32::Foundation::HWND, SW_HIDE);
                }
                // eframe reveals its native window after the first rendered frame.
                // Queue the matching viewport command so startup-to-tray stays hidden
                // when that post-render reveal runs after the direct Win32 hide.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                self.windows_window_hidden_to_tray = true;
                self.status_msg = background_status.into();
            }
        }
        #[cfg(target_os = "linux")]
        {
            // Winit cannot hide or restore a Wayland window. Never mark it hidden
            // or minimize it: Wayland cannot programmatically unminimize either.
            if !linux_can_hide_window(self.parent_display_handle) {
                self.linux_window_hidden_to_tray = false;
                self.linux_hide_unavailable_status();
                return;
            }
            self.ensure_tray_icon(ctx);
            // A desktop without a StatusNotifier host has no restore affordance.
            // Leave its window accessible instead of hiding it permanently.
            if linux_tray_available() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                self.linux_window_hidden_to_tray = true;
                self.linux_hidden_to_tray = true;
                self.linux_background_since = Some(ctx.input(|i| i.time));
                self.linux_background_focus_left = false;
                self.status_msg = background_status.into();
            } else {
                self.restore_from_tray(ctx);
                self.status_msg = "No system tray host is available".into();
            }
        }
        #[cfg(target_os = "macos")]
        {
            if self.tray_icon.is_none() {
                self.restore_from_tray(ctx);
                return;
            }
            self.macos_window_hidden_to_menu_bar = true;
            self.macos_hidden_to_menu_bar_at = Some(std::time::Instant::now());
            self.macos_app_was_hidden = true;
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            #[cfg(target_os = "macos")]
            hide_macos_app();
            self.status_msg = background_status.into();
        }
    }

    fn persist_close_to_tray_behavior(&mut self, behavior: CloseToTrayBehavior) {
        self.app_settings.close_to_tray_behavior = behavior;
        self.app_settings.minimize_to_tray_on_close = matches!(behavior, CloseToTrayBehavior::Tray);
        if !self.app_settings.minimize_to_tray_on_close {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            {
                self.tray_icon = None;
            }
            #[cfg(target_os = "linux")]
            {
                self.linux_tray = None;
            }
        }
        save_app_settings(&self.app_settings);
    }

    pub(super) fn draw_close_to_tray_prompt(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        self.draw_unsaved_scene_quit(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        super::ak820_offline_files::draw_unsaved_decision(self, ctx);
        if !self.close_to_tray_prompt_open {
            return;
        }

        let dark = ctx.global_style().visuals.dark_mode;
        let screen_rect = ctx.content_rect();
        egui::Area::new(egui::Id::unique("close_to_tray_prompt_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen_rect.min)
            .show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, screen_rect.size());
                ui.interact(
                    rect,
                    egui::Id::unique("close_to_tray_prompt_blocker"),
                    egui::Sense::click_and_drag(),
                );
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    Color32::from_black_alpha(crate::ui_style::modal_backdrop_alpha(dark)),
                );
            });

        let lang = self.app_settings.language;
        #[cfg(target_os = "linux")]
        let (title, body, remember, close_label, tray_label, cancel_label) =
            linux_close_to_tray_prompt_copy(
                lang,
                text_expander_through_ibus(
                    self.app_settings.text_expander_enabled,
                    self.ibus_registration.get(),
                ),
            );
        #[cfg(target_os = "macos")]
        let (title, body, remember, close_label, tray_label, cancel_label) = match lang {
            crate::i18n::Language::Russian => (
                "Закрыть AK Configurator?",
                "Text Expander и фоновые функции остановятся, если закрыть приложение",
                "Запомнить выбор",
                "Закрыть",
                "В менюбар",
                "Отмена",
            ),
            crate::i18n::Language::English => (
                "Close AK Configurator?",
                "Closing the app will stop Text Expander and other background tasks",
                "Remember my choice",
                "Close",
                "Keep in menu bar",
                "Cancel",
            ),
        };
        #[cfg(all(not(target_os = "linux"), not(target_os = "macos")))]
        let (title, body, remember, close_label, tray_label, cancel_label) = match lang {
            crate::i18n::Language::Russian => (
                "Закрыть AK Configurator?",
                "Text Expander и фоновые функции остановятся, если закрыть приложение",
                "Запомнить выбор",
                "Закрыть",
                "Свернуть в трей",
                "Отмена",
            ),
            crate::i18n::Language::English => (
                "Close AK Configurator?",
                "Closing the app will stop Text Expander and other background tasks",
                "Remember my choice",
                "Close",
                "Minimize to tray",
                "Cancel",
            ),
        };

        let mut close_app = false;
        let mut minimize_to_tray = false;
        let mut cancel = false;

        let panel_size = Vec2::new(460.0, 176.0);
        let frame = crate::ui_style::modal_window_frame(ctx.global_style().as_ref(), dark);
        egui::Window::new("")
            .id(egui::Id::unique("close_to_tray_prompt_window"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .movable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            // The panel is the content; egui sizes a window with its frame.
            .fixed_size(panel_size + frame.total_margin().sum())
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_min_size(panel_size);
                let rect = egui::Rect::from_min_size(ui.min_rect().min, panel_size);
                let painter = ui.painter().clone();

                let close_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 22.0, rect.top() + 22.0),
                    Vec2::new(26.0, 26.0),
                );
                let close_resp = ui.interact(
                    close_rect,
                    egui::Id::unique("close_to_tray_prompt_x"),
                    egui::Sense::click(),
                );
                if close_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if close_resp.clicked() {
                    cancel = true;
                }
                painter.text(
                    close_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    FontId::proportional(24.0),
                    app_muted_text(dark),
                );

                painter.text(
                    egui::pos2(rect.center().x, rect.top() + 25.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    FontId::proportional(18.0),
                    ui.visuals().text_color(),
                );

                let body_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.center().x, rect.top() + 72.0),
                    Vec2::new(400.0, 28.0),
                );
                crate::ui_style::allocate_ui_at_rect(ui, body_rect, |ui| {
                    ui.add_sized(
                        body_rect.size(),
                        egui::Label::new(
                            RichText::new(body)
                                .size(12.5)
                                .color(ui.visuals().text_color()),
                        )
                        .wrap()
                        .halign(egui::Align::Center),
                    );
                });

                let checkbox_size = 13.0;
                let remember_gap = 7.0;
                let remember_font = FontId::proportional(12.5);
                let remember_text_width = ui.fonts_mut(|f| {
                    f.layout_no_wrap(
                        remember.to_owned(),
                        remember_font.clone(),
                        ui.visuals().text_color(),
                    )
                    .size()
                    .x
                });
                let remember_width = checkbox_size + remember_gap + remember_text_width;
                let remember_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.center().x, rect.top() + 105.0),
                    Vec2::new(remember_width, 24.0),
                );
                let remember_resp = ui.interact(
                    remember_rect,
                    egui::Id::unique("close_to_tray_prompt_remember"),
                    egui::Sense::click(),
                );
                if remember_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if remember_resp.clicked() {
                    self.close_to_tray_prompt_remember = !self.close_to_tray_prompt_remember;
                }
                let check_rect = egui::Rect::from_min_size(
                    egui::pos2(
                        remember_rect.left(),
                        remember_rect.center().y - checkbox_size * 0.5,
                    ),
                    Vec2::splat(checkbox_size),
                );
                painter.rect(
                    check_rect,
                    3.0,
                    if self.close_to_tray_prompt_remember {
                        app_accent()
                    } else {
                        app_surface_fill(dark)
                    },
                    crate::ui_style::modal_outline_stroke(dark),
                    egui::StrokeKind::Inside,
                );
                if self.close_to_tray_prompt_remember {
                    painter.text(
                        check_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "✓",
                        FontId::proportional(10.0),
                        app_window_fill(dark),
                    );
                }
                painter.text(
                    egui::pos2(check_rect.right() + remember_gap, remember_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    remember,
                    remember_font,
                    ui.visuals().text_color(),
                );

                let close_size = Vec2::new(104.0, 32.0);
                let tray_size = Vec2::new(142.0, 32.0);
                let cancel_size = Vec2::new(104.0, 32.0);
                let gap = 8.0;
                let total_width = close_size.x + tray_size.x + cancel_size.x + gap * 2.0;
                let top = rect.top() + 132.0;
                let mut left = rect.center().x - total_width * 0.5;

                let close_button_rect =
                    egui::Rect::from_min_size(egui::pos2(left, top), close_size);
                left += close_size.x + gap;
                let tray_rect = egui::Rect::from_min_size(egui::pos2(left, top), tray_size);
                left += tray_size.x + gap;
                let cancel_rect = egui::Rect::from_min_size(egui::pos2(left, top), cancel_size);

                crate::ui_style::allocate_ui_at_rect(ui, close_button_rect, |ui| {
                    if crate::ui_style::modern_button(ui, close_label, close_size, true).clicked() {
                        close_app = true;
                    }
                });
                crate::ui_style::allocate_ui_at_rect(ui, tray_rect, |ui| {
                    if crate::ui_style::modern_button(ui, tray_label, tray_size, true).clicked() {
                        minimize_to_tray = true;
                    }
                });
                crate::ui_style::allocate_ui_at_rect(ui, cancel_rect, |ui| {
                    if crate::ui_style::modern_button(ui, cancel_label, cancel_size, true).clicked()
                    {
                        cancel = true;
                    }
                });
            });

        if close_app {
            if self.close_to_tray_prompt_remember {
                self.persist_close_to_tray_behavior(CloseToTrayBehavior::Close);
            }
            self.close_to_tray_prompt_open = false;
            self.request_explicit_quit(ctx);
        } else if minimize_to_tray {
            if self.close_to_tray_prompt_remember {
                self.persist_close_to_tray_behavior(CloseToTrayBehavior::Tray);
            }
            self.close_to_tray_prompt_open = false;
            self.minimize_window_to_tray(ctx);
        } else if cancel {
            self.close_to_tray_prompt_open = false;
        }
    }

    pub(super) fn set_launch_at_startup(&mut self, enabled: bool, launch_minimized: bool) -> bool {
        Self::update_launch_registration(enabled, launch_minimized)
    }

    // Only the installed desktop can be registered. Tests, the isolated
    // example and smoke runs never touch the user's login configuration.
    #[cfg(test)]
    pub(super) fn update_launch_registration(_enabled: bool, _launch_minimized: bool) -> bool {
        false
    }

    #[cfg(not(test))]
    pub(super) fn update_launch_registration(enabled: bool, launch_minimized: bool) -> bool {
        if crate::isolated_runtime() {
            return false;
        }
        #[cfg(target_os = "windows")]
        {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            let exe_arg =
                with_launch_minimized_arg(format!("\"{}\"", exe.display()), launch_minimized);
            let status = if enabled {
                std::process::Command::new("reg")
                    .args([
                        "add",
                        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                        "/v",
                        AUTOSTART_WINDOWS_VALUE,
                        "/t",
                        "REG_SZ",
                        "/d",
                        &exe_arg,
                        "/f",
                    ])
                    .output()
            } else {
                std::process::Command::new("reg")
                    .args([
                        "delete",
                        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                        "/v",
                        AUTOSTART_WINDOWS_VALUE,
                        "/f",
                    ])
                    .output()
            };
            status.map(|output| output.status.success()).unwrap_or(false)
        }
        #[cfg(target_os = "linux")]
        {
            let Some(autostart_dir) = dirs::config_dir().map(|dir| dir.join("autostart")) else {
                return false;
            };
            let desktop_path = autostart_dir.join(AUTOSTART_LINUX_FILE);
            if !enabled {
                return match std::fs::remove_file(&desktop_path) {
                    Ok(()) => true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                    Err(e) => {
                        log::warn!("failed to remove autostart entry: {e}");
                        false
                    }
                };
            }

            let exe = std::env::var_os("APPIMAGE")
                .filter(|path| !path.is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| std::env::current_exe().ok());
            let Some(exe) = exe else {
                return false;
            };

            if let Err(e) = std::fs::create_dir_all(&autostart_dir) {
                log::warn!("failed to create autostart directory: {e}");
                return false;
            }

            let Some(exe) = exe.to_str().filter(|path| !path.chars().any(char::is_control)) else {
                return false;
            };
            let exec = with_launch_minimized_arg(
                desktop_exec_arg(exe),
                launch_minimized,
            );
            let desktop_entry = format!(
                "[Desktop Entry]\nType=Application\nName=AK Configurator\nComment=AK820 keyboard configuration\nExec={exec}\nTerminal=false\nStartupNotify=false\nX-GNOME-Autostart-enabled=true\n"
            );
            if let Err(e) = write_login_entry(&desktop_path, &desktop_entry) {
                log::warn!("failed to write autostart entry: {e}");
                return false;
            }
            true
        }
        #[cfg(target_os = "macos")]
        {
            let Some(launch_agents_dir) =
                dirs::home_dir().map(|dir| dir.join("Library").join("LaunchAgents"))
            else {
                return false;
            };
            let plist_path = launch_agents_dir.join(AUTOSTART_MACOS_FILE);
            if !enabled {
                return match std::fs::remove_file(&plist_path) {
                    Ok(()) => true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                    Err(e) => {
                        log::warn!("failed to remove macOS launch agent: {e}");
                        false
                    }
                };
            }

            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            let program_arguments = macos_launch_agent_program_arguments(&exe, launch_minimized);

            if let Err(e) = std::fs::create_dir_all(&launch_agents_dir) {
                log::warn!("failed to create macOS LaunchAgents directory: {e}");
                return false;
            }

            let plist = macos_launch_agent_plist(&program_arguments);
            if let Err(e) = write_login_entry(&plist_path, &plist) {
                log::warn!("failed to write macOS launch agent: {e}");
                return false;
            }
            true
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            let _ = (enabled, launch_minimized);
            false
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(super) fn native_tray_available(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            linux_tray_available()
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            self.tray_icon.is_some()
        }
    }

    // Native menus cache their labels. Only rebuild a tray that was already
    // present. Do not clear queued Quit/Restore requests when relabelling it.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(super) fn refresh_tray_language(&mut self, ctx: &egui::Context) {
        if !self.native_tray_available() {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            let old = LINUX_TRAY.lock().unwrap_or_else(|e| e.into_inner()).take();
            drop(old);
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            self.tray_icon = None;
        }
        self.ensure_tray_icon(ctx);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn ensure_tray_icon(&mut self, ctx: &egui::Context) {
        #[cfg(not(test))]
        {
            *TRAY_GUI.lock().unwrap_or_else(|e| e.into_inner()) = Some(TrayGui {
                context: ctx.clone(),
            });
            let mut tray = LINUX_TRAY.lock().unwrap_or_else(|e| e.into_inner());
            if tray
                .as_ref()
                .is_some_and(|tray| !tray.available.load(std::sync::atomic::Ordering::Acquire))
            {
                *tray = None;
            }
            if tray.is_none() {
                match create_linux_tray(self.app_settings.language) {
                    Ok(connection) => *tray = Some(connection),
                    Err(error) => log::warn!("failed to create Linux tray icon: {error}"),
                }
            }
        }
        #[cfg(test)]
        let _ = (self, ctx);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn release_tray_before_gui_drop(&mut self) {
        *TRAY_GUI.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let tray = LINUX_TRAY.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(tray);
        TRAY_RESTORE_REQUESTED.store(false, std::sync::atomic::Ordering::Relaxed);
        TRAY_QUIT_REQUESTED.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(target_os = "linux")]
    pub(super) fn poll_tray_events(&mut self, _ctx: &egui::Context) {
        // zbus dispatches SNI methods on its executor and wakes egui directly.
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub(super) fn ensure_tray_icon(&mut self, ctx: &egui::Context) {
        // Unit tests exercise close policy without creating native tray state
        // or installing process-global callbacks.
        #[cfg(test)]
        {
            let _ = (self, ctx);
        }

        #[cfg(not(test))]
        {
            *TRAY_GUI.lock().unwrap_or_else(|e| e.into_inner()) = Some(TrayGui {
                context: ctx.clone(),
                #[cfg(target_os = "windows")]
                windows_hwnd: self.windows_hwnd,
            });
            if self.tray_icon.is_some() {
                return;
            }
            let Some(icon) = crate::app_icon::SMALL.tray() else {
                return;
            };
            TRAY_HANDLERS.call_once(|| {
                tray_icon::TrayIconEvent::set_event_handler(Some(|event| {
                    use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
                    match event {
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                        | TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } => {
                            let target = {
                                let relay = TRAY_GUI.lock().unwrap_or_else(|e| e.into_inner());
                                relay.as_ref().map(|gui| {
                                    (gui.context.clone(), {
                                        #[cfg(target_os = "windows")]
                                        {
                                            gui.windows_hwnd
                                        }
                                        #[cfg(target_os = "macos")]
                                        {
                                            ()
                                        }
                                    })
                                })
                            };
                            let Some((context, hwnd)) = target else {
                                return;
                            };
                            TRAY_RESTORE_REQUESTED
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                            #[cfg(target_os = "windows")]
                            if let Some(hwnd) = hwnd {
                                unsafe {
                                    use windows_sys::Win32::UI::WindowsAndMessaging::{
                                        SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
                                    };
                                    let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
                                    ShowWindow(hwnd, SW_SHOW);
                                    ShowWindow(hwnd, SW_RESTORE);
                                    SetForegroundWindow(hwnd);
                                }
                            }
                            context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                            context.send_viewport_cmd(egui::ViewportCommand::Focus);
                            context.request_repaint();
                        }
                        _ => {}
                    }
                }));
                tray_icon::menu::MenuEvent::set_event_handler(Some(
                    |event: tray_icon::menu::MenuEvent| {
                        if event.id == "entropy_tray_quit" {
                            let target = {
                                let relay = TRAY_GUI.lock().unwrap_or_else(|e| e.into_inner());
                                relay.as_ref().map(|gui| {
                                    (gui.context.clone(), {
                                        #[cfg(target_os = "windows")]
                                        {
                                            gui.windows_hwnd
                                        }
                                        #[cfg(target_os = "macos")]
                                        {
                                            ()
                                        }
                                    })
                                })
                            };
                            let Some((context, hwnd)) = target else {
                                return;
                            };
                            TRAY_QUIT_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
                            #[cfg(target_os = "windows")]
                            if let Some(hwnd) = hwnd {
                                request_windows_window_close_from_tray(hwnd);
                            }
                            context.request_repaint();
                        }
                    },
                ));
            });
            let tray_menu = tray_icon::menu::Menu::new();
            let quit_item = tray_icon::menu::MenuItem::with_id(
                "entropy_tray_quit",
                crate::i18n::tr_catalog(self.app_settings.language, "tray.quit"),
                true,
                None,
            );
            if let Err(e) = tray_menu.append(&quit_item) {
                log::warn!("failed to create tray menu: {e}");
            }
            match tray_icon::TrayIconBuilder::new()
                .with_tooltip("AK Configurator")
                .with_menu(Box::new(tray_menu))
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(true)
                .with_icon(icon)
                .build()
            {
                Ok(icon) => self.tray_icon = Some(icon),
                Err(e) => log::warn!("failed to create tray icon: {e}"),
            }
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub(super) fn release_tray_before_gui_drop(&mut self) {
        // Clear the target for subsequent callbacks and drop the tray before
        // GUI teardown. An already-running callback may retain its own clone;
        // this mutex is not a callback join mechanism.
        *TRAY_GUI.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.tray_icon = None;
        TRAY_RESTORE_REQUESTED.store(false, std::sync::atomic::Ordering::Relaxed);
        TRAY_QUIT_REQUESTED.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    fn consume_tray_quit_request(&mut self) -> bool {
        if !TRAY_QUIT_REQUESTED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        crate::cancel_background_helper_request();
        self.force_close_requested = true;
        save_app_settings(&self.app_settings);
        true
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(super) fn handle_tray_quit_request(&mut self, ctx: &egui::Context) {
        if should_keep_vial_unlock_visible(self.unlock_open, self.vial_unlock_polling)
            && TRAY_QUIT_REQUESTED.swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            self.keep_vial_unlock_visible(ctx);
            return;
        }

        if self.consume_tray_quit_request() {
            if self.file_operation_blocks_quit(ctx) || self.guard_unsaved_scene_quit(ctx) {
                self.force_close_requested = false;
                self.restore_from_tray(ctx);
                return;
            }
            if super::ak820_offline_files::guard_quit(self, ctx) {
                self.force_close_requested = false;
                self.restore_from_tray(ctx);
                return;
            }
            #[cfg(target_os = "windows")]
            {
                if let Some(hwnd) = self.windows_hwnd {
                    request_windows_window_close_from_tray(hwnd);
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            #[cfg(not(target_os = "windows"))]
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(super) fn handle_tray_restore_request(&mut self, ctx: &egui::Context) {
        if TRAY_RESTORE_REQUESTED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.restore_from_tray(ctx);
            ctx.request_repaint();
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn handle_macos_dock_reopen(&mut self, ctx: &egui::Context) {
        let app_is_hidden = macos_app_is_hidden();
        if self.macos_window_hidden_to_menu_bar {
            let recently_hidden = self.macos_hidden_to_menu_bar_at.is_some_and(|hidden_at| {
                hidden_at.elapsed() < std::time::Duration::from_millis(500)
            });
            if recently_hidden {
                self.macos_app_was_hidden = true;
                return;
            }
            if !app_is_hidden && self.macos_app_was_hidden {
                self.restore_from_tray(ctx);
                ctx.request_repaint();
            }
        }
        self.macos_app_was_hidden = app_is_hidden;
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub(super) fn poll_tray_events(&mut self, ctx: &egui::Context) {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => self.restore_from_tray(ctx),
                _ => {}
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn request_windows_window_close_from_tray(hwnd: isize) {
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            PostMessageW, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow, WM_CLOSE,
        };

        let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
}

#[cfg(target_os = "macos")]
fn macos_shared_application() -> Option<*mut objc::runtime::Object> {
    unsafe {
        let ns_application = objc::runtime::Class::get("NSApplication")?;
        let app: *mut objc::runtime::Object = msg_send![ns_application, sharedApplication];
        (!app.is_null()).then_some(app)
    }
}

#[cfg(target_os = "macos")]
fn macos_ns_window_from_view(ns_view: *mut std::ffi::c_void) -> Option<usize> {
    unsafe {
        let ns_view = ns_view.cast::<objc::runtime::Object>();
        if ns_view.is_null() {
            return None;
        }
        let window: *mut objc::runtime::Object = msg_send![ns_view, window];
        (!window.is_null()).then_some(window as usize)
    }
}

#[cfg(target_os = "macos")]
fn restore_macos_app_window(ns_window: Option<usize>) {
    unsafe {
        let Some(app) = macos_shared_application() else {
            return;
        };
        let nil: *mut objc::runtime::Object = std::ptr::null_mut();
        let _: () = msg_send![app, unhide: nil];
        let _: () = msg_send![app, activateIgnoringOtherApps: objc::runtime::YES];

        let Some(ns_window) = ns_window else {
            return;
        };
        let window = ns_window as *mut objc::runtime::Object;
        if window.is_null() {
            return;
        }
        let _: () = msg_send![window, makeKeyAndOrderFront: nil];
        let _: () = msg_send![window, orderFrontRegardless];
    }
}

#[cfg(target_os = "macos")]
fn hide_macos_app() {
    unsafe {
        let Some(app) = macos_shared_application() else {
            return;
        };
        let nil: *mut objc::runtime::Object = std::ptr::null_mut();
        let _: () = msg_send![app, hide: nil];
    }
}

#[cfg(target_os = "macos")]
fn macos_app_is_hidden() -> bool {
    unsafe {
        let Some(app) = macos_shared_application() else {
            return false;
        };
        let hidden: objc::runtime::BOOL = msg_send![app, isHidden];
        hidden == objc::runtime::YES
    }
}

#[cfg(all(not(test), any(target_os = "linux", target_os = "macos")))]
fn write_login_entry(path: &std::path::Path, value: &str) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or_else(|| std::io::Error::other("Missing parent"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(value.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn desktop_exec_arg(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}

fn with_launch_minimized_arg(command: String, launch_minimized: bool) -> String {
    if launch_minimized {
        format!("{command} {}", crate::LAUNCH_MINIMIZED_ARG)
    } else {
        command
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_launch_agent_program_arguments(
    exe: &std::path::Path,
    launch_minimized: bool,
) -> Vec<String> {
    if let Some(app_bundle) = exe.ancestors().find(|path| {
        path.extension()
            .is_some_and(|ext| ext == std::ffi::OsStr::new("app"))
    }) {
        let mut arguments = vec![
            "/usr/bin/open".to_string(),
            "-n".to_string(),
            app_bundle.to_string_lossy().into_owned(),
        ];
        if launch_minimized {
            arguments.extend([
                "--args".to_string(),
                crate::LAUNCH_MINIMIZED_ARG.to_string(),
            ]);
        }
        return arguments;
    }

    let mut arguments = vec![exe.to_string_lossy().into_owned()];
    if launch_minimized {
        arguments.push(crate::LAUNCH_MINIMIZED_ARG.to_string());
    }
    arguments
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_launch_agent_plist(program_arguments: &[String]) -> String {
    let mut arguments_xml = String::new();
    for argument in program_arguments {
        arguments_xml.push_str("        <string>");
        arguments_xml.push_str(&plist_xml_escape(argument));
        arguments_xml.push_str("</string>\n");
    }

    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" ",
            "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\">\n",
            "<dict>\n",
            "    <key>Label</key>\n",
            "    <string>{label}</string>\n",
            "    <key>ProgramArguments</key>\n",
            "    <array>\n",
            "{arguments_xml}",
            "    </array>\n",
            "    <key>RunAtLoad</key>\n",
            "    <true/>\n",
            "</dict>\n",
            "</plist>\n"
        ),
        arguments_xml = arguments_xml,
        label = AUTOSTART_MACOS_LABEL
    )
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn plist_xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Whether Text Expander keeps running once Entropy closes; `None` with it
/// off. On Linux it lives only in the Entropy IBus engine, so what counts is
/// that IBus has the engine to load, not whether this process was started
/// with IBus input-module variables.
#[cfg(target_os = "linux")]
fn text_expander_through_ibus(
    enabled: bool,
    registration: crate::linux_setup::IbusRegistration,
) -> Option<bool> {
    enabled.then_some(registration.user || registration.system)
}

#[cfg(target_os = "linux")]
/// `input_method_backend` is `None` with Text Expander off: the prompt then
/// only comes up because the tray can bring the window back.
fn linux_close_to_tray_prompt_copy(
    lang: crate::i18n::Language,
    input_method_backend: Option<bool>,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match (lang, input_method_backend) {
        (crate::i18n::Language::Russian, Some(true)) => (
            "Закрыть AK Configurator?",
            "Text Expander продолжит работать через IBus после закрытия приложения",
            "Запомнить выбор",
            "Закрыть",
            "В фон",
            "Отмена",
        ),
        (crate::i18n::Language::English, Some(true)) => (
            "Close AK Configurator?",
            "Text Expander keeps running through IBus after the app closes",
            "Remember my choice",
            "Close",
            "Keep running",
            "Cancel",
        ),
        (crate::i18n::Language::Russian, Some(false)) => (
            "Закрыть AK Configurator?",
            "Для Text Expander нужна служба IBus. Окно приложения можно закрыть.",
            "Запомнить выбор",
            "Закрыть",
            "В фон",
            "Отмена",
        ),
        (crate::i18n::Language::English, Some(false)) => (
            "Close AK Configurator?",
            "Text Expander needs IBus. You can close the app window.",
            "Remember my choice",
            "Close",
            "Keep running",
            "Cancel",
        ),
        (crate::i18n::Language::Russian, None) => (
            "Закрыть AK Configurator?",
            "При выходе фоновые задачи остановятся",
            "Запомнить выбор",
            "Закрыть",
            "В фон",
            "Отмена",
        ),
        (crate::i18n::Language::English, None) => (
            "Close AK Configurator?",
            "Quitting the app stops background tasks",
            "Remember my choice",
            "Close",
            "Keep running",
            "Cancel",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_signal_checks_skip_intermediate_animation_frames() {
        let mut app = EntropyApp::new_inert_for_test();
        let ctx = egui::Context::default();
        app.test_set_app_clock(1.0);
        app.poll_single_instance_signal(&ctx);
        let deadline = app.next_instance_signal_check;
        assert!(deadline > 1.0);
        app.test_set_app_clock(1.016);
        app.poll_single_instance_signal(&ctx);
        assert_eq!(deadline, app.next_instance_signal_check);
        app.test_set_app_clock(deadline);
        app.poll_single_instance_signal(&ctx);
        assert!(app.next_instance_signal_check > deadline);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_desktop_exec_arg_quotes_paths_and_escapes_field_codes() {
        for (value, expected) in [
            ("", "\"\""),
            ("/opt/ak", "\"/opt/ak\""),
            ("/opt/AK Configurator", "\"/opt/AK Configurator\""),
            ("/home/Юзер/ak", "\"/home/Юзер/ak\""),
            ("%f %U", "\"%%f %%U\""),
            (r"a\b", r#""a\\b""#),
            (r#"a"b`$%c"#, r#""a\"b\`\$%%c""#),
        ] {
            assert_eq!(desktop_exec_arg(value), expected, "input {value:?}");
        }
    }

    #[cfg(target_os = "linux")]
    fn wayland_display() -> raw_window_handle::RawDisplayHandle {
        raw_window_handle::RawDisplayHandle::Wayland(raw_window_handle::WaylandDisplayHandle::new(
            std::ptr::NonNull::dangling(),
        ))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_backend_policy_uses_actual_handle_and_fails_closed() {
        use raw_window_handle::{RawDisplayHandle, XcbDisplayHandle, XlibDisplayHandle};
        assert!(linux_can_hide_window(Some(RawDisplayHandle::Xlib(
            XlibDisplayHandle::new(None, 0)
        ))));
        assert!(linux_can_hide_window(Some(RawDisplayHandle::Xcb(
            XcbDisplayHandle::new(None, 0)
        ))));
        assert!(!linux_can_hide_window(Some(wayland_display())));
        assert!(!linux_can_hide_window(None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wayland_close_and_tray_action_keep_window_accessible() {
        let mut app = EntropyApp::new_inert_for_test();
        app.parent_display_handle = Some(wayland_display());
        app.app_settings.minimize_to_tray_on_close = true;
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let output = crate::app::discard_texture_deltas(ctx.run_ui(input, |_ui| app.handle_close_to_tray(&ctx)));
        let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        assert!(!commands.contains(&egui::ViewportCommand::Visible(false)));
        assert!(!commands.contains(&egui::ViewportCommand::Minimized(true)));
        assert!(!app.linux_window_hidden_to_tray);
        assert!(app.status_msg.contains("unavailable"));
        let output = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
            app.minimize_window_to_tray(&ctx)
        }));
        assert!(!output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::Minimized(true)));
        assert!(!app.linux_window_hidden_to_tray);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_start_minimized_only_uses_x11_and_runs_once() {
        use raw_window_handle::{RawDisplayHandle, XlibDisplayHandle};
        for (handle, expected) in [
            (Some(wayland_display()), false),
            (None, false),
            (
                Some(RawDisplayHandle::Xlib(XlibDisplayHandle::new(None, 0))),
                true,
            ),
        ] {
            let mut app = EntropyApp::new_inert_for_test().with_start_minimized_on_linux();
            app.parent_display_handle = handle;
            let ctx = egui::Context::default();
            let output = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                app.handle_linux_start_minimized(&ctx)
            }));
            assert_eq!(
                output.viewport_output[&egui::ViewportId::ROOT]
                    .commands
                    .contains(&egui::ViewportCommand::Minimized(true)),
                expected
            );
            let output = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                app.handle_linux_start_minimized(&ctx)
            }));
            assert!(!output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Minimized(true)));
        }
    }

    #[test]
    fn active_vial_unlock_blocks_close_and_tray_actions() {
        assert!(should_keep_vial_unlock_visible(true, false));
        assert!(should_keep_vial_unlock_visible(false, true));
        assert!(should_keep_vial_unlock_visible(true, true));
        assert!(!should_keep_vial_unlock_visible(false, false));
    }

    #[cfg(target_os = "linux")]
    fn background_frame(
        app: &mut EntropyApp,
        ctx: &egui::Context,
        time: f64,
        focused: bool,
        events: Vec<egui::Event>,
    ) {
        crate::app::discard_texture_deltas(ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                focused,
                events,
                ..Default::default()
            },
            |ui| app.track_linux_background_window(ui.ctx()),
        ))
        .drop_without_applying_deltas();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_background_ends_when_the_minimized_window_regains_focus() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test();
        app.linux_background_since = Some(1.0);
        assert!(app.linux_background_since.is_some());

        // Focus leaves only after the compositor has minimized the window.
        background_frame(&mut app, &ctx, 1.1, true, Vec::new());
        assert!(app.linux_background_since.is_some());
        background_frame(&mut app, &ctx, 2.0, false, Vec::new());
        assert!(app.linux_background_since.is_some());

        background_frame(&mut app, &ctx, 30.0, true, Vec::new());
        assert!(app.linux_background_since.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_background_ends_on_input_when_minimize_is_ignored() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test();
        app.linux_background_since = Some(1.0);
        let pointer = || vec![egui::Event::PointerMoved(egui::pos2(10.0, 10.0))];

        // The click that minimized the window must not restore it.
        background_frame(&mut app, &ctx, 1.2, true, pointer());
        assert!(app.linux_background_since.is_some());

        background_frame(&mut app, &ctx, 2.5, true, pointer());
        assert!(app.linux_background_since.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_minimized_launch_stays_in_background_until_restored() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test();
        app.linux_background_since = Some(0.0);
        background_frame(&mut app, &ctx, 0.0, false, Vec::new());
        background_frame(&mut app, &ctx, 60.0, false, Vec::new());
        assert!(app.linux_background_since.is_some());

        crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
            app.restore_from_tray(ui.ctx())
        }))
        .drop_without_applying_deltas();
        assert!(app.linux_background_since.is_none());
    }

    #[cfg(target_os = "linux")]
    fn root_commands(output: &egui::FullOutput) -> Vec<egui::ViewportCommand> {
        // egui sends the theme itself on the first pass of a context.
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| {
                viewport
                    .commands
                    .iter()
                    .filter(|command| !matches!(command, egui::ViewportCommand::SetTheme(_)))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_window_with_unknown_backend_stays_accessible() {
        // An unknown backend must leave the window within reach.
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test();
        let output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
                app.minimize_window_to_tray(ui.ctx())
            }));
        assert!(root_commands(&output).is_empty());
        assert!(!app.linux_hidden_to_tray);
        assert!(app.linux_tray.is_none());
        assert!(app.linux_background_since.is_none());
        assert!(app.status_msg.contains("unavailable"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_minimized_launch_decides_on_the_first_pass() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test().with_start_in_background();
        let mut frame = || {
            root_commands(&crate::app::discard_texture_deltas(
                ctx.run_ui(egui::RawInput::default(), |ui| {
                    app.handle_linux_start_hidden_to_tray(ui.ctx())
                }),
            ))
        };
        // An unknown backend stays accessible, and startup is handled once.
        assert!(frame().is_empty());
        assert!(frame().is_empty());
        assert!(!app.linux_start_hidden_to_tray_pending);
        assert!(!app.linux_hidden_to_tray);
        assert!(app.linux_background_since.is_none());
    }

    #[test]
    fn close_asks_to_keep_running_where_the_tray_brings_the_window_back() {
        assert!(close_to_tray_prompt_needed(true, false));
        assert!(close_to_tray_prompt_needed(false, true));
        assert!(close_to_tray_prompt_needed(true, true));
        // Nothing runs in the background, and no icon to come back from.
        assert!(!close_to_tray_prompt_needed(false, false));
    }

    #[cfg(target_os = "linux")]
    fn close_request() -> egui::RawInput {
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .expect("root viewport exists")
            .events
            .push(egui::ViewportEvent::Close);
        input
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_close_without_a_tray_asks_only_for_text_expander() {
        // Tests never see a panel, as a session without a tray.
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.minimize_to_tray_on_close = false;
        app.app_settings.close_to_tray_behavior = CloseToTrayBehavior::Ask;

        let output = crate::app::discard_texture_deltas(
            ctx.run_ui(close_request(), |ui| app.handle_close_to_tray(ui.ctx())),
        );
        assert!(!root_commands(&output).contains(&egui::ViewportCommand::CancelClose));
        assert!(!app.close_to_tray_prompt_open);

        app.app_settings.text_expander_enabled = true;
        let output = crate::app::discard_texture_deltas(
            ctx.run_ui(close_request(), |ui| app.handle_close_to_tray(ui.ctx())),
        );
        assert!(root_commands(&output).contains(&egui::ViewportCommand::CancelClose));
        assert!(app.close_to_tray_prompt_open);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_close_prompt_for_the_tray_alone_leaves_text_expander_out() {
        use crate::i18n::Language;

        for lang in [Language::English, Language::Russian] {
            let (_, tray_alone, ..) = linux_close_to_tray_prompt_copy(lang, None);
            let (_, text_expander, ..) = linux_close_to_tray_prompt_copy(lang, Some(true));
            assert!(!tray_alone.contains("Text Expander"));
            assert!(text_expander.contains("Text Expander"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_close_prompt_keeps_text_expander_running_wherever_the_engine_is_registered() {
        use crate::linux_setup::IbusRegistration;

        let registered = |user, system| IbusRegistration { user, system };
        assert_eq!(
            text_expander_through_ibus(false, registered(true, true)),
            None
        );
        assert_eq!(
            text_expander_through_ibus(true, registered(false, false)),
            Some(false)
        );
        assert_eq!(
            text_expander_through_ibus(true, registered(true, false)),
            Some(true)
        );
        assert_eq!(
            text_expander_through_ibus(true, registered(false, true)),
            Some(true)
        );
    }

    #[test]
    fn startup_command_only_adds_minimized_argument_when_enabled() {
        assert_eq!(
            with_launch_minimized_arg("\"/opt/Entropy\"".to_owned(), false),
            "\"/opt/Entropy\""
        );
        assert_eq!(
            with_launch_minimized_arg("\"/opt/Entropy\"".to_owned(), true),
            "\"/opt/Entropy\" --minimized"
        );
    }

    #[test]
    fn ak_configurator_autostart_names_do_not_replace_entropy_entries() {
        assert_eq!(AUTOSTART_WINDOWS_VALUE, "AK Configurator");
        assert_eq!(AUTOSTART_LINUX_FILE, "ak-configurator.desktop");
        assert_eq!(AUTOSTART_MACOS_FILE, "com.dvino.ak-configurator.plist");
        let plist = macos_launch_agent_plist(&["/Applications/AK-Configurator.app".into()]);
        assert!(plist.contains(AUTOSTART_MACOS_LABEL));
        assert!(!plist.contains("com.ergohaven.entropy"));
    }

    #[test]
    fn helper_close_handoff_requires_opt_in_and_never_intercepts_explicit_quit() {
        assert!(should_handoff_close_to_helper(true, true, false, false));
        assert!(!should_handoff_close_to_helper(false, true, false, false));
        assert!(!should_handoff_close_to_helper(true, false, false, false));
        assert!(!should_handoff_close_to_helper(true, true, true, false));
        assert!(!should_handoff_close_to_helper(true, true, false, true));
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn configured_tray_close_takes_priority_over_background_handoff() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        crate::cancel_background_helper_request();
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.ak820_os_indicator.enabled = true;
        app.app_settings.minimize_to_tray_on_close = true;
        app.app_settings.close_to_tray_behavior = CloseToTrayBehavior::Tray;
        save_app_settings(&app.app_settings);
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let output = crate::app::discard_texture_deltas(ctx.run_ui(input, |_ui| app.handle_close_to_tray(&ctx)));
        assert!(output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose));
        assert!(!crate::background_helper_requested());
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        app.release_tray_before_gui_drop();
    }

    #[test]
    fn macos_launch_agent_forwards_minimized_argument() {
        let bundled = macos_launch_agent_program_arguments(
            std::path::Path::new("/Applications/Entropy.app/Contents/MacOS/entropy"),
            true,
        );
        assert_eq!(
            bundled,
            vec![
                "/usr/bin/open",
                "-n",
                "/Applications/Entropy.app",
                "--args",
                "--minimized"
            ]
        );

        let direct =
            macos_launch_agent_program_arguments(std::path::Path::new("/usr/bin/entropy"), true);
        assert_eq!(direct, vec!["/usr/bin/entropy", "--minimized"]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn deferred_exit_flushes_debounce_added_after_close_request() {
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let (hid_device, recorder) = crate::hid::HidDevice::test_device();
        app.hid_device = Some(hid_device.into());
        app.exit_after_hid_write = true;
        app.touchpad_settings.scroll_sens = 12;
        app.debounce_touchpad_setting_write(&ctx, "Scroll sensitivity".to_owned(), 122, 8, 12);

        let first_output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                app.finish_deferred_exit_after_hid_write(&ctx);
            }));
        assert!(app.settings_write_task.is_some());
        assert!(
            !first_output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .into_iter()
                .flat_map(|viewport| &viewport.commands)
                .any(|command| *command == egui::ViewportCommand::Close)
        );

        let mut close_sent = false;
        for _ in 0..200 {
            app.poll_settings_write(&ctx);
            let output =
                crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                    app.finish_deferred_exit_after_hid_write(&ctx);
                }));
            close_sent |= output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close));
            if close_sent {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        assert!(close_sent);
        assert!(!app.qmk_settings_write_pending());
        assert!(
            recorder
                .requests()
                .iter()
                .filter(|request| request[2] == 122 && request[3] == 0)
                .count()
                >= 2
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn deferred_exit_does_not_wait_for_macros_over_the_keyboard_memory() {
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let (hid_device, recorder) = crate::hid::HidDevice::test_device();
        app.hid_device = Some(hid_device.into());
        app.device_about_info = Some(DeviceAboutInfo {
            macro_memory_bytes: Some(16),
            ..Default::default()
        });
        app.keycode_picker.macro_texts = vec![vec![b'x'; 16]];
        app.keycode_picker.mark_macros_dirty();
        app.maybe_start_macro_write(&ctx);
        app.exit_after_hid_write = true;

        let output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                app.finish_deferred_exit_after_hid_write(&ctx);
            }));

        assert!(
            output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
        );
        assert!(!app.exit_after_hid_write);
        assert!(app.keycode_picker.macros_dirty);
        assert!(
            recorder
                .requests()
                .iter()
                .all(|request| request[0] != 0x0D && request[0] != 0x0F)
        );
    }

    /// The connect could not read the memory size, so the write goes ahead
    /// and learns it: 8 bytes, one short of the macro and its terminator.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn deferred_exit_does_not_wait_for_macros_their_write_found_over_memory() {
        use super::super::vial_hid_task::{poll_until_vial_hid_idle, vial_macro_worker_fixture};

        let ctx = egui::Context::default();
        let (mut app, recorder) = vial_macro_worker_fixture(1, 8, None);
        app.device_about_info = Some(DeviceAboutInfo::default());
        app.keycode_picker.macro_texts = vec![vec![b'x'; 8]];
        app.keycode_picker.mark_macros_dirty();
        assert_eq!(app.macro_memory_use(), None);
        app.maybe_start_macro_write(&ctx);
        assert!(
            app.vial_hid_task_active(),
            "an unknown size admits the write"
        );
        poll_until_vial_hid_idle(&mut app, &ctx);
        assert!(
            !app.vial_hid_task_active(),
            "the macro write did not finish"
        );
        assert!(app.hid_device.is_some(), "close must not rely on a disconnect");
        app.exit_after_hid_write = true;

        let output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                app.finish_deferred_exit_after_hid_write(&ctx);
            }));

        assert!(output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close)));
        assert!(!app.exit_after_hid_write);
        assert!(app.keycode_picker.macros_dirty, "the edit is kept");
        assert_eq!(app.macro_memory_use(), Some((9, 8)));
        let requests = recorder.requests();
        assert_eq!(requests.len(), 3, "preflight reads only; no SET");
        assert_eq!(requests[0][0], 0x0D);
        assert_eq!(requests[1][0], 0x0C);
        assert_eq!(&requests[2][..4], &[0x0E, 0, 0, 8]);
    }
}

// StatusNotifierItem uses the session bus directly: no GTK loop is mixed into
// winit's event loop. Keeping the connection owns the exported object, and
// dropping it unregisters the icon before the GUI is destroyed.
#[cfg(target_os = "linux")]
static LINUX_TRAY: std::sync::Mutex<Option<LinuxTray>> = std::sync::Mutex::new(None);

#[cfg(all(target_os = "linux", not(test)))]
struct LinuxTrayItem;

#[cfg(target_os = "linux")]
fn request_linux_tray_restore() {
    let context = TRAY_GUI
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|gui| gui.context.clone());
    if let Some(context) = context {
        TRAY_RESTORE_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
        context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        context.send_viewport_cmd(egui::ViewportCommand::Focus);
        context.request_repaint();
    }
}

#[cfg(all(target_os = "linux", not(test)))]
#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl LinuxTrayItem {
    fn activate(&self, _x: i32, _y: i32) {
        request_linux_tray_restore();
    }
    fn secondary_activate(&self, _x: i32, _y: i32) {
        request_linux_tray_restore();
    }
    fn context_menu(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _delta: i32, _orientation: &str) {}
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "ak-configurator"
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "AK Configurator"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn window_id(&self) -> u32 {
        0
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        let rgba = crate::app_icon::SMALL.rgba;
        let mut argb = Vec::with_capacity(rgba.len());
        for pixel in rgba.as_chunks::<4>().0 {
            argb.extend_from_slice(&[pixel[3], pixel[0], pixel[1], pixel[2]]);
        }
        vec![(32, 32, argb)]
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn menu(&self) -> zbus::zvariant::ObjectPath<'static> {
        zbus::zvariant::ObjectPath::try_from("/MenuBar").expect("static menu path")
    }
}

#[cfg(all(target_os = "linux", not(test)))]
fn create_linux_tray(language: crate::i18n::Language) -> anyhow::Result<LinuxTray> {
    let connection = zbus::blocking::connection::Builder::session()?
        .method_timeout(std::time::Duration::from_millis(750))
        .serve_at("/StatusNotifierItem", LinuxTrayItem)?
        .serve_at("/MenuBar", LinuxTrayMenu(language))?
        .build()?;
    let watcher = zbus::blocking::Proxy::new(
        &connection,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )?;
    anyhow::ensure!(
        watcher.get_property::<bool>("IsStatusNotifierHostRegistered")?,
        "no StatusNotifier host registered"
    );
    let owner = linux_watcher_owner(&connection)?;
    let _: () = watcher.call("RegisterStatusNotifierItem", &("/StatusNotifierItem",))?;
    anyhow::ensure!(
        linux_watcher_owner(&connection)? == owner,
        "StatusNotifier watcher changed during registration"
    );
    let available = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let worker_available = available.clone();
    let (stop, stopped) = std::sync::mpsc::channel();
    let monitor = connection.clone();
    std::thread::Builder::new()
        .name("linux-tray-monitor".into())
        .spawn(move || {
            while matches!(
                stopped.recv_timeout(std::time::Duration::from_millis(500)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                let healthy = linux_watcher_owner(&monitor).is_ok_and(|current| current == owner)
                    && linux_tray_host_registered(&monitor).unwrap_or(false);
                if !healthy {
                    worker_available.store(false, std::sync::atomic::Ordering::Release);
                    // Teardown disconnects the stop channel and clears the GUI relay.
                    // Never hold the tray mutex while calling back into egui.
                    if matches!(
                        stopped.try_recv(),
                        Err(std::sync::mpsc::TryRecvError::Empty)
                    ) {
                        request_linux_tray_restore();
                    }
                    break;
                }
            }
        })?;
    Ok(LinuxTray {
        _connection: connection,
        available,
        stop,
    })
}

#[cfg(target_os = "linux")]
struct LinuxTray {
    _connection: zbus::blocking::Connection,
    available: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stop: std::sync::mpsc::Sender<()>,
}

#[cfg(target_os = "linux")]
impl Drop for LinuxTray {
    fn drop(&mut self) {
        self.available
            .store(false, std::sync::atomic::Ordering::Release);
        let _ = self.stop.send(());
        // The worker exits after its current bounded call. No GUI-thread join.
    }
}

#[cfg(all(target_os = "linux", not(test)))]
fn linux_watcher_owner(connection: &zbus::blocking::Connection) -> zbus::Result<String> {
    let bus = zbus::blocking::Proxy::new(
        connection,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )?;
    bus.call("GetNameOwner", &("org.kde.StatusNotifierWatcher",))
}

#[cfg(all(target_os = "linux", not(test)))]
fn linux_tray_host_registered(connection: &zbus::blocking::Connection) -> anyhow::Result<bool> {
    // Explicit Properties.Get avoids the proxy property cache after host loss.
    let properties = zbus::blocking::Proxy::new(
        connection,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.freedesktop.DBus.Properties",
    )?;
    let value: zbus::zvariant::OwnedValue = properties.call(
        "Get",
        &(
            "org.kde.StatusNotifierWatcher",
            "IsStatusNotifierHostRegistered",
        ),
    )?;
    Ok(bool::try_from(value)?)
}

#[cfg(target_os = "linux")]
fn linux_tray_available() -> bool {
    LINUX_TRAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|tray| tray.available.load(std::sync::atomic::Ordering::Acquire))
}

#[cfg(target_os = "linux")]
struct LinuxTrayMenu(crate::i18n::Language);

#[cfg(target_os = "linux")]
type LinuxMenuProperties = std::collections::HashMap<String, zbus::zvariant::OwnedValue>;
#[cfg(target_os = "linux")]
type LinuxMenuLayout = (i32, LinuxMenuProperties, Vec<zbus::zvariant::OwnedValue>);

#[cfg(target_os = "linux")]
const LINUX_TRAY_MENU_ITEMS: [(i32, &str); 2] = [(1, "tray.open"), (2, "tray.quit")];

#[cfg(target_os = "linux")]
impl LinuxTrayMenu {
    fn properties(&self, id: i32, names: &[String]) -> zbus::fdo::Result<LinuxMenuProperties> {
        use zbus::zvariant::{OwnedValue, Value};
        let mut properties = LinuxMenuProperties::new();
        if id == 0 {
            properties.insert(
                "children-display".into(),
                OwnedValue::try_from(Value::from("submenu")).expect("static menu property"),
            );
        } else {
            let (_, label) = LINUX_TRAY_MENU_ITEMS
                .iter()
                .find(|(item, _)| *item == id)
                .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("Unknown menu item {id}")))?;
            properties.insert(
                "label".into(),
                OwnedValue::try_from(Value::from(crate::i18n::tr_catalog(self.0, label)))
                    .expect("static menu property"),
            );
            properties.insert("enabled".into(), true.into());
            properties.insert("visible".into(), true.into());
        }
        if !names.is_empty() {
            properties.retain(|name, _| names.contains(name));
        }
        Ok(properties)
    }

    fn dispatch(&self, id: i32, event_id: &str) -> zbus::fdo::Result<()> {
        self.properties(id, &[])?;
        if event_id != "clicked" {
            return Ok(());
        }
        if id == 1 {
            request_linux_tray_restore();
        }
        if id == 2 {
            let context = TRAY_GUI
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|gui| gui.context.clone());
            if let Some(context) = context {
                TRAY_QUIT_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
                context.request_repaint();
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
#[zbus::interface(name = "com.canonical.dbusmenu")]
impl LinuxTrayMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<(u32, LinuxMenuLayout)> {
        use zbus::zvariant::{OwnedValue, Value};
        if recursion_depth < -1 {
            return Err(zbus::fdo::Error::InvalidArgs(
                "Invalid recursion depth".into(),
            ));
        }
        let properties = self.properties(parent_id, &property_names)?;
        let mut children = Vec::new();
        if parent_id == 0 && recursion_depth != 0 {
            for (id, _) in LINUX_TRAY_MENU_ITEMS {
                let properties = self.properties(id, &property_names)?;
                children.push(
                    OwnedValue::try_from(Value::new((id, properties, Vec::<OwnedValue>::new())))
                        .expect("static menu layout"),
                );
            }
        }
        Ok((1, (parent_id, properties, children)))
    }
    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<Vec<(i32, LinuxMenuProperties)>> {
        let ids = if ids.is_empty() {
            std::iter::once(0)
                .chain(LINUX_TRAY_MENU_ITEMS.iter().map(|(id, _)| *id))
                .collect()
        } else {
            ids
        };
        ids.into_iter()
            .map(|id| Ok((id, self.properties(id, &property_names)?)))
            .collect()
    }
    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<zbus::zvariant::OwnedValue> {
        self.properties(id, &[])?
            .remove(name)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("Unknown menu property {name}")))
    }
    fn about_to_show(&self, id: i32) -> zbus::fdo::Result<bool> {
        self.properties(id, &[])?;
        Ok(false)
    }
    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        let errors = ids
            .into_iter()
            .filter(|id| self.properties(*id, &[]).is_err())
            .collect();
        (Vec::new(), errors)
    }
    fn event(
        &self,
        id: i32,
        event_id: &str,
        _data: zbus::zvariant::Value<'_>,
        _timestamp: u32,
    ) -> zbus::fdo::Result<()> {
        self.dispatch(id, event_id)
    }
    fn event_group(&self, events: Vec<(i32, String, zbus::zvariant::OwnedValue, u32)>) -> Vec<i32> {
        events
            .into_iter()
            .filter_map(|(id, event_id, _, _)| self.dispatch(id, &event_id).err().map(|_| id))
            .collect()
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_menu_tests {
    use super::*;

    #[test]
    fn tray_labels_follow_the_editor_for_single_and_grouped_reads() {
        use crate::i18n::Language::{English, Russian};
        for (language, open, quit) in [
            (English, "Show AK Configurator", "Quit AK Configurator"),
            (
                Russian,
                "Открыть AK Configurator",
                "Выйти из AK Configurator",
            ),
            (English, "Show AK Configurator", "Quit AK Configurator"),
        ] {
            let menu = LinuxTrayMenu(language);
            let labels = menu
                .get_group_properties(vec![1, 2], vec!["label".into()])
                .unwrap();
            for ((id, properties), expected) in labels.iter().zip([open, quit]) {
                let single = menu.get_property(*id, "label").unwrap();
                assert_eq!(<&str>::try_from(&single).unwrap(), expected);
                assert_eq!(<&str>::try_from(&properties["label"]).unwrap(), expected);
            }
            assert_eq!(labels.len(), 2);
        }
    }

    #[test]
    fn layout_obeys_parent_depth_and_property_filter() {
        let menu = LinuxTrayMenu(crate::i18n::Language::English);
        let (_, (id, properties, children)) = menu.get_layout(0, 0, vec![]).unwrap();
        assert_eq!(id, 0);
        assert!(properties.contains_key("children-display"));
        assert!(children.is_empty());
        let (_, (_, _, children)) = menu.get_layout(0, 1, vec!["label".into()]).unwrap();
        assert_eq!(children.len(), LINUX_TRAY_MENU_ITEMS.len());
        let (_, (id, properties, children)) = menu.get_layout(1, -1, vec!["label".into()]).unwrap();
        assert_eq!(id, 1);
        assert_eq!(properties.len(), 1);
        assert!(properties.contains_key("label"));
        assert!(children.is_empty());
        assert!(menu.get_layout(99, -1, vec![]).is_err());
        assert!(menu.get_layout(0, -2, vec![]).is_err());
    }

    #[test]
    fn grouped_menu_reads_and_invalid_ids_follow_contract() {
        let menu = LinuxTrayMenu(crate::i18n::Language::English);
        let properties = menu
            .get_group_properties(vec![1, 2], vec!["enabled".into()])
            .unwrap();
        assert_eq!(properties.len(), 2);
        assert!(properties
            .iter()
            .all(|(_, values)| values.len() == 1 && values.contains_key("enabled")));
        assert_eq!(menu.get_group_properties(vec![], vec![]).unwrap().len(), 3);
        assert!(menu.get_group_properties(vec![99], vec![]).is_err());
        assert!(menu.get_property(1, "label").is_ok());
        assert!(menu.get_property(1, "missing").is_err());
        assert_eq!(menu.about_to_show_group(vec![0, 1, 99]), (vec![], vec![99]));
        assert_eq!(
            menu.event_group(vec![(99, "clicked".into(), true.into(), 0)]),
            vec![99]
        );
    }
}
