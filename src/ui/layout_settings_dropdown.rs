#[cfg(not(target_arch = "wasm32"))]
use super::vial_hid_task::VialHidTaskStart;
use super::*;
use crate::app::application_layout_runtime::app_layout_text;

fn about_entropy_label(lang: crate::i18n::Language) -> &'static str {
    match lang {
        crate::i18n::Language::Russian => "О приложении",
        crate::i18n::Language::English => "About the app",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VialLockMenuState {
    visible: bool,
    enabled: bool,
}

fn vial_lock_menu_state(
    vial_firmware: bool,
    layout_loaded: bool,
    unlock_polling: bool,
    unlock_open: bool,
    vial_hid_idle: bool,
) -> VialLockMenuState {
    let visible = vial_firmware && layout_loaded && !unlock_polling && !unlock_open;
    VialLockMenuState {
        visible,
        enabled: visible && vial_hid_idle,
    }
}

fn vial_lock_control_idle(
    user_action_busy: bool,
    background_layer_active: bool,
    is_unlocked: bool,
) -> bool {
    !user_action_busy && (!is_unlocked || !background_layer_active)
}

fn display_menu_available(selected_dedicated_display: bool) -> bool {
    // Pending reads must not hide known controls; retained flags and overlapping
    // QSID namespaces must not grant another selected device this page.
    selected_dedicated_display
}

impl EntropyApp {
    pub(super) fn rgb_navigation_available(&self, layout: Option<&KeyboardLayout>) -> bool {
        let supported = layout.is_some()
            && (self.rgb_settings.supported || layout.is_some_and(|l| l.supports_rgb));
        #[cfg(not(target_arch = "wasm32"))]
        let deferred = self.deferred_section_available(DeferredLoadSection::Rgb);
        #[cfg(target_arch = "wasm32")]
        let deferred = false;
        supported || deferred
    }

    pub(super) fn open_rgb_settings_page(&mut self, ctx: &egui::Context) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.service_navigation_busy(ctx) {
                return;
            }
            super::ak820_status::leave_service_pages(ctx);
        }
        self.close_top_dropdowns(ctx);
        self.settings_tab = SettingsTab::Rgb;
        self.main_menu_tab = MainMenuTab::Settings;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_layout_settings_dropdown(
        &mut self,
        ui: &mut egui::Ui,
        layout: Option<&KeyboardLayout>,
        lang: crate::i18n::Language,
        settings_tab_rect: Option<egui::Rect>,
        device_tab_hovered: bool,
        advanced_tab_hovered: bool,
        settings_tab_hovered: bool,
    ) {
        use crate::i18n::Key as TrKey;

        if let Some(settings_rect) = settings_tab_rect {
            let dropdown_id = settings_dropdown_open_id();
            let was_open = ui
                .ctx()
                .data(|d| d.get_temp::<bool>(dropdown_id))
                .unwrap_or(false);
            #[cfg(not(target_arch = "wasm32"))]
            let known_display_device = self
                .selected_device
                .and_then(|index| self.device_manager.devices().get(index))
                .is_some_and(crate::device::Device::supports_dedicated_display_settings);
            #[cfg(target_arch = "wasm32")]
            let known_display_device = false;
            let show_display_item = display_menu_available(known_display_device)
                || !self.qube_display_fields().is_empty();
            let layer_leds_available_for_menu = self.layer_led_settings.supported;
            let show_encoders_item =
                layout.is_some_and(|l| self.show_separate_encoder_visibility_settings(l));
            let show_layout_options_item =
                layout.is_some_and(|l| !self.user_layout_option_indices(l).is_empty());
            #[cfg(not(target_arch = "wasm32"))]
            let deferred_modules = self.deferred_section_available(DeferredLoadSection::Modules);
            #[cfg(target_arch = "wasm32")]
            let deferred_modules = false;
            #[cfg(not(target_arch = "wasm32"))]
            let deferred_touchpad = self.deferred_section_available(DeferredLoadSection::Touchpad);
            #[cfg(target_arch = "wasm32")]
            let deferred_touchpad = false;
            #[cfg(not(target_arch = "wasm32"))]
            let deferred_bluetooth =
                self.deferred_section_available(DeferredLoadSection::Bluetooth);
            #[cfg(target_arch = "wasm32")]
            let deferred_bluetooth = false;
            #[cfg(not(target_arch = "wasm32"))]
            let deferred_layer_leds =
                self.deferred_section_available(DeferredLoadSection::LayerLeds);
            #[cfg(target_arch = "wasm32")]
            let deferred_layer_leds = false;
            let show_rgb_item = self.rgb_navigation_available(layout);
            let show_modules_item = (self.module_settings.supported || deferred_modules)
                && layout.is_some_and(|layout| self.module_settings_route_available(layout));
            let show_touchpad_item = self.touchpad_settings.supported || deferred_touchpad;
            let show_bluetooth_item = self.bluetooth_settings.supported || deferred_bluetooth;
            let show_layer_leds_item = layer_leds_available_for_menu || deferred_layer_leds;
            let show_live_features_item = self.live_features_available_for_selected_device();
            let show_magic_item =
                self.magic_settings.supported || self.supported_qmk_settings.contains(&21);
            let mouse_shortcut = self.keycode_picker.ak820_profile;
            let (input_label, magic_label) = if mouse_shortcut {
                (
                    app_layout_text(lang, "Клавиши мыши", "Mouse keys"),
                    app_layout_text(lang, "Замены клавиш и NKRO", "Key swaps and NKRO"),
                )
            } else {
                (
                    crate::i18n::tr(lang, TrKey::TapHoldOneShotTitle),
                    crate::i18n::tr(lang, TrKey::MagicTitle),
                )
            };
            let show_input_item = if mouse_shortcut {
                self.mouse_keys_settings.supported
            } else {
                self.tap_hold_settings.supported
                    || self.one_shot_settings.supported
                    || [5u16, 6, 7, 18, 19, 20, 22, 23, 24, 25, 26, 27]
                        .iter()
                        .any(|qsid| self.supported_qmk_settings.contains(qsid))
            };
            let show_update_indicator = crate::app::update_available(&self.update_check);
            let show_matrix_item = layout.is_some() && self.has_keyboard_lock();
            let show_key_tester = cfg!(not(target_arch = "wasm32")) && layout.is_some();
            let key_tester_label = super::ak820_key_tester::title(lang);
            let is_unlocked = self.vial_unlocked == Some(true);
            #[cfg(not(target_arch = "wasm32"))]
            let vial_hid_idle = vial_lock_control_idle(
                self.hid_user_action_busy(),
                self.vial_hid_background_layer_active(),
                is_unlocked,
            );
            #[cfg(target_arch = "wasm32")]
            let vial_hid_idle = true;
            let lock_menu_state = vial_lock_menu_state(
                self.has_keyboard_lock(),
                self.layout.is_some(),
                self.vial_unlock_polling,
                self.unlock_open,
                vial_hid_idle,
            );
            let show_lock_item = lock_menu_state.visible;
            let default_lock_label = crate::i18n::tr_catalog(lang, "ui.unlock_keyboard_action");
            let app_rows = 3 + usize::from(cfg!(not(target_arch = "wasm32")));
            let settings_item_count = app_rows
                + show_matrix_item as usize
                + show_key_tester as usize
                + show_rgb_item as usize
                + show_display_item as usize
                + show_layer_leds_item as usize
                + show_encoders_item as usize
                + show_layout_options_item as usize
                + show_modules_item as usize
                + show_touchpad_item as usize
                + show_bluetooth_item as usize
                + show_live_features_item as usize
                + show_magic_item as usize
                + show_input_item as usize
                + show_lock_item as usize;
            // Visible rows per group, in drawing order: lighting and display,
            // input and connectivity, key behavior, service, app.
            let dividers = top_menu_dividers([
                show_rgb_item as usize
                    + show_layer_leds_item as usize
                    + show_display_item as usize
                    + show_layout_options_item as usize,
                show_encoders_item as usize
                    + show_touchpad_item as usize
                    + show_modules_item as usize
                    + show_bluetooth_item as usize
                    + show_live_features_item as usize,
                show_input_item as usize + show_magic_item as usize,
                show_matrix_item as usize + show_key_tester as usize + show_lock_item as usize,
                app_rows,
            ]);
            let divider_count = dividers.iter().filter(|shown| **shown).count();
            let dropdown_height = top_dropdown_height(settings_item_count, divider_count);
            let mut settings_menu_labels = Vec::new();
            let help_label = crate::i18n::tr_catalog(lang, "ak820_ui.help");
            settings_menu_labels.push(crate::i18n::tr(lang, TrKey::AppSettingsTitle));
            let language_label = crate::i18n::tr_catalog(lang, "app_sections.input_language");
            settings_menu_labels.push(language_label);
            settings_menu_labels.push(help_label);
            if show_key_tester {
                settings_menu_labels.push(key_tester_label);
            }
            if show_matrix_item {
                settings_menu_labels.push(crate::i18n::tr(lang, TrKey::MatrixTesterTitle));
            }
            if show_rgb_item {
                settings_menu_labels.push(crate::i18n::tr(lang, TrKey::RgbTitle));
            }
            if show_display_item {
                settings_menu_labels.push(crate::i18n::tr_catalog(lang, "display_settings.title"));
            }
            if show_layer_leds_item {
                settings_menu_labels.push(crate::i18n::tr(lang, TrKey::LayerLedsTitle));
            }
            if show_encoders_item {
                settings_menu_labels.push(crate::i18n::tr(lang, TrKey::EncodersTitle));
            }
            if show_layout_options_item {
                settings_menu_labels.push(crate::i18n::tr(lang, TrKey::DisplayPresetsTitle));
            }
            if show_modules_item {
                settings_menu_labels.push(crate::i18n::tr_catalog(
                    lang,
                    self.module_settings_title_key(),
                ));
            }
            if show_touchpad_item {
                settings_menu_labels.push(crate::i18n::tr(lang, TrKey::TouchpadTitle));
            }
            if show_bluetooth_item {
                settings_menu_labels
                    .push(crate::i18n::tr_catalog(lang, "bluetooth_settings.title"));
            }
            if show_live_features_item {
                settings_menu_labels.push(crate::i18n::tr(lang, TrKey::LiveFeaturesTitle));
            }
            if show_magic_item {
                settings_menu_labels.push(magic_label);
            }
            if show_input_item {
                settings_menu_labels.push(input_label);
            }
            if show_lock_item {
                settings_menu_labels.push(default_lock_label);
            }
            settings_menu_labels.push(about_entropy_label(lang));
            let dropdown_width = adaptive_top_icon_dropdown_width(ui, settings_menu_labels, 184.0);
            let dropdown_rect = egui::Rect::from_min_size(
                egui::pos2(
                    settings_rect.center().x - dropdown_width / 2.0,
                    settings_rect.bottom() + 6.0,
                ),
                Vec2::new(dropdown_width, dropdown_height),
            );
            let hover_bridge_rect = settings_rect.union(dropdown_rect).expand(3.0);
            let pointer_over_bridge = ui
                .ctx()
                .input(|i| i.pointer.hover_pos())
                .map(|pos| hover_bridge_rect.contains(pos))
                .unwrap_or(false);
            let pinned = breadcrumb_menu_open(
                ui.ctx(),
                BreadcrumbMenu::Settings,
                (self.main_menu_tab, self.settings_tab),
                dropdown_rect,
            );
            let show_dropdown = breadcrumb_menu_active(ui.ctx())
                .is_none_or(|active| active == BreadcrumbMenu::Settings)
                && !egui::Popup::is_any_open(ui.ctx())
                && (pinned
                    || (!device_tab_hovered
                        && !advanced_tab_hovered
                        && (settings_tab_hovered || (was_open && pointer_over_bridge))));

            if show_dropdown {
                let rgb_available = show_rgb_item;
                let lock_label = if is_unlocked {
                    crate::i18n::tr_catalog(lang, "ui.lock_keyboard_action")
                } else {
                    default_lock_label
                };
                let item_width = dropdown_rect.width() - 16.0;
                let (
                    app_hovered,
                    matrix_hovered,
                    rgb_hovered,
                    display_hovered,
                    layer_leds_hovered,
                    encoders_hovered,
                    layout_options_hovered,
                    modules_hovered,
                    touchpad_hovered,
                    bluetooth_hovered,
                    live_features_hovered,
                    magic_hovered,
                    input_hovered,
                    lock_hovered,
                    about_entropy_hovered,
                    settings_clicked,
                ) = show_top_dropdown(
                    ui.ctx(),
                    egui::Id::unique("settings_dropdown_area"),
                    dropdown_rect.min,
                    |ui| {
                        ui.set_min_width(item_width);
                        let rgb_resp = show_rgb_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::Rgb,
                                crate::i18n::tr(lang, TrKey::RgbTitle),
                                rgb_available,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::Rgb,
                            )
                        });
                        let layer_leds_resp = show_layer_leds_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::LayerLeds,
                                crate::i18n::tr(lang, TrKey::LayerLedsTitle),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::LayerLeds,
                            )
                        });
                        let display_resp = show_display_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::Display,
                                crate::i18n::tr_catalog(lang, "display_settings.title"),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::Display,
                            )
                        });
                        let layout_options_resp = show_layout_options_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::DisplayPresets,
                                crate::i18n::tr(lang, TrKey::DisplayPresetsTitle),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::LayoutOptions,
                            )
                        });
                        if dividers[0] {
                            top_dropdown_divider(ui, item_width);
                        }
                        let encoders_resp = show_encoders_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::Encoders,
                                crate::i18n::tr(lang, TrKey::EncodersTitle),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::Encoders,
                            )
                        });
                        let touchpad_resp = show_touchpad_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::Touchpad,
                                crate::i18n::tr(lang, TrKey::TouchpadTitle),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::Touchpad,
                            )
                        });
                        let modules_resp = show_modules_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::Modules,
                                crate::i18n::tr_catalog(lang, self.module_settings_title_key()),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::Modules,
                            )
                        });
                        let bluetooth_resp = show_bluetooth_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::Bluetooth,
                                crate::i18n::tr_catalog(lang, "bluetooth_settings.title"),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::Bluetooth,
                            )
                        });
                        let live_features_resp = show_live_features_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::LiveFeatures,
                                crate::i18n::tr(lang, TrKey::LiveFeaturesTitle),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::LiveFeatures,
                            )
                        });
                        if dividers[1] {
                            top_dropdown_divider(ui, item_width);
                        }
                        let input_resp = show_input_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                if mouse_shortcut {
                                    TopMenuIcon::MouseKeys
                                } else {
                                    TopMenuIcon::TapHold
                                },
                                input_label,
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab
                                        == if mouse_shortcut {
                                            SettingsTab::MouseKeys
                                        } else {
                                            SettingsTab::TapHold
                                        },
                            )
                        });
                        let magic_resp = show_magic_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::Magic,
                                magic_label,
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::Magic,
                            )
                        });
                        if dividers[2] {
                            top_dropdown_divider(ui, item_width);
                        }
                        let key_tester_resp = show_key_tester.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::MatrixTester,
                                key_tester_label,
                                true,
                                false,
                            )
                        });
                        if key_tester_resp.as_ref().is_some_and(|r| r.clicked()) {
                            self.close_top_dropdowns(ui.ctx());
                            super::ak820_key_tester::open(ui.ctx());
                        }
                        let matrix_resp = show_matrix_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                TopMenuIcon::MatrixTester,
                                crate::i18n::tr(lang, TrKey::MatrixTesterTitle),
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::MatrixTester,
                            )
                        });
                        let lock_resp = show_lock_item.then(|| {
                            top_dropdown_icon_item(
                                ui,
                                item_width,
                                if is_unlocked {
                                    TopMenuIcon::Lock
                                } else {
                                    TopMenuIcon::Unlock
                                },
                                lock_label,
                                lock_menu_state.enabled,
                                false,
                            )
                        });
                        if dividers[3] {
                            top_dropdown_divider(ui, item_width);
                        }
                        let app_resp = top_dropdown_icon_item(
                            ui,
                            item_width,
                            TopMenuIcon::AppSettings,
                            crate::i18n::tr(lang, TrKey::AppSettingsTitle),
                            true,
                            self.main_menu_tab == MainMenuTab::Settings
                                && self.settings_tab == SettingsTab::AppSettings,
                        );
                        if app_resp.clicked() {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_app_settings_page();
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        let (language_hovered, language_clicked) = {
                            let resp = top_dropdown_icon_item_with_indicator(
                                ui,
                                item_width,
                                TopMenuIcon::KeyLegendOrder,
                                language_label,
                                true,
                                self.main_menu_tab == MainMenuTab::Settings
                                    && self.settings_tab == SettingsTab::OsIndicator,
                                self.indicator_needs_attention(),
                            );
                            if resp.clicked() {
                                self.close_top_dropdowns(ui.ctx());
                                self.settings_tab = SettingsTab::OsIndicator;
                                self.main_menu_tab = MainMenuTab::Settings;
                            }
                            (resp.hovered(), resp.clicked())
                        };
                        #[cfg(target_arch = "wasm32")]
                        let (language_hovered, language_clicked) = (false, false);
                        let help_resp = top_dropdown_icon_item(
                            ui,
                            item_width,
                            TopMenuIcon::Help,
                            help_label,
                            true,
                            false,
                        );
                        if help_resp.clicked() {
                            self.close_hover_top_dropdowns(ui.ctx());
                            super::ak820_help_ui::open(ui.ctx());
                        }
                        let about_entropy_resp = top_dropdown_icon_item_with_indicator(
                            ui,
                            item_width,
                            TopMenuIcon::AboutEntropy,
                            about_entropy_label(lang),
                            true,
                            self.main_menu_tab == MainMenuTab::Settings
                                && self.settings_tab == SettingsTab::AboutEntropy,
                            show_update_indicator,
                        );
                        if matrix_resp.as_ref().map(|r| r.clicked()).unwrap_or(false) {
                            self.close_top_dropdowns(ui.ctx());
                            self.settings_tab = SettingsTab::MatrixTester;
                            if self.main_menu_tab != MainMenuTab::Settings {
                                self.reset_matrix_tester_state();
                            }
                            self.matrix_tester_unlock_prompted = false;
                            self.matrix_tester_lock_checked = false;
                            self.main_menu_tab = MainMenuTab::Settings;
                        }
                        if let Some(rgb_resp) = &rgb_resp {
                            if rgb_resp.clicked() && rgb_available {
                                self.open_rgb_settings_page(ui.ctx());
                            }
                            if !rgb_available {
                                let _ = rgb_resp.clone().on_hover_text(crate::i18n::tr(
                                    lang,
                                    TrKey::RgbUnavailableTooltip,
                                ));
                            }
                        }
                        if display_resp
                            .as_ref()
                            .map(|response| response.clicked())
                            .unwrap_or(false)
                        {
                            self.close_top_dropdowns(ui.ctx());
                            self.settings_tab = SettingsTab::Display;
                            self.main_menu_tab = MainMenuTab::Settings;
                        }
                        if layer_leds_resp
                            .as_ref()
                            .map(|r| r.clicked())
                            .unwrap_or(false)
                        {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_layer_led_settings_page();
                        }
                        if encoders_resp.as_ref().map(|r| r.clicked()).unwrap_or(false) {
                            self.close_top_dropdowns(ui.ctx());
                            self.settings_tab = SettingsTab::Encoders;
                            self.main_menu_tab = MainMenuTab::Settings;
                        }
                        if layout_options_resp
                            .as_ref()
                            .map(|r| r.clicked())
                            .unwrap_or(false)
                        {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_layout_options_settings_page();
                        }
                        if modules_resp.as_ref().map(|r| r.clicked()).unwrap_or(false) {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_modules_settings_page();
                        }
                        if touchpad_resp.as_ref().map(|r| r.clicked()).unwrap_or(false) {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_touchpad_settings_page();
                        }
                        if bluetooth_resp
                            .as_ref()
                            .map(|r| r.clicked())
                            .unwrap_or(false)
                        {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_bluetooth_settings_page();
                        }
                        if live_features_resp
                            .as_ref()
                            .map(|r| r.clicked())
                            .unwrap_or(false)
                        {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_live_features_settings_page();
                        }
                        if magic_resp.as_ref().map(|r| r.clicked()).unwrap_or(false) {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_magic_settings_page();
                        }
                        if input_resp.as_ref().map(|r| r.clicked()).unwrap_or(false) {
                            self.close_top_dropdowns(ui.ctx());
                            if mouse_shortcut {
                                self.open_mouse_keys_settings_page();
                            } else {
                                self.open_tap_hold_settings_page();
                            }
                        }
                        if lock_resp.as_ref().map(|r| r.clicked()).unwrap_or(false) {
                            self.close_top_dropdowns(ui.ctx());
                            if is_unlocked {
                                #[cfg(not(target_arch = "wasm32"))]
                                if self.start_vial_lock(ui.ctx()) == VialHidTaskStart::NoDevice {
                                    self.status_msg = crate::i18n::tr_catalog_format(
                                        self.app_settings.language,
                                        "dynamic_status.lock_failed",
                                        &[(
                                            "error",
                                            crate::i18n::tr_catalog(
                                                self.app_settings.language,
                                                "status_messages.device_unavailable",
                                            ),
                                        )],
                                    );
                                }
                            } else {
                                self.unlock_open = true;
                            }
                        }
                        if about_entropy_resp.clicked() {
                            self.close_top_dropdowns(ui.ctx());
                            self.open_about_entropy_page();
                        }
                        (
                            app_resp.hovered() || language_hovered || help_resp.hovered(),
                            matrix_resp.as_ref().is_some_and(|r| r.hovered())
                                || key_tester_resp.as_ref().is_some_and(|r| r.hovered()),
                            rgb_resp
                                .as_ref()
                                .map(|resp| resp.hovered())
                                .unwrap_or(false),
                            display_resp
                                .as_ref()
                                .map(|resp| resp.hovered())
                                .unwrap_or(false),
                            layer_leds_resp
                                .as_ref()
                                .map(|r| r.hovered())
                                .unwrap_or(false),
                            encoders_resp.as_ref().map(|r| r.hovered()).unwrap_or(false),
                            layout_options_resp
                                .as_ref()
                                .map(|r| r.hovered())
                                .unwrap_or(false),
                            modules_resp.as_ref().map(|r| r.hovered()).unwrap_or(false),
                            touchpad_resp.as_ref().map(|r| r.hovered()).unwrap_or(false),
                            bluetooth_resp
                                .as_ref()
                                .map(|r| r.hovered())
                                .unwrap_or(false),
                            live_features_resp
                                .as_ref()
                                .map(|r| r.hovered())
                                .unwrap_or(false),
                            magic_resp.as_ref().map(|r| r.hovered()).unwrap_or(false),
                            input_resp.as_ref().map(|r| r.hovered()).unwrap_or(false),
                            lock_resp.as_ref().map(|r| r.hovered()).unwrap_or(false),
                            about_entropy_resp.hovered(),
                            app_resp.clicked()
                                || language_clicked
                                || help_resp.clicked()
                                || key_tester_resp.as_ref().is_some_and(|r| r.clicked())
                                || matrix_resp.as_ref().map(|r| r.clicked()).unwrap_or(false)
                                || rgb_resp
                                    .as_ref()
                                    .map(|resp| resp.clicked() && rgb_available)
                                    .unwrap_or(false)
                                || display_resp
                                    .as_ref()
                                    .map(|resp| resp.clicked())
                                    .unwrap_or(false)
                                || layer_leds_resp
                                    .as_ref()
                                    .map(|r| r.clicked())
                                    .unwrap_or(false)
                                || encoders_resp.as_ref().map(|r| r.clicked()).unwrap_or(false)
                                || layout_options_resp
                                    .as_ref()
                                    .map(|r| r.clicked())
                                    .unwrap_or(false)
                                || modules_resp.as_ref().map(|r| r.clicked()).unwrap_or(false)
                                || touchpad_resp.as_ref().map(|r| r.clicked()).unwrap_or(false)
                                || bluetooth_resp
                                    .as_ref()
                                    .map(|r| r.clicked())
                                    .unwrap_or(false)
                                || live_features_resp
                                    .as_ref()
                                    .map(|r| r.clicked())
                                    .unwrap_or(false)
                                || magic_resp.as_ref().map(|r| r.clicked()).unwrap_or(false)
                                || input_resp.as_ref().map(|r| r.clicked()).unwrap_or(false)
                                || lock_resp.as_ref().map(|r| r.clicked()).unwrap_or(false)
                                || about_entropy_resp.clicked(),
                        )
                    },
                )
                .inner;
                if settings_clicked {
                    self.close_hover_top_dropdowns(ui.ctx());
                }
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        dropdown_id,
                        !settings_clicked
                            && (settings_tab_hovered
                                || app_hovered
                                || matrix_hovered
                                || rgb_hovered
                                || display_hovered
                                || layer_leds_hovered
                                || encoders_hovered
                                || layout_options_hovered
                                || modules_hovered
                                || touchpad_hovered
                                || bluetooth_hovered
                                || live_features_hovered
                                || magic_hovered
                                || input_hovered
                                || lock_hovered
                                || about_entropy_hovered
                                || pointer_over_bridge),
                    )
                });
            } else {
                ui.ctx().data_mut(|d| d.insert_temp(dropdown_id, false));
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "layout_settings_dropdown_tests.rs"]
mod production_menu_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_vial_worker_keeps_lock_item_visible() {
        assert_eq!(
            vial_lock_menu_state(true, true, false, false, false),
            VialLockMenuState {
                visible: true,
                enabled: false,
            }
        );
    }

    #[test]
    fn idle_vial_worker_enables_lock_item() {
        assert_eq!(
            vial_lock_menu_state(true, true, false, false, true),
            VialLockMenuState {
                visible: true,
                enabled: true,
            }
        );
    }

    #[test]
    fn active_unlock_flow_hides_lock_item() {
        assert!(!vial_lock_menu_state(true, true, true, false, true).visible);
        assert!(!vial_lock_menu_state(true, true, false, true, true).visible);
    }

    #[test]
    fn background_layer_keeps_unlock_available_but_not_unqueued_lock() {
        assert!(vial_lock_control_idle(false, true, false));
        assert!(!vial_lock_control_idle(false, true, true));
    }

    #[test]
    fn known_display_device_keeps_display_menu_visible_during_capability_reload() {
        assert!(display_menu_available(true));
        assert!(!display_menu_available(false));
    }
}
