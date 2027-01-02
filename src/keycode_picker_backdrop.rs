//! Keep the backdrop interactive over the entire viewport. Skip only painting
//! which is fully occluded by this pass's opaque picker content.
use super::KeycodePicker;
use egui::{Color32, Context, LayerId, Painter, Rect, Shape, Ui};

pub(crate) struct PickerBackdrop {
    painter: Painter,
    rect: Rect,
    color: Color32,
}

impl KeycodePicker {
    pub(crate) fn picker_backdrop(&mut self, ctx: &Context) -> Option<PickerBackdrop> {
        if !self.has_open_modal() {
            return None;
        }
        let screen = ctx.content_rect();
        let backdrop = egui::Area::new(egui::Id::unique("window_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let response = ui.interact(
                    screen,
                    ui.scope_id().with("backdrop_click"),
                    egui::Sense::click(),
                );
                if response.clicked() {
                    self.close_from_backdrop();
                    if let Some(id) = ctx.memory(|m| m.focused()) {
                        ctx.memory_mut(|m| m.surrender_focus(id));
                    }
                }
                PickerBackdrop {
                    painter: ui.painter().clone(),
                    rect: screen,
                    color: Color32::from_black_alpha(crate::ui_style::modal_backdrop_alpha(
                        ui.visuals().dark_mode,
                    )),
                }
            });
        Some(backdrop.inner)
    }
}

fn transformed(ctx: &Context, layer: LayerId) -> bool {
    ctx.layer_transform_to_global(layer)
        .is_some_and(|t| t != egui::emath::TSTransform::IDENTITY)
}

pub(super) fn opaque_content(ui: &Ui) -> Rect {
    if !ui.is_visible()
        || ui.opacity() < 1.0
        || !crate::ui_style::window_fill(ui.visuals().dark_mode).is_opaque()
        || transformed(ui.ctx(), ui.layer_id())
    {
        return Rect::NOTHING;
    }
    // Stay inside the window's padding, away from its rounded corners and
    // antialiasing. Never infer the cover from an earlier size or position.
    ui.min_rect()
        .intersect(ui.clip_rect())
        .shrink(4.0 / ui.pixels_per_point())
}

impl PickerBackdrop {
    pub(crate) fn paint(self, opaque: Rect) {
        let Self {
            painter,
            rect,
            color,
        } = self;
        let cover = rect.intersect(opaque);
        if !cover.is_positive() || transformed(painter.ctx(), painter.layer_id()) {
            painter.rect_filled(rect, 0.0, color);
            return;
        }
        skip_covered_background(painter.ctx(), cover);
        // Keep the original rectangle and change only the scissor. Adjacent
        // strips share edges, including at fractional display scales.
        for clip in visible_strips(rect, cover) {
            if clip.is_positive() {
                painter.with_clip_rect(clip).rect_filled(rect, 0.0, color);
            }
        }
    }
}

fn visible_strips(rect: Rect, cover: Rect) -> [Rect; 4] {
    let (top, below_top) = rect.split_top_bottom_at_y(cover.top());
    let (middle, bottom) = below_top.split_top_bottom_at_y(cover.bottom());
    let (left, rest) = middle.split_left_right_at_x(cover.left());
    let (_, right) = rest.split_left_right_at_x(cover.right());
    [top, bottom, left, right]
}

fn skip_covered_background(ctx: &Context, cover: Rect) {
    let layer = LayerId::background();
    if transformed(ctx, layer) {
        return;
    }
    ctx.graphics_mut(|layers| {
        let Some(list) = layers.get_mut(layer) else {
            return;
        };
        for idx in 0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(idx), |paint| {
                // Leave callbacks, compound shapes and deferred transforms
                // alone. Do not remove any entries or change shape indices.
                if matches!(paint.shape, Shape::Rect(_) | Shape::Text(_))
                    && paint.transform_after_tessellation == egui::emath::TSTransform::IDENTITY
                    && cover.contains_rect(paint.shape.visual_bounding_rect())
                {
                    paint.shape = Shape::Noop;
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn clipped_backdrop_has_no_holes_or_overlapping_strips() {
        let outer = Rect::from_min_size(pos2(7.5, 11.25), vec2(800.0, 500.0));
        for cover in [
            outer,
            outer.shrink(32.75),
            Rect::from_min_size(outer.min, vec2(250.0, 177.25)),
            Rect::from_min_max(pos2(715.25, 55.0), outer.max),
        ] {
            let strips = visible_strips(outer, cover);
            let area = strips.into_iter().map(|r| r.area()).sum::<f32>();
            assert_eq!(area + cover.area(), outer.area());
            for (i, a) in strips.iter().enumerate() {
                assert!(outer.contains_rect(*a));
                assert!(!a.intersect(cover).is_positive());
                for b in &strips[i + 1..] {
                    assert!(!a.intersect(*b).is_positive());
                }
            }
        }
    }

    #[test]
    fn fading_or_transformed_picker_never_culls_the_background() {
        let ctx = Context::default();
        let _ = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_min_size(vec2(300.0, 200.0));
            assert!(opaque_content(ui).is_positive());
            ui.set_opacity(0.7);
            assert!(!opaque_content(ui).is_positive());
            ui.set_opacity(1.0);
            let moved = egui::emath::TSTransform::from_translation(vec2(12., 3.));
            ctx.set_transform_layer(ui.layer_id(), moved);
            assert!(!opaque_content(ui).is_positive());
        }));
    }

    #[test]
    fn keycaps_disappear_only_when_fully_covered_and_untransformed() {
        let ctx = Context::default();
        let cover = Rect::from_min_size(pos2(30., 40.), vec2(120., 80.));
        let bg = LayerId::background();
        let painter = egui::Painter::new(ctx.clone(), bg, Rect::EVERYTHING);
        let full = painter.rect_filled(cover.shrink(4.), 5., Color32::BLUE);
        let edge = painter.rect_filled(cover.translate(vec2(2., 0.)), 5., Color32::RED);
        let moved = painter.rect_filled(cover.shrink(8.), 5., Color32::WHITE);
        ctx.graphics_mut(|layers| {
            layers.get_mut(bg).unwrap().mutate_shape(moved, |p| {
                p.transform_after_tessellation =
                    egui::emath::TSTransform::from_translation(vec2(80., 2.));
            });
        });
        skip_covered_background(&ctx, cover);
        ctx.graphics(|layers| {
            let list = layers.get(bg).unwrap();
            let skipped = |idx: egui::layers::ShapeIdx| {
                matches!(list.all_entries().nth(idx.0).unwrap().shape, Shape::Noop)
            };
            assert!(skipped(full));
            assert!(!skipped(edge));
            assert!(!skipped(moved));
        });
    }
}
