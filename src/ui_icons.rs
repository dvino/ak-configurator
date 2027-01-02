//! Shared outline icons. The GPU sees a single alpha atlas per egui context.
//! Both densities have transparent margins, so filtering cannot bleed between cells.
mod catalog;
pub(crate) use catalog::Icon;
use egui::{Color32, Pos2, Rect, TextureHandle, TextureOptions, Ui};
use std::sync::Arc;

const ATLAS: &[u8] = include_bytes!("../assets/ui-icons.png");
const COLUMNS: usize = 12;
const CELL: [usize; 2] = [56, 36];

fn decode_atlas() -> egui::ColorImage {
    let a = image::load_from_memory_with_format(ATLAS, image::ImageFormat::Png)
        .expect("bundled icon atlas")
        .into_luma8();
    let size = [a.width() as usize, a.height() as usize];
    let pixels = a
        .into_raw()
        .into_iter()
        .map(Color32::from_white_alpha)
        .collect();
    egui::ColorImage::new(size, pixels)
}

fn texture(ui: &Ui) -> Arc<TextureHandle> {
    let id = egui::Id::unique("ak-configurator-ui-icons");
    let ctx = ui.ctx();
    if let Some(texture) = ctx.data(|d| d.get_temp::<Arc<TextureHandle>>(id)) {
        return texture;
    }
    let texture = Arc::new(ctx.load_texture("ak-ui-icons", decode_atlas(), TextureOptions::LINEAR));
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

#[cfg(test)]
pub(crate) fn is_ui_atlas(ctx: &egui::Context, texture_id: egui::TextureId) -> bool {
    let id = egui::Id::unique("ak-configurator-ui-icons");
    ctx.data(|d| d.get_temp::<Arc<TextureHandle>>(id))
        .is_some_and(|handle| handle.id() == texture_id)
}

impl Icon {
    fn source(self, high: bool) -> Rect {
        let i = self as usize;
        let x = i % COLUMNS * CELL[0];
        let y = i / COLUMNS * CELL[1];
        let (dx, dy, pixels) = if high { (2, 2, 32.) } else { (38, 10, 16.) };
        Rect::from_min_size(
            egui::pos2((x + dx) as f32, (y + dy) as f32),
            egui::Vec2::splat(pixels),
        )
    }

    /// Identify the actual atlas glyph and measure its visible texel centers
    /// in a test frame at native density, excluding transparent padding.
    #[cfg(test)]
    pub(crate) fn test_ink(self, shape: &egui::Shape) -> Option<(Rect, Color32)> {
        let egui::Shape::Mesh(mesh) = shape else {
            return None;
        };
        let bounds = mesh.calc_bounds();
        let atlas = decode_atlas();
        let [w, h] = atlas.size;
        let mut uv = Rect::NOTHING;
        for v in &mesh.vertices {
            uv.extend_with(egui::pos2(v.uv.x * w as f32, v.uv.y * h as f32));
        }
        let source = self.source(false);
        if (uv.min - source.min).length() > 0.01 || (uv.max - source.max).length() > 0.01 {
            return None;
        }
        assert_eq!(bounds.size(), source.size());
        let color = mesh.vertices[0].color;
        assert!(mesh.vertices.iter().all(|v| v.color == color));
        assert!(color.a() > 0);
        let mut ink = Rect::NOTHING;
        for y in source.top() as usize..source.bottom() as usize {
            for x in source.left() as usize..source.right() as usize {
                if atlas[(x, y)].a() > 64 {
                    let center = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                    ink.extend_with(bounds.min + (center - source.min));
                }
            }
        }
        assert!(ink.is_positive());
        Some((ink, color))
    }

    pub(crate) fn paint(self, ui: &Ui, center: Pos2, side: f32, tint: Color32) {
        let scale = ui.ctx().pixels_per_point();
        let physical = (side * scale).round().max(1.);
        let size = egui::Vec2::splat(physical / scale);
        let top_left = center - 0.5 * size;
        let snapped = egui::pos2(
            (top_left.x * scale).round() / scale,
            (top_left.y * scale).round() / scale,
        );
        let bounds = Rect::from_min_size(snapped, size);
        if !ui.is_rect_visible(bounds) {
            return;
        }
        let texture = texture(ui);
        let source = self.source(physical > 18.);
        let [w, h] = texture.size();
        let uv = |p: Pos2| egui::pos2(p.x / w as f32, p.y / h as f32);
        ui.painter().image(
            texture.id(),
            bounds,
            Rect::from_min_max(uv(source.min), uv(source.max)),
            tint,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_icon_has_two_nonempty_masks_with_padding_and_no_overlap() {
        let atlas = decode_atlas();
        assert_eq!(
            atlas.size,
            [
                COLUMNS * CELL[0],
                Icon::ALL.len().div_ceil(COLUMNS) * CELL[1]
            ]
        );
        for (i, icon) in Icon::ALL.into_iter().enumerate() {
            assert_eq!(icon as usize, i);
            let mut last = None;
            for large in [false, true] {
                let rect = icon.source(large);
                assert!(last.is_none_or(|old: Rect| !old.intersects(rect)));
                last = Some(rect);
                let mut ink = 0;
                for y in rect.top() as usize - 1..=rect.bottom() as usize {
                    for x in rect.left() as usize - 1..=rect.right() as usize {
                        let alpha = atlas[(x, y)].a();
                        if rect.contains(egui::pos2(x as f32 + 0.5, y as f32 + 0.5)) {
                            ink += usize::from(alpha > 80);
                        } else {
                            assert!(alpha < 22, "{icon:?} bleeds outside its cell");
                        }
                    }
                }
                assert!(ink > 6, "{icon:?} is empty");
            }
        }
    }
}
