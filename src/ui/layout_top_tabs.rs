use super::*;

#[cfg(not(target_arch = "wasm32"))]
#[path = "where_used.rs"]
mod where_used;

pub(super) struct LayoutTopTabsState {
    pub(super) lang: crate::i18n::Language,
    pub(super) device_tab_rect: Option<egui::Rect>,
    pub(super) device_tab_hovered: bool,
    pub(super) advanced_tab_rect: Option<egui::Rect>,
    pub(super) advanced_tab_hovered: bool,
    pub(super) settings_tab_rect: Option<egui::Rect>,
    pub(super) settings_tab_hovered: bool,
}

struct LayoutTopTabMetrics {
    font_size: f32,
    gap: f32,
    widths: [f32; 4],
    total_width: f32,
    icons: bool,
    icon_only: bool,
}

fn top_tab_direct_navigation_target(tab: MainMenuTab) -> Option<MainMenuTab> {
    match tab {
        MainMenuTab::Keyboard => Some(MainMenuTab::Keyboard),
        MainMenuTab::Advanced | MainMenuTab::Settings => None,
    }
}

fn layout_top_tab_metrics(
    ui: &egui::Ui,
    labels: [Option<&str>; 4],
    available_width: f32,
) -> LayoutTopTabMetrics {
    const ATTEMPTS: [(f32, f32, f32, f32); 5] = [
        (15.0, 16.0, 34.0, 96.0),
        (15.0, 10.0, 24.0, 0.0),
        (14.0, 8.0, 18.0, 0.0),
        (13.0, 6.0, 14.0, 0.0),
        (12.0, 6.0, 10.0, 0.0),
    ];

    let mut selected = None;
    for (font_size, gap, padding, min_width, icons) in ATTEMPTS
        .into_iter()
        .map(|(f, g, p, m)| (f, g, p, m, true))
        .chain([(12.0, 6.0, 10.0, 0.0, false)])
    {
        let widths = labels.map(|label| {
            label.map_or(0., |text| {
                (top_menu_text_width(ui, text, font_size)
                    + padding
                    + if icons { 19.0 } else { 0.0 })
                .max(min_width)
            })
        });
        let gaps = labels.iter().flatten().count().saturating_sub(1);
        let total_width = widths.iter().sum::<f32>() + gap * gaps as f32;
        selected = Some(LayoutTopTabMetrics {
            font_size,
            gap,
            widths,
            total_width,
            icons,
            icon_only: false,
        });
        if available_width <= 0.0 || total_width <= available_width {
            break;
        }
    }

    let metrics = selected.expect("top tab metrics attempts are non-empty");
    if available_width > 0.0 && metrics.total_width > available_width {
        let count = labels.iter().flatten().count();
        let gap = 2.0;
        let width = ((available_width - gap * count.saturating_sub(1) as f32) / count.max(1) as f32).max(1.0);
        return LayoutTopTabMetrics {
            font_size: 12.0, gap, widths: labels.map(|label| if label.is_some() { width } else { 0.0 }),
            total_width: width * count as f32 + gap * count.saturating_sub(1) as f32,
            icons: true, icon_only: true,
        };
    }
    metrics
}

fn navigation_text(dark: bool, enabled: bool, emphasized: bool) -> Color32 {
    Color32::from_gray(match (dark, enabled, emphasized) {
        (true, false, _) => 102,
        (false, false, _) => 164,
        (true, true, true) => 232,
        (false, true, true) => 45,
        (true, true, false) => 163,
        (false, true, false) => 104,
    })
}

impl EntropyApp {
    pub(super) fn draw_layout_top_tabs(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        viewport: egui::Rect,
        top_base_y: f32,
        suppress_tooltips: bool,
    ) -> LayoutTopTabsState {
        use crate::i18n::Key as TrKey;

        let lang = self.app_settings.language;
        let center_x = viewport.center().x;
        let tabs_y = top_base_y;
        let tab_height = 28.0;
        #[cfg(not(target_arch = "wasm32"))]
        let show_rgb_shortcut = self.keycode_picker.ak820_profile
            && self.layout.is_some()
            && self.rgb_navigation_available(self.layout.as_ref());
        #[cfg(target_arch = "wasm32")]
        let show_rgb_shortcut = false;
        // RGB opens a settings page directly. It does not own another menu.
        let tabs = [
            (
                Some(MainMenuTab::Keyboard),
                crate::i18n::tr(lang, TrKey::MainTabLayout),
                "main_menu.layout_tooltip",
            ),
            (None, match lang {
                crate::i18n::Language::Russian => "Подсветка",
                crate::i18n::Language::English => "Lighting",
            }, ""),
            (
                Some(MainMenuTab::Advanced),
                crate::i18n::tr(lang, TrKey::MainTabAdvanced),
                "main_menu.advanced_tooltip",
            ),
            (
                Some(MainMenuTab::Settings),
                crate::i18n::tr(lang, TrKey::MainTabConfig),
                "main_menu.settings_tooltip",
            ),
        ];
        let tab_labels =
            tabs.map(|(tab, name, _)| (tab.is_some() || show_rgb_shortcut).then_some(name));
        let undo_rect = egui::Rect::from_min_size(
            egui::pos2(viewport.left() + 24.0, tabs_y),
            Vec2::new(28.0, tab_height),
        );
        let redo_rect = egui::Rect::from_min_size(
            egui::pos2(undo_rect.right(), tabs_y),
            Vec2::new(28.0, tab_height),
        );
        let zoom_width = 108.0;
        let zoom_left_top = egui::pos2(viewport.right() - 18.0 - zoom_width, tabs_y);
        let side_gap = 12.0;
        let safe_left = redo_rect.right() + if self.keycode_picker.ak820_profile { 28.0 } else { 0.0 } + side_gap;
        let safe_right = zoom_left_top.x - side_gap;
        let safe_width = (safe_right - safe_left).max(0.0);
        let metrics = layout_top_tab_metrics(ui, tab_labels, safe_width);
        let tab_font_size = metrics.font_size;
        let tab_icons = metrics.icons;
        let icon_only = metrics.icon_only;
        let tab_gap = metrics.gap;
        let tab_widths = metrics.widths;
        let total_w = metrics.total_width;
        let preferred_start_x = center_x - total_w / 2.0;
        let start_x = if safe_width >= total_w {
            preferred_start_x.clamp(safe_left, safe_right - total_w)
        } else if safe_width > 0.0 {
            safe_left
        } else {
            preferred_start_x
        };
        let mut device_tab_rect = None;
        let mut device_tab_hovered = false;
        let mut advanced_tab_rect = None;
        let mut advanced_tab_hovered = false;
        let mut settings_tab_rect = None;
        let mut settings_tab_hovered = false;

        // Utility pages opened from Layout use the shared settings body,
        // but the active menu item must still match their entry point.
        let active_tab = match self.settings_tab {
            #[cfg(not(target_arch = "wasm32"))]
            SettingsTab::Backups | SettingsTab::OfflineProject | SettingsTab::AboutDevice
                if self.main_menu_tab == MainMenuTab::Settings =>
            {
                MainMenuTab::Keyboard
            }
            _ => self.main_menu_tab,
        };
        let rgb_active = show_rgb_shortcut
            && self.main_menu_tab == MainMenuTab::Settings
            && self.settings_tab == SettingsTab::Rgb;
        #[cfg(not(target_arch = "wasm32"))]
        let can_navigate = !self.service_navigation_busy(ctx);
        #[cfg(target_arch = "wasm32")]
        let can_navigate = true;
        let mut tab_x = start_x;
        for (idx, (tab, label, tooltip)) in tabs.into_iter().enumerate() {
            if tab_labels[idx].is_none() {
                continue;
            }
            let slot_rect = egui::Rect::from_min_size(
                egui::pos2(tab_x, tabs_y),
                Vec2::new(tab_widths[idx], tab_height),
            );
            tab_x += tab_widths[idx] + tab_gap;
            let is_active = if rgb_active {
                tab.is_none()
            } else {
                tab == Some(active_tab)
            };
            let enabled = ui.is_enabled()
                && (tab.is_some() || (can_navigate && !egui::Popup::is_any_open(ctx)));
            let resp = ui.allocate_rect(
                slot_rect,
                if enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            // Keep the Layout entry and its keyboard shortcut unchanged.
            // Use the same accent dot as the About device menu item.
            #[cfg(not(target_arch = "wasm32"))]
            let show_update = tab == Some(MainMenuTab::Keyboard)
                && !(self.main_menu_tab == MainMenuTab::Settings
                    && self.settings_tab == SettingsTab::AboutDevice)
                && super::ak820_install::update_available(self);
            #[cfg(target_arch = "wasm32")]
            let show_update = false;
            let hint = if show_update {
                "notifications.firmware_title"
            } else {
                tooltip
            };
            resp.widget_info(|| {
                let name = if show_update {
                    format!("{label} · {}", crate::i18n::tr_catalog(lang, hint))
                } else {
                    label.to_owned()
                };
                egui::WidgetInfo::selected(egui::Role::Button, enabled, is_active, name)
            });
            if !suppress_tooltips && !self.top_dropdown_open(ctx) {
                if icon_only && hint.is_empty() { resp.clone().on_hover_text(label); }
                else if !hint.is_empty() { resp.clone().on_hover_text(crate::i18n::tr_catalog(lang, hint)); }
            }
            match tab {
                Some(MainMenuTab::Keyboard) => {
                    device_tab_rect = Some(slot_rect);
                    device_tab_hovered = resp.hovered();
                }
                Some(MainMenuTab::Advanced) => {
                    advanced_tab_rect = Some(slot_rect);
                    advanced_tab_hovered = resp.hovered();
                }
                Some(MainMenuTab::Settings) => {
                    settings_tab_rect = Some(slot_rect);
                    settings_tab_hovered = resp.hovered();
                }
                None => {}
            }
            if enabled && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if enabled && can_navigate && resp.clicked() {
                if let Some(target) = tab.and_then(top_tab_direct_navigation_target) {
                    #[cfg(not(target_arch = "wasm32"))]
                    super::ak820_status::leave_service_pages(ctx);
                    self.main_menu_tab = target;
                } else if tab.is_none() {
                    self.open_rgb_settings_page(ctx);
                }
            }

            let text_color = navigation_text(
                ui.visuals().dark_mode,
                enabled,
                is_active || resp.hovered() || resp.has_focus(),
            );
            if enabled && resp.has_focus() {
                ui.painter().rect_stroke(
                    slot_rect,
                    6.,
                    egui::Stroke::new(1.5, app_accent()),
                    egui::StrokeKind::Inside,
                );
            }
            let label_width = if icon_only { 0.0 } else { top_menu_text_width(ui, label, tab_font_size) };
            let icon_space = if tab_icons { 19.0 } else { 0.0 };
            let content_left = slot_rect.center().x - (label_width + icon_space) / 2.0;
            if tab_icons {
                let icon = match tab {
                    Some(MainMenuTab::Keyboard) => crate::ui_icons::Icon::Keyboard,
                    Some(MainMenuTab::Advanced) => crate::ui_icons::Icon::SlidersHorizontal,
                    Some(MainMenuTab::Settings) => crate::ui_icons::Icon::Settings,
                    None => crate::ui_icons::Icon::Palette,
                };
                icon.paint(
                    ui,
                    egui::pos2(content_left + 7.0, slot_rect.center().y),
                    14.0,
                    text_color,
                );
            }
            let label_rect = if icon_only { slot_rect } else { ui.painter().text(
                egui::pos2(content_left + icon_space, slot_rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                FontId::proportional(tab_font_size),
                text_color,
            ) };
            if is_active {
                let underline = egui::Rect::from_center_size(
                    slot_rect.center_bottom() - egui::vec2(0., 1.),
                    egui::vec2(label_width + icon_space, 2.),
                );
                ui.painter().rect_filled(underline, 1., app_accent());
            }
            if show_update {
                let x = (label_rect.right() + 8.0).min(slot_rect.right() + tab_gap * 0.5 - 5.0);
                ui.painter()
                    .circle_filled(egui::pos2(x, slot_rect.center().y), 2.5, app_accent());
            }
        }

        if let Some(device_rect) = device_tab_rect {
            self.register_tour_target(TourTarget::DeviceSelector, device_rect);
        }

        self.draw_ui_scale_controls(ui, zoom_left_top);

        #[cfg(not(target_arch = "wasm32"))]
        if self.keycode_picker.ak820_profile && self.main_menu_tab == MainMenuTab::Keyboard && !rgb_active {
            let rect = egui::Rect::from_min_size(egui::pos2(redo_rect.right(), tabs_y), Vec2::new(28.0, tab_height));
            let enabled = can_navigate && ui.is_enabled();
            self.draw_changed_assignments(ui, rect, enabled);
        }


        #[cfg(not(target_arch = "wasm32"))]
        let undo_enabled = !self.undo_stack.is_empty()
            && !self.pending_layout_undo
            && self.pending_middle_click_assignments.is_empty()
            && !self.ak820_persistent_edits_blocked()
            && !self.hid_user_action_busy();
        #[cfg(target_arch = "wasm32")]
        let undo_enabled = !self.undo_stack.is_empty();
        let undo_enabled = undo_enabled && !rgb_active;
        let undo_resp = ui.allocate_rect(undo_rect, Sense::CLICK);
        if undo_enabled && !suppress_tooltips {
            let text = crate::i18n::tr_catalog(lang, "key_picker_text.undo_last_change");
            #[cfg(not(target_arch = "wasm32"))]
            let text = self
                .assignment_preview(false)
                .map_or_else(|| text.to_owned(), |detail| format!("{text}\n{detail}"));
            undo_resp.clone().on_hover_text(text);
        }
        if undo_resp.hovered() && undo_enabled {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // Scope the shortcut to the actual Layout page. Its click and keyboard
        // paths share the same device admission, undo stack and readback.
        #[cfg(not(target_arch = "wasm32"))]
        let shortcut = undo_enabled
            && ui.is_enabled()
            && self.keycode_picker.ak820_profile
            && self.main_menu_tab == MainMenuTab::Keyboard
            && can_navigate
            && self.editing_layer.is_none()
            && !self.modal_or_popup_open(ctx)
            && !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|input| {
                let single = input.events.iter().any(|event| matches!(event,
                    egui::Event::Key { key: egui::Key::Z, pressed: true, repeat: false, modifiers, .. }
                        if modifiers.command && !modifiers.alt && !modifiers.shift));
                single && input.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)
            });
        #[cfg(target_arch = "wasm32")]
        let shortcut = false;
        if undo_enabled && (undo_resp.clicked() || shortcut) {
            self.undo(ctx);
            ctx.request_repaint();
        }
        let undo_color = if !undo_enabled {
            app_top_bar_quiet_text(ui.visuals().dark_mode)
        } else if undo_resp.hovered() {
            app_accent()
        } else {
            ui.visuals().widgets.inactive.fg_stroke.color
        };
        undo_resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                undo_enabled,
                crate::i18n::tr_catalog(lang, "key_picker_text.undo_last_change"),
            )
        });
        crate::ui_icons::Icon::Undo2.paint(ui, undo_rect.center(), 16.0, undo_color);

        #[cfg(not(target_arch = "wasm32"))]
        {
            let redo_enabled = self.assignment_redo_available()
                && !rgb_active
                && ui.is_enabled()
                && self.main_menu_tab == MainMenuTab::Keyboard
                && can_navigate
                && self.editing_layer.is_none()
                && !self.modal_or_popup_open(ctx);
            let response = ui.allocate_rect(redo_rect, Sense::CLICK);
            let title = match lang {
                crate::i18n::Language::Russian => "Повторить назначение (Ctrl/Cmd+Shift+Z)",
                _ => "Redo assignment (Ctrl/Cmd+Shift+Z)",
            };
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, redo_enabled, title));
            if redo_enabled && !suppress_tooltips {
                response.clone().on_hover_text(format!(
                    "{title}\n{}",
                    self.assignment_preview(true).unwrap_or_default()
                ));
            }
            let shortcut = redo_enabled && !ctx.egui_wants_keyboard_input()
                && ctx.input_mut(|input| {
                    let single = input.events.iter().any(|event| matches!(event,
                        egui::Event::Key { key: egui::Key::Z, pressed: true, repeat: false, modifiers, .. }
                            if modifiers.command && !modifiers.alt && modifiers.shift));
                    single && input.consume_key(egui::Modifiers { shift: true, ..egui::Modifiers::COMMAND }, egui::Key::Z)
                });
            if redo_enabled && (response.clicked() || shortcut) {
                self.replay_assignment(ctx, true);
                ctx.request_repaint();
            }
            let color = if !redo_enabled {
                app_top_bar_quiet_text(ui.visuals().dark_mode)
            } else if response.hovered() {
                app_accent()
            } else {
                ui.visuals().widgets.inactive.fg_stroke.color
            };
            crate::ui_icons::Icon::Redo2.paint(ui, redo_rect.center(), 16.0, color);
        }

        let divider_stroke = top_menu_divider_stroke(ui.visuals().dark_mode);
        let divider_top = tabs_y + 4.0;
        let divider_bottom = tabs_y + tab_height - 4.0;
        let mut divider_x = start_x;
        for width in tab_widths[..3].iter().filter(|&&w| w > 0.) {
            divider_x += *width;
            let x = divider_x + tab_gap / 2.0;
            ui.painter().line_segment(
                [egui::pos2(x, divider_top), egui::pos2(x, divider_bottom)],
                divider_stroke,
            );
            divider_x += tab_gap;
        }

        LayoutTopTabsState {
            lang,
            device_tab_rect,
            device_tab_hovered,
            advanced_tab_rect,
            advanced_tab_hovered,
            settings_tab_rect,
            settings_tab_hovered,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_navigation_labels_remain_legible_in_both_themes() {
        for (dark, background) in [(false, 247), (true, 31)] {
            let bg = egui::Rgba::from(Color32::from_gray(background)).r();
            for active in [false, true] {
                let fg = egui::Rgba::from(navigation_text(dark, true, active)).r();
                assert!((fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.5);
            }
        }
    }

    #[test]
    fn four_navigation_tabs_fit_compact_header() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            for labels in [
                ["Layout", "Lighting", "Advanced", "Config"],
                ["Раскладка", "Подсветка", "Дополнительно", "Настройки"],
            ] {
                // 800 px viewport, allowing 150 px for undo and 138 px for zoom.
                let metrics = layout_top_tab_metrics(ui, labels.map(Some), 512.0);
                assert_eq!(metrics.widths.len(), 4);
                assert!(metrics.total_width <= 512.0);
            }
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn navigation_fits_small_logical_viewports_in_both_languages() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            for width in [400.0_f32, 533.0, 640.0, 800.0, 1200.0] {
                // Undo, redo, changed assignments, zoom and their gaps.
                let available = width - 24.0 - 84.0 - 12.0 - 108.0 - 18.0 - 12.0;
                for labels in [
                    ["Layout", "Lighting", "Advanced", "Config"],
                    ["Раскладка", "Подсветка", "Дополнительно", "Настройки"],
                ] {
                    let metrics = layout_top_tab_metrics(ui, labels.map(Some), available);
                    assert!(metrics.total_width <= available + 0.01);
                    assert!(metrics.widths.iter().all(|width| *width > 0.0));
                }
            }
        }).drop_without_applying_deltas();
    }

    #[test]
    fn dropdown_tabs_do_not_navigate_until_an_item_is_selected() {
        assert!(matches!(
            top_tab_direct_navigation_target(MainMenuTab::Keyboard),
            Some(MainMenuTab::Keyboard)
        ));
        assert!(top_tab_direct_navigation_target(MainMenuTab::Advanced).is_none());
        assert!(top_tab_direct_navigation_target(MainMenuTab::Settings).is_none());
    }
}
