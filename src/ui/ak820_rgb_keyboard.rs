use super::*;
use crate::ui_style::contrast_ink as ink;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum MembershipMode {
    #[default]
    Select,
    Add,
    Remove,
}

#[derive(Clone)]
pub(super) struct BoardGesture {
    start: egui::Pos2,
    last: egui::Pos2,
    touched: [bool; LED_COUNT],
    mode: MembershipMode,
    layer: Option<usize>,
}

fn edit_membership(layer: &mut Layer, slot: usize, add: bool) -> bool {
    if slot >= LED_COUNT {
        return false;
    }
    let present = layer.mask.contains(&slot);
    if add && !present {
        layer.mask.push(slot);
        layer.mask.sort_unstable();
        true
    } else if !add && present {
        layer.mask.retain(|&key| key != slot);
        true
    } else {
        false
    }
}

/// Keep the actual press and all bends, even if press, movement and release
/// arrived in one UI frame. Motion after release belongs to the next gesture.
fn stroke_path(events: &[egui::Event], previous: Option<egui::Pos2>) -> (bool, Vec<egui::Pos2>) {
    let mut pressed = false;
    let mut points = Vec::new();
    if let Some(last) = previous {
        points.push(last);
    }
    for event in events {
        match *event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: down,
                ..
            } => {
                if down {
                    points.clear();
                    pressed = true;
                } else if points.is_empty() {
                    continue;
                }
                points.push(pos);
                if !down {
                    break;
                }
            }
            egui::Event::PointerMoved(pos) if !points.is_empty() => points.push(pos),
            _ => {}
        }
    }
    (pressed, points)
}

fn stroke_hits_rect(points: &[egui::Pos2], rect: egui::Rect) -> bool {
    points.first().is_some_and(|&p| rect.contains(p))
        || points
            .windows(2)
            .any(|p| segment_hits_rect(p[0], p[1], rect))
}

fn segment_hits_rect(a: egui::Pos2, b: egui::Pos2, rect: egui::Rect) -> bool {
    let d = b - a;
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for (p, q) in [
        (-d.x, a.x - rect.left()),
        (d.x, rect.right() - a.x),
        (-d.y, a.y - rect.top()),
        (d.y, rect.bottom() - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                lo = lo.max(t);
            } else {
                hi = hi.min(t);
            }
        }
    }
    lo <= hi
}

/// The cap in the transport is 160. Expand that range only on screen. Even
/// an unlit key has a visible outline, so it remains easy to find and paint.
pub(super) fn preview_color(rgb: [u8; 3]) -> Color32 {
    let [r, g, b] = rgb.map(|channel| {
        let c = u16::from(channel.min(crate::ak820_rgb::RGB_MAX_BRIGHTNESS));
        (17 + c * 238 / u16::from(crate::ak820_rgb::RGB_MAX_BRIGHTNESS)) as u8
    });
    Color32::from_rgb(r, g, b)
}

fn legend(kc: u16, label: &str) -> &str {
    match kc {
        0x28 => "Enter",
        0x2a => "←",
        0x39 => "Caps",
        0x4c => "Del",
        0x4b => "PgUp",
        0x4e => "PgDn",
        0xe3 | 0xe7 => crate::keycode::gui_label(kc == 0xe7),
        _ if label.starts_with("MO(") => "Fn",
        _ => label.lines().next_back().unwrap_or(label).trim(),
    }
}

/// Only the factory legends depend on the chosen legend layout. Keep a
/// single set per UI context and leave glyph caching/DPI changes to egui.
#[derive(Clone)]
struct FactoryLegends {
    layout: crate::key_legends::KeyLegendLayout,
    labels: std::sync::Arc<[String]>,
}

fn factory_legends(
    ui: &egui::Ui,
    layout: crate::key_legends::KeyLegendLayout,
) -> std::sync::Arc<[String]> {
    let id = egui::Id::unique("ak820-rgb-legends");
    if let Some(cached) = ui
        .ctx()
        .data(|d| d.get_temp::<FactoryLegends>(id))
        .filter(|c| c.layout == layout)
    {
        return cached.labels;
    }
    let labels: std::sync::Arc<[String]> = base_keycodes()
        .iter()
        .map(|&code| crate::keycode::keycode_label_with_names_and_layout(code, &[], &[], layout))
        .collect();
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id,
            FactoryLegends {
                layout,
                labels: labels.clone(),
            },
        )
    });
    labels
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
        let viewport = crate::ui_style::ResponsiveViewport::from_ctx(ui.ctx());
        let height = if viewport.short() {
            (ui.clip_rect().height() - 48.).clamp(66., 192.)
        } else {
            (ui.ctx().content_rect().height() - 439.).clamp(164., 274.)
        };
        self.ak820_paint_keyboard_sized(ui, id, preview, selected, height, 0, None)
    }

    pub(super) fn ak820_paint_keyboard_sized(
        &self,
        ui: &mut egui::Ui,
        id: egui::Id,
        preview: Option<crate::ak820_rgb_scheduler::Frame>,
        selected: Option<&[usize]>,
        height: f32,
        preview_layers: u8,
        mut editor: Option<&mut Editor>,
    ) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let keycodes = base_keycodes();
        let labels = factory_legends(ui, self.app_settings.key_legend_layout);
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
        let enabled = ui.is_enabled();
        let mut path = Vec::new();
        let mut down = false;
        if let Some(e) = editor.as_deref_mut() {
            if !enabled || e.sampling || egui::Popup::is_any_open(ui.ctx()) {
                e.board_gesture = None;
            } else {
                let previous = e.board_gesture.as_ref().map(|g| g.last);
                let pressed;
                (down, (pressed, path)) = ui.input(|input| {
                    let motion = if previous.is_some() || input.pointer.primary_pressed() {
                        stroke_path(&input.events, previous)
                    } else {
                        (false, Vec::new())
                    };
                    (input.pointer.primary_down(), motion)
                });
                if pressed {
                    let start = path[0];
                    let on_board = ui.clip_rect().intersect(response.rect).contains(start)
                        && ui.ctx().layer_id_at(start) == Some(ui.layer_id());
                    e.board_gesture = on_board.then_some(BoardGesture {
                        start,
                        last: start,
                        touched: [false; LED_COUNT],
                        mode: e.membership_mode,
                        layer: e.active_layer,
                    });
                }
            }
        }
        let pointer = path.last().copied();
        let mut marquee = [false; LED_COUNT];
        // Draw the rim and fill together. A second rounded shadow under
        // every key would mostly be hidden by its opaque fill.
        let rim = if ui.visuals().dark_mode {
            Color32::from_white_alpha(32)
        } else {
            Color32::from_black_alpha(32)
        };
        let outline = Stroke::new(1., rim);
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
            let interactive = selected.is_some() || editor.is_some();
            let marked = editor.as_deref().map_or_else(
                || selected.is_some_and(|s| s.contains(&slot)),
                |e| {
                    if e.membership_mode == MembershipMode::Select {
                        e.selected.contains(&slot)
                    } else {
                        e.active_layer
                            .and_then(|i| e.scene.layers.get(i))
                            .is_some_and(|l| l.mask.contains(&slot))
                    }
                },
            );
            if let Some(e) = editor.as_deref_mut() {
                if let (Some(g), Some(pos)) = (&mut e.board_gesture, pointer) {
                    if g.mode == MembershipMode::Select {
                        if egui::Rect::from_two_pos(g.start, pos).intersects(rect) {
                            marquee[slot] = true;
                        }
                    } else if !g.touched[slot] && stroke_hits_rect(&path, rect) {
                        g.touched[slot] = true;
                        if let Some(layer) = g.layer.and_then(|i| e.scene.layers.get_mut(i)) {
                            edit_membership(layer, slot, g.mode == MembershipMode::Add);
                        }
                    }
                }
            }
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
            painter.rect(rect, radius, fill, outline, egui::StrokeKind::Inside);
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
            let full = labels.get(matrix).map(String::as_str).unwrap_or("");
            let text = legend(kc, full);
            let mut font = egui::FontId::proportional((unit * 0.33).clamp(9., 14.));
            let mut galley = painter.layout_no_wrap(text.to_owned(), font.clone(), fg);
            let width = galley.size().x;
            if width > rect.width() - 5. {
                font.size *= ((rect.width() - 5.) / width).clamp(0.55, 1.);
                galley = painter.layout_no_wrap(text.to_owned(), font, fg);
            }
            let position = egui::Align2::CENTER_CENTER
                .anchor_size(center, galley.size())
                .min;
            painter.galley(position, galley, fg);
            if resp.clicked() {
                // A focused key can also be activated without a pointer path.
                if let Some(e) = editor
                    .as_deref_mut()
                    .filter(|e| !e.sampling && e.membership_mode != MembershipMode::Select)
                {
                    if e.board_gesture.is_none() {
                        if let Some(layer) = e.active_layer.and_then(|i| e.scene.layers.get_mut(i))
                        {
                            edit_membership(layer, slot, e.membership_mode == MembershipMode::Add);
                        }
                    }
                } else {
                    clicked = Some(slot);
                }
            }
            if interactive {
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), marked, full)
                });
                let cursor = if editor.as_deref().is_some_and(|e| e.sampling) {
                    egui::CursorIcon::Crosshair
                } else {
                    egui::CursorIcon::PointingHand
                };
                resp.on_hover_cursor(cursor).on_hover_ui(|ui| {
                    ui.label(full);
                    if let Some(e) = editor.as_deref() {
                        let ru = self.app_settings.language == crate::i18n::Language::Russian;
                        for (i, layer) in e.scene.layers.iter().enumerate().rev() {
                            if layer.mask.contains(&slot) {
                                ui.label(format!(
                                    "{} {} · {}{}",
                                    if ru { "Слой" } else { "Layer" },
                                    i + 1,
                                    layer.name,
                                    if layer.enabled {
                                        ""
                                    } else if ru {
                                        " (выкл.)"
                                    } else {
                                        " (off)"
                                    }
                                ));
                            }
                        }
                    }
                    if preview_layers != 0 && preview.is_some() {
                        if let Some((source, code)) =
                            layer_preview::action_at(layout, preview_layers, index)
                        {
                            let ru = self.app_settings.language == crate::i18n::Language::Russian;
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
        if let Some(e) = editor.as_deref_mut() {
            if let (Some(g), Some(pos)) = (&mut e.board_gesture, pointer) {
                if g.mode == MembershipMode::Select && g.start.distance(pos) > 4. {
                    painter.rect_stroke(
                        egui::Rect::from_two_pos(g.start, pos),
                        0.,
                        Stroke::new(1.5, crate::ui_style::accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                g.last = pos;
            }
            if !down {
                if let Some(g) = e.board_gesture.take() {
                    if g.mode != MembershipMode::Select {
                        clicked = None;
                    } else if pointer.is_some_and(|p| g.start.distance(p) > 4.) {
                        e.selected = marquee
                            .iter()
                            .enumerate()
                            .filter_map(|(i, hit)| hit.then_some(i))
                            .collect();
                        e.anchor = e.selected.first().copied();
                        e.select_group_layer();
                        clicked = None;
                    }
                }
            }
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn membership_edits_are_idempotent_and_undo_as_one_stroke() {
        let mut editor = Editor::default();
        editor.scene.layers.push(Layer {
            mask: vec![1],
            ..Layer::default()
        });
        editor.active_layer = Some(0);
        let before = editor.scene.clone();
        assert!(edit_membership(&mut editor.scene.layers[0], 2, true));
        assert!(!edit_membership(&mut editor.scene.layers[0], 2, true));
        assert!(edit_membership(&mut editor.scene.layers[0], 3, true));
        assert!(!edit_membership(
            &mut editor.scene.layers[0],
            LED_COUNT,
            true
        ));
        editor.push_undo(before.clone());
        assert!(editor.undo_scene());
        assert_eq!(editor.scene, before);
        assert!(editor.redo_scene());
        assert_eq!(editor.scene.layers[0].mask, vec![1, 2, 3]);
        assert!(edit_membership(&mut editor.scene.layers[0], 2, false));
        assert!(!edit_membership(&mut editor.scene.layers[0], 2, false));
    }

    #[test]
    fn fast_brush_preserves_origin_and_bends_but_not_hover_after_release() {
        use egui::{pos2, Event, Rect, Vec2};
        let primary = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let start = pos2(10., 10.);
        let bend = pos2(90., 10.);
        let end = pos2(90., 90.);
        let events = [
            Event::PointerMoved(pos2(-20., 10.)),
            primary(start, true),
            Event::PointerMoved(bend),
            primary(end, false),
            Event::PointerMoved(pos2(10., 90.)),
        ];
        let (pressed, points) = stroke_path(&events, None);
        assert!(pressed);
        assert_eq!(points, [start, bend, end]);
        let hits = |p| stroke_hits_rect(&points, Rect::from_center_size(p, Vec2::splat(8.)));
        assert!(hits(start) && hits(bend) && hits(end));
        assert!(hits(pos2(50., 10.)) && hits(pos2(90., 50.)));
        assert!(!hits(pos2(50., 50.)) && !hits(pos2(50., 90.)));
        assert!(!hits(pos2(-10., 10.)));
        let (pressed, continued) = stroke_path(&events[2..], Some(start));
        assert!(!pressed);
        assert_eq!(continued, points);
        assert!(stroke_path(&events[2..], None).1.is_empty());
    }

    #[test]
    fn segment_covers_crossed_keys() {
        let rect = egui::Rect::from_min_max(egui::pos2(5., 5.), egui::pos2(10., 10.));
        assert!(segment_hits_rect(
            egui::pos2(0., 7.),
            egui::pos2(15., 7.),
            rect
        ));
        assert!(!segment_hits_rect(
            egui::pos2(0., 4.),
            egui::pos2(15., 4.),
            rect
        ));
    }

    #[test]
    fn screen_normalizes_the_cap_without_changing_transport_colors() {
        assert_eq!(preview_color([160; 3]), Color32::WHITE);
        assert_eq!(ink(preview_color([0, 160, 40])), Color32::BLACK);
        assert_eq!(ink(preview_color([0, 30, 160])), Color32::WHITE);
        assert_eq!(legend(0x4e, "Page\nDown"), "PgDn");
        assert_eq!(legend(0, "%\n5"), "5");
        assert_eq!(legend(0, "MO(1)"), "Fn");
        assert_eq!(legend(0xe3, ""), crate::keycode::gui_label(false));
        assert_eq!(legend(0xe7, ""), crate::keycode::gui_label(true));
    }
}
