use super::*;

impl EntropyApp {
    pub(super) fn draw_layout_chrome(
        &mut self,
        ui: &mut egui::Ui,
        layout: &KeyboardLayout,
        ctx: &egui::Context,
        top_base_y: f32,
        main_tabs_h: f32,
        layer_bar_h: f32,
        viewport: egui::Rect,
    ) -> bool {
        let typing_trainer_page = self.main_menu_tab == MainMenuTab::Advanced
            && self.settings_tab == SettingsTab::TypingTrainer;
        if typing_trainer_page {
            let now = std::time::Instant::now();
            self.typing_trainer.remaining_secs_at(now);
            if self.typing_trainer.is_finished() {
                self.typing_trainer.ui_hidden = false;
            }
            self.handle_typing_trainer_input(ctx);
            if self.typing_trainer.ui_hidden {
                self.close_top_dropdowns(ctx);
            }
        }
        let chrome_opacity = self.typing_trainer_chrome_opacity(ctx);
        if chrome_opacity > 0.0 && chrome_opacity < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }

        // ── Main menu tabs ────────────────────────────────────────────────
        {
            let chrome_rect = viewport;
            let top_tabs = crate::ui_style::allocate_ui_at_rect(ui, chrome_rect, |ui| {
                ui.set_opacity(chrome_opacity);
                if chrome_opacity <= 0.96 {
                    ui.disable();
                }
                self.draw_layout_top_tabs(
                    ui,
                    ctx,
                    chrome_rect,
                    top_base_y,
                    self.unlock_open || self.vial_unlock_polling || chrome_opacity < 0.96,
                )
            })
            .inner;

            if self.unlock_open || self.vial_unlock_polling {
                self.close_top_dropdowns(ctx);
            } else if chrome_opacity > 0.01 {
                crate::ui_style::allocate_ui_at_rect(ui, chrome_rect, |ui| {
                    ui.set_opacity(chrome_opacity);
                    if chrome_opacity <= 0.96 {
                        ui.disable();
                    }
                    self.draw_layout_top_dropdowns(
                        ui,
                        Some(layout),
                        ctx,
                        top_tabs.lang,
                        top_tabs.device_tab_rect,
                        top_tabs.device_tab_hovered && chrome_opacity > 0.96,
                        top_tabs.advanced_tab_rect,
                        top_tabs.advanced_tab_hovered && chrome_opacity > 0.96,
                        top_tabs.settings_tab_rect,
                        top_tabs.settings_tab_hovered && chrome_opacity > 0.96,
                    );
                });
            }
            self.dismiss_application_layouts_dialogs_if_page_inactive();
            self.dismiss_text_expander_rule_editor_if_page_inactive();
            if self.main_menu_tab != MainMenuTab::Advanced
                || self.settings_tab != SettingsTab::Macros
            {
                self.keycode_picker.dismiss_macro_text_editor(ctx);
            }
            if matches!(
                self.main_menu_tab,
                MainMenuTab::Settings | MainMenuTab::Advanced
            ) {
                let mut content_top =
                    crate::ui_style::settings_page_content_top(top_base_y, main_tabs_h);
                if self.uses_ak820_interface() {
                    let lang = top_tabs.lang;
                    let ru = lang == crate::i18n::Language::Russian;
                    let text = |ru_text, en_text| if ru { ru_text } else { en_text };
                    use crate::i18n::Key as TrKey;
                    let label = match (self.main_menu_tab, self.settings_tab) {
                        (MainMenuTab::Advanced, SettingsTab::Macros) => {
                            Some(crate::i18n::tr_catalog(lang, "macro_editor.title"))
                        }
                        (MainMenuTab::Advanced, SettingsTab::TapDance) => {
                            Some(crate::i18n::tr_catalog(lang, "tap_dance_editor.title"))
                        }
                        (MainMenuTab::Advanced, SettingsTab::Combo) => {
                            Some(crate::i18n::tr(lang, TrKey::ComboTitle))
                        }
                        (MainMenuTab::Advanced, SettingsTab::KeyOverrides) => {
                            Some(crate::i18n::tr(lang, TrKey::KeyOverridesTitle))
                        }
                        (MainMenuTab::Advanced, SettingsTab::AltRepeat) => {
                            Some(text("Альтернативный повтор", "Alternate Repeat"))
                        }
                        (MainMenuTab::Advanced, SettingsTab::ApplicationLayouts) => {
                            Some(text("Автослой", "Autolayer"))
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        (MainMenuTab::Advanced, SettingsTab::KeyBehavior) => {
                            Some(text("Поведение клавиш", "Key behavior"))
                        }
                        (MainMenuTab::Settings, SettingsTab::AppSettings) => {
                            Some(crate::i18n::tr(lang, TrKey::AppSettingsTitle))
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        (MainMenuTab::Settings, SettingsTab::OsIndicator) => {
                            Some(crate::i18n::tr_catalog(lang, "app_sections.input_language"))
                        }
                        (MainMenuTab::Settings, SettingsTab::LayerLeds) => {
                            Some(crate::i18n::tr(lang, TrKey::LayerLedsTitle))
                        }
                        (MainMenuTab::Settings, SettingsTab::Display) => {
                            Some(crate::i18n::tr_catalog(lang, "display_settings.title"))
                        }
                        (MainMenuTab::Settings, SettingsTab::Encoders) => {
                            Some(crate::i18n::tr(lang, TrKey::EncodersTitle))
                        }
                        (MainMenuTab::Settings, SettingsTab::LayoutOptions) => {
                            Some(crate::i18n::tr(lang, TrKey::DisplayPresetsTitle))
                        }
                        (MainMenuTab::Settings, SettingsTab::Modules) => Some(
                            crate::i18n::tr_catalog(lang, self.module_settings_title_key()),
                        ),
                        (MainMenuTab::Settings, SettingsTab::Touchpad) => {
                            Some(crate::i18n::tr(lang, TrKey::TouchpadTitle))
                        }
                        (MainMenuTab::Settings, SettingsTab::Bluetooth) => {
                            Some(crate::i18n::tr_catalog(lang, "bluetooth_settings.title"))
                        }
                        (MainMenuTab::Settings, SettingsTab::LiveFeatures) => {
                            Some(crate::i18n::tr(lang, TrKey::LiveFeaturesTitle))
                        }
                        (MainMenuTab::Settings, SettingsTab::MouseKeys) => {
                            Some(text("Клавиши мыши", "Mouse keys"))
                        }
                        (MainMenuTab::Settings, SettingsTab::Magic) => {
                            Some(text("Замены клавиш и NKRO", "Key swaps and NKRO"))
                        }
                        (MainMenuTab::Settings, SettingsTab::MatrixTester) => {
                            Some(crate::i18n::tr(lang, TrKey::MatrixTesterTitle))
                        }
                        (MainMenuTab::Settings, SettingsTab::AboutEntropy) => {
                            Some(text("О приложении", "About the app"))
                        }
                        _ => None,
                    };
                    if let Some(label) = label {
                        let (root, menu) = if self.main_menu_tab == MainMenuTab::Advanced {
                            (
                                crate::i18n::tr(lang, TrKey::MainTabAdvanced),
                                BreadcrumbMenu::Advanced,
                            )
                        } else {
                            (
                                crate::i18n::tr(lang, TrKey::MainTabConfig),
                                BreadcrumbMenu::Settings,
                            )
                        };
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(chrome_rect.left() + 20.0, content_top),
                            egui::vec2((chrome_rect.width() - 40.0).max(0.0), 26.0),
                        );
                        let selected = crate::ui_style::allocate_ui_at_rect(ui, rect, |ui| {
                            if self.unlock_open
                                || self.vial_unlock_polling
                                || chrome_opacity <= 0.96
                            {
                                ui.disable();
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            if self.service_navigation_busy(ctx) {
                                ui.disable();
                            }
                            super::ak820_breadcrumbs::path(
                                ui,
                                egui::Id::unique("settings_breadcrumb_path"),
                                &[root, label],
                                ru,
                            )
                        })
                        .inner;
                        if selected == Some(0) {
                            self.close_hover_top_dropdowns(ctx);
                            open_breadcrumb_menu(
                                ctx,
                                menu,
                                (self.main_menu_tab, self.settings_tab),
                            );
                            ctx.request_repaint();
                        }
                        content_top += 26.0;
                    }
                }
                #[cfg(any(
                    all(test, target_os = "linux"),
                    not(any(target_os = "linux", target_os = "windows"))
                ))]
                if self.uses_ak820_interface()
                    && self.main_menu_tab == MainMenuTab::Advanced
                    && self.settings_tab == SettingsTab::TextExpanderSetup
                {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(chrome_rect.left() + 20.0, content_top),
                        egui::vec2((chrome_rect.width() - 40.0).max(0.0), 26.0),
                    );
                    let ru = top_tabs.lang == crate::i18n::Language::Russian;
                    let labels = if ru {
                        ["Замена текста", "Настройка"]
                    } else {
                        ["Text expander", "Setup"]
                    };
                    let selected = crate::ui_style::allocate_ui_at_rect(ui, rect, |ui| {
                        if self.unlock_open || self.vial_unlock_polling || chrome_opacity <= 0.96 {
                            ui.disable();
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        if self.service_navigation_busy(ctx) {
                            ui.disable();
                        }
                        super::ak820_breadcrumbs::path(
                            ui,
                            egui::Id::unique("text_expander_setup_path"),
                            &labels,
                            ru,
                        )
                    })
                    .inner;
                    if selected == Some(0) {
                        self.open_text_expander_settings_page();
                    }
                    content_top += 26.0;
                }
                self.draw_settings_screen(ui, layout, ctx, content_top, chrome_rect);
                return true;
            }

            self.observe_feature_editor(ctx);
            self.tour_state.feature = None;
            crate::ui_style::allocate_ui_at_rect(ui, chrome_rect, |ui| {
                ui.set_opacity(chrome_opacity);
                if chrome_opacity <= 0.96 {
                    ui.disable();
                }
                self.draw_layout_layer_switcher_and_hints(ui, top_base_y, main_tabs_h, layer_bar_h);
            });
        }
        false
    }
}
