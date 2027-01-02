use super::*;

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
    for (font_size, gap, padding, min_width) in ATTEMPTS {
        let widths = labels.map(|label| {
            label.map_or(0., |text| {
                (top_menu_text_width(ui, text, font_size) + padding).max(min_width)
            })
        });
        let gaps = labels.iter().flatten().count().saturating_sub(1);
        let total_width = widths.iter().sum::<f32>() + gap * gaps as f32;
        selected = Some(LayoutTopTabMetrics {
            font_size,
            gap,
            widths,
            total_width,
        });
        if available_width <= 0.0 || total_width <= available_width {
            break;
        }
    }

    selected.expect("top tab metrics attempts are non-empty")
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
            (None, crate::i18n::tr(lang, TrKey::RgbTitle), ""),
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
        let undo_label = crate::i18n::tr_catalog(lang, "alt_repeat_editor.undo_curved");
        let undo_font = FontId::proportional(14.0);
        let undo_text_w = ui.fonts_mut(|f| {
            f.layout_no_wrap(
                undo_label.to_owned(),
                undo_font.clone(),
                ui.visuals().widgets.inactive.fg_stroke.color,
            )
            .size()
            .x
        });
        let undo_rect = egui::Rect::from_min_size(
            egui::pos2(viewport.left() + 24.0, tabs_y),
            Vec2::new(undo_text_w + 12.0, tab_height),
        );
        let zoom_width = 108.0;
        let zoom_left_top = egui::pos2(viewport.right() - 18.0 - zoom_width, tabs_y);
        let side_gap = 12.0;
        let safe_left = undo_rect.right() + side_gap;
        let safe_right = zoom_left_top.x - side_gap;
        let safe_width = (safe_right - safe_left).max(0.0);
        let metrics = layout_top_tab_metrics(ui, tab_labels, safe_width);
        let tab_font_size = metrics.font_size;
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
            if !hint.is_empty() && !suppress_tooltips && !self.top_dropdown_open(ctx) {
                resp.clone()
                    .on_hover_text(crate::i18n::tr_catalog(lang, hint));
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

            let text_color = if is_active {
                ui.visuals().widgets.inactive.fg_stroke.color
            } else if resp.hovered() && enabled {
                if ui.visuals().dark_mode {
                    Color32::from_gray(135)
                } else {
                    Color32::from_gray(120)
                }
            } else if ui.visuals().dark_mode {
                Color32::from_gray(90)
            } else {
                Color32::from_gray(150)
            };
            let label_rect = ui.painter().text(
                slot_rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional(tab_font_size),
                text_color,
            );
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
        let undo_enabled = !self.undo_stack.is_empty()
            && !self.pending_layout_undo
            && !self.hid_user_action_busy();
        #[cfg(target_arch = "wasm32")]
        let undo_enabled = !self.undo_stack.is_empty();
        let undo_enabled = undo_enabled && !rgb_active;
        let undo_resp = ui.allocate_rect(undo_rect, Sense::CLICK);
        if undo_enabled && !suppress_tooltips {
            undo_resp.clone().on_hover_text(crate::i18n::tr_catalog(
                lang,
                "key_picker_text.undo_last_change",
            ));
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
        let undo_text_pos = egui::pos2(undo_rect.left() + 6.0, undo_rect.center().y);
        ui.painter().text(
            undo_text_pos,
            egui::Align2::LEFT_CENTER,
            undo_label,
            undo_font,
            undo_color,
        );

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
    fn four_navigation_tabs_fit_compact_header() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            for labels in [
                ["Layout", "RGB", "Advanced", "Config"],
                ["Раскладка", "RGB", "Дополнительно", "Настройки"],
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
    fn dropdown_tabs_do_not_navigate_until_an_item_is_selected() {
        assert!(matches!(
            top_tab_direct_navigation_target(MainMenuTab::Keyboard),
            Some(MainMenuTab::Keyboard)
        ));
        assert!(top_tab_direct_navigation_target(MainMenuTab::Advanced).is_none());
        assert!(top_tab_direct_navigation_target(MainMenuTab::Settings).is_none());
    }
}
