use super::*;

/// The cap in the transport is 160. Expand that range only on screen. Even
/// an unlit key has a visible outline, so it remains easy to find and paint.
fn preview_color(rgb: [u8; 3]) -> Color32 {
    let [r, g, b] = rgb.map(|channel| {
        let c = u16::from(channel.min(crate::ak820_rgb::RGB_MAX_BRIGHTNESS));
        (17 + c * 238 / u16::from(crate::ak820_rgb::RGB_MAX_BRIGHTNESS)) as u8
    });
    Color32::from_rgb(r, g, b)
}

fn ink(color: Color32) -> Color32 {
    let linear = egui::Rgba::from(color);
    let y = 0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b();
    if y > 0.179 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

fn legend(kc: u16, label: &str) -> &str {
    match kc {
        0x28 => "Enter",
        0x2a => "←",
        0x39 => "Caps",
        0x4c => "Del",
        0x4b => "PgUp",
        0x4e => "PgDn",
        0xe3 | 0xe7 => "Win",
        _ if label.starts_with("MO(") => "Fn",
        _ => label.lines().next_back().unwrap_or(label).trim(),
    }
}

impl EntropyApp {
    /// This is always the board's physical layout. The LEDs are not
    /// rearranged when a layer or a key assignment changes.
    pub(in crate::app) fn ak820_paint_keyboard(
        &self,
        ui: &mut egui::Ui,
        id: egui::Id,
        preview: Option<crate::ak820_rgb_scheduler::Frame>,
        selected: Option<&[usize]>,
    ) -> Option<usize> {
        let height = (ui.ctx().content_rect().height() - 439.).clamp(164., 274.);
        self.ak820_paint_keyboard_sized(ui, id, preview, selected, height, 0)
    }

    pub(super) fn ak820_paint_keyboard_sized(
        &self,
        ui: &mut egui::Ui,
        id: egui::Id,
        preview: Option<crate::ak820_rgb_scheduler::Frame>,
        selected: Option<&[usize]>,
        height: f32,
        preview_layers: u8,
    ) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let keycodes = base_keycodes();
        let mut min = egui::pos2(f32::INFINITY, f32::INFINITY);
        let mut max = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for k in &layout.keys {
            min.x = min.x.min(k.x);
            min.y = min.y.min(k.y);
            max.x = max.x.max(k.x + k.w);
            max.y = max.y.max(k.y + k.h);
        }
        let span = max - min;
        if span.x <= 0. || span.y <= 0. {
            return None;
        }
        let unit = ((ui.available_width() - 2.) / span.x)
            .min(height / span.y)
            .max(4.);
        let (response, painter) = ui.allocate_painter(
            Vec2::new(ui.available_width(), span.y * unit + 4.),
            Sense::hover(),
        );
        let origin = response.rect.center() - (span * 0.5 + min.to_vec2()) * unit;
        let mut clicked = None;
        for (index, key) in layout.keys.iter().enumerate() {
            let center = origin + egui::vec2(key.x + key.w * 0.5, key.y + key.h * 0.5) * unit;
            let size = egui::vec2(key.w, key.h) * unit;
            let rect =
                egui::Rect::from_center_size(center, size).shrink((unit * 0.055).clamp(1.3, 2.3));
            let Some(slot) = slot_for_matrix(key.row, key.col) else {
                // The encoder has a press action but no LED.
                if (key.row, key.col) == (13, 0) {
                    let radius = rect.width().min(rect.height()) * 0.49;
                    let visual = ui.visuals();
                    painter.circle(
                        center,
                        radius,
                        visual.faint_bg_color,
                        Stroke::new(1.5, visual.weak_text_color()),
                    );
                    painter.circle_stroke(
                        center,
                        radius * 0.8,
                        visual.widgets.noninteractive.bg_stroke,
                    );
                    painter.line_segment(
                        [
                            center - egui::vec2(0., radius * 0.44),
                            center - egui::vec2(0., radius * 0.82),
                        ],
                        Stroke::new(2., visual.text_color()),
                    );
                }
                continue;
            };
            let fill = preview
                .map(|f| preview_color(f[slot]))
                .unwrap_or(Color32::from_gray(49));
            let fg = ink(fill);
            let interactive = selected.is_some();
            let marked = selected.is_some_and(|s| s.contains(&slot));
            let resp = ui.interact(
                rect,
                id.with((key.row, key.col)),
                if interactive {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let hovered = interactive && (resp.hovered() || resp.has_focus());
            let radius = (unit * 0.13).round() as u8;
            painter.rect_filled(
                rect.translate(egui::vec2(0., 1.)),
                radius,
                Color32::from_black_alpha(85),
            );
            painter.rect(
                rect,
                radius,
                fill,
                Stroke::new(1., Color32::from_white_alpha(32)),
                egui::StrokeKind::Inside,
            );
            if marked || hovered {
                let edge = if marked {
                    crate::ui_style::accent()
                } else {
                    ui.visuals().text_color()
                };
                painter.rect_stroke(
                    rect.expand(1.2),
                    radius + 1,
                    Stroke::new(2., edge),
                    egui::StrokeKind::Inside,
                );
                painter.rect_stroke(
                    rect.shrink(1.),
                    radius.saturating_sub(1),
                    Stroke::new(1.3, fg),
                    egui::StrokeKind::Inside,
                );
            }
            let matrix = usize::from(key.row) * 8 + usize::from(key.col);
            let kc = keycodes.get(matrix).copied().unwrap_or(0);
            let full = crate::keycode::keycode_label_with_names_and_layout(
                kc,
                &[],
                &[],
                self.app_settings.key_legend_layout,
            );
            let text = legend(kc, &full);
            let mut font = egui::FontId::proportional((unit * 0.33).clamp(9., 14.));
            let text_width = ui
                .painter()
                .layout_no_wrap(text.to_owned(), font.clone(), fg)
                .size()
                .x;
            if text_width > rect.width() - 5. {
                font.size *= ((rect.width() - 5.) / text_width).clamp(0.55, 1.);
            }
            painter.text(center, egui::Align2::CENTER_CENTER, text, font, fg);
            if resp.clicked() {
                clicked = Some(slot);
            }
            if interactive {
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), marked, &full)
                });
                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_ui(|ui| {
                        ui.label(full);
                        if preview_layers != 0 && preview.is_some() {
                            if let Some((source, code)) =
                                layer_preview::action_at(layout, 1 | preview_layers, index)
                            {
                                let ru =
                                    self.app_settings.language == crate::i18n::Language::Russian;
                                let binding = crate::keyboard::KeyBinding::Vial(code);
                                let action = self.layout_binding_hover_text(
                                    binding,
                                    &layout.custom_keycodes,
                                    false,
                                    true,
                                );
                                ui.label(if ru {
                                    format!("Слой {source} · {action}")
                                } else {
                                    format!("Layer {source} · {action}")
                                });
                            }
                        }
                    });
            }
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_normalizes_the_cap_without_changing_transport_colors() {
        assert_eq!(preview_color([160; 3]), Color32::WHITE);
        assert_eq!(ink(preview_color([0, 160, 40])), Color32::BLACK);
        assert_eq!(ink(preview_color([0, 30, 160])), Color32::WHITE);
        assert_eq!(legend(0x4e, "Page\nDown"), "PgDn");
        assert_eq!(legend(0, "%\n5"), "5");
        assert_eq!(legend(0, "MO(1)"), "Fn");
    }
}
