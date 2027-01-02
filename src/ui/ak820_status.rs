//! Application controls share Entropy's navigation row, including before connection.
//! Opening a page or browsing a catalog never starts a device operation.
use super::*;

fn text(language: crate::i18n::Language, key: &'static str) -> &'static str {
    crate::i18n::tr_catalog(language, key)
}

pub(super) struct ConnectedImage {
    pub(super) generation: u64,
    pub(super) device: crate::device::Device,
    pub(super) image: crate::ak820::ImageContract,
    pub(super) saved_writes: bool,
    pub(super) key_behavior: Option<crate::ak820_storage::KeyboardSettings>,
}

pub(super) fn leave_service_pages(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::unique(super::ak820_backup_inspection::OPEN_ID),
            false,
        )
    });
    super::ak820_backup_inspection::close_page(ctx);
    super::ak820_offline_files::close(ctx);
}

impl EntropyApp {
    pub(super) fn service_navigation_busy(&self, ctx: &egui::Context) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        let native_busy = self.ak820_install_runtime.owns_hid()
            || self.ak820_install_runtime.has_result()
            || self.hid_user_action_busy()
            || !self.pending_layer_name_writes.is_empty()
            || self.pending_universal_geometry.is_some()
            || self.pending_file_dialog.is_some();
        #[cfg(target_arch = "wasm32")]
        let native_busy = false;
        native_busy
            || self.unlock_open
            || self.vial_unlock_polling
            || !matches!(self.connect_state, ConnectState::Idle)
            || super::ak820_backup_inspection::page_busy(ctx)
            || super::ak820_offline_files::is_busy(ctx)
    }
    /// One preference drives the shell, settings, picker and open dialogs.
    pub(super) fn set_app_language(&mut self, language: crate::i18n::Language) {
        if self.app_settings.language == language {
            return;
        }
        self.app_settings.language = language;
        self.keycode_picker.language = language;
        save_app_settings(&self.app_settings);
    }

    /// A worker may temporarily own the handle. Never use this cached label to
    /// admit a read, write, unlock or installer transition.
    pub(super) fn ak820_display_image(&self) -> Option<crate::ak820::ImageContract> {
        if let Some(session) = self.hid_device.as_ref() {
            let device = self.device_manager.devices().get(self.selected_device?)?;
            if !device.is_ak820()
                || device.path.is_empty()
                || device.instance_token.is_empty()
                || !session.is_bound_to(device)
            {
                return None;
            }
            return session.ak820_image();
        }
        if !self.hid_write_task_owner_active() {
            return None;
        }
        if let Some(image) = self.ak820_os_indicator_display_image() {
            return Some(image);
        }
        Some(self.current_connection_view()?.image)
    }

    pub(super) fn current_connection_view(&self) -> Option<&ConnectedImage> {
        let view = self.ak820_connected_image.as_ref()?;
        let bound = &view.device;
        let current = self.device_manager.devices().get(self.selected_device?)?;
        (view.generation == self.connection_generation
            && current.is_ak820()
            && !bound.path.is_empty()
            && bound.path == current.path
            && !bound.instance_token.is_empty()
            && bound.instance_token == current.instance_token)
            .then_some(view)
    }

    pub(super) fn ak820_key_behavior_snapshot(
        &self,
    ) -> Option<&crate::ak820_storage::KeyboardSettings> {
        let view = self.current_connection_view()?;
        if self.ak820_display_image()? != view.image
            || self
                .hid_device
                .as_ref()
                .is_some_and(|session| session.ak820_failure().is_some())
        {
            return None;
        }
        view.key_behavior.as_ref()
    }

    pub(super) fn draw_ak820_status(&self, ui: &mut egui::Ui) {
        let lang = self.app_settings.language;
        let failure = self
            .hid_device
            .as_ref()
            .and_then(|session| session.ak820_failure());
        let ru = lang == crate::i18n::Language::Russian;
        let label = if failure.is_some() {
            text(lang, "ak820_ui.stopped").to_owned()
        } else if self.ak820_demo {
            text(lang, "ak820_ui.offline").to_owned()
        } else if self.ak820_display_image().is_some() && self.ak820_read_only_for_display() {
            let temporary = self.main_menu_tab == MainMenuTab::Settings
                && matches!(
                    self.settings_tab,
                    SettingsTab::Rgb | SettingsTab::OsIndicator
                );
            match (temporary, ru) {
                (true, true) => "AK820 · без записи в память",
                (true, false) => "AK820 · no changes saved to device",
                (false, true) => "AK820 · только чтение",
                (false, false) => "AK820 · read only",
            }
            .to_owned()
        } else {
            // The empty state already describes a disconnected device.
            return;
        };
        let color = if failure.is_some() {
            ui.visuals().error_fg_color
        } else {
            app_muted_text(self.dark_mode)
        };
        let response =
            ui.add(egui::Label::new(RichText::new(label).size(12.0).color(color)).truncate());
        if self.ak820_read_only_for_display() && failure.is_none() {
            response.on_hover_text(if ru {
                "Подсветка и индикатор языка могут работать временно. Запись настроек в память клавиатуры пока недоступна."
            } else {
                "Lighting and the language indicator can run temporarily. Saving settings to the keyboard is currently unavailable."
            });
        } else if let Some(failure) = failure {
            response.on_hover_text(format!(
                "{}\n{}",
                text(lang, "ak820_ui.reread_hint"),
                failure
            ));
        }
    }

    pub(super) fn draw_demo_action(&self, ui: &mut egui::Ui) {
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let failed = egui::Id::unique("ak820_demo_launch_error");
        if crate::ui_style::icon_button(
            ui,
            crate::ui_icons::Icon::Keyboard,
            if ru {
                "Открыть демо AK820"
            } else {
                "Open AK820 demo"
            },
            egui::vec2(190.0, 34.0),
            true,
        )
        .clicked()
        {
            let result = launch_demo(ru);
            ui.ctx()
                .data_mut(|d| d.insert_temp(failed, result.is_err()));
        }
        if ui
            .ctx()
            .data(|d| d.get_temp::<bool>(failed).unwrap_or_default())
        {
            ui.colored_label(
                ui.visuals().error_fg_color,
                if ru {
                    "Не удалось открыть демо. Запустите приложение с параметром --demo-ak820."
                } else {
                    "Could not open the demo. Start the app with --demo-ak820."
                },
            );
        }
    }

    pub(super) fn draw_disconnected_navigation(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        viewport: egui::Rect,
    ) -> bool {
        let tabs = self.draw_layout_top_tabs(ui, ctx, viewport, viewport.top() + 6.0, false);
        self.draw_layout_top_dropdowns(
            ui,
            None,
            ctx,
            tabs.lang,
            tabs.device_tab_rect,
            tabs.device_tab_hovered,
            tabs.advanced_tab_rect,
            tabs.advanced_tab_hovered,
            tabs.settings_tab_rect,
            tabs.settings_tab_hovered,
        );
        if self.main_menu_tab == MainMenuTab::Keyboard {
            #[cfg(not(target_arch = "wasm32"))]
            if self.ak820_update_only() {
                self.open_about_device_page();
            }
            if self.main_menu_tab == MainMenuTab::Keyboard {
                return false;
            }
        }
        let content = egui::Rect::from_min_max(
            viewport.min + egui::vec2(20.0, 52.0),
            viewport.max - egui::vec2(20.0, 76.0),
        );
        match self.settings_tab {
            SettingsTab::AppSettings => self.draw_app_settings_page(ui, content),
            SettingsTab::AboutDevice => super::ak820_install::show_page(self, ui, content),
            SettingsTab::Backups => super::ak820_backup_inspection::show_page(self, ui, content),
            #[cfg(not(target_arch = "wasm32"))]
            SettingsTab::OsIndicator => self.draw_ak820_os_indicator_page(ui, content),
            SettingsTab::AboutEntropy => self.draw_about_entropy_page(ui, content),
            SettingsTab::ApplicationLayouts if self.offline_application_layouts_available() => {
                self.draw_application_layouts_settings_page(ui, content);
                let back = egui::Rect::from_min_size(
                    content.min + egui::vec2(4.0, 4.0),
                    egui::vec2(138.0, 32.0),
                );
                crate::ui_style::allocate_ui_at_rect(ui, back, |ui| {
                    let caption = super::application_layout_runtime::app_layout_text(
                        self.app_settings.language,
                        "К подключению",
                        "Back to connection",
                    );
                    if crate::ui_style::icon_button(
                        ui,
                        crate::ui_icons::Icon::ArrowLeft,
                        caption,
                        back.size(),
                        true,
                    )
                    .clicked()
                    {
                        self.main_menu_tab = MainMenuTab::Keyboard;
                        self.settings_tab = SettingsTab::AppSettings;
                    }
                });
            }
            _ => {
                self.main_menu_tab = MainMenuTab::Keyboard;
                return false;
            }
        }
        // An update-only connection has no layout to go back to.
        if self.settings_tab != SettingsTab::AboutDevice {
            self.draw_settings_navigation_hint(ui, viewport.center().x, viewport.bottom(), false);
        }
        true
    }
}

// Isolation is established before discovery and storage setup in main.
// A live process must never be partially switched into offline mode.
fn launch_demo(ru: bool) -> std::io::Result<()> {
    if crate::isolated_runtime() {
        return Err(std::io::Error::other("demo is already isolated"));
    }
    let mut child = std::process::Command::new(std::env::current_exe()?)
        .arg("--demo-ak820")
        .env("AK820_DEMO_LANGUAGE", if ru { "ru" } else { "en" })
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
