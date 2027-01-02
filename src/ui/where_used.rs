use super::*;
use crate::keyboard::KeyBinding;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WhereUsedTarget {
    Position(usize, usize, bool),
    Combo(usize),
    Dance(usize),
    Override(usize),
    Macro(usize),
}

// Only exact stored bindings count here. Labels can collide, and transparent or
// empty slots are not meaningful action references.
fn where_used_equal(a: KeyBinding, b: KeyBinding) -> bool {
    !a.is_no() && !a.is_transparent() && a == b
}

impl EntropyApp {
    /// The search field is centered. Use the clear space on either side of
    /// that field and the capture button, without covering the tabs below.
    pub(in crate::app) fn draw_assignment_context(
        &mut self,
        ctx: &egui::Context,
        cover: egui::Rect,
    ) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        let (layer, index, encoder) = if let Some((l, i)) = self.selected_key {
            (l, i, false)
        } else if let Some((l, i)) = self.selected_encoder {
            (l, i, true)
        } else {
            return;
        };
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let compact = crate::ui_style::ResponsiveViewport::from_ctx(ctx).compact();
        let width = if compact {
            (cover.width() - 8.0).max(0.0)
        } else {
            (cover.width() / 2.0 - 188.0).min(334.0)
        };
        if width < 60.0 {
            return;
        }
        let pos = cover.left_top() + egui::vec2(4.0, -2.0);
        let current = self.ak820_assignment_caption(layout, layer, index, encoder, true);
        let direction = if !encoder {
            ""
        } else if layout.encoders.get(index).is_some_and(|e| e.direction == 0) {
            if ru {
                "Влево · "
            } else {
                "CCW · "
            }
        } else if ru {
            "Вправо · "
        } else {
            "CW · "
        };
        let name = self.ak820_layer_caption(layer);
        let heading = format!("{name}  ›  {direction}{current}");
        let baseline = self
            .selected_assignment_baseline()
            .map(|(_, _, _, before)| self.ak820_binding_caption(layout, before));
        if !compact && width >= 148.0 {
            let origin = egui::pos2(cover.right() - width - 4.0, pos.y);
            egui::Area::new(egui::Id::unique("ak820_assignment_by_layer"))
                .order(egui::Order::Foreground)
                .fixed_pos(origin)
                .movable(false)
                .show(ctx, |ui| {
                    ui.set_min_size(egui::vec2(width, 54.0));
                    let cell = width / 3.0;
                    let dark = ui.visuals().dark_mode;
                    for l in 0..6 {
                        let top = origin + egui::vec2((l % 3) as f32 * cell, (l / 3) as f32 * 27.0);
                        let rect = egui::Rect::from_min_size(top, egui::vec2(cell - 3.0, 24.0));
                        ui.painter().rect_filled(
                            rect,
                            5.0,
                            if l == layer {
                                crate::ui_style::selected_fill_for_accent(dark, app_accent())
                            } else {
                                ui.visuals().faint_bg_color
                            },
                        );
                        let value = self.ak820_assignment_caption(layout, l, index, encoder, true);
                        let label = egui::RichText::new(format!("{l} · {value}"))
                            .size(if cell < 68.0 { 10.5 } else { 12.0 });
                        let resp = ui.put(
                            rect.shrink2(egui::vec2(3.0, 0.0)),
                            egui::Label::new(label).selectable(false).truncate(),
                        );
                        resp.on_hover_ui(|ui| {
                            ui.strong(self.ak820_layer_caption(l));
                            ui.label(
                                self.ak820_assignment_caption(layout, l, index, encoder, false),
                            );
                        });
                    }
                });
        }
        let available = baseline.is_some()
            && !self.pending_layout_undo
            && self.pending_middle_click_assignments.is_empty()
            && !self.hid_user_action_busy()
            && !self.vial_hid_background_layer_active()
            && !self.ak820_persistent_edits_blocked();
        egui::Area::new(egui::Id::unique("ak820_assignment_picker_tools"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .movable(false)
            .show(ctx, |ui| {
                ui.set_min_size(egui::vec2(width, if compact { 28.0 } else { 54.0 }));
                let label = egui::Label::new(egui::RichText::new(&heading).strong().size(13.0))
                    .selectable(false)
                    .truncate();
                ui.put(
                    egui::Rect::from_min_size(pos, egui::vec2(if compact { (width - 72.0).max(0.0) } else { width }, 23.0)),
                    label,
                )
                .on_hover_text(heading);
                let mut start = if compact {
                    pos + egui::vec2((width - 64.0).max(0.0), 0.0)
                } else {
                    pos + egui::vec2(0.0, 25.0)
                };
                if let Some(initial) = baseline {
                    let title = if ru {
                        format!("Восстановить назначение в начале сеанса · {initial}")
                    } else {
                        format!("Restore assignment from start of session · {initial}")
                    };
                    let rect = egui::Rect::from_min_size(start, egui::vec2(28.0, 28.0));
                    let response = ui.allocate_rect(
                        rect,
                        if available {
                            Sense::CLICK
                        } else {
                            Sense::hover()
                        },
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, available, &title)
                    });
                    response.clone().on_hover_text(title);
                    let color = if !available {
                        app_top_bar_quiet_text(ui.visuals().dark_mode)
                    } else if response.hovered() || response.has_focus() {
                        app_accent()
                    } else {
                        ui.visuals().widgets.inactive.fg_stroke.color
                    };
                    crate::ui_icons::Icon::RotateCcw.paint(ui, rect.center(), 16.0, color);
                    if available && response.clicked() {
                        self.restore_selected_assignment(ctx);
                        return;
                    }
                    start.x += 32.0;
                }
                let rect =
                    egui::Rect::from_min_size(start, egui::vec2(pos.x + width - start.x, 28.0));
                self.draw_where_used(ui, rect, true);
            });
    }

    /// The switch position is fixed even if the user reassigns the base layer.
    pub(in crate::app) fn ak820_position_label(
        &self,
        layout: &crate::keyboard::KeyboardLayout,
        index: usize,
        encoder: bool,
    ) -> String {
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        if encoder {
            let ccw = layout.encoders.get(index).is_some_and(|e| e.direction == 0);
            return match (ru, ccw) {
                (true, true) => "Ручка влево",
                (true, false) => "Ручка вправо",
                (false, true) => "Knob CCW",
                (false, false) => "Knob CW",
            }
            .to_owned();
        }
        let code = layout
            .keys
            .get(index)
            .filter(|key| key.col < 8 && key.row < 16)
            .and_then(|key| {
                crate::ak820_rgb_apps::base_keycodes()
                    .get(usize::from(key.row) * 8 + usize::from(key.col))
            });
        if let Some(&v) = code.filter(|&&v| v > 1) {
            self.ak820_binding_caption(layout, v.into())
        } else if ru {
            format!("Клавиша {}", index + 1)
        } else {
            format!("Key {}", index + 1)
        }
    }

    pub(super) fn draw_changed_assignments(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        enabled: bool,
    ) {
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let title = if ru {
            "Изменённые назначения"
        } else {
            "Changed assignments"
        };
        let response = ui.allocate_rect(
            rect,
            if enabled {
                Sense::CLICK
            } else {
                Sense::hover()
            },
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, title));
        response.clone().on_hover_text(title);
        let color = if enabled && response.hovered() {
            app_accent()
        } else {
            ui.visuals().widgets.inactive.fg_stroke.color
        };
        crate::ui_icons::Icon::ScrollText.paint(ui, rect.center(), 16.0, color);
        let id = ui.make_persistent_id("ak820_changed_assignments");
        if enabled && response.clicked() {
            egui::Popup::toggle_id(ui.ctx(), id);
        }
        if !enabled {
            egui::Popup::close_id(ui.ctx(), id);
            return;
        }
        if !egui::Popup::is_id_open(ui.ctx(), id) {
            return;
        }
        let changes = self.changed_assignments();
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        let mut destination = None;
        crate::ui_style::popup_below_widget(
            ui,
            id,
            &response,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(260.0_f32.min((ui.ctx().content_rect().width() - 32.0).max(1.0)));
                ui.strong(format!("{title} · {}", changes.len()));
                if changes.is_empty() {
                    ui.label(if ru {
                        "Изменений нет"
                    } else {
                        "No changes"
                    });
                }
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 100.0).clamp(40.0, 280.0))
                    .show(ui, |ui| {
                        for &(layer, index, encoder, before, after) in &changes {
                            let position = self.ak820_position_label(layout, index, encoder);
                            let before = self.ak820_binding_caption(layout, before);
                            let after = self.ak820_binding_caption(layout, after);
                            let layer_name = self.ak820_layer_caption(layer);
                            let label = if position == before {
                                format!("{layer_name} · {before} → {after}")
                            } else {
                                format!("{layer_name} · {position} · {before} → {after}")
                            };
                            if ui.button(label).clicked() {
                                destination = Some((layer, index, encoder));
                            }
                        }
                    });
            },
        );
        if let Some((layer, index, encoder)) = destination {
            egui::Popup::close_id(ui.ctx(), id);
            self.keycode_picker.reset_picker_session();
            self.selected_key = None;
            self.selected_encoder = None;
            self.selected_layer = layer;
            self.open_picker_for_target((!encoder).then_some(index), encoder.then_some(index));
        }
    }

    pub(crate) fn draw_where_used(&mut self, ui: &mut egui::Ui, rect: egui::Rect, enabled: bool) {
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let title = if ru {
            "Где используется"
        } else {
            "Where used"
        };
        let response = ui.allocate_rect(
            rect,
            if enabled {
                Sense::CLICK
            } else {
                Sense::hover()
            },
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, title));
        if enabled {
            response.clone().on_hover_text(title);
        }
        let color = if !enabled {
            app_top_bar_quiet_text(ui.visuals().dark_mode)
        } else if response.hovered() {
            app_accent()
        } else {
            ui.visuals().widgets.inactive.fg_stroke.color
        };
        let center = egui::pos2(rect.left() + 14.0, rect.center().y);
        crate::ui_icons::Icon::Search.paint(ui, center, 16.0, color);
        if rect.width() >= if ru { 131.0 } else { 97.0 } {
            ui.painter().text(
                center + egui::vec2(14.0, 0.0),
                egui::Align2::LEFT_CENTER,
                title,
                egui::FontId::proportional(12.0),
                color,
            );
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                6.0,
                Stroke::new(
                    1.5,
                    crate::ui_style::focus_color_for_accent(ui.visuals().dark_mode, app_accent()),
                ),
                egui::StrokeKind::Inside,
            );
        }
        let id = ui.make_persistent_id("ak820_where_used");
        if enabled && response.clicked() {
            egui::Popup::toggle_id(ui.ctx(), id);
        }
        if !enabled {
            egui::Popup::close_id(ui.ctx(), id);
            return;
        }
        if !egui::Popup::is_id_open(ui.ctx(), id) {
            return;
        }
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        let (layer, index, encoder) = if let Some((l, i)) = self.selected_key {
            (l, i, false)
        } else if let Some((l, i)) = self.selected_encoder {
            (l, i, true)
        } else {
            return;
        };
        let binding = if encoder {
            layout.get_encoder_binding(layer, index)
        } else {
            layout.get_key_binding(layer, index)
        };
        let mut positions: Vec<(String, WhereUsedTarget)> = Vec::new();
        let mut matches: Vec<(String, WhereUsedTarget)> = Vec::new();
        let mut editors: Vec<(String, WhereUsedTarget)> = Vec::new();
        let mut incomplete = false;
        for l in 0..6 {
            if !self.ak820_demo
                && (self.deferred_device_load.import_layer_unconfirmed(l)
                    || !self.deferred_device_load.layer_status(l).ready())
            {
                incomplete = true;
                continue;
            }
            let layer_name = self.ak820_layer_caption(l);
            let text = self.ak820_assignment_caption(layout, l, index, encoder, false);
            positions.push((
                format!("{layer_name} · {text}"),
                WhereUsedTarget::Position(l, index, encoder),
            ));
            if let Some(keys) = layout.layers.get(l) {
                for (i, &value) in keys.iter().enumerate() {
                    if (!encoder && i == index) || !where_used_equal(binding, value) {
                        continue;
                    }
                    let pos = self.ak820_position_label(layout, i, false);
                    matches.push((
                        format!("{layer_name} · {pos}"),
                        WhereUsedTarget::Position(l, i, false),
                    ));
                }
            }
            if let Some(encoders) = layout.encoder_layers.get(l) {
                for (i, &value) in encoders.iter().enumerate() {
                    if (encoder && i == index)
                        || !where_used_equal(binding, KeyBinding::Vial(value))
                    {
                        continue;
                    }
                    let pos = self.ak820_position_label(layout, i, true);
                    matches.push((
                        format!("{layer_name} · {pos}"),
                        WhereUsedTarget::Position(l, i, true),
                    ));
                }
            }
        }
        let sections = [
            DeferredLoadSection::Combos,
            DeferredLoadSection::TapDance,
            DeferredLoadSection::KeyOverrides,
            DeferredLoadSection::Macros,
        ];
        let ready = sections.map(|s| {
            self.ak820_demo
                || (!self.deferred_device_load.import_section_unconfirmed(s)
                    && self.deferred_device_load.section_status(s).ready())
        });
        incomplete |= ready.iter().any(|r| !r);
        if let KeyBinding::Vial(code) = binding {
            if ready[3] && (0x7700..=0x77ff).contains(&code) {
                let slot = (code - 0x7700) as usize;
                if slot < self.keycode_picker.macro_actions.len() {
                    editors.push((
                        format!(
                            "{} {}",
                            if ru {
                                "Открыть макрос"
                            } else {
                                "Open macro"
                            },
                            slot + 1
                        ),
                        WhereUsedTarget::Macro(slot),
                    ));
                }
            }
            if ready[1] && (0x5700..=0x57ff).contains(&code) {
                let slot = (code - 0x5700) as usize;
                if slot < self.keycode_picker.tap_dance_entries.len() {
                    editors.push((
                        format!(
                            "{} Tap Dance {}",
                            if ru { "Открыть" } else { "Open" },
                            slot + 1
                        ),
                        WhereUsedTarget::Dance(slot),
                    ));
                }
            }
        }
        if ready[0] {
            for (i, e) in self.combo_entries.iter().enumerate() {
                if e.trigger_bindings().any(|x| where_used_equal(binding, x)) {
                    editors.push((
                        format!("Combo {} · {}", i + 1, if ru { "вход" } else { "input" }),
                        WhereUsedTarget::Combo(i),
                    ));
                }
                if where_used_equal(binding, e.output) {
                    editors.push((
                        format!("Combo {} · {}", i + 1, if ru { "выход" } else { "output" }),
                        WhereUsedTarget::Combo(i),
                    ));
                }
            }
        }
        if ready[1] {
            for (i, e) in self.keycode_picker.tap_dance_entries.iter().enumerate() {
                for (name, value) in [
                    (if ru { "нажатие" } else { "tap" }, e.on_tap),
                    (if ru { "удержание" } else { "hold" }, e.on_hold),
                    (
                        if ru {
                            "двойное нажатие"
                        } else {
                            "double tap"
                        },
                        e.on_double_tap,
                    ),
                    (
                        if ru {
                            "нажатие и удержание"
                        } else {
                            "tap-hold"
                        },
                        e.on_tap_hold,
                    ),
                ] {
                    if where_used_equal(binding, value) {
                        editors.push((
                            format!("Tap Dance {} · {name}", i + 1),
                            WhereUsedTarget::Dance(i),
                        ));
                    }
                }
            }
        }
        if ready[2] {
            for (i, e) in self.key_override_entries.iter().enumerate() {
                for (name, value) in [
                    (if ru { "условие" } else { "trigger" }, e.trigger),
                    (if ru { "замена" } else { "replacement" }, e.replacement),
                ] {
                    if where_used_equal(binding, value) {
                        editors.push((
                            format!("Key Override {} · {name}", i + 1),
                            WhereUsedTarget::Override(i),
                        ));
                    }
                }
            }
        }
        if ready[3] {
            if let KeyBinding::Vial(code) = binding {
                if code > 1 {
                    for (i, actions) in self.keycode_picker.macro_actions.iter().enumerate() {
                        if actions.iter().any(|a| matches!(a, crate::keycode_picker::MacroAction::Tap(k) | crate::keycode_picker::MacroAction::Down(k) | crate::keycode_picker::MacroAction::Up(k) if *k == code)) {
                editors.push((format!("{} {}", if ru { "Макрос" } else { "Macro" }, i + 1), WhereUsedTarget::Macro(i)));
            }
                    }
                }
            }
        }
        // A direct editor link and a reference in that same editor lead to the
        // same place; keep the descriptive reference when both exist.
        let references = editors.clone();
        editors.retain(|(label, target)| {
            !(label.starts_with("Open ") || label.starts_with("Открыть "))
                || references
                    .iter()
                    .filter(|(_, other)| other == target)
                    .count()
                    == 1
        });
        let mut destination = None;
        crate::ui_style::popup_below_widget(
            ui,
            id,
            &response,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(260.0_f32.min((ui.ctx().content_rect().width() - 32.0).max(1.0)));
                ui.strong(title);
                if incomplete {
                    ui.label(if ru {
                        "Не все данные прочитаны"
                    } else {
                        "Some data has not been read"
                    });
                }
                if positions.is_empty() && matches.is_empty() && editors.is_empty() {
                    ui.label(if ru {
                        "Совпадений нет среди прочитанных данных"
                    } else {
                        "No matches in loaded data"
                    });
                }
                egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 100.0).clamp(40.0, 280.0))
                    .show(ui, |ui| {
                        for (heading, rows) in [
                            (
                                if ru {
                                    "Эта позиция на всех слоях"
                                } else {
                                    "This position on all layers"
                                },
                                &positions,
                            ),
                            (
                                if ru {
                                    "То же действие"
                                } else {
                                    "Same action"
                                },
                                &matches,
                            ),
                            (
                                if ru {
                                    "Другие редакторы"
                                } else {
                                    "Other editors"
                                },
                                &editors,
                            ),
                        ] {
                            if !rows.is_empty() {
                                ui.strong(format!("{heading} · {}", rows.len()));
                                for (label, target) in rows {
                                    if ui.button(label).clicked() {
                                        destination = Some(*target);
                                    }
                                }
                            }
                        }
                    });
            },
        );
        if let Some(target) = destination {
            egui::Popup::close_id(ui.ctx(), id);
            self.navigate_where_used(target);
        }
    }
    fn navigate_where_used(&mut self, target: WhereUsedTarget) {
        self.keycode_picker.reset_picker_session();
        self.selected_key = None;
        self.selected_encoder = None;
        match target {
            WhereUsedTarget::Position(l, i, e) => {
                self.selected_layer = l;
                self.open_picker_for_target((!e).then_some(i), e.then_some(i));
            }
            WhereUsedTarget::Combo(i) => {
                self.selected_combo = i;
                self.combo_visible_count = self.combo_visible_count.max(1);
                self.settings_tab = SettingsTab::Combo;
                self.main_menu_tab = MainMenuTab::Advanced;
            }
            WhereUsedTarget::Dance(i) => {
                self.keycode_picker.tap_dance_editor_open = Some(i as u8);
                self.open_tap_dance_settings_page();
            }
            WhereUsedTarget::Override(i) => {
                self.selected_key_override = i;
                self.settings_tab = SettingsTab::KeyOverrides;
                self.main_menu_tab = MainMenuTab::Advanced;
            }
            WhereUsedTarget::Macro(i) => {
                self.keycode_picker.macro_inline_selected = Some(i as u8);
                self.open_macro_settings_page();
            }
        }
    }
}

#[cfg(test)]
mod where_used_tests {
    use super::*;
    #[test]
    fn editor_destinations_select_the_requested_slot() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
        app.navigate_where_used(WhereUsedTarget::Combo(1));
        assert_eq!(app.selected_combo, 1);
        assert!(matches!(app.settings_tab, SettingsTab::Combo));
        app.navigate_where_used(WhereUsedTarget::Override(1));
        assert_eq!(app.selected_key_override, 1);
        assert!(matches!(app.settings_tab, SettingsTab::KeyOverrides));
        app.keycode_picker.macro_count = 3;
        app.navigate_where_used(WhereUsedTarget::Macro(2));
        assert_eq!(app.keycode_picker.macro_inline_selected, Some(2));
        assert!(matches!(app.settings_tab, SettingsTab::Macros));
        if app.keycode_picker.tap_dance_entries.len() > 1 {
            app.navigate_where_used(WhereUsedTarget::Dance(1));
            assert_eq!(app.keycode_picker.tap_dance_editor_open, Some(1));
            assert!(matches!(app.settings_tab, SettingsTab::TapDance));
        }
        app.navigate_where_used(WhereUsedTarget::Position(1, 0, true));
        assert_eq!(app.selected_layer, 1);
        assert_eq!(app.selected_encoder, Some((1, 0)));
    }

    #[test]
    fn matching_uses_identity_and_excludes_empty_and_transparent() {
        assert!(where_used_equal(4u16.into(), 4u16.into()));
        assert!(!where_used_equal(4u16.into(), 5u16.into()));
        assert!(!where_used_equal(0u16.into(), 0u16.into()));
        assert!(!where_used_equal(1u16.into(), 1u16.into()));
        assert!(!where_used_equal(4u16.into(), 0x104u16.into()));
    }
}
