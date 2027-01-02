use super::*;

fn periodic_device_scan_allowed(
    selected_device_is_bluetooth: bool,
    hid_session_active: bool,
) -> bool {
    // Scanning can contend with an active Bluetooth HID session. USB sessions
    // are still checked, but at a deliberately low frequency below.
    !(selected_device_is_bluetooth && hid_session_active)
}

fn periodic_device_scan_interval_secs(
    hid_session_active: bool,
    has_discovered_devices: bool,
) -> f64 {
    if hid_session_active {
        30.0
    } else if has_discovered_devices {
        10.0
    } else {
        2.0
    }
}

fn theme_application_required(
    last_applied_theme: Option<(bool, AppAccentColor)>,
    dark_mode: bool,
    accent_color: AppAccentColor,
) -> bool {
    last_applied_theme != Some((dark_mode, accent_color))
}

#[cfg(test)]
pub(super) fn audit_app_visuals(dark_mode: bool) -> egui::Visuals { app_visuals(dark_mode) }

fn app_visuals(dark_mode: bool) -> egui::Visuals {
    app_visuals_for_accent(dark_mode, app_accent())
}

fn app_visuals_for_accent(dark_mode: bool, accent: Color32) -> egui::Visuals {
    let mut visuals = if dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let ink = crate::ui_style::body_ink(dark_mode);
    visuals.widgets.noninteractive.fg_stroke.color = ink;
    visuals.widgets.inactive.fg_stroke.color = ink;
    visuals.widgets.hovered.fg_stroke.color = ink;
    visuals.widgets.active.fg_stroke.color = ink;
    visuals.widgets.open.fg_stroke.color = ink;
    visuals.weak_text_color = Some(app_muted_text(dark_mode));
    visuals.panel_fill = app_panel_fill(dark_mode);
    visuals.window_fill = app_window_fill(dark_mode);
    visuals.faint_bg_color = if dark_mode {
        app_window_fill(true)
    } else {
        app_panel_fill(false)
    };
    visuals.extreme_bg_color = if dark_mode {
        Color32::from_rgb(21, 23, 30)
    } else {
        Color32::from_rgb(232, 234, 241)
    };
    visuals.widgets.noninteractive.bg_fill = if dark_mode {
        app_window_fill(true)
    } else {
        app_panel_fill(false)
    };
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, app_border_color(dark_mode));
    visuals.widgets.inactive.bg_fill = app_surface_fill(dark_mode);
    visuals.widgets.inactive.weak_bg_fill = app_surface_fill(dark_mode);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, app_border_color(dark_mode));
    visuals.widgets.hovered.bg_fill = app_hover_fill(dark_mode);
    visuals.widgets.hovered.weak_bg_fill = app_hover_fill(dark_mode);
    visuals.widgets.hovered.bg_stroke = Stroke::new(
        1.0_f32,
        if dark_mode {
            accent
        } else {
            Color32::from_rgb(230, 230, 233)
        },
    );
    let selected = crate::ui_style::selected_fill_for_accent(dark_mode, accent);
    let focus = crate::ui_style::focus_color_for_accent(dark_mode, accent);
    visuals.widgets.active.bg_fill = selected;
    visuals.widgets.active.weak_bg_fill = selected;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5, focus);
    visuals.selection.bg_fill = selected;
    visuals.selection.stroke = Stroke::new(1.5, focus);
    visuals.text_cursor.stroke = Stroke::new(1.5, focus);
    visuals.hyperlink_color = accent;
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals
}

fn hid_lifecycle_writes_available(hid_write_task_active: bool) -> bool {
    !hid_write_task_active
}

fn should_disable_layout_background(
    bluetooth_reconnecting: bool,
    unlock_open: bool,
    unlock_polling: bool,
) -> bool {
    bluetooth_reconnecting || unlock_open || unlock_polling
}

#[cfg(not(target_arch = "wasm32"))]
fn connection_replaces_layout_canvas(connect_state: &ConnectState, layout_loaded: bool) -> bool {
    match connect_state {
        ConnectState::Loading {
            reconnect: None, ..
        } => true,
        ConnectState::Reconnecting(_)
        | ConnectState::Loading {
            reconnect: Some(_), ..
        } => !layout_loaded,
        ConnectState::Idle | ConnectState::SelectingDevice => false,
    }
}

impl EntropyApp {
    // egui keeps separate styles per theme. Resolve the user's preference before
    // installing the initial style, including on the very first frame.
    fn resolve_main_theme(&mut self, ctx: &egui::Context) {
        ctx.options_mut(|options| {
            options.theme_preference = self.app_settings.theme_preference;
            options.fallback_theme = egui::Theme::Light;
            // egui's SystemDefault command does not forward live portal colors
            // to winit. Sync the resolved theme to the Linux title bar below.
            // Leave other platforms' native appearance alone.
            options.sync_window_theme = false;
        });
        self.dark_mode = ctx.theme() == egui::Theme::Dark;
    }

    fn sync_main_theme(&mut self, root_ui: &mut egui::Ui) {
        let ctx = root_ui.ctx();
        self.resolve_main_theme(ctx);
        #[cfg(target_os = "linux")]
        if self.last_applied_theme.map(|(dark, _)| dark) != Some(self.dark_mode) {
            let theme = if self.dark_mode {
                egui::SystemTheme::Dark
            } else {
                egui::SystemTheme::Light
            };
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::SetTheme(theme));
        }
        let accent = self.app_settings.accent_color;
        if theme_application_required(self.last_applied_theme, self.dark_mode, accent) {
            ctx.set_visuals(app_visuals(self.dark_mode));
            self.last_applied_theme = Some((self.dark_mode, accent));
        }
        root_ui.set_style(ctx.global_style());
    }

    fn flush_tap_dance_metadata(&mut self) {
        if !self.keycode_picker.tap_dance_metadata_dirty || self.current_device_name.is_empty() {
            return;
        }
        save_tap_dance_names(
            &self.keycode_picker.tap_dance_names,
            &self.current_device_name,
        );
        save_tap_dance_descriptions(
            &self.keycode_picker.tap_dance_descriptions,
            &self.current_device_name,
        );
        self.keycode_picker.tap_dance_metadata_dirty = false;
    }

    /// Services shared by the renderer and the Windows windowless tray loop.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn tick_background(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "linux")]
        self.handle_linux_start_hidden_to_tray(ctx);
        #[cfg(target_os = "linux")]
        self.sync_linux_tray(ctx);
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        self.handle_tray_quit_request(ctx);
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        self.handle_tray_restore_request(ctx);
        self.handle_close_to_tray(ctx);
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        self.poll_tray_events(ctx);
        #[cfg(target_os = "macos")]
        self.handle_macos_dock_reopen(ctx);

        #[cfg(test)]
        crate::app::poll_update_check(&mut self.update_check);
        crate::app::poll_firmware_update_check(&mut self.firmware_update_check);
        self.poll_update_notifications(ctx);
        let main_window_hidden_to_tray = self.main_window_hidden_to_tray();
        let selected_device_is_bluetooth = self
            .selected_device
            .and_then(|idx| self.device_manager.devices().get(idx))
            .map(|device| device.is_bluetooth_transport())
            .unwrap_or(false)
            || self.bluetooth_reconnect_active();
        let main_window_uses_wayland = matches!(
            self.parent_display_handle,
            Some(raw_window_handle::RawDisplayHandle::Wayland(_))
        );
        let main_window_attended = ctx.input(|i| i.focused || i.pointer.has_pointer());
        let bluetooth_visible_interval = bluetooth_visible_repaint_interval(
            selected_device_is_bluetooth,
            main_window_uses_wayland,
            main_window_attended,
        );
        let connect_pending = matches!(self.connect_state, ConnectState::Loading { .. });
        let update_check_pending = self.app_update_runtime.busy()
            || crate::app::firmware_update_check_pending(&self.firmware_update_check);
        let sticky_polling = self.sticky_layout_polling();
        if !sticky_polling
            && !(self.main_menu_tab == MainMenuTab::Settings
                && self.settings_tab == SettingsTab::MatrixTester)
        {
            self.matrix_worker.stop();
        }
        let layout_indicator_interval = sticky_polling
            .then(|| self.matrix_tester_poll_interval())
            .into_iter()
            .chain(self.ak820_os_indicator_repaint_interval())
            .min();
        #[cfg(target_os = "linux")]
        self.track_linux_background_window(ctx);
        ctx.request_repaint_after(native_repaint_interval(
            self.main_window_in_background(),
            bluetooth_visible_interval,
            connect_pending,
            update_check_pending,
            layout_indicator_interval,
        ));
        // Wayland may keep painting a window requested to minimize. Retain its
        // bounded cache until the backend confirms that painting has stopped.
        if self.main_window_hidden_to_tray()
            || ctx.input(|input| input.viewport().minimized == Some(true))
        {
            crate::ui_textures::clear(ctx);
        }
        // Native ROOT input preserves the adjusted windowless/painted epoch;
        // child input must not replace it. Integrations without that hook still
        // need a live clock during logic-only ticks, not frozen painted time.
        let background_time = ctx.data(|data| {
            data.get_temp::<f64>(egui::Id::new("entropy.native_background_time"))
        }).unwrap_or_else(|| self.app_clock_now());
        self.update_native_background(
            ctx,
            background_time,
            main_window_hidden_to_tray,
            selected_device_is_bluetooth,
        );
    }

    /// Shared ownership gate for shortcuts on pages behind app modals.
    pub(super) fn modal_or_popup_open(&self, ctx: &egui::Context) -> bool {
        #[cfg(target_os = "linux")]
        if self.gnome_confirmation_open {
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let import_pending = self.helper_notice_open()
            || super::ak820_report_ui::is_open(ctx)
            || self.import_pending()
            || self.entlayout_losses_prompt.is_some()
            || self.cross_keyboard_import.is_some();
        #[cfg(target_arch = "wasm32")]
        let import_pending = false;
        self.tour_state.active
            || self.application_categories_open
            || super::ak820_help_ui::is_open(ctx)
            || super::ak820_key_tester::is_open(ctx)
            || self.application_picker_open
            || self.text_expander_rule_editor.is_some()
            || self.keycode_picker.has_open_modal()
            || self.unlock_open
            || self.vial_unlock_polling
            || self.close_to_tray_prompt_open
            || self.import_report_open
            || self.typing_trainer_history_open
            || import_pending
            || self.top_dropdown_open(ctx)
            || egui::Popup::is_any_open(ctx)
    }

    fn maybe_open_macro_unlock_preflight(&mut self) {
        if self.ak820_persistent_edits_blocked() || !self.keycode_picker.is_open()
            || self.keycode_picker.selected_tab != KeycodeTab::Macro
        {
            self.macro_auto_unlock_cancelled = false;
            return;
        }
        if self.firmware == FirmwareProtocol::Vial
            && !self.unlock_open
            && !self.vial_unlock_session_started
            && !self.vial_unlock_polling
            && !self.macro_auto_unlock_cancelled
            && self.is_vial_locked()
        {
            self.unlock_open = true;
            self.status_msg = crate::i18n::tr_catalog(
                self.app_settings.language,
                "connection.keyboard_locked_edit_macros",
            )
            .into();
        }
    }

    fn main_window_hidden_to_tray(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            self.windows_window_hidden_to_tray
        }
        #[cfg(target_os = "macos")]
        {
            self.macos_window_hidden_to_menu_bar
        }
        #[cfg(target_os = "linux")]
        {
            self.linux_window_hidden_to_tray
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        {
            false
        }
    }

    // On Linux the background window is minimized, or hidden to the tray where
    // it can come back from there; device polling stays on either way, but
    // nobody sees the window repaint.
    fn main_window_in_background(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.linux_background_since.is_some()
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.main_window_hidden_to_tray()
        }
    }

    /// Starts writing the edits waiting for the board: macros, key overrides,
    /// the combo term, tap dance and combos. `ui` does it every pass; a root
    /// hidden to the Linux tray gets no `ui` pass, so the tick does it there.
    fn write_pending_dynamic_entries(&mut self, ctx: &egui::Context) {
        let active_hid_is_bluetooth = self
            .hid_device
            .as_ref()
            .map(|hid| hid.is_bluetooth_transport())
            .unwrap_or(false);

        self.flush_pending_key_override_writes();

        #[cfg(not(target_arch = "wasm32"))]
        self.maybe_start_macro_write(ctx);

        #[cfg(not(target_arch = "wasm32"))]
        let hid_write_task_active = self.hid_write_task_active();
        #[cfg(target_arch = "wasm32")]
        let hid_write_task_active = false;

        if self.combo_term_dirty
            && !self.ak820_demo
            && !self.keycode_picker.ak820_profile
            && !self.keycode_picker.is_open()
            && !active_hid_is_bluetooth
            && !hid_write_task_active
        {
            let mut term_save_ok = false;
            if let (Some(hid), Some(value)) = (&self.hid_device, self.combo_term) {
                match hid.set_qmk_setting_u16(2, value) {
                    Ok(()) => term_save_ok = true,
                    Err(e) => {
                        self.status_msg = crate::i18n::tr_catalog_format(
                            self.app_settings.language,
                            "status_messages.combo_timeout_write_error",
                            &[("error", &e.to_string())],
                        );
                    }
                }
            }
            if term_save_ok {
                self.combo_term_dirty = false;
                self.status_msg = crate::i18n::tr_catalog(
                    self.app_settings.language,
                    "status_messages.combo_timeout_saved",
                )
                .into();
            }
        }

        if self.combo_names_dirty {
            save_combo_names(&self.combo_names, &self.current_device_name);
            self.combo_names_dirty = false;
        }

        if self.keycode_picker.macro_metadata_dirty && !self.current_device_name.is_empty() {
            save_macro_metadata(
                &self.keycode_picker.macro_names,
                &self.keycode_picker.macro_descriptions,
                &self.current_device_name,
            );
            self.keycode_picker.macro_metadata_dirty = false;
        }

        self.flush_tap_dance_metadata();

        if self.combo_colors_dirty {
            save_combo_colors(&self.combo_colors, &self.current_device_name);
            self.combo_colors_dirty = false;
        }

        if !hid_write_task_active {
            self.flush_due_qmk_setting_writes();
            self.flush_due_tap_hold_numeric_writes();
        }

        // Write tap dance to device if changed
        if !self.ak820_demo
            && !self.keycode_picker.ak820_profile
            && !self.is_vial_locked()
            && !self.vial_unlock_polling
            && should_write_dynamic_entries(
                self.keycode_picker.tap_dance_dirty,
                self.keycode_picker.is_open(),
                active_hid_is_bluetooth,
                hid_write_task_active,
            )
        {
            let entries_to_write = tap_dance_entries_to_write(
                &self.keycode_picker.tap_dance_entries,
                &self.keycode_picker.tap_dance_synced_entries,
            );
            let admission = self.check_tap_dance_action_assignments();
            let mut td_save_ok = true;
            if let Err(reason) = admission {
                self.status_msg = reason;
                td_save_ok = false;
            } else if entries_to_write.is_empty() {
                // Names are local metadata; no device round-trip is needed.
            } else if let Some(hid) = &self.hid_device {
                // Validate this entire pending batch before any entry can be
                // written or marked synced. Rynk keeps its own write policy.
                let preflight = (|| -> anyhow::Result<()> {
                    if let Some(vial) = hid.as_vial() {
                        for &i in &entries_to_write {
                            let td = &self.keycode_picker.tap_dance_entries[i];
                            for binding in [td.on_tap, td.on_hold, td.on_double_tap, td.on_tap_hold]
                            {
                                if binding.is_vial_native() {
                                    vial.preflight_vial_dynamic(binding, true)?;
                                }
                            }
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = preflight {
                    self.status_msg = crate::i18n::tr_catalog_format(
                        self.app_settings.language,
                        "status_messages.tap_dance_write_error",
                        &[("error", &e.to_string())],
                    );
                    td_save_ok = false;
                }
                for i in entries_to_write {
                    if !td_save_ok {
                        break;
                    }
                    let Some(td) = self.keycode_picker.tap_dance_entries.get(i).cloned() else {
                        continue;
                    };
                    match hid.set_tap_dance_bindings(
                        i as u8,
                        [td.on_tap, td.on_hold, td.on_double_tap, td.on_tap_hold],
                        td.tapping_term,
                    ) {
                        Ok(()) => {
                            if self.keycode_picker.tap_dance_synced_entries.len() <= i {
                                self.keycode_picker
                                    .tap_dance_synced_entries
                                    .resize(i + 1, Default::default());
                            }
                            self.keycode_picker.tap_dance_synced_entries[i] = td;
                        }
                        Err(e) => {
                            self.status_msg = crate::i18n::tr_catalog_format(
                                self.app_settings.language,
                                "status_messages.tap_dance_write_error",
                                &[("error", &e.to_string())],
                            );
                            td_save_ok = false;
                            break;
                        }
                    }
                }
            } else {
                self.status_msg = crate::i18n::tr_catalog_format(
                    self.app_settings.language,
                    "status_messages.tap_dance_write_error",
                    &[(
                        "error",
                        crate::i18n::tr_catalog(
                            self.app_settings.language,
                            "status_messages.device_unavailable",
                        ),
                    )],
                );
                td_save_ok = false;
            }
            // Consume this attempt. Failed device entries remain different from the
            // synced snapshot and retry after the next edit or picker close.
            self.keycode_picker.tap_dance_dirty = false;
            if td_save_ok && (self.status_msg.is_empty() || self.status_msg.starts_with("✓")) {
                self.status_msg = crate::i18n::tr_catalog(
                    self.app_settings.language,
                    "status_messages.tap_dance_saved",
                )
                .into();
            }
        }

        // AK820 serializes all four tables on the verified background owner.
        #[cfg(not(target_arch = "wasm32"))]
        self.maybe_start_combo_write(ctx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn update_native_background(
        &mut self,
        ctx: &egui::Context,
        now: f64,
        main_window_hidden_to_tray: bool,
        selected_device_is_bluetooth: bool,
    ) {
        self.update_native_background_for_platform(
            ctx,
            now,
            main_window_hidden_to_tray,
            selected_device_is_bluetooth,
            std::env::consts::OS,
        );
    }

    // OS policy is explicit so foreign admission can be exercised through the
    // complete production tick without pretending Linux is a native Mac.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn update_native_background_for_platform(
        &mut self,
        ctx: &egui::Context,
        now: f64,
        main_window_hidden_to_tray: bool,
        selected_device_is_bluetooth: bool,
        discovery_platform: &str,
    ) {
        #[cfg(feature = "mcp")]
        self.poll_mcp_loan(ctx);
        if self.rgb_exit_pending {
            self.poll_vial_hid_task(ctx);
            self.finish_deferred_exit_after_hid_write(ctx);
            return;
        }
        self.ak820_install_runtime.factory.poll(ctx);
        if self.ak820_install_runtime.factory.active() {
            return;
        }
        self.poll_ak820_install(ctx);
        if self.ak820_install_runtime.owns_hid() {
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
            return;
        }
        self.poll_ak820_rgb_task();
        self.poll_ak820_os_indicator_task();
        #[cfg(feature = "mcp")]
        self.poll_mcp_requests(ctx);
        self.poll_vial_hid_task(ctx);
        self.tick_sm62_fps(ctx);
        self.poll_sticky_layout_background(ctx);
        self.poll_settings_write(ctx);
        self.flush_due_qmk_setting_writes();
        if !main_window_hidden_to_tray
            && hid_lifecycle_writes_available(self.hid_write_lifecycle_busy())
        {
            self.handle_pending_imports(ctx, now);
        }
        // Discovery must progress while hidden and during device-scoped HID
        // work. After an unplug that work can remain pending until a scan
        // observes the missing endpoint and advances connection_generation.
        self.poll_device_scan(ctx);
        if !self.rynk_host_opens.is_empty() {
            // A background Rynk board's link opened, or its retry is due.
            self.sync_rynk_host_bridges();
        }
        self.maybe_start_bluetooth_reconnect_scan(ctx);

        // A worker temporarily borrows the handle; it is still the same
        // active transport and must not authorize full Bluetooth enumeration.
        // A Rynk session whose link broke is over: the next full scan,
        // which reopens its board, is not held back as for a live one.
        let hid_session_active = self
            .hid_device
            .as_ref()
            .is_some_and(|session| !session.link_lost())
            || self.hid_write_task_owner_active()
            || matches!(self.connect_state, ConnectState::Loading { .. });
        let bluetooth_busy = (selected_device_is_bluetooth && hid_session_active)
            || self.bluetooth_discovery_owner_active();
        // USB-only metadata enumeration is implemented without Bluetooth
        // device opens on these platforms. Keep the old fail-safe elsewhere.
        let has_discovered_devices = !self.device_manager.devices().is_empty();
        let full_interval =
            periodic_device_scan_interval_secs(hid_session_active, has_discovered_devices);
        // USB hotplug on every supported OS must not wait for global HID
        // refresh even with no Bluetooth keyboards. Keep full discovery for
        // cold startup/new Bluetooth devices, only when every owner allows it.
        let usb_metadata_supported = matches!(discovery_platform, "linux" | "windows" | "macos");
        let full_due = self.last_full_device_scan_at == 0.0
            || now - self.last_full_device_scan_at >= full_interval;
        let usb_only = usb_metadata_supported && (bluetooth_busy || !full_due);
        let interval = if usb_only || usb_metadata_supported {
            2.0
        } else {
            full_interval
        };
        if usb_only
            || periodic_device_scan_allowed(bluetooth_busy, hid_session_active || bluetooth_busy)
        {
            if (self.last_device_scan_at == 0.0 || now - self.last_device_scan_at >= interval)
                && (!usb_metadata_supported
                    || matches!(self.device_scan_state, DeviceScanState::Idle))
            {
                self.scan_frame = self.scan_frame.wrapping_add(1);
                self.last_device_scan_at = now;
                if !usb_only {
                    self.last_full_device_scan_at = now;
                }
                if usb_only {
                    self.start_usb_device_scan();
                } else {
                    self.start_device_scan();
                }
            }
            if usb_only || usb_metadata_supported {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                    (interval - (now - self.last_device_scan_at)).clamp(0.025, interval),
                ));
            }
        }

        self.poll_layer_write(ctx);
        self.poll_combo_write(ctx);
        #[cfg(target_os = "linux")]
        self.poll_ibus_reload(ctx);
        self.maybe_start_pending_layout_undo(ctx);
        self.maybe_start_pending_layer_write();
        self.maybe_start_combo_write(ctx);
        // Without a window the root gets no `ui` pass, where these start.
        #[cfg(target_os = "linux")]
        if self.linux_hidden_to_tray {
            self.write_pending_dynamic_entries(ctx);
        }
        self.finish_deferred_exit_after_hid_write(ctx);
        self.poll_text_expander_deferred_save();
        self.auto_reload_text_expander_rules_file();
        #[cfg(target_os = "linux")]
        self.poll_linux_universal_symbols_setup(ctx);
        self.poll_single_instance_signal(ctx);
        self.poll_connect(ctx);
        self.maybe_begin_bluetooth_reconnect();
        #[cfg(all(test, unix))]
        self.poll_console_export(ctx);
        let battery_view_attended = !self.main_window_in_background()
            && self.layout.is_some()
            && (self.main_menu_tab == MainMenuTab::Keyboard
                || (self.main_menu_tab == MainMenuTab::Settings && self.settings_tab == SettingsTab::AboutDevice))
            && ctx.input(|i| i.focused && i.viewport().minimized != Some(true));
        self.maybe_start_periodic_battery_refresh(ctx, main_window_hidden_to_tray, battery_view_attended);
        self.maybe_start_deferred_device_load(ctx, main_window_hidden_to_tray);
        if self.application_layout_runtime_needed() {
            self.foreground_repaint_subscription.get_or_insert_with(||
                crate::app_discovery::subscribe_foreground_repaint(ctx));
        } else {
            self.foreground_repaint_subscription = None;
        }
        self.update_application_layout_runtime();
        // eframe keeps App::logic alive while the GUI is hidden. Explicit RGB
        // sources keep their existing bounded tick; on_exit still stops them
        // when quitting or handing off to the lightweight layout helper.
        self.tick_ak820_rgb_scene(ctx);
        self.tick_ak820_os_indicator(ctx);
        // A cold full read can complete in this frame. Reconcile native Default
        // through its normal owner before an export freezes the profile library;
        // otherwise its author-data guard compares yesterday's Default to the
        // freshly read keys and the first request only warms the next attempt.
        self.finish_deferred_full_layout_action(ctx);
        // Foreground application changes happen while Entropy itself is not
        // focused. Keep a lightweight runtime tick alive so auto-switching is
        // not accidentally tied to egui input/repaint events.
        if self.application_layouts_supported()
            || (self.application_layout_bridge_connected()
                && !self.app_settings.application_layouts.is_empty())
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn tick_layout_import_lifecycle_for_test(&mut self, ctx: &egui::Context, now: f64) {
        // Exercise the same worker/deferred/import/runtime ordering as a native frame.
        // Keep periodic discovery not due even while a worker owns hid_device:
        // pretending the device is Bluetooth alone only suppresses scanning when
        // hid_device is Some. A real scan can invalidate this synthetic connection.
        self.last_device_scan_at = now.max(f64::EPSILON);
        // These synthetic import ticks do not model external rule-file edits.
        // Keep their unrelated watcher from replacing the operation's status
        // when an isolated test has no Text Expander rule files on disk.
        self.text_expander_rules_last_check_at = self.app_clock_now() + 60.0;
        crate::app_discovery::with_test_application_discovery_or_default(|| {
            self.update_native_background(ctx, now, false, true);
        });
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) fn tick_foreground_runtime_for_test(&mut self, ctx: &egui::Context, now: f64, hidden: bool) {
        self.last_device_scan_at = now.max(f64::EPSILON);
        self.last_full_device_scan_at = now.max(f64::EPSILON);
        self.text_expander_rules_last_check_at = self.app_clock_now() + 60.0;
        self.update_native_background(ctx, now, hidden, true);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn import_pending(&self) -> bool {
        self.pending_entlayout_import_path.is_some()
            || self.pending_entsettings_import_path.is_some()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn handle_pending_imports(&mut self, ctx: &egui::Context, now: f64) {
        if !self.import_pending() {
            self.import_progress_started_at = None;
            return;
        }
        // Unlock owns the foreground and the transport until it completes.
        // Leave the queued path (and its connection generation) intact.
        if self.pending_entlayout_import_path.is_some()
            && (self.unlock_open || self.vial_unlock_session_started || self.vial_unlock_polling)
        {
            self.import_progress_started_at = None;
            return;
        }
        let Some(started_at) = self.import_progress_started_at else {
            self.import_progress_started_at = Some(now);
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            return;
        };
        if now - started_at < 0.05 {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            return;
        }

        if let Some((path, opened_generation)) = self.pending_entlayout_import_path.clone() {
            if super::file_dialog::device_generation_stale(
                opened_generation,
                self.connection_generation,
            ) {
                // The device changed between choosing the file and this deferred
                // write; do not program the new device with the old one's import.
                self.pending_entlayout_import_path = None;
                self.fail_gui_entlayout_preparation("Keyboard changed before import dispatch".into());
                self.report_import_failure(
                    "status_messages.layout_import_failed_title",
                    crate::i18n::tr_catalog(
                        self.app_settings.language,
                        "status_messages.file_dialog_device_changed",
                    )
                    .into(),
                );
                self.import_progress_started_at = None;
                return;
            }
            match self.prepare_pending_entlayout_import_backup(ctx, &path) {
                Ok(false) => return, // Retain path while the existing owner worker reads.
                Ok(true) => {}
                Err(error) => {
                    self.pending_entlayout_import_path = None;
                    self.fail_gui_entlayout_preparation(format!("{error:#}"));
                    self.report_import_failure("status_messages.layout_import_failed_title",
                        format!("Layout import backup incomplete: {error:#}"));
                    self.import_progress_started_at = None;
                    return;
                }
            }
            match self.maybe_open_cross_keyboard_import(&path) {
                Ok(true) => {
                    self.pending_entlayout_import_path = None;
                    self.import_progress_started_at = None;
                    return;
                }
                Ok(false) => {}
                Err(error) => {
                    self.pending_entlayout_import_path = None;
                    self.gui_entlayout_preparation = None;
                    self.cross_keyboard_import = None;
                    self.report_import_failure("status_messages.layout_import_failed_title", format!("{error:#}"));
                    self.import_progress_started_at = None;
                    return;
                }
            }
            self.pending_entlayout_import_path = None;
            let result = self.import_entlayout_from_path(&path);
            // A consented transfer is one attempt, never a reusable write token.
            self.cross_keyboard_import = None;
            match result {
                Ok(report) => {
                    self.status_msg = crate::i18n::tr_catalog(
                        self.app_settings.language,
                        "status_messages.imported_entlayout",
                    )
                    .into();
                    self.import_report_title = crate::i18n::tr_catalog(
                        self.app_settings.language,
                        "status_messages.layout_import_report_title",
                    )
                    .into();
                    self.import_report_body = report;
                    self.import_report_open = true;
                }
                Err(e) => {
                    match e.downcast::<crate::rynk::entlayout::EntLayoutLossesNeedConsent>() {
                        // Nothing is written yet: the user decides on the list.
                        Ok(losses) => {
                            self.entlayout_losses_prompt =
                                Some((path, opened_generation, losses.message));
                        }
                        Err(e) => self.report_import_failure(
                            "status_messages.layout_import_failed_title",
                            crate::i18n::tr_catalog_format(
                                self.app_settings.language,
                                "status_messages.import_failed",
                                &[("error", &format!("{e:#}"))],
                            ),
                        ),
                    }
                }
            }
        }
        if let Some(path) = self.pending_entsettings_import_path.take() {
            match self.import_entsettings_from_path(ctx, &path) {
                Ok(report) => {
                    self.status_msg = crate::i18n::tr_catalog(
                        self.app_settings.language,
                        "status_messages.imported_app_settings",
                    )
                    .into();
                    self.import_report_title = crate::i18n::tr_catalog(
                        self.app_settings.language,
                        "status_messages.app_settings_import_report_title",
                    )
                    .into();
                    self.import_report_body = report;
                    self.import_report_open = true;
                }
                Err(e) => self.report_import_failure(
                    "status_messages.app_settings_import_failed_title",
                    crate::i18n::tr_catalog_format(
                        self.app_settings.language,
                        "status_messages.import_app_settings_failed",
                        &[("error", &format!("{e:#}"))],
                    ),
                ),
            }
        }
        self.import_progress_started_at = None;
    }

    /// A failed import says why in the report window and the log: with a
    /// layout on screen the status message is drawn nowhere.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn report_import_failure(&mut self, title_key: &'static str, message: String) {
        log::warn!("{message}");
        self.import_report_title =
            crate::i18n::tr_catalog(self.app_settings.language, title_key).into();
        self.import_report_body = message.clone();
        self.import_report_open = true;
        self.status_msg = message;
    }

    fn draw_import_report_text(ui: &mut egui::Ui, body: &str) {
        crate::ui_style::import_summary_text(ui, body);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn draw_import_progress_overlay(&mut self, ctx: &egui::Context) {
        if !self.import_pending() || self.unlock_open || self.vial_unlock_polling {
            return;
        }
        let width = (ctx.content_rect().width() - 56.0).clamp(100.0, 390.0);
        let style = ctx.global_style();
        egui::Modal::new(egui::Id::unique("import_progress_window"))
            .frame(crate::ui_style::modal_window_frame(&style, style.visuals.dark_mode))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.add(egui::Label::new(RichText::new(&self.import_progress_title).strong()).wrap());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(20.0));
                    ui.add(egui::Label::new(RichText::new(&self.import_progress_body).size(12.0)).wrap());
                });
            });
    }

    fn draw_import_report(&mut self, ctx: &egui::Context) {
        if !self.import_report_open {
            return;
        }
        let screen = ctx.content_rect().size();
        let short = self.import_report_body.lines().take(4).count() <= 3;
        let width = (screen.x - 56.0).clamp(100.0, if short { 480.0 } else { 600.0 });
        // The text may include a long path or a full list of import details.
        // Keep the title and dismissal action pinned across window/scale changes.
        let height = (screen.y - 128.0).clamp(32.0, if short { 104.0 } else { 410.0 });
        let style = ctx.global_style();
        let modal = egui::Modal::new(egui::Id::unique("import_report_window"))
            .frame(crate::ui_style::modal_window_frame(&style, style.visuals.dark_mode))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.add(egui::Label::new(RichText::new(&self.import_report_title).strong()).truncate());
                ui.separator();
                let (content, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
                crate::ui_style::import_summary_content(ui, content, &self.import_report_body);
                ui.add_space(4.0);
                ui.vertical_centered(|ui| {
                    crate::ui_style::modern_button(
                        ui, "OK", crate::ui_style::modal_action_button_size(), true,
                    ).clicked()
                }).inner
            });
        if modal.inner || modal.should_close() {
            self.import_report_open = false;
        }
    }

    /// What a Rynk board would not take from an `.entlayout`, and the choice
    /// to import without it or to leave the board as it is.
    #[cfg(not(target_arch = "wasm32"))]
    fn draw_entlayout_losses_prompt(&mut self, ctx: &egui::Context) {
        let Some((_, _, message)) = &self.entlayout_losses_prompt else {
            return;
        };
        let lang = self.app_settings.language;
        let body = format!(
            "{}\n{message}",
            crate::i18n::tr_catalog(lang, "entlayout.rynk_losses_hint")
        );
        let screen_rect = ctx.content_rect();
        egui::Area::new(egui::Id::unique("entlayout_losses_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen_rect.min)
            .show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, screen_rect.size());
                ui.interact(
                    rect,
                    egui::Id::unique("entlayout_losses_backdrop_blocker"),
                    egui::Sense::click_and_drag(),
                );
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    Color32::from_black_alpha(crate::ui_style::modal_backdrop_alpha(
                        ctx.global_style().visuals.dark_mode,
                    )),
                );
            });

        let mut open = true;
        let mut import_clicked = false;
        let mut cancel_clicked = false;
        crate::ui_style::centered_modal_window(
            ctx,
            crate::i18n::tr_catalog(lang, "entlayout.rynk_losses_title"),
            egui::Id::unique("entlayout_losses_window"),
            &mut open,
            Vec2::new(680.0, 620.0),
        )
        .show(ctx, |ui| {
            ui.set_min_size(Vec2::new(660.0, 560.0));
            let rect = ui.max_rect();
            let content_rect = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 34.0, rect.top() + 18.0),
                egui::pos2(rect.right() - 34.0, rect.bottom() - 74.0),
            );
            let button_size = crate::ui_style::modal_action_button_size();
            let button_gap = 10.0;
            let button_rect = egui::Rect::from_center_size(
                egui::pos2(rect.center().x, rect.bottom() - 34.0),
                egui::vec2(button_size.x * 2.0 + button_gap, button_size.y),
            );

            crate::ui_style::allocate_ui_at_rect(ui, content_rect, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(content_rect.height())
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(content_rect.width() - 18.0);
                        Self::draw_import_report_text(ui, &body);
                    });
            });

            crate::ui_style::allocate_ui_at_rect(ui, button_rect, |ui| {
                ui.allocate_ui_with_layout(
                    button_rect.size(),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        if crate::ui_style::modern_button(
                            ui,
                            crate::i18n::tr_catalog(lang, "common.cancel"),
                            button_size,
                            true,
                        )
                        .clicked()
                        {
                            cancel_clicked = true;
                        }
                        ui.add_space(button_gap);
                        if crate::ui_style::modern_button(
                            ui,
                            crate::i18n::tr_catalog(lang, "entlayout.rynk_losses_import"),
                            button_size,
                            true,
                        )
                        .clicked()
                        {
                            import_clicked = true;
                        }
                    },
                );
            });
        });

        if import_clicked {
            if let Some((path, generation, _)) = self.entlayout_losses_prompt.take() {
                self.begin_entlayout_import(path.clone());
                // The retry belongs to the connection the file was chosen for.
                self.pending_entlayout_import_path = Some((path.clone(), generation));
                self.entlayout_losses_accepted = Some(path);
            }
        } else if cancel_clicked || !open {
            self.entlayout_losses_prompt = None;
            self.status_msg =
                crate::i18n::tr_catalog(lang, "status_messages.import_cancelled").into();
        }
    }
}

fn should_write_dynamic_entries(
    entries_dirty: bool,
    keycode_picker_open: bool,
    _active_hid_is_bluetooth: bool,
    hid_write_task_active: bool,
) -> bool {
    entries_dirty && !keycode_picker_open && !hid_write_task_active
}

pub(super) fn combo_write_lifecycle_plan(
    combo_dirty: bool,
    keycode_picker_open: bool,
    entries: &[ComboEntry],
    synced_entries: &[ComboEntry],
) -> Option<super::combo_write::ComboWritePlan> {
    (combo_dirty && !keycode_picker_open)
        .then(|| super::combo_write::next_combo_write(entries, synced_entries))
}

fn tap_dance_entries_to_write(
    entries: &[crate::keycode_picker::TapDanceEntry],
    synced_entries: &[crate::keycode_picker::TapDanceEntry],
) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| (synced_entries.get(index) != Some(entry)).then_some(index))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::combo_write::ComboWritePlan;
    use super::super::layer_operations::LayerSnapshot;
    use super::super::settings_write_queue::SettingsWriteStatus;
    #[cfg(target_os = "linux")]
    use super::super::vial_hid_task::vial_macro_worker_fixture;
    use super::*;
    use crate::keyboard::{KeyboardLayout, LayoutOption, PhysicalKey};

    #[cfg(target_os = "linux")]
    type TestScanReceiver =
        std::sync::mpsc::Receiver<(bool, std::sync::mpsc::Sender<Result<Vec<Device>, String>>)>;

    #[cfg(target_os = "linux")]
    fn intercept_macro_fixture_scans(app: &mut EntropyApp) -> TestScanReceiver {
        assert!(matches!(app.update_check, UpdateCheckState::Idle));
        assert!(app.device_manager.devices().is_empty());
        let (sender, receiver) = std::sync::mpsc::channel();
        app.test_device_scan_requests = Some(sender);
        receiver
    }

    fn start_screen_texts(app: &mut EntropyApp) -> Vec<String> {
        #[cfg(target_os = "linux")]
        { app.test_device_scan_udev_access = Some(super::super::app_settings_ui::UdevAccess {
            vial: true, rynk: true,
        }); }
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for _ in 0..3 {
            let output = crate::app::discard_texture_deltas(ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()),
            ));
            texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if shape.clip_rect.intersects(text.visual_bounding_rect()) =>
                {
                    Some(text.galley.text().to_owned())
                }
                _ => None,
            }).collect();
        }
        texts
    }

    #[test]
    fn selected_keyboard_without_layout_shows_reconnecting_instead_of_fake_keys() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.language = crate::i18n::Language::English;
        // A USB inventory refresh can retain the selected index before the
        // full discovery pass has a chance to start the connection worker.
        app.device_manager.replace_devices(vec![Device {
            name: "Phenom".into(),
            vendor_id: 0x1209,
            product_id: 0x2327,
            manufacturer: "Ergohaven".into(),
            serial_number: "test".into(),
            bus_type: "Usb".into(),
            path: "test".into(),
            instance_token: "test".into(),
            firmware: FirmwareProtocol::Vial,
        }]);
        app.selected_device = Some(0);
        assert!(app.layout.is_none());
        assert!(matches!(app.connect_state, ConnectState::Idle));
        assert!(app.status_msg.is_empty());

        let texts = start_screen_texts(&mut app);
        assert!(
            texts.iter().any(|text| text == "Reconnecting keyboard…"),
            "expected reconnect status, painted: {texts:?}",
        );
        assert!(!texts.iter().any(|text| text == "K0" || text == "K47"));
    }

    #[test]
    fn start_screen_hides_application_layouts_with_cached_offline_device() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.language = crate::i18n::Language::Russian;
        let key = "vial-0000000000000042".to_owned();
        app.app_settings.application_layouts.insert(
            key.clone(),
            crate::application_layouts::DeviceApplicationLayouts::default(),
        );
        app.app_settings.last_application_layout_device_key = Some(key);
        app.app_settings.last_application_layout_device_name = Some("Macropad v3".to_owned());
        assert!(app.offline_application_layouts_available());
        let texts = start_screen_texts(&mut app);
        assert!(texts.iter().any(|text| text == crate::i18n::tr_catalog(
            crate::i18n::Language::Russian, "connection.waiting_for_keyboard"
        )), "must exercise the waiting screen: {texts:?}");
        assert!(!texts.iter().any(|text| text == "Раскладки приложений"),
            "disconnected start screen exposes cached application layouts: {texts:?}");
    }

    #[test]
    fn start_screen_without_cached_device_hides_application_layouts() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.language = crate::i18n::Language::English;
        let texts = start_screen_texts(&mut app);
        assert!(texts.iter().any(|text| text == crate::i18n::tr_catalog(crate::i18n::Language::English, "connection.waiting_for_keyboard")), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "Application layouts"), "{texts:?}");
    }

    #[test]
    fn start_screen_disconnect_hides_layouts_and_connected_capability_keeps_menu() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.language = crate::i18n::Language::English;
        let device = crate::device::Device {
            name: "M4CR0Pad v3".into(), vendor_id: 0xE126, product_id: 0x0042,
            manufacturer: "Ergohaven".into(), serial_number: "visibility-test".into(),
            bus_type: "Usb".into(), path: "/dev/hidraw-visibility-test".into(),
            instance_token: "visibility-test-instance".into(), firmware: FirmwareProtocol::Vial,
        };
        app.device_manager.replace_devices(vec![device.clone()]);
        app.selected_device = Some(0);
        app.current_keyboard_id = Some(0x42);
        app.device_about_info = Some(DeviceAboutInfo {
            vendor_id: device.vendor_id, product_id: device.product_id, path: device.path.clone(),
            supports_application_layouts: true, ..Default::default()
        });
        app.remember_connected_application_layout_device();
        let key = app.application_layout_device_key().unwrap();
        app.app_settings.application_layouts.entry(key).or_default();
        let ctx = egui::Context::default();
        let menu = |app: &mut EntropyApp| {
            let mut output = None;
            for _ in 0..3 {
                output = Some(crate::app::discard_texture_deltas(ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))),
                        ..Default::default()
                    },
                    |ui| app.draw_layout_advanced_dropdown(ui, crate::i18n::Language::English,
                        Some(egui::Rect::from_min_size(egui::pos2(400.0, 10.0), egui::vec2(100.0, 32.0))),
                        false, true, false),
                )));
            }
            output.unwrap().shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text() == "Autolayer"
                    && shape.clip_rect.intersects(text.visual_bounding_rect())))
        };
        assert!(menu(&mut app), "live compatible device retains its application-layout menu");
        app.device_about_info.as_mut().unwrap().supports_application_layouts = false;
        assert!(!menu(&mut app), "cached profiles cannot enable an incompatible live device");
        app.device_about_info.as_mut().unwrap().supports_application_layouts = true;
        app.device_about_info.as_mut().unwrap().path = "different-device".into();
        assert!(!menu(&mut app), "stale capability for another path cannot enable the menu");
        app.selected_device = None;
        app.device_manager.replace_devices(Vec::new());
        app.clear_connected_keyboard_state("No device detected");
        assert!(app.offline_application_layouts_available(), "disconnect retains the saved library");
        let texts = start_screen_texts(&mut app);
        assert!(texts.iter().any(|text| text == crate::i18n::tr_catalog(crate::i18n::Language::English, "connection.waiting_for_keyboard")), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "Application layouts" || text == "Autolayer"), "{texts:?}");
    }

    // Click the production reconnect banner, then render the real App dispatcher.
    fn choose_device_from_autolayer(available: Vec<Device>) -> EntropyApp {
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.language = crate::i18n::Language::English;
        let key = "vial-0000000000000042".to_owned();
        app.app_settings.application_layouts.insert(
            key.clone(), crate::application_layouts::DeviceApplicationLayouts::default());
        app.app_settings.last_application_layout_device_key = Some(key);
        app.app_settings.last_application_layout_device_name = Some("Macropad v3".into());
        app.open_application_layouts_page();
        assert!(app.settings_tab == SettingsTab::ApplicationLayouts);
        let device = Device {
            name: "K:04".into(), vendor_id: 0xE126, product_id: 0x0074,
            manufacturer: "Ergohaven".into(), serial_number: "navigation-test".into(),
            bus_type: "Bluetooth".into(), path: "/nonexistent/navigation-bt".into(),
            instance_token: "navigation-bt".into(), firmware: FirmwareProtocol::Vial,
        };
        app.connect_state = ConnectState::Reconnecting(BluetoothReconnectState::new(
            device.stable_identity(), device.name));
        app.device_manager.replace_devices(available);
        // Hold discovery completion under test control, never query physical HID.
        let (tx, _rx) = std::sync::mpsc::channel();
        app.test_device_scan_requests = Some(tx);
        let ctx = egui::Context::default();
        let mut button = None;
        for events in [Vec::new(), Vec::new(), Vec::new()] {
            let output = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))),
                events, ..Default::default()
            }, |_ui| app.draw_bluetooth_reconnect_status(&ctx)));
            button = output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == crate::i18n::tr_catalog(
                    crate::i18n::Language::English, "connection.choose_another_device") =>
                    Some(t.visual_bounding_rect().center()),
                _ => None,
            });
        }
        let pos = button.expect("production Choose device button must be visible");
        for pressed in [true, false] {
            let _ = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))),
                events: vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
                }], ..Default::default()
            }, |_ui| app.draw_bluetooth_reconnect_status(&ctx)));
        }
        assert!(matches!(app.connect_state, ConnectState::SelectingDevice), "button did not dispatch");
        assert!(app.selected_device.is_none());
        app
    }

    #[test]
    fn choose_device_from_autolayer_without_devices_renders_neutral_waiting_screen() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = choose_device_from_autolayer(Vec::new());
        let saved = app.app_settings.application_layouts.clone();
        let mapping_title = crate::i18n::tr_catalog(
            app.app_settings.language,
            "autolayer_guide.mapping_title",
        );
        let texts = start_screen_texts(&mut app);
        assert!(texts.iter().any(|t| t == crate::i18n::tr_catalog(
            crate::i18n::Language::English, "connection.waiting_for_keyboard")),
            "Choose device must show neutral waiting screen, not stale Autolayer: {texts:?}");
        assert!(!texts.iter().any(|t| ["Application layouts", "Autolayer", "Back to connection"].contains(&t.as_str())), "{texts:?}");
        assert!(!texts.iter().any(|t| t == mapping_title), "{texts:?}");
        assert_eq!(app.app_settings.application_layouts, saved, "saved profiles must survive navigation");
        assert!(!texts.iter().any(|t| ["Enable", "Edit", "Categories", "Add", "Delete"].contains(&t.as_str())), "no stale page actions: {texts:?}");
        // Navigation reset must not disable explicit offline library editing.
        app.open_application_layouts_page();
        let offline = start_screen_texts(&mut app);
        assert!(offline.iter().any(|t| t == mapping_title), "{offline:?}");
        assert!(offline.iter().any(|t| t == "Back to connection"), "{offline:?}");
    }

    #[test]
    fn choose_device_from_autolayer_with_available_device_renders_actual_picker() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let device = Device {
            name: "Navigation control USB".into(), vendor_id: 0xE126, product_id: 0x0042,
            manufacturer: "Ergohaven".into(), serial_number: "navigation-usb".into(),
            bus_type: "Usb".into(), path: "/nonexistent/navigation-usb".into(),
            instance_token: "navigation-usb".into(), firmware: FirmwareProtocol::Vial,
        };
        let label = device.display_name_with_transport(&device.name);
        let mut app = choose_device_from_autolayer(vec![device]);
        let texts = start_screen_texts(&mut app);
        assert!(texts.iter().any(|t| t == &label), "actual picker entry missing: {texts:?}");
        assert!(!texts.iter().any(|t| ["Application layouts", "Autolayer", "Back to connection"].contains(&t.as_str())), "{texts:?}");
        assert!(matches!(app.connect_state, ConnectState::SelectingDevice));
        assert!(app.main_menu_tab == MainMenuTab::Keyboard);
    }

    #[test]
    fn scripted_app_clock_does_not_advance_with_host_time() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        app.test_set_app_clock(11.5);
        // Simulate a slow frame or a scheduler pause without sleeping.
        app.app_clock -= std::time::Duration::from_secs(3);
        assert_eq!(app.app_clock_now(), 11.5);
    }

    #[test]
    fn logic_only_ticks_advance_device_discovery_with_frozen_painted_time() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_inert_for_test();
        ctx.run_ui(
            egui::RawInput {
                time: Some(10.0),
                ..Default::default()
            },
            |_| {},
        )
        .drop_without_applying_deltas();
        let painted_time = ctx.input(|i| i.time);
        let (tx, scans) = mpsc::channel();
        app.test_device_scan_requests = Some(tx);
        app.last_device_scan_at = 10.0;
        app.last_full_device_scan_at = 10.0;
        let mut frame = eframe::Frame::_new_kittest();
        for (now, due) in [(11.5, false), (12.1, true), (12.2, false), (14.2, true)] {
            app.test_set_app_clock(now);
            let raw = egui::RawInput {
                time: Some(now),
                ..Default::default()
            };
            let _ = ctx.run_logic(&raw, |ctx| eframe::App::logic(&mut app, ctx, &mut frame));
            assert_eq!(ctx.input(|i| i.time), painted_time);
            if due {
                let (usb_only, complete) = scans
                    .try_recv()
                    .expect("live deadline must dispatch discovery");
                assert!(!usb_only, "an empty inventory needs full discovery");
                complete.send(Ok(vec![])).unwrap();
            } else {
                assert!(
                    scans.try_recv().is_err(),
                    "keep the scan rate limit at scripted time {now}; last scan at {}",
                    app.last_device_scan_at,
                );
            }
        }
        assert!(app.last_full_device_scan_at >= 14.2);
    }

    #[test]
    fn hidden_window_keeps_text_expander_debounce_and_reload_progressing() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        let ctx = egui::Context::default();
        let hi = crate::text_expander::TextExpansionRule {
            enabled: true,
            trigger: "hi".into(),
            replacement: "hello".into(),
        };
        app.app_settings.text_expansion_rules.push(hi);
        // An edit at t=10s queues a save. The window then hides, so every
        // background tick below paints nothing: the painted egui input time
        // stays frozen at 10.0 while the monotonic app clock keeps advancing.
        app.test_set_app_clock(10.0);
        app.queue_text_expander_settings_save();
        assert!(app.text_expander_settings_save_pending);
        // Hidden 0.2s later, before the 0.45s debounce deadline: no save yet.
        app.test_set_app_clock(10.2);
        app.update_native_background(&ctx, 10.0, true, false);
        assert!(
            app.text_expander_settings_save_pending,
            "debounce must not fire before its deadline"
        );
        // Hidden past the deadline: the deferred save fires even though the
        // painted time never moved (only `run_logic` ticked).
        app.test_set_app_clock(10.5);
        app.update_native_background(&ctx, 10.0, true, false);
        assert!(
            !app.text_expander_settings_save_pending,
            "deferred save must fire while the window is hidden"
        );
        // External reload: rewrite the primary rules file (new content) and mark
        // the stored signature stale, then tick hidden past the 1.0s interval.
        let bye = crate::text_expander::TextExpansionRule {
            enabled: true,
            trigger: "bye".into(),
            replacement: "goodbye".into(),
        };
        crate::app::app_storage::save_text_expansion_rules(&[bye.clone()]);
        app.text_expander_rules_signature = Vec::new();
        app.test_set_app_clock(12.0);
        app.update_native_background(&ctx, 10.0, true, false);
        assert!(
            app.text_expander_rules_last_check_at > 10.5,
            "the reload check must keep advancing on the app clock"
        );
        assert_eq!(
            app.app_settings.text_expansion_rules,
            vec![bye],
            "the external reload must progress while the window is hidden"
        );
    }

    #[test]
    fn tray_background_tick_keeps_macropad_service_alive_with_k04_selected() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        let mut macropad = crate::device::test_usb_device("3-3", 5, 0x42);
        macropad.name = "M4CR0Pad v3".into();
        let mut k04 = crate::device::test_usb_device("3-2", 9, 0x04);
        k04.name = "K:04".into();
        app.device_manager
            .replace_devices(vec![macropad.clone(), k04]);
        app.selected_device = Some(1);
        app.last_device_scan_at = 1.0;
        app.app_settings
            .application_layouts
            .insert("tray-macropad".into(), Default::default());
        let bridge = crate::qmk_hid_host::QmkHidHostBridge::test_inert(
            macropad.clone(),
            Default::default(),
            None,
            crate::qmk_hid_host::HostProtocol::Discover,
        );
        // Cold-start worker has not published UID/capabilities yet.
        app.qmk_hid_hosts.insert(macropad.path.clone(), bridge);
        let ctx = egui::Context::default();
        let mut delay = std::time::Duration::MAX;
        for frame in 0..4 {
            let output = crate::app::discard_texture_deltas(ctx.run_ui(
                egui::RawInput {
                    time: Some(f64::from(frame)),
                    ..Default::default()
                },
                |ui| {
                    app.update_native_background(ui.ctx(), 1.0, true, true);
                },
            ));
            delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        assert!(
            delay <= std::time::Duration::from_millis(200),
            "hidden tray runtime stopped ticking while Macropad is connected: {delay:?}"
        );
        assert_eq!(app.selected_device, Some(1));
    }

    #[test]
    fn a_failed_layout_import_says_why_in_the_report_window() {
        let storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        let ctx = egui::Context::default();
        let title = crate::i18n::tr_catalog(
            app.app_settings.language,
            "status_messages.layout_import_failed_title",
        );
        // With a layout on screen the status message is drawn nowhere.
        let missing = storage.path().join("missing.entlayout");
        app.begin_entlayout_import(missing.clone());
        app.handle_pending_imports(&ctx, 1.0);
        app.handle_pending_imports(&ctx, 1.1);
        assert!(!app.import_pending());
        assert!(app.import_report_open);
        assert_eq!(app.import_report_title, title);
        assert!(
            app.import_report_body
                .contains(&missing.display().to_string()),
            "{}",
            app.import_report_body
        );

        app.import_report_open = false;
        app.begin_entlayout_import(missing);
        app.connection_generation += 1;
        app.handle_pending_imports(&ctx, 2.0);
        app.handle_pending_imports(&ctx, 2.1);
        assert!(
            app.import_report_open,
            "a device change stops the import too"
        );
        assert_eq!(
            app.import_report_body,
            crate::i18n::tr_catalog(
                app.app_settings.language,
                "status_messages.file_dialog_device_changed"
            )
        );
    }

    #[test]
    fn a_rynk_import_asks_about_its_losses_and_other_failures_say_why() {
        let storage = crate::app::app_storage::ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        let ctx = egui::Context::default();
        // A non-Magic key a Rynk board cannot hold: ordinary losses still ask
        // for consent, while unsupported QMK Magic is a hard preflight error.
        let mut layout = KeyboardLayout::from_vial_json(&serde_json::json!({
            "name": "Rynk import fixture",
            "matrix": { "rows": 1, "cols": 1 },
            "layouts": { "keymap": [["0,0"]] }
        }))
        .unwrap();
        // A same-keyboard Rynk document exercises the loss prompt. A Vial
        // document instead goes through cross-keyboard transfer review.
        layout.firmware = FirmwareProtocol::Rynk;
        app.firmware = FirmwareProtocol::Rynk;
        layout.layers = vec![vec![crate::keyboard::KeyBinding::Vial(0xFFFF)]];
        app.layout = Some(layout);
        let file = storage.path().join("lossy.entlayout");
        std::fs::write(&file, app.entlayout_export_json().unwrap().unwrap()).unwrap();
        app.layout.as_mut().unwrap().layers[0][0] = 0x0004.into();
        let stored = crate::rynk::session::testing::Stored::new(1, 1, 1);
        let (board, state) = crate::rynk::session::testing::board(stored);
        let link = crate::rynk::session::testing::link("import-consent", &board);
        app.hid_device = Some(crate::device_session::DeviceSession::Rynk(
            crate::rynk::session::RynkSession::new(link),
        ));

        // What the board would lose waits for the user, before any write.
        app.begin_entlayout_import(file.clone());
        app.handle_pending_imports(&ctx, 1.0);
        app.handle_pending_imports(&ctx, 1.1);
        assert!(
            app.entlayout_losses_prompt.as_ref().is_some_and(|(path, generation, message)|
                *path == file && *generation == app.connection_generation && !message.is_empty()),
            "{}", app.import_report_body
        );
        assert!(!app.import_report_open);
        assert!(app.cross_keyboard_import.is_none());
        assert_eq!(state.lock().unwrap().writes(), []);

        // Any other failure says why in the report window.
        app.entlayout_losses_prompt = None;
        app.begin_entlayout_import(storage.path().join("missing.entlayout"));
        app.handle_pending_imports(&ctx, 2.0);
        app.handle_pending_imports(&ctx, 2.1);
        assert!(app.entlayout_losses_prompt.is_none());
        assert!(app.import_report_open);
        assert_eq!(
            app.import_report_title,
            crate::i18n::tr_catalog(
                app.app_settings.language,
                "status_messages.layout_import_failed_title",
            )
        );
        assert!(app.import_report_body.contains("missing.entlayout"));
        assert_eq!(state.lock().unwrap().writes(), []);
    }

    #[test]
    fn macro_tab_preflight_does_not_reopen_after_cancel_until_tab_changes() {
        let mut app = EntropyApp::new_inert_for_test();
        app.firmware = FirmwareProtocol::Vial;
        app.layout = Some(
            KeyboardLayout::from_vial_json(&serde_json::json!({
                "name": "Test keyboard",
                "matrix": { "rows": 1, "cols": 1 },
                "layouts": { "keymap": [["0,0"]] }
            }))
            .unwrap(),
        );
        app.vial_unlocked = Some(false);
        app.keycode_picker.open_full_key_picker(app.keycode_picker.selected_tab);
        app.keycode_picker.selected_tab = KeycodeTab::Macro;

        app.maybe_open_macro_unlock_preflight();
        assert!(app.unlock_open);
        assert!(!app.vial_unlock_session_started);
        app.dismiss_vial_unlock_preflight();
        app.maybe_open_macro_unlock_preflight();
        assert!(!app.unlock_open);

        app.keycode_picker.reset_picker_session();
        app.maybe_open_macro_unlock_preflight();
        app.keycode_picker.macros_dirty = true;
        app.maybe_start_macro_write(&egui::Context::default());
        assert!(!app.unlock_open);
        assert!(app.keycode_picker.macros_dirty);
        app.keycode_picker.open_full_key_picker(app.keycode_picker.selected_tab);
        app.maybe_open_macro_unlock_preflight();
        assert!(app.unlock_open);
    }

    #[test]
    fn logic_never_paints_the_layout_indicator_viewport() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let mut frame = eframe::Frame::_new_kittest();
        app.app_settings.sticky_layout_window = true;

        let output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
                eframe::App::logic(&mut app, ui.ctx(), &mut frame);
            }));

        assert!(output.shapes.is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn only_device_connection_replaces_the_layout_canvas() {
        let idle = ConnectState::Idle;
        assert!(!connection_replaces_layout_canvas(&idle, false));
        let selecting = ConnectState::SelectingDevice;
        assert!(!connection_replaces_layout_canvas(&selecting, false));

        let (_sender, receiver) = std::sync::mpsc::channel();
        let now = std::time::Instant::now();
        let device = Device {
            name: "Test keyboard".to_owned(),
            vendor_id: 0xFFFF,
            product_id: 0xFFFF,
            manufacturer: "Test".to_owned(),
            serial_number: "test".to_owned(),
            bus_type: "Usb".to_owned(),
            path: "/nonexistent/entropy-test".to_owned(),
            instance_token: "test".to_owned(),
            firmware: FirmwareProtocol::Vial,
        };
        let loading = ConnectState::Loading {
            device: Box::new(device.clone()),
            rx: receiver,
            started_at: now,
            last_progress_at: now,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            reconnect: None,
        };
        assert!(connection_replaces_layout_canvas(&loading, false));
        assert!(connection_replaces_layout_canvas(&loading, true));

        let reconnecting_loading = ConnectState::Loading {
            device: Box::new(device),
            rx: std::sync::mpsc::channel().1,
            started_at: now,
            last_progress_at: now,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            reconnect: Some(BluetoothReconnectState::new(
                Device {
                    name: "K:04".to_owned(),
                    vendor_id: 0xE126,
                    product_id: 0x0074,
                    manufacturer: "Ergohaven".to_owned(),
                    serial_number: "AA:BB:CC:DD:EE:FF".to_owned(),
                    bus_type: "Bluetooth".to_owned(),
                    path: "/dev/hidraw4".to_owned(),
                    instance_token: "/dev/hidraw4".to_owned(),
                    firmware: FirmwareProtocol::Vial,
                }
                .stable_identity(),
                "K:04 (Bluetooth)".to_owned(),
            )),
        };
        assert!(connection_replaces_layout_canvas(
            &reconnecting_loading,
            false
        ));
        assert!(!connection_replaces_layout_canvas(
            &reconnecting_loading,
            true
        ));
    }

    #[test]
    fn vial_unlock_disables_layout_background_interactions() {
        assert!(should_disable_layout_background(false, true, false));
        assert!(should_disable_layout_background(false, false, true));
        assert!(should_disable_layout_background(false, true, true));
        assert!(!should_disable_layout_background(false, false, false));
    }

    #[test]
    fn bluetooth_reconnect_keeps_layout_background_disabled() {
        assert!(should_disable_layout_background(true, false, false));
    }

    #[test]
    fn dirty_dynamic_entries_write_over_bluetooth() {
        assert!(should_write_dynamic_entries(true, false, true, false));
    }

    #[test]
    fn dynamic_entries_wait_while_key_picker_is_open() {
        assert!(!should_write_dynamic_entries(true, true, true, false));
        assert!(!should_write_dynamic_entries(true, true, false, false));
    }

    #[test]
    fn clean_dynamic_entries_do_not_write() {
        assert!(!should_write_dynamic_entries(false, false, true, false));
        assert!(!should_write_dynamic_entries(false, false, false, false));
    }

    #[test]
    fn dirty_dynamic_entries_wait_while_hid_is_owned_by_another_write_task() {
        assert!(!should_write_dynamic_entries(true, false, false, true));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn locked_vial_retains_pending_tap_dance_write_until_unlock() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let (hid_device, recorder) = crate::hid::HidDevice::test_device();
        app.firmware = FirmwareProtocol::Vial;
        app.layout = Some(
            KeyboardLayout::from_vial_json(&serde_json::json!({
                "name": "Test keyboard",
                "matrix": { "rows": 1, "cols": 1 },
                "layouts": { "keymap": [["0,0"]] }
            }))
            .unwrap(),
        );
        app.hid_device = Some(hid_device.into());
        app.vial_unlocked = Some(false);
        let entry = crate::keycode_picker::TapDanceEntry {
            on_tap: 0x0004.into(),
            tapping_term: 175,
            ..Default::default()
        };
        app.keycode_picker.tap_dance_entries = vec![entry.clone()];
        app.keycode_picker.tap_dance_synced_entries = vec![Default::default()];
        app.keycode_picker.tap_dance_dirty = true;
        let mut frame = eframe::Frame::_new_kittest();

        crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
            eframe::App::ui(&mut app, ui, &mut frame);
        }))
        .drop_without_applying_deltas();
        assert!(app.keycode_picker.tap_dance_dirty);
        assert!(recorder.requests().is_empty());

        let mut readback = [0; 32];
        readback[1..3].copy_from_slice(&entry.on_tap.vial_keycode().to_le_bytes());
        readback[9..11].copy_from_slice(&entry.tapping_term.to_le_bytes());
        recorder.respond_with([[0; 32], readback]);
        app.vial_unlocked = Some(true);
        crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
            eframe::App::ui(&mut app, ui, &mut frame);
        }))
        .drop_without_applying_deltas();
        assert!(!app.keycode_picker.tap_dance_dirty);
        assert_eq!(app.keycode_picker.tap_dance_synced_entries[0], entry);
        assert!(!recorder.requests().is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn settings_task_defers_and_drains_hid_writes_before_exit() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let (mut app, scans) = EntropyApp::new_isolated_hid_for_test();
        let (hid_device, recorder) = crate::hid::HidDevice::test_device();
        let mut tap_dance = [0; 10];
        recorder.respond_by(move |request| {
            let mut reply = [0; 32];
            match request[..4] {
                // The built-in replies supply a 64-byte, empty macro buffer.
                [0x0C, ..] => reply[..2].copy_from_slice(&[0x0C, 1]),
                [0xFE, 0x0D, 0x02, 0] => tap_dance.copy_from_slice(&request[4..14]),
                [0xFE, 0x0D, 0x01, 0] => reply[1..11].copy_from_slice(&tap_dance),
                _ => return None,
            }
            Some(Ok(reply))
        });
        app.hid_device = Some(hid_device.into());
        app.keycode_picker.supports_macro = true;
        app.keycode_picker.macro_count = 1;
        app.queue_touchpad_setting_write("Sniper sensitivity".to_owned(), 121, 1, 1, 2);
        assert!(app.settings_write_task.is_some());

        app.keycode_picker.macro_texts = vec![b"abc".to_vec()];
        app.keycode_picker.mark_macros_dirty();
        app.combo_entries = vec![combo([0x0004, 0x0005, 0, 0], 0x0006)];
        app.combo_synced_entries = vec![ComboEntry::default()];
        app.combo_dirty = true;
        app.combo_edit_revision = 1;
        app.combo_term = Some(150);
        app.combo_term_dirty = true;
        app.keycode_picker.tap_dance_entries = vec![crate::keycode_picker::TapDanceEntry {
            on_tap: 0x0004.into(),
            tapping_term: 175,
            ..Default::default()
        }];
        app.keycode_picker.tap_dance_synced_entries = vec![Default::default()];
        app.keycode_picker.tap_dance_dirty = true;
        app.key_override_entries = vec![KeyOverrideEntry::default()];
        app.key_override_pick_target = Some(KeyOverridePickField::Trigger);
        app.keycode_picker.result = Some(0x0004.into());
        app.pending_tap_hold_numeric_writes.insert(7, 175);
        app.tap_hold_numeric_write_due = Some(std::time::Instant::now());
        let deferred =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                assert!(app.defer_exit_until_hid_write_returns(&ctx));
            }));
        assert!(deferred.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose));
        assert!(app.exit_after_hid_write);
        assert!(app.keycode_picker.macros_dirty);
        assert!(app.combo_dirty);
        assert_eq!(app.pending_tap_hold_numeric_writes.get(&7), Some(&175));

        let mut frame = eframe::Frame::_new_kittest();
        let mut close_sent = false;
        for _ in 0..200 {
            let output =
                crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
                    app.update_native_background(&ctx, 0.0, false, false);
                    eframe::App::ui(&mut app, ui, &mut frame);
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

        // Keep this unrelated scan pending rather than publishing an empty
        // inventory against the synthetic connection during writeback.
        let _scan_completion = scans.try_recv().expect("discovery was intercepted").1;
        assert!(close_sent, "{}", app.status_msg);
        assert!(app.hid_device.is_some(), "Close must not rely on disconnect");
        assert!(!app.hid_write_task_active());
        assert!(!app.keycode_picker.macros_dirty);
        assert!(!app.combo_dirty);
        assert!(!app.combo_term_dirty);
        assert!(!app.keycode_picker.tap_dance_dirty);
        assert_eq!(
            app.keycode_picker.tap_dance_entries,
            app.keycode_picker.tap_dance_synced_entries
        );
        assert!(!app.key_override_dirty);
        assert!(app.pending_tap_hold_numeric_writes.is_empty());
        let requests = recorder.requests();
        assert!(requests
            .iter()
            .any(|request| request[..8] == *b"\x0f\x00\x00\x04abc\x00"));
        assert!(requests
            .iter()
            .any(|request| request[..6] == [0xFE, 0x0D, 0x06, 0, 4, 0]));
        assert!(requests
            .iter()
            .any(|request| request[..3] == [0xfe, 0x0d, 0x04]));
        assert!(requests
            .iter()
            .any(|request| request[..3] == [0xfe, 0x0d, 0x02]));
        assert!(requests
            .iter()
            .any(|request| request[..4] == [0xfe, 0x0b, 7, 0]));
    }

    fn combo(keys: [u16; 4], output: u16) -> ComboEntry {
        ComboEntry {
            keys: keys.map(crate::keyboard::KeyBinding::Vial),
            output: output.into(),
            layer: None,
            ..Default::default()
        }
    }

    #[test]
    fn combo_lifecycle_keeps_incomplete_draft_off_hid_path() {
        let entries = [combo([0x0004, 0, 0, 0], 0x0005)];
        let synced = [ComboEntry::default()];

        assert_eq!(
            combo_write_lifecycle_plan(true, false, &entries, &synced),
            Some(ComboWritePlan::Incomplete { index: 0 })
        );
    }

    #[test]
    fn combo_lifecycle_schedules_only_changed_valid_slot() {
        let unchanged = combo([0x0004, 0x0005, 0, 0], 0x0006);
        let changed = combo([0x0007, 0x0008, 0, 0], 0x0009);
        let previous = combo([0x0007, 0x0008, 0, 0], 0x000a);

        assert_eq!(
            combo_write_lifecycle_plan(
                true,
                false,
                &[unchanged.clone(), changed.clone(), unchanged.clone()],
                &[unchanged.clone(), previous, unchanged]
            ),
            Some(ComboWritePlan::Write {
                index: 1,
                entry: changed,
            })
        );
    }

    #[test]
    fn tap_dance_writeback_targets_only_changed_entries() {
        let unchanged = crate::keycode_picker::TapDanceEntry {
            on_tap: 0x002c.into(),
            tapping_term: 150,
            ..Default::default()
        };
        let changed = crate::keycode_picker::TapDanceEntry {
            on_hold: 0x0202.into(),
            ..unchanged.clone()
        };

        assert_eq!(
            tap_dance_entries_to_write(
                &[unchanged.clone(), changed],
                &[unchanged.clone(), unchanged]
            ),
            vec![1]
        );
    }

    #[test]
    fn combo_task_defers_settings_changes_and_exit_writes_until_handle_returns() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let (hid_device, recorder) = crate::hid::HidDevice::test_device();
        app.hid_device = Some(hid_device.into());
        app.combo_entries = vec![combo([0x0004, 0x0005, 0, 0], 0x0006)];
        app.combo_synced_entries = vec![ComboEntry::default()];
        app.combo_dirty = true;
        app.combo_edit_revision = 1;
        app.maybe_start_combo_write(&ctx);
        assert!(app.hid_write_task_active());

        app.key_override_entries = vec![KeyOverrideEntry::default()];
        app.key_override_pick_target = Some(KeyOverridePickField::Trigger);
        app.keycode_picker.result = Some(0x0004.into());
        app.pending_tap_hold_numeric_writes.insert(7, 175);
        app.layout = Some(KeyboardLayout {
            name: "Test".into(),
            rows: 0,
            cols: 0,
            keys: vec![],
            encoders: vec![],
            layers: vec![],
            encoder_layers: vec![],
            native_encoder_layers: Vec::new(), native_matrix_layers: Vec::new(),
            layer_names: vec![],
            custom_keycodes: vec![],
            layout_options: vec![LayoutOption {
                label: "Display preset".into(),
                choices: vec!["Disabled".into(), "Clock".into()],
            }],
            live_features: Default::default(),
            supports_rgb: false,
            lighting_mode: None,
            firmware: FirmwareProtocol::Vial,
        });
        app.layout_options_value = Some(1);

        app.apply_picker_results(&ctx);
        assert_eq!(app.keycode_picker.result, Some(0x0004.into()));
        assert_eq!(app.key_override_entries[0].trigger, crate::keyboard::KeyBinding::Vial(0));

        app.app_settings.minimize_to_tray_on_close = false;
        app.app_settings.close_to_tray_behavior = CloseToTrayBehavior::Close;
        let mut close_input = egui::RawInput::default();
        close_input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .expect("root viewport exists")
            .events
            .push(egui::ViewportEvent::Close);
        let close_output = crate::app::discard_texture_deltas(ctx.run_ui(close_input, |_ui| {
            app.handle_close_to_tray(&ctx);
        }));
        assert!(close_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .expect("root viewport output exists")
            .commands
            .contains(&egui::ViewportCommand::CancelClose));
        assert!(app.exit_after_hid_write);
        eframe::App::on_exit(&mut app, None);
        assert_eq!(app.pending_tap_hold_numeric_writes.get(&7), Some(&175));

        let active_requests = recorder.requests();
        assert_eq!(
            active_requests
                .iter()
                .filter(|request| request[..3] == [0xfe, 0x0d, 0x06])
                .count(),
            0
        );
        assert_eq!(
            active_requests
                .iter()
                .filter(|request| request[..2] == [0xfe, 0x0b])
                .count(),
            0
        );
        assert_eq!(
            active_requests
                .iter()
                .filter(|request| request[..6] == [0x03, 0x02, 0, 0, 0, 0])
                .count(),
            0
        );

        for _ in 0..100 {
            app.poll_combo_write(&ctx);
            if !app.hid_write_task_active() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!app.hid_write_task_active());
        assert!(app.hid_device.is_some());

        app.apply_picker_results(&ctx);
        assert_eq!(app.key_override_entries[0].trigger, crate::keyboard::KeyBinding::Vial(0x0004));
        assert!(app.keycode_picker.result.is_none());
        app.apply_picker_results(&ctx);
        assert_eq!(app.key_override_entries[0].trigger, crate::keyboard::KeyBinding::Vial(0x0004));
        app.flush_pending_key_override_writes();

        let first_close_output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                app.finish_deferred_exit_after_hid_write(&ctx);
            }));
        assert!(app.exit_after_hid_write);
        assert!(app.pending_tap_hold_numeric_writes.is_empty());
        assert!(app.settings_write_task.is_some());
        assert!(!first_close_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .into_iter()
            .flat_map(|viewport| &viewport.commands)
            .any(|command| *command == egui::ViewportCommand::Close));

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
        assert!(!app.exit_after_hid_write);
        assert_eq!(app.layout_options_value, Some(0));

        let completed_requests = recorder.requests();
        assert_eq!(
            completed_requests
                .iter()
                .filter(|request| request[..3] == [0xfe, 0x0d, 0x04])
                .count(),
            1
        );
        assert_eq!(
            completed_requests
                .iter()
                .filter(|request| request[..3] == [0xfe, 0x0d, 0x06])
                .count(),
            1
        );
        assert_eq!(
            completed_requests
                .iter()
                .filter(|request| request[..2] == [0xfe, 0x0b])
                .count(),
            1
        );
        assert_eq!(
            completed_requests
                .iter()
                .filter(|request| request[..6] == [0x03, 0x02, 0, 0, 0, 0])
                .count(),
            1
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn combo_completion_starts_settings_queued_behind_it() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let (hid_device, _recorder) = crate::hid::HidDevice::test_device();
        app.hid_device = Some(hid_device.into());
        app.combo_entries = vec![combo([0x0004, 0x0005, 0, 0], 0x0006)];
        app.combo_synced_entries = vec![ComboEntry::default()];
        app.combo_dirty = true;
        app.combo_edit_revision = 1;
        app.maybe_start_combo_write(&ctx);
        app.queue_touchpad_setting_write("Sniper sensitivity".to_owned(), 121, 1, 1, 2);
        assert!(app.settings_write_task.is_none());

        for _ in 0..100 {
            app.poll_combo_write(&ctx);
            if app.settings_write_task.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        assert!(app.settings_write_task.is_some());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn layer_completion_starts_settings_queued_behind_it() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let (hid_device, _recorder) = crate::hid::HidDevice::test_device();
        app.hid_device = Some(hid_device.into());
        app.layout = Some(KeyboardLayout {
            name: "Test".into(),
            rows: 1,
            cols: 1,
            keys: vec![PhysicalKey {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
                row: 0,
                col: 0,
                label: "0".into(),
                rotation: 0.0,
                rotation_x: 0.0,
                rotation_y: 0.0,
                layout_condition: None,
            }],
            encoders: vec![],
            layers: vec![vec![0x0004.into()]],
            encoder_layers: vec![vec![]],
            native_encoder_layers: Vec::new(), native_matrix_layers: Vec::new(),
            layer_names: vec![],
            custom_keycodes: vec![],
            layout_options: vec![],
            live_features: Default::default(),
            supports_rgb: false,
            lighting_mode: None,
            firmware: FirmwareProtocol::Vial,
        });
        app.apply_layer_snapshot(
            0,
            LayerSnapshot {
                keycodes: vec![0x0005.into()],
                encoder_keycodes: vec![],
                native_encoder_bindings: Vec::new(),
            },
            "layer_actions.paste",
        );
        assert!(app.layer_write_task.is_some());
        app.queue_touchpad_setting_write("Sniper sensitivity".to_owned(), 121, 1, 1, 2);
        assert!(app.settings_write_task.is_none());

        for _ in 0..500 {
            app.poll_layer_write(&ctx);
            if app.settings_write_task.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        assert!(app.settings_write_task.is_some());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn isolated_hid_fixture_routes_discovery_without_desktop_bootstrap() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let (mut app, scans) = EntropyApp::new_isolated_hid_for_test();
        let ctx = egui::Context::default();
        assert!(matches!(app.update_check, UpdateCheckState::Idle));
        assert!(app.device_manager.devices().is_empty());
        app.update_native_background(&ctx, 1.0, true, false);
        let (usb_only, completion) = scans
            .try_recv()
            .expect("hidden discovery must be intercepted before the native backend");
        assert!(!usb_only);
        assert!(matches!(
            app.device_scan_state,
            DeviceScanState::Scanning { .. }
        ));
        completion.send(Ok(vec![])).unwrap();
        app.update_native_background(&ctx, 1.1, true, false);
        assert!(matches!(app.device_scan_state, DeviceScanState::Idle));
        assert!(scans.try_recv().is_err(), "discovery remains rate limited");
        assert!(app.device_manager.devices().is_empty());
        assert!(matches!(app.update_check, UpdateCheckState::Idle));
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn settings_worker_fault_allows_deferred_exit(fault: crate::hid::TestHidFault) {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let (mut app, scans) = EntropyApp::new_isolated_hid_for_test();
        let (hid_device, recorder) =
            crate::hid::HidDevice::test_device_with_fault_after_requests(Some((2, fault)));
        app.hid_device = Some(hid_device.into());
        app.combo_entries = vec![combo([0x0004, 0x0005, 0, 0], 0x0006)];
        app.combo_synced_entries = vec![ComboEntry::default()];
        app.combo_dirty = true;
        app.combo_edit_revision = 1;
        app.maybe_start_combo_write(&ctx);
        app.queue_touchpad_setting_write("Sniper sensitivity".to_owned(), 121, 1, 1, 2);
        app.keycode_picker.mark_macros_dirty();
        app.exit_after_hid_write = true;

        let mut close_count = 0;
        for _ in 0..200 {
            let output =
                crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                    app.update_native_background(&ctx, 0.0, true, false);
                }));
            close_count += output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .into_iter()
                .flat_map(|viewport| &viewport.commands)
                .filter(|command| **command == egui::ViewportCommand::Close)
                .count();
            if close_count == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        let (usb_only, scan_completion) = scans
            .try_recv()
            .expect("hidden lifecycle discovery must reach the fixture, not native HID");
        assert!(!usb_only, "the empty fixture starts with full discovery");
        assert!(scans.try_recv().is_err(), "keep one discovery owner");
        // Keep this scan pending: publishing an empty inventory is unrelated
        // to the worker fault and could invalidate its connection generation.
        let _scan_completion = scan_completion;
        assert_eq!(close_count, 1);
        assert!(!app.exit_after_hid_write);
        assert!(app.hid_device.is_none());
        assert!(!app.qmk_settings_write_busy());
        assert!(matches!(
            app.settings_write_status(121),
            Some(SettingsWriteStatus::Failed(_))
        ));
        assert!(!app.combo_dirty);
        assert!(app.keycode_picker.macros_dirty);
        let requests = recorder.requests();
        assert_eq!(
            requests
                .iter()
                .filter(|request| request[..3] == [0xfe, 0x0d, 0x04])
                .count(),
            1
        );
        assert_eq!(
            requests
                .iter()
                .filter(|request| u16::from_le_bytes([request[2], request[3]]) == 121)
                .count(),
            1
        );
        assert_eq!(
            requests.len(),
            3,
            "combo SET/GET completes before settings fails"
        );
        assert_eq!(&requests[0][..3], &[0xfe, 0x0d, 0x04]);
        assert_eq!(&requests[1][..3], &[0xfe, 0x0d, 0x03]);
        assert_eq!(&requests[2][..4], &[0xfe, 0x0b, 121, 0]);

        let output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |_ui| {
                app.update_native_background(&ctx, 0.0, true, false);
            }));
        assert!(!output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .into_iter()
            .flat_map(|viewport| &viewport.commands)
            .any(|command| *command == egui::ViewportCommand::Close));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn settings_disconnect_allows_deferred_exit_after_completed_combo() {
        settings_worker_fault_allows_deferred_exit(crate::hid::TestHidFault::Disconnect);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn settings_worker_channel_failure_allows_deferred_exit_after_completed_combo() {
        settings_worker_fault_allows_deferred_exit(crate::hid::TestHidFault::WorkerPanic);
    }

    #[test]
    fn background_lifecycle_chains_combo_writes_before_deferred_exit() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let ctx = egui::Context::default();
        let creation_context = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = EntropyApp::new(&creation_context);
        let (hid_device, _recorder) = crate::hid::HidDevice::test_device();
        let first = combo([0x0004, 0x0005, 0, 0], 0x0006);
        let second = combo([0x0007, 0x0008, 0, 0], 0x0009);
        app.hid_device = Some(hid_device.into());
        app.combo_entries = vec![first.clone(), second];
        app.combo_synced_entries = vec![ComboEntry::default(), ComboEntry::default()];
        app.combo_dirty = true;
        app.combo_edit_revision = 1;
        app.exit_after_hid_write = true;
        app.maybe_start_combo_write(&ctx);

        for _ in 0..100 {
            app.update_native_background(&ctx, 0.0, true, true);
            if app.combo_synced_entries.first() == Some(&first) && app.combo_write_task.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        assert_eq!(app.combo_synced_entries.first(), Some(&first));
        assert!(app.combo_write_task.is_some());
        assert!(app.exit_after_hid_write);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn hidden_to_tray_keeps_explicit_rgb_sources_until_exit() {
        for music in [false, true] {
            let mut app = EntropyApp::new_inert_for_test();
            app.ak820_demo = true;
            app.ak820_demo_profile = Some(crate::app::ak820_profile::ProfileId::Main);
            let scene = crate::ak820_rgb_compositor::Scene::default();
            if music {
                app.ak820_rgb_music_start(scene, crate::ak820_rgb_audio::Options::default(), true);
            } else {
                app.ak820_rgb_scene_start(scene);
            }
            assert!(app.ak820_rgb_scene_running());
            app.update_native_background_for_platform(
                &egui::Context::default(),
                0.0,
                true,
                false,
                "windows",
            );
            assert!(app.ak820_rgb_scene_running());
            assert!(app.ak820_rgb_scene_preview().is_some());
            assert!(app.hid_device.is_none());
            eframe::App::on_exit(&mut app, None);
            assert!(!app.ak820_rgb_scene_running());
        }
    }

    #[test]
    fn selected_bluetooth_device_does_not_hide_new_usb_devices() {
        assert!(periodic_device_scan_allowed(true, false));
        assert!(periodic_device_scan_allowed(false, false));
        assert!(!periodic_device_scan_allowed(true, true));
        assert!(periodic_device_scan_allowed(false, true));
        assert_eq!(periodic_device_scan_interval_secs(false, false), 2.0);
        assert_eq!(periodic_device_scan_interval_secs(false, true), 10.0);
        assert_eq!(periodic_device_scan_interval_secs(true, true), 30.0);
    }

    #[test]
    fn accent_visuals_keep_selection_and_focus_readable() {
        fn contrast(a: Color32, b: Color32) -> f32 {
            let luminance = |color| {
                let c = egui::Rgba::from(color);
                0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
            };
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        }
        for dark in [false, true] {
            for accent in [
                Color32::from_rgb(196, 132, 144),
                Color32::from_rgb(20, 120, 210),
                Color32::BLACK,
                Color32::WHITE,
                app_surface_fill(dark),
            ] {
                let visuals = app_visuals_for_accent(dark, accent);
                let selected = visuals.selection.bg_fill;
                let focus = visuals.widgets.active.bg_stroke.color;
                assert_eq!(selected, crate::ui_style::selected_fill_for_accent(dark, accent));
                assert_eq!(visuals.widgets.active.bg_fill, selected);
                assert!(contrast(selected, visuals.selection.stroke.color) >= 4.5);
                assert!(contrast(focus, selected) >= 3.0);
                assert!(contrast(focus, app_surface_fill(dark)) >= 4.5);
                assert!(contrast(visuals.text_color(), app_surface_fill(dark)) >= 4.5);
                assert!(contrast(visuals.text_color(), selected) >= 4.5);
                assert!(contrast(app_muted_text(dark), app_panel_fill(dark)) >= 4.5);
            }
        }
        assert_ne!(
            app_visuals_for_accent(false, Color32::from_rgb(196, 132, 144)).selection.bg_fill,
            app_visuals_for_accent(false, Color32::from_rgb(20, 120, 210)).selection.bg_fill,
        );
    }

    #[test]
    fn startup_theme_is_active_before_the_first_root_ui_is_created() {
        for dark_mode in [false, true] {
            let mut app = EntropyApp::new_inert_for_test();
            app.app_settings.theme_preference = if dark_mode {
                egui::ThemePreference::Dark
            } else {
                egui::ThemePreference::Light
            };
            let ctx = egui::Context::default();
            ctx.set_theme(if dark_mode { egui::Theme::Light } else { egui::Theme::Dark });
            app.apply_initial_ui_theme(&ctx);
            assert_eq!(ctx.theme() == egui::Theme::Dark, dark_mode);
            assert_eq!(ctx.global_style().visuals.selection.bg_fill, app_visuals(dark_mode).selection.bg_fill);
            let mut checked = false;
            let _ = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |root_ui| {
                app.sync_main_theme(root_ui);
                egui::CentralPanel::default().show(root_ui, |ui| {
                    assert_eq!(ui.visuals().dark_mode, dark_mode);
                    assert_eq!(ui.visuals().panel_fill, app_panel_fill(dark_mode));
                    assert_eq!(ui.visuals().selection.bg_fill, app_visuals(dark_mode).selection.bg_fill);
                    checked = true;
                });
            }));
            assert!(checked);
            assert!(app.last_applied_theme == Some((dark_mode, app.app_settings.accent_color)));
        }
    }

    #[test]
    fn theme_is_applied_only_initially_and_after_changes() {
        assert!(theme_application_required(
            None,
            false,
            AppAccentColor::Rose
        ));
        assert!(!theme_application_required(
            Some((false, AppAccentColor::Rose)),
            false,
            AppAccentColor::Rose
        ));
        assert!(theme_application_required(
            Some((false, AppAccentColor::Rose)),
            true,
            AppAccentColor::Rose
        ));
        assert!(theme_application_required(
            Some((false, AppAccentColor::Rose)),
            false,
            AppAccentColor::Blue
        ));
    }

    /// An app whose next macro edit waits behind a write still on the board.
    #[cfg(target_os = "linux")]
    fn app_with_a_macro_edit_queued() -> (
        EntropyApp,
        egui::Context,
        crate::hid::TestHidRecorder,
        TestScanReceiver,
    ) {
        let ctx = egui::Context::default();
        let (mut app, recorder) = vial_macro_worker_fixture(32, 64, None);
        let scans = intercept_macro_fixture_scans(&mut app);
        app.keycode_picker.macro_texts = vec![Vec::new(); 32];
        app.keycode_picker.mark_macros_dirty();
        app.maybe_start_macro_write(&ctx);
        assert!(
            app.vial_hid_task_active(),
            "the first write owns the transport"
        );
        app.keycode_picker.macro_texts[0] = b"newer".to_vec();
        app.keycode_picker.mark_macros_dirty();
        (app, ctx, recorder, scans)
    }

    #[cfg(target_os = "linux")]
    fn macro_write_starts(recorder: &crate::hid::TestHidRecorder) -> Vec<[u8; 32]> {
        recorder
            .requests()
            .into_iter()
            .filter(|request| request[..3] == [0x0F, 0, 0])
            .collect()
    }

    /// Passes of the tick `logic` runs, as a root without a window gets them:
    /// no `ui`. Returns the root's viewport commands.
    #[cfg(target_os = "linux")]
    fn tick(app: &mut EntropyApp, ctx: &egui::Context, now: f64) -> Vec<egui::ViewportCommand> {
        let output =
            crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
                app.update_native_background(ui.ctx(), now, false, false);
            }));
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.commands.clone())
            .unwrap_or_default()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_window_hidden_to_the_tray_writes_the_queued_edit_and_then_quits() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let (mut app, ctx, recorder, scans) = app_with_a_macro_edit_queued();
        app.linux_hidden_to_tray = true;
        assert!(
            app.defer_exit_until_hid_write_returns(&ctx),
            "Quit waits for the edit"
        );

        let mut commands = Vec::new();
        for pass in 0..2000 {
            commands = tick(&mut app, &ctx, f64::from(pass) * 0.016);
            if commands.contains(&egui::ViewportCommand::Close) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            commands.contains(&egui::ViewportCommand::Close),
            "Quit ends once the edit is on the board: {}",
            app.status_msg
        );
        let _scan_completion = scans.try_recv().expect("discovery was intercepted").1;
        assert!(app.hid_device.is_some(), "Close must not rely on disconnect");
        assert!(!app.keycode_picker.macros_dirty);
        assert!(app.linux_hidden_to_tray, "the window stays hidden");
        let writes = macro_write_starts(&recorder);
        assert_eq!(writes.len(), 2, "both macro writes reached the board");
        assert_eq!(&writes[0][4..10], &[0; 6]);
        assert_eq!(&writes[1][4..10], b"newer\0");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_window_hidden_to_the_tray_comes_back_for_an_edit_only_it_can_finish() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let (mut app, ctx, _, _scans) = app_with_a_macro_edit_queued();
        app.linux_hidden_to_tray = true;
        // Hidden with the picker still open: the edit waits for it to close.
        app.keycode_picker.open_full_key_picker(app.keycode_picker.selected_tab);
        assert!(app.defer_exit_until_hid_write_returns(&ctx));

        let mut commands = Vec::new();
        for pass in 0..2000 {
            commands.extend(tick(&mut app, &ctx, f64::from(pass) * 0.016));
            if !app.linux_hidden_to_tray {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!app.linux_hidden_to_tray, "the window is back");
        assert!(commands.contains(&egui::ViewportCommand::Visible(true)));
        assert!(!commands.contains(&egui::ViewportCommand::Close));
        assert!(app.keycode_picker.macros_dirty, "the edit is kept");
        assert!(app.exit_after_hid_write, "Quit still waits for it");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_visible_window_leaves_the_queued_edit_to_ui() {
        let _storage = crate::app::app_storage::ScopedTempConfig::new();
        let (mut app, ctx, recorder, _scans) = app_with_a_macro_edit_queued();
        for pass in 0..2000 {
            tick(&mut app, &ctx, f64::from(pass) * 0.016);
            if !app.vial_hid_task_active() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!app.vial_hid_task_active());
        assert!(app.keycode_picker.macros_dirty, "ui admits it, in its pass");
        assert_eq!(macro_write_starts(&recorder).len(), 1);
    }
}

impl EntropyApp {
    // Footer controls belong to the main canvas layer. Floating windows and
    // menus must own pointer input above them, regardless of creation order.
    fn draw_canvas_footer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let opacity = self.typing_trainer_chrome_opacity(ctx);
        if opacity <= 0.01 {
            return;
        }
        if opacity < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        let rect = ui.max_rect();
        let view = crate::ui_style::ResponsiveViewport::new(rect.size());
        let compact = view.compact();
        let x = rect.left() + if compact { view.inset() } else { 16.0 };
        let y = rect.bottom() - if view.short() { 25.0 } else { 28.0 };
        let theme_w = if view.narrow() { 92.0 } else { 217.0 };
        let theme_x = rect.right() - theme_w - 10.0;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let status = egui::Rect::from_min_size(
                egui::pos2(x, y),
                egui::vec2((theme_x - x - 8.0).max(0.0), 20.0),
            );
            crate::ui_style::allocate_ui_at_rect(ui, status, |ui| self.draw_ak820_status(ui));
        }
        let theme = egui::Rect::from_min_size(
            egui::pos2(theme_x, y),
            egui::vec2(theme_w, 20.0),
        );
        crate::ui_style::allocate_ui_at_rect(ui, theme, |ui| {
            ui.set_opacity(opacity);
            if opacity <= 0.96 {
                ui.disable();
            }
            use egui::ThemePreference::{Dark, Light, System};
            if let Some(preference) = draw_theme_selector_labels(
                ui,
                self.app_settings.language,
                self.app_settings.theme_preference,
                self.dark_mode,
                &[System, Light, Dark],
            ) {
                self.app_settings.theme_preference = preference;
                save_app_settings(&self.app_settings);
                ctx.request_repaint();
            }
        });
    }
}

impl EntropyApp {
    /// Apply the editor theme before its first root Ui inherits the context style.
    /// Also reused by normal rendering when the user changes the theme/accent.
    pub(crate) fn apply_initial_ui_theme(&mut self, ctx: &egui::Context) {
        self.resolve_main_theme(ctx);
        let accent_color = self.app_settings.accent_color;
        if theme_application_required(self.last_applied_theme, self.dark_mode, accent_color) {
            ctx.set_visuals(app_visuals(self.dark_mode));
            self.last_applied_theme = Some((self.dark_mode, accent_color));
        }
    }
}

impl eframe::App for EntropyApp {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        app_panel_fill(visuals.dark_mode).to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        self.release_tray_before_gui_drop();
        #[cfg(not(target_arch = "wasm32"))]
        self.ak820_rgb_scene_stop();
        if self.ak820_demo {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.rgb_exit_pending && !self.hid_write_task_active() {
            self.flush_pending_tap_hold_numeric_writes();
            self.fallback_entropy_display_presets_before_exit();
        }
        #[cfg(target_arch = "wasm32")]
        self.flush_pending_tap_hold_numeric_writes();
        self.flush_pending_text_expander_settings();
        self.flush_typing_trainer_symbol_stats();
        save_app_settings(&self.app_settings);
        #[cfg(target_os = "linux")]
        crate::app_discovery::unload_kwin_foreground_script();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        #[cfg(target_os = "linux")]
        if raw_input.system_theme.is_none() {
            raw_input.system_theme = portal_theme::preference(ctx);
        }
        // Keep the window clock continuous with windowless tray startup first.
        if let Some(time) = raw_input.time.as_mut() {
            *time += self.native_time_offset;
        }
        // Logic-only egui passes retain old painted input time. Preserve the
        // actual native ROOT timestamp in that same adjusted epoch instead.
        if raw_input.viewport_id == egui::ViewportId::ROOT {
            if self.main_window_hidden_to_tray() || ctx.input(|i| i.viewport().close_requested()) {
                super::ak820_key_tester::close(ctx);
            } else {
                super::ak820_key_tester::capture_raw(ctx, raw_input);
            }
            ctx.data_mut(|data| {
                let id = egui::Id::new("entropy.native_background_time");
                if let Some(time) = raw_input.time {
                    data.insert_temp(id, time);
                } else {
                    data.remove::<f64>(id);
                }
            });
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(all(feature = "mcp", not(target_arch = "wasm32")))]
        if !crate::isolated_runtime() && !self.headless && !self.ak820_demo
            && self.mcp_inbox.is_none() && self.hid_device.as_ref().is_some_and(|hid| hid.ak820_editing_ready()) {
            crate::mcp::ipc::start(self.mcp_owner(ctx));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.rgb_exit_pending {
            self.handle_close_to_tray(ctx);
            self.update_native_background(ctx, ctx.input(|i| i.time), false, false);
            return;
        }
        #[cfg(all(not(test), not(target_arch = "wasm32")))]
        super::ak820_offline_files::poll_project_worker(self, ctx);
        // Application-only update jobs also run in the offline keyboard demo.
        // Poll before its device-work early return; starting a job remains explicit.
        #[cfg(not(target_arch = "wasm32"))]
        self.app_update_runtime.poll(&mut self.update_check);
        #[cfg(windows)]
        if self.app_update_runtime.take_install_request() {
            if self.unsaved_edits_prevent_install(ctx) {
                self.app_update_runtime.report_unsaved_edits(self.app_settings.language);
                return;
            }
            let blocked = self.file_operation_blocks_quit(ctx)
                || self.unlock_open
                || self.vial_unlock_polling
                || self.hid_write_lifecycle_busy()
                || self.deferred_exit_has_pending_hid_writes()
                || self.ak820_install_runtime.blocks_exit();
            if self.app_update_runtime.launch_installer(self.app_settings.language, blocked) {
                self.request_explicit_quit(ctx);
                return;
            }
        }
        #[cfg(target_os = "linux")]
        {
            // Linux startup and tray actions must use the actual winit backend,
            // including in the isolated demo/smoke path.
            self.cache_parent_window_handles(frame);
            self.handle_linux_start_minimized(ctx);
        }
        if self.ak820_demo {
            #[cfg(all(not(target_arch = "wasm32"), not(target_os = "linux")))]
            self.cache_parent_window_handles(frame);
            #[cfg(not(target_arch = "wasm32"))]
            {
                // A demo has no device queue, discovery, tray handoff or
                // application-layout worker. Native file dialogs and OS
                // close requests still need the same foreground decisions.
                if self.pending_entsettings_import_path.is_some()
                    && self.pending_entlayout_import_path.is_none()
                {
                    self.handle_pending_imports(ctx, ctx.input(|i| i.time));
                }
                if ctx.input(|i| i.viewport().close_requested())
                    && !self.force_close_requested
                    && (self.file_operation_blocks_quit(ctx)
                        || self.guard_unsaved_scene_quit(ctx)
                        || super::ak820_offline_files::guard_quit(self, ctx))
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                self.tick_ak820_rgb_scene(ctx);
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            #[cfg(target_os = "windows")]
            self.cache_windows_hwnd(frame, ctx);
            #[cfg(target_os = "windows")]
            self.handle_windows_start_hidden_to_tray(ctx);
            #[cfg(target_os = "macos")]
            self.cache_macos_ns_window(frame);
            // Cache the winit window/display handles so native file dialogs can be
            // parented to the main window instead of opening behind it.
            self.cache_parent_window_handles(frame);
            self.tick_background(ctx);
        }

        #[cfg(target_arch = "wasm32")]
        {
            #[cfg(test)]
            crate::app::poll_update_check(&mut self.update_check);
            crate::app::poll_firmware_update_check(&mut self.firmware_update_check);
            self.poll_text_expander_deferred_save();
            self.auto_reload_text_expander_rules_file();
        }
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(all(feature = "mcp", not(target_arch = "wasm32")))]
        if self.mcp_pending.is_some() {
            root_ui.disable();
        }
        self.sync_main_theme(root_ui);
        let ctx_owned = root_ui.ctx().clone();
        let ctx = &ctx_owned;
        #[cfg(not(target_arch = "wasm32"))]
        if app_storage::app_settings_unsaved() {
            let russian = self.app_settings.language == crate::i18n::Language::Russian;
            egui::Window::new(if russian { "Настройки не сохранены" } else { "Preferences not saved" })
                .default_width(320.0)
                .default_pos(egui::pos2(16.0, 60.0))
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(if russian {
                        "Изменения действуют в этом сеансе, но могут не сохраниться после закрытия. Автозапуск в системе мог уже измениться."
                    } else {
                        "Changes apply in this session but may be lost when the app closes. System autostart may already have changed."
                    });
                    let failed = ui.id().with("preferences_retry_failed");
                    if ui.button(if russian { "Повторить сохранение" } else { "Retry saving" }).clicked() {
                        match app_storage::retry_app_settings(&self.app_settings) {
                            Ok(()) => ctx.data_mut(|d| d.remove::<bool>(failed)),
                            Err(error) => {
                                ctx.data_mut(|d| d.insert_temp(failed, true));
                                log::warn!("Retrying preferences save failed: {error:#}");
                            }
                        }
                    }
                    if ctx.data(|d| d.get_temp::<bool>(failed)) == Some(true) {
                        ui.label(if russian {
                            "Снова не удалось сохранить. Проверьте файл настроек, права на запись и место на диске."
                        } else {
                            "Saving failed again. Check the preferences file, write permissions and free space."
                        });
                    }
                });
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.rgb_exit_pending {
            egui::CentralPanel::default().show(root_ui, |ui| {
                ui.label(
                    if self.app_settings.language == crate::i18n::Language::Russian {
                        "Завершение операции с клавиатурой и закрытие…"
                    } else {
                        "Finishing keyboard operation and closing…"
                    },
                );
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return;
        }
        super::ak820_key_tester::capture_input(ctx);
        self.apply_ui_scale(ctx);
        self.handle_ui_scale_shortcuts(ctx);
        self.remember_main_window_size(ctx);
        // Submit the independent layout-indicator viewport from `ui`; `logic`
        // remains model-only, while the native renderer owns viewport scheduling.
        self.draw_sticky_layout_window(ctx);

        self.tour_target_rects.clear();

        let keyboard_input_wanted_at_frame_start = ctx.egui_wants_keyboard_input();
        let modal_or_popup_open_at_frame_start = self.modal_or_popup_open(ctx);

        // Auto-scan for device connect/disconnect changes.
        self.secondary_click_handled = false;

        if let Some((layer, ki, binding)) = self.pending_handed_swap {
            if !ctx.input(|i| i.modifiers.ctrl) {
                #[cfg(not(target_arch = "wasm32"))]
                if !self.hid_write_task_active() && self.assign_key_binding(ctx, layer, ki, binding)
                {
                    self.pending_handed_swap = None;
                }
                #[cfg(target_arch = "wasm32")]
                {
                    if let Some(layout) = &mut self.layout {
                        layout.set_key_binding(layer, ki, binding);
                    }
                    self.pending_handed_swap = None;
                }
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        self.flush_pending_middle_click_assignments(ctx);

        // Deliver results from any background file dialog (import/export pickers
        // run off the UI thread so the portal round-trip never freezes egui).
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_file_dialog(ctx);

        self.apply_picker_results(ctx);

        // Deselect key when picker is closed without choosing
        if !self.keycode_picker.is_open()
            && (self.selected_key.is_some() || self.selected_encoder.is_some())
            && self.keycode_picker.result.is_none()
        {
            self.selected_key = None;
            self.selected_encoder = None;
        }

        self.maybe_open_macro_unlock_preflight();

        // Arrow keys Left/Right switch layers (when picker is closed and no text field is focused)
        if !self.tour_state.active
            && !self.keycode_picker.has_open_modal()
            && !modal_or_popup_open_at_frame_start
            && !ctx.egui_wants_keyboard_input()
        {
            let layer_count = self.layer_count;
            ctx.input(|i| {
                if i.key_pressed(egui::Key::ArrowLeft) && self.selected_layer > 0 {
                    self.selected_layer -= 1;
                    self.jump_back_stack.clear();
                }
                if i.key_pressed(egui::Key::ArrowRight) && self.selected_layer + 1 < layer_count {
                    self.selected_layer += 1;
                    self.jump_back_stack.clear();
                }
            });
        }

        // Only a device connection replaces the canvas. Background HID writes keep the
        // current layer visible until their result is applied.
        #[cfg(not(target_arch = "wasm32"))]
        let is_loading =
            connection_replaces_layout_canvas(&self.connect_state, self.layout.is_some());
        #[cfg(target_arch = "wasm32")]
        let is_loading = false;

        #[cfg(not(target_arch = "wasm32"))]
        if ctx.input_mut(|input| {
            input.consume_key(egui::Modifiers::CTRL, egui::Key::Q)
                || input.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)
        }) {
            self.request_explicit_quit(ctx);
            if self.rgb_exit_pending {
                ctx.request_repaint();
                return;
            }
        }

        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F1)) {
            super::ak820_help_ui::open(ctx);
        }

        #[cfg(not(target_arch = "wasm32"))]
        super::ak820_backup_inspection::invalidate_closed(ctx, self.connection_generation);

        #[cfg(not(target_arch = "wasm32"))]
        if self.rgb_exit_pending {
            ctx.request_repaint();
            return;
        }

        // Main canvas
        egui::CentralPanel::default().show(root_ui, |ui| {
            #[cfg(not(target_arch = "wasm32"))]
            if self.pending_file_dialog.is_some() {
                ui.disable();
            }
            self.draw_canvas_footer(ui, ctx);
            #[cfg(not(target_arch = "wasm32"))]
            if self.ak820_install_runtime.factory.active() {
                self.draw_factory_install(ui, ctx);
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            let reconnecting_with_layout =
                self.bluetooth_reconnect_active() && self.layout.is_some();
            #[cfg(target_arch = "wasm32")]
            let reconnecting_with_layout = false;

            #[cfg(not(target_arch = "wasm32"))]
            if self.layout.is_none()
                && (self.ak820_update_only()
                    || (self.main_menu_tab == MainMenuTab::Settings
                        && matches!(
                            self.settings_tab,
                            SettingsTab::Backups | SettingsTab::AboutDevice
                        )))
                && self.draw_disconnected_navigation(ui, ctx, ui.max_rect())
            {
                return;
            }
            if self.selected_device.is_none() && !reconnecting_with_layout {
                let rect = ui.max_rect();
                #[cfg(not(target_arch = "wasm32"))]
                if self.draw_disconnected_navigation(ui, ctx, rect) {
                    return;
                }
                #[cfg(target_os = "linux")]
                if {
                    let access = super::app_settings_ui::linux_udev_access();
                    #[cfg(test)]
                    let access = self.test_device_scan_udev_access.unwrap_or(access);
                    super::device_scan::udev_rule_missing(self.device_manager.devices(), access)
                        || self.startup_target_needs_udev(access)
                        || (self.linux_usb_setup_issue.is_some()
                            && self.device_manager.devices().is_empty())
                } {
                    let empty_rect = egui::Rect::from_center_size(
                        rect.center(),
                        egui::vec2(rect.width().min(520.0), 258.0),
                    );
                    crate::ui_style::allocate_ui_at_rect(ui, empty_rect, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(4.0);
                            ui.label(RichText::new("✦").size(28.0).color(app_accent()));
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(crate::i18n::tr_catalog(
                                    self.app_settings.language,
                                    "connection.linux_device_udev_required_title",
                                ))
                                .size(20.0)
                                .strong()
                                .color(if self.dark_mode {
                                    Color32::from_rgb(235, 235, 235)
                                } else {
                                    Color32::from_rgb(42, 42, 44)
                                }),
                            );
                            ui.add_space(7.0);
                            ui.add_sized(
                                egui::vec2(empty_rect.width().min(440.0), 42.0),
                                egui::Label::new(
                                    RichText::new(crate::i18n::tr_catalog(
                                        self.app_settings.language,
                                        self.linux_usb_setup_issue.map_or(
                                            "connection.linux_device_udev_required_body",
                                            super::app_settings_ui::UsbSetupIssue::key,
                                        ),
                                    ))
                                    .size(13.0)
                                    .color(app_muted_text(self.dark_mode)),
                                )
                                .wrap()
                                .halign(egui::Align::Center),
                            );
                            ui.add_space(14.0);
                            if crate::ui_style::modern_button(
                                ui,
                                crate::i18n::tr_catalog(
                                    self.app_settings.language,
                                    "ui.install_device_udev_rules",
                                ),
                                egui::vec2(168.0, 34.0),
                                true,
                            )
                            .clicked()
                                && self.run_linux_device_udev_rules_install()
                            {
                                self.start_device_scan();
                            }
                            ui.add_space(8.0);
                            #[cfg(not(target_arch = "wasm32"))]
                            self.draw_demo_action(ui);
                        });
                    });
                    return;
                }

                #[cfg(not(target_arch = "wasm32"))]
                if self.device_manager.devices().is_empty() && self.draw_factory_install(ui, ctx) {
                    return;
                }
                if !self.device_manager.devices().is_empty() {
                    self.draw_device_selection_empty_state(ui, rect);
                    return;
                }

                let empty_rect = egui::Rect::from_center_size(
                    rect.center(),
                    egui::vec2(rect.width().min(520.0), 242.0),
                );
                crate::ui_style::allocate_ui_at_rect(ui, empty_rect, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new("✦").size(28.0).color(app_accent()));
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(crate::i18n::tr_catalog(
                                self.app_settings.language,
                                "connection.waiting_for_keyboard",
                            ))
                            .size(20.0)
                            .strong()
                            .color(if self.dark_mode {
                                Color32::from_rgb(235, 235, 235)
                            } else {
                                Color32::from_rgb(42, 42, 44)
                            }),
                        );
                        ui.add_space(7.0);
                        ui.label(
                            RichText::new(crate::i18n::tr_catalog(
                                self.app_settings.language,
                                "connection.connect_device",
                            ))
                            .size(13.0)
                            .color(app_muted_text(self.dark_mode)),
                        );
                        ui.add_space(8.0);
                        #[cfg(not(target_arch = "wasm32"))]
                        self.draw_demo_action(ui);
                    });
                });
                return;
            }

            let awaiting_layout = !is_loading && self.layout.is_none() && self.status_msg.is_empty();
            if is_loading || awaiting_layout {
                let rect = ui.max_rect();
                let text = if awaiting_layout {
                    crate::i18n::tr_catalog(self.app_settings.language, "connection.reconnecting_keyboard")
                        .to_owned()
                } else if self.status_msg.is_empty()
                    || (self.bluetooth_reconnect_active() && self.layout.is_none())
                {
                    crate::i18n::tr_catalog(
                        self.app_settings.language,
                        "connection.loading_keyboard",
                    )
                    .to_owned()
                } else {
                    crate::i18n::tr_text(self.app_settings.language, &self.status_msg)
                };
                let font_id = FontId::proportional(16.0);
                let text_width = ui.fonts_mut(|f| {
                    f.layout_no_wrap(text.to_owned(), font_id.clone(), Color32::GRAY)
                        .size()
                        .x
                });
                let spinner_size = 18.0;
                let gap = 8.0;
                let row_width = spinner_size + gap + text_width;
                let row_left = rect.center().x - row_width * 0.5;
                let spinner_rect = egui::Rect::from_center_size(
                    egui::pos2(row_left + spinner_size * 0.5, rect.center().y),
                    egui::vec2(spinner_size, spinner_size),
                );
                egui::Spinner::new()
                    .size(spinner_size)
                    .color(Color32::GRAY)
                    .paint_at(ui, spinner_rect);
                ui.painter().text(
                    egui::pos2(row_left + spinner_size + gap, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &text,
                    font_id,
                    Color32::GRAY,
                );
                return;
            }

            if let Some(layout) = self.layout.clone() {
                let disable_layout_background = should_disable_layout_background(
                    reconnecting_with_layout,
                    self.unlock_open,
                    self.vial_unlock_polling,
                );
                #[cfg(not(target_arch = "wasm32"))]
                let deferred_keyboard_blocked = self.main_menu_tab == MainMenuTab::Keyboard
                    && (!self.selected_layer_data_ready()
                        || !self.sticky_layout_deferred_data_ready()
                        || self.deferred_vial_hid_task_blocks_keyboard()
                        || self.deferred_full_layout_action_pending());
                #[cfg(target_arch = "wasm32")]
                let deferred_keyboard_blocked = false;
                if disable_layout_background || deferred_keyboard_blocked {
                    // The footer is positioned first. A plain scope here would
                    // inherit its cursor and squeeze the keyboard below it.
                    crate::ui_style::allocate_ui_at_rect(ui, ui.max_rect(), |ui| {
                        ui.disable();
                        self.draw_layout(ui, &layout, ctx);
                    });
                    #[cfg(not(target_arch = "wasm32"))]
                    if reconnecting_with_layout {
                        self.draw_bluetooth_reconnect_status(ctx);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if deferred_keyboard_blocked && !reconnecting_with_layout {
                        self.draw_deferred_keyboard_overlay(ui);
                    }
                    return;
                }
                self.draw_layout(ui, &layout, ctx);
            } else if !self.status_msg.is_empty() {
                let rect = ui.max_rect();
                let status_text =
                    crate::i18n::tr_text(self.app_settings.language, &self.status_msg);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    status_text,
                    FontId::proportional(16.0),
                    Color32::GRAY,
                );
            }
        });

        #[cfg(not(target_arch = "wasm32"))]
        if self.bluetooth_reconnect_active() && self.layout.is_none() {
            self.draw_bluetooth_reconnect_status(ctx);
        }

        #[cfg(not(target_arch = "wasm32"))]
        self.draw_import_progress_overlay(ctx);

        self.draw_import_report(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.draw_entlayout_losses_prompt(ctx);

        #[cfg(not(target_arch = "wasm32"))]
        self.draw_cross_keyboard_import(ctx);

        self.draw_close_to_tray_prompt(ctx);
        #[cfg(not(target_arch = "wasm32"))]
        if self.rgb_exit_pending {
            ctx.request_repaint();
            return;
        }

        // Keycode picker modal
        self.draw_vial_unlock_overlay(ctx);

        let backdrop = self.keycode_picker.picker_backdrop(ctx);
        let mut picker_cover = egui::Rect::NOTHING;
        if !self.unlock_open && !self.vial_unlock_polling {
            self.keycode_picker.language = self.app_settings.language;
            self.keycode_picker.rynk_board = self.rynk_board_connected();
            self.keycode_picker.key_legend_layout = self.app_settings.key_legend_layout;
            self.keycode_picker.show_shifted_number_symbols =
                self.app_settings.show_shifted_number_symbols;
            let macro_data_state = self.picker_macro_data_state();
            let tap_dance_data_state = self.picker_tap_dance_data_state();
            let show_current_keyboard = self.keycode_picker.is_open()
                && self.main_menu_tab != MainMenuTab::Keyboard
                && (self.combo_pick_target.is_some()
                    || self.key_override_pick_target.is_some()
                    || self.alt_repeat_pick_target.is_some()
                    || self.keycode_picker.macro_step_destination().is_some()
                    || self.keycode_picker.tap_dance_destination().is_some());
            let keyboard_layout = self.layout.as_ref().filter(|_| show_current_keyboard);
            let keyboard = if let Some(layout) = keyboard_layout {
                use std::borrow::Cow;
                let (layout, layer_names) = if self.application_layouts_supported() {
                    (
                        Cow::Owned(self.application_layout_rendered_copy(layout)),
                        Cow::Owned(self.application_layout_editor_layer_names()),
                    )
                } else {
                    (
                        Cow::Borrowed(layout),
                        Cow::Borrowed(self.layer_names.as_slice()),
                    )
                };
                layout
                    .layers
                    .len()
                    .checked_sub(1)
                    .and_then(|last_layer| {
                        let layer = self.selected_layer.min(last_layer);
                        let visible = layout
                            .keys
                            .iter()
                            .map(|key| self.exported_layout_key_visible(&layout, key))
                            .collect::<Vec<_>>();
                        visible
                            .iter()
                            .any(|&visible| visible)
                            .then_some((layer, visible))
                    })
                    .map(|(layer, visible)| crate::keycode_picker::PickerKeyboard {
                        layout,
                        layer_names,
                        layer,
                        visible,
                    })
            } else {
                None
            };
            picker_cover = self.keycode_picker.show_with_keyboard(
                ctx,
                macro_data_state,
                tap_dance_data_state,
                keyboard,
            );
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(tab) = self.keycode_picker.deferred_retry_tab.take() {
                self.retry_picker_deferred_data(tab);
            }
            self.apply_picker_results(ctx);
        }
        if let Some(backdrop) = backdrop {
            backdrop.paint(picker_cover);
        }

        // The assignment picker owns the viewport backdrop. Put these controls
        // on its foreground layer so the selected assignment remains actionable.
        #[cfg(not(target_arch = "wasm32"))]
        if picker_cover.is_positive() && self.keycode_picker.ak820_profile
            && !self.application_layout_editor_active && self.main_menu_tab == MainMenuTab::Keyboard
            && (self.selected_key.is_some() || self.selected_encoder.is_some())
            && self.keycode_picker.picker_phase() == Some(crate::keycode_picker::PickerPhase::Action)
        {
            self.draw_assignment_context(ctx, picker_cover);
        }

        if self.combo_pick_target.is_some()
            && !self.keycode_picker.is_open()
            && self.keycode_picker.result.is_none()
        {
            self.combo_pick_target = None;
        }
        if self.key_override_pick_target.is_some()
            && !self.keycode_picker.is_open()
            && self.keycode_picker.result.is_none()
        {
            self.key_override_pick_target = None;
        }
        if self.alt_repeat_pick_target.is_some()
            && !self.keycode_picker.is_open()
            && self.keycode_picker.result.is_none()
        {
            self.alt_repeat_pick_target = None;
        }

        #[cfg(target_os = "linux")]
        if self.gnome_confirmation_open {
            self.show_gnome_confirmation(ctx);
        }
        self.maybe_start_onboarding_tour(ctx);
        self.draw_onboarding_tour(ctx);

        self.write_pending_dynamic_entries(ctx);

        if self.main_menu_tab != MainMenuTab::Keyboard
            || self.layout.is_none()
            || self.current_encoder_visibility_id.is_empty()
        {
            self.editing_layout_visibility = false;
        }
        let mut settings_page_navigation_handled = self.finish_layout_visibility_edit_on_input(ctx);
        if !settings_page_navigation_handled
            && self.can_return_from_settings_page(
                ctx,
                modal_or_popup_open_at_frame_start,
                keyboard_input_wanted_at_frame_start,
            )
        {
            let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let rclick = ctx.input(|i| i.pointer.secondary_clicked());
            if esc_pressed || rclick {
                self.close_top_dropdowns(ctx);
                egui::Popup::close_all(ctx);
                self.main_menu_tab = MainMenuTab::Keyboard;
                settings_page_navigation_handled = true;
            }
        }

        // Right-click anywhere = pop back one step (only if NOT hovering a layer key and not handled by key)
        if !settings_page_navigation_handled
            && !modal_or_popup_open_at_frame_start
            && !self.tour_state.active
            && !self.jump_back_stack.is_empty()
            && !modal_or_popup_open_at_frame_start
            && !self.modal_or_popup_open(ctx)
            && !self.keycode_picker.is_open()
            && !self.secondary_click_handled
        {
            let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let rclick = self.hover_layer.is_none() && ctx.input(|i| i.pointer.secondary_clicked());
            if rclick || esc_pressed {
                if let Some(back_layer) = self.jump_back_stack.pop() {
                    self.selected_layer = back_layer;
                }
            }
        }

        // Help may be opened from another utility in this frame. Render it last
        // so its topic is immediately available above the originating window.
        #[cfg(not(target_arch = "wasm32"))]
        self.show_helper_notice(ctx);
        super::ak820_key_tester::show(ctx, self.app_settings.language);
        #[cfg(not(target_arch = "wasm32"))]
        super::ak820_report_ui::show(self, root_ui);
        super::ak820_help_ui::show(ctx, self.app_settings.language);
        self.pause_typing_trainer_if_inactive(std::time::Instant::now());
    }
}

#[cfg(all(
    test,
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
include!("usb_hotplug_tests.rs");

#[cfg(test)]
mod ak820_footer_window_tests {
    use super::*;
    use egui_kittest::{kittest::Queryable, Harness};

    #[test]
    fn report_keeps_its_action_visible_after_resize_for_both_short_and_long_results() {
        for language in [crate::i18n::Language::English, crate::i18n::Language::Russian] {
            let ctx = egui::Context::default();
            let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
            app.app_settings.language = language;
            app.import_report_open = true;
            app.import_report_title = "Импорт настроек приложения".into();
            app.import_report_body = format!("Preferences saved\n{}.entsettings", "x".repeat(220));
            let mut h = Harness::builder().with_size(egui::vec2(1200., 700.)).build_ui_state(
                |ui, app: &mut EntropyApp| app.draw_import_report(ui.ctx()),
                app,
            );
            for long in [false, true] {
                if long {
                    h.state_mut().import_report_body = "Report\nKeys:\n• F1\n• F2\n".repeat(60);
                }
                for size in [egui::vec2(1200., 700.), egui::vec2(400., 250.),
                             egui::vec2(800., 500.), egui::vec2(400., 250.)] {
                    h.set_size(size);
                    h.step();
                    h.run();
                    let ok = h.get_by_label("OK").rect();
                    assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains_rect(ok),
                        "{ok:?} outside {size:?}");
                }
            }
            h.get_by_label("OK").hover();
            h.run();
            h.get_by_label("OK").click();
            h.run();
            assert!(!h.state().import_report_open);
            h.state_mut().import_report_open = true;
            h.step();
            h.run();
            h.key_press(egui::Key::Escape);
            h.run();
            assert!(!h.state().import_report_open);
        }
    }

    #[test]
    fn entropy_link_is_only_on_about_regardless_of_the_legacy_preference() {
        for language in [crate::i18n::Language::English, crate::i18n::Language::Russian] {
            for size in [egui::vec2(400., 250.), egui::vec2(800., 500.), egui::vec2(1200., 700.)] {
                for legacy in [false, true] {
                    let ctx = egui::Context::default();
                    let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
                    app.app_settings.language = language;
                    app.app_settings.show_made_by_signature = legacy;
                    let mut h = Harness::builder().with_size(size).build_ui_state(
                        |ui, app: &mut EntropyApp| {
                            let ctx = ui.ctx().clone();
                            app.draw_canvas_footer(ui, &ctx);
                            if app.settings_tab == SettingsTab::AboutEntropy {
                                let rect = ui.max_rect().shrink(8.);
                                app.draw_about_entropy_page(ui, rect);
                            }
                        },
                        app,
                    );
                    h.run();
                    assert!(h.query_by_label_contains("Entropy").is_none());
                    h.state_mut().settings_tab = SettingsTab::AboutEntropy;
                    h.run();
                    assert_eq!(h.query_all_by_label_contains("Entropy").count(), 1);
                    assert!(h.query_by_label_contains("GPL-3.0-or-later").is_some());
                }
            }
        }
    }

    #[test]
    fn demo_macro_editor_never_requests_physical_unlock() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.keycode_picker.open_full_key_picker(KeycodeTab::Macro);
        app.maybe_open_macro_unlock_preflight();
        assert!(!app.is_vial_locked());
        assert!(!app.unlock_open && !app.vial_unlock_polling);
        app.keycode_picker.reset_picker_session();
        app.keycode_picker.macros_dirty = true;
        let status = app.status_msg.clone();
        app.maybe_start_macro_write(&cc.egui_ctx);
        assert_eq!(
            app.status_msg, status,
            "offline edit must not report a missing device"
        );
        assert!(app.keycode_picker.macros_dirty);
        assert!(app.keycode_picker.macro_attempted_revision.is_none());
        assert!(app.hid_device.is_none() && app.shared_hid_output.is_none());
    }

    #[test]
    fn floating_window_owns_clicks_over_main_canvas_footer() {
        struct State {
            app: EntropyApp,
            clicked: bool,
        }
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let app = EntropyApp::new_ak820_demo(&cc);
        let mut harness = Harness::builder().with_context_setup(crate::install_editor_fonts)
            .with_size(egui::vec2(800.0, 500.0))
            .build_ui_state(
                |ui, state: &mut State| {
                    eframe::App::ui(&mut state.app, ui, &mut eframe::Frame::_new_kittest());
                    egui::Window::new("Footer overlap regression")
                        .fixed_pos(egui::pos2(0.0, 440.0))
                        .fixed_size(egui::vec2(350.0, 50.0))
                        .title_bar(false)
                        .resizable(false)
                        .show(ui.ctx(), |ui| {
                            if ui
                                .put(
                                    egui::Rect::from_min_size(
                                        egui::pos2(16.0, 465.0),
                                        egui::vec2(280.0, 22.0),
                                    ),
                                    egui::Button::new("Apply floating example"),
                                )
                                .clicked()
                            {
                                state.clicked = true;
                            }
                        });
                },
                State {
                    app,
                    clicked: false,
                },
            );
        harness.run();
        harness.get_by_label("Apply floating example").click();
        harness.run();
        assert!(harness.state().clicked);
        assert!(harness.state().app.hid_device.is_none());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod ak820_navigation_tests {
    use super::*;
    use egui_kittest::{kittest::{NodeT, Queryable}, Harness};

    #[test]
    fn disconnected_layout_menu_offers_local_backups_without_device_actions() {
        let _config = ScopedTempConfig::new();
        for (language, layout, backups) in [
            (crate::i18n::Language::English, "Layout", "Backups"),
            (crate::i18n::Language::Russian, "Раскладка", "Резервные копии"),
        ] {
            for width in [800.0, 1400.0] {
                let mut app = EntropyApp::new_inert_for_test();
                app.app_settings.language = language;
                let mut harness = Harness::builder().with_context_setup(crate::install_editor_fonts)
                    .with_size(egui::vec2(width, 500.0))
                    .build_ui_state(
                        |ui, app: &mut EntropyApp| {
                            eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
                        },
                        app,
                    );
                harness.run();
                harness.get_by_label(layout).hover();
                harness.run();
                harness.get_by_label(backups).click();
                harness.run_steps(3);
                let ru = language == crate::i18n::Language::Russian;
                assert!(harness.state().hid_device.is_none());
                assert!(harness.state().settings_tab == SettingsTab::Backups);
                assert!(harness
                    .query_by_label(if ru {
                        "Открыть копию…"
                    } else {
                        "Open backup…"
                    })
                    .is_some());
                for label in [
                    "Reset keyboard…",
                    "Сбросить настройки…",
                    "Save backup",
                    "Сохранить копию",
                ] {
                    assert!(harness.query_by_label(label).is_none());
                }
            }
        }
    }

    #[test]
    fn both_locales_can_reopen_app_settings_from_the_native_menu() {
        let _config = ScopedTempConfig::new();
        for (language, layout, config, settings, import) in [
            (crate::i18n::Language::English, "Layout", "Config", "App Settings", "Import settings"),
            (crate::i18n::Language::Russian, "Раскладка", "Настройки", "Настройки приложения", "Импорт настроек"),
        ] {
            let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
            app.app_settings.language = language;
            let mut harness = Harness::builder().with_context_setup(crate::install_editor_fonts)
                .with_size(egui::vec2(1000.0, 600.0))
                .build_ui_state(
                    |ui, app: &mut EntropyApp| {
                        eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
                    },
                    app,
                );
            harness.run();
            for _ in 0..2 {
                harness.get_by_label(config).hover();
                harness.run();
                harness.get_by_label(settings).click();
                harness.run();
                harness.get_by_label(import);
                assert!(harness.state().settings_tab == SettingsTab::AppSettings);
                assert!(harness.output().viewport_output.keys().all(|id| *id == egui::ViewportId::ROOT));
                harness.get_by_label(layout).click();
                harness.run();
                assert!(harness.query_by_label(import).is_none());
                assert!(harness.state().hid_device.is_none());
            }
        }
    }

    #[test]
    fn disconnected_language_picker_persists_and_updates_demo_and_picker() {
        let _config = ScopedTempConfig::new();
        let mut app = EntropyApp::new_inert_for_test();
        app.app_settings.language = crate::i18n::Language::English;
        let mut harness = Harness::builder().with_context_setup(crate::install_editor_fonts)
            .with_size(egui::vec2(800.0, 500.0))
            .build_ui_state(
                |ui, app: &mut EntropyApp| {
                    eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
                },
                app,
            );
        harness.run();
        harness.get_by_label("Config").hover();
        harness.run();
        harness.get_by_label("App Settings").click();
        harness.run();
        // The disabled primary legend and the active language selector
        // can both be visible after removing the old footer preference.
        harness.query_all_by_label("English")
            .find(|node| !node.accesskit_node().is_disabled())
            .expect("enabled language selector").click();
        harness.run();
        harness.get_by_label("Русский").click();
        harness.run();
        assert_eq!(
            harness.state().app_settings.language,
            crate::i18n::Language::Russian
        );
        assert_eq!(
            harness.state().keycode_picker.language,
            crate::i18n::Language::Russian
        );
        assert!(harness.state().hid_device.is_none());
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let reopened = EntropyApp::new_ak820_demo(&cc);
        assert_eq!(
            reopened.app_settings.language,
            crate::i18n::Language::Russian
        );
        assert_eq!(
            reopened.keycode_picker.language,
            crate::i18n::Language::Russian
        );
    }

    #[test]
    fn ctrl_q_requests_full_quit_even_with_tray_enabled() {
        let _config = ScopedTempConfig::new();
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.app_settings.minimize_to_tray_on_close = true;
        app.app_settings.close_to_tray_behavior = CloseToTrayBehavior::Tray;
        let mut harness = Harness::builder().with_context_setup(crate::install_editor_fonts)
            .with_size(egui::vec2(800.0, 500.0))
            .build_ui_state(
                |ui, app: &mut EntropyApp| {
                    eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
                },
                app,
            );
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Q);
        harness.run();
        assert!(harness.state().force_close_requested);
        assert!(!crate::background_helper_requested());
        assert!(!harness.state().close_to_tray_prompt_open);
        assert!(harness.state().hid_device.is_none());
    }

    #[test]
    fn demo_tester_reachable_and_consumes_shortcuts_without_a_device() {
        let _config = ScopedTempConfig::new();
        for (language, menu, title) in [
            (crate::i18n::Language::English, "Config", "Key tester"),
            (
                crate::i18n::Language::Russian,
                "Настройки",
                "Проверка клавиш",
            ),
        ] {
            let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
            let mut app = EntropyApp::new_ak820_demo(&cc);
            app.app_settings.language = language;
            let mut harness = Harness::builder()
                .with_context_setup(crate::install_editor_fonts)
                .with_size(egui::vec2(800.0, 500.0))
                .build_ui_state(
                    |ui, app: &mut EntropyApp| {
                        eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
                    },
                    app,
                );
            harness.run();
            harness.get_by_label(menu).hover();
            harness.run();
            harness.get_by_label(title).click();
            harness.run_steps(4);
            harness.get_by_label(title);
            harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Q);
            harness.run_steps(3);
            assert!(!harness.state().force_close_requested);
            harness.key_press(egui::Key::F1);
            harness.run_steps(3);
            let last = if language == crate::i18n::Language::Russian {
                "Последняя клавиша: F1"
            } else {
                "Last key: F1"
            };
            harness.get_by_label(last);
            harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Enter);
            harness.run_steps(3);
            assert!(harness.query_by_label(title).is_none());
            assert!(harness.state().hid_device.is_none());
        }
    }

    #[test]
    fn help_owns_escape_and_arrows_without_navigating_underlying_page() {
        let _config = ScopedTempConfig::new();
        struct State {
            app: EntropyApp,
            help_open: bool,
        }
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.main_menu_tab = MainMenuTab::Settings;
        app.settings_tab = SettingsTab::AppSettings;
        app.selected_layer = 1;
        app.jump_back_stack.push(0);
        let mut harness = Harness::builder().with_context_setup(crate::install_editor_fonts)
            .with_size(egui::vec2(800.0, 500.0))
            .build_ui_state(
                |ui, state: &mut State| {
                    eframe::App::ui(&mut state.app, ui, &mut eframe::Frame::_new_kittest());
                    state.help_open = super::super::ak820_help_ui::is_open(ui.ctx());
                },
                State {
                    app,
                    help_open: false,
                },
            );
        harness.run();
        harness.key_press(egui::Key::F1);
        harness.run();
        assert!(harness.state().help_open);
        harness.key_press(egui::Key::ArrowRight);
        harness.run();
        assert_eq!(harness.state().app.selected_layer, 1);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(!harness.state().help_open);
        assert!(harness.state().app.main_menu_tab == MainMenuTab::Settings);
        assert_eq!(harness.state().app.jump_back_stack, vec![0]);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(harness.state().app.main_menu_tab == MainMenuTab::Keyboard);
        assert!(harness.state().app.hid_device.is_none());
    }
}

#[cfg(all(test, any(target_os="linux",target_os="windows",target_os="macos")))]
include!("native_background_clock_tests.inc");
