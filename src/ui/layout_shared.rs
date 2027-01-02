use super::*;
use crate::keyboard::LayoutCondition;

#[derive(Clone, Copy)]
pub(crate) struct LayoutGeometry {
    pub(crate) offset_x: f32,
    pub(crate) offset_y: f32,
    pub(crate) unit: f32,
    pub(crate) padding: f32,
    pub(crate) layout_h: f32,
}

pub(crate) fn responsive_layout_max_scale(ctx: &egui::Context, viewport: egui::Rect) -> f32 {
    let native_scale = ctx
        .native_pixels_per_point()
        .unwrap_or_else(|| ctx.pixels_per_point() / ctx.zoom_factor().max(0.1))
        .max(1.0);
    let physical_short_side = (viewport.width().min(viewport.height()) * native_scale).max(0.0);
    let t = ((physical_short_side - 1_080.0) / (2_160.0 - 1_080.0)).clamp(0.0, 1.0);
    1.0 + 0.35 * t
}

pub(crate) struct LayoutFit {
    pub(crate) ui_scale: f32,
    pub(crate) top_reserved: f32,
    pub(crate) bottom_reserved: f32,
    pub(crate) fit_margin: f32,
    pub(crate) max_scale_override: Option<f32>,
}

pub(crate) fn layout_geometry_with_reserved_and_filter(
    ctx: &egui::Context,
    layout: &KeyboardLayout,
    viewport: egui::Rect,
    fit: LayoutFit,
    include_key: impl Fn(&PhysicalKey) -> bool,
    include_encoder: impl Fn(&PhysicalEncoder) -> bool,
) -> LayoutGeometry {
    let LayoutFit {
        ui_scale,
        top_reserved,
        bottom_reserved,
        fit_margin,
        max_scale_override,
    } = fit;
    let mut min_x: f32 = f32::MAX;
    let mut min_y: f32 = f32::MAX;
    let mut max_x: f32 = f32::MIN;
    let mut max_y: f32 = f32::MIN;
    for key in &layout.keys {
        if !include_key(key) {
            continue;
        }
        let (x1, y1, x2, y2) = rotated_item_aabb(
            key.x,
            key.y,
            key.w,
            key.h,
            key.rotation,
            key.rotation_x,
            key.rotation_y,
        );
        min_x = min_x.min(x1);
        min_y = min_y.min(y1);
        max_x = max_x.max(x2);
        max_y = max_y.max(y2);
    }
    for encoder in &layout.encoders {
        if !include_encoder(encoder) {
            continue;
        }
        let (x1, y1, x2, y2) = rotated_item_aabb(
            encoder.x,
            encoder.y,
            encoder.w,
            encoder.h,
            encoder.rotation,
            encoder.rotation_x,
            encoder.rotation_y,
        );
        min_x = min_x.min(x1);
        min_y = min_y.min(y1);
        max_x = max_x.max(x2);
        max_y = max_y.max(y2);
    }
    if min_x == f32::MAX {
        min_x = 0.0;
        min_y = 0.0;
        max_x = 1.0;
        max_y = 1.0;
    }

    let span_x = max_x - min_x;
    let span_y = max_y - min_y;
    let fit_width = viewport.width() * ui_scale;
    let fit_height = viewport.height() * ui_scale;
    let scale_x = (fit_width - fit_margin) / (span_x * LAYOUT_BASE_UNIT).max(1.0);
    let scale_y = (fit_height - fit_margin) / (span_y * LAYOUT_BASE_UNIT).max(1.0);
    let max_scale =
        max_scale_override.unwrap_or_else(|| responsive_layout_max_scale(ctx, viewport));
    let scale = scale_x.min(scale_y).min(max_scale);
    let unit = LAYOUT_BASE_UNIT * scale;
    let layout_w = span_x * unit;
    let layout_h = span_y * unit;
    let content_top = viewport.top() + top_reserved;
    let content_bottom = viewport.bottom() - bottom_reserved;

    LayoutGeometry {
        offset_x: viewport.center().x - layout_w / 2.0 - min_x * unit,
        offset_y: ((content_top + content_bottom) - layout_h) / 2.0 - min_y * unit,
        unit,
        padding: LAYOUT_KEY_PADDING,
        layout_h,
    }
}

#[cfg(test)]
pub(crate) fn layout_keycap_rect(
    geometry: LayoutGeometry,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> egui::Rect {
    let LayoutGeometry {
        offset_x,
        offset_y,
        unit,
        padding,
        ..
    } = geometry;
    egui::Rect::from_min_size(
        egui::pos2(offset_x + x * unit + padding, offset_y + y * unit + padding),
        Vec2::new(w * unit - padding * 2.0, h * unit - padding * 2.0),
    )
}

pub(crate) fn rotate_layout_point(
    x: f32,
    y: f32,
    origin_x: f32,
    origin_y: f32,
    rotation_deg: f32,
) -> (f32, f32) {
    if rotation_deg == 0.0 {
        return (x, y);
    }
    let angle = rotation_deg.to_radians();
    let dx = x - origin_x;
    let dy = y - origin_y;
    (
        origin_x + dx * angle.cos() - dy * angle.sin(),
        origin_y + dx * angle.sin() + dy * angle.cos(),
    )
}

fn rotated_item_center(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rotation: f32,
    rotation_x: f32,
    rotation_y: f32,
) -> (f32, f32) {
    rotate_layout_point(x + w * 0.5, y + h * 0.5, rotation_x, rotation_y, rotation)
}

pub(crate) fn rotated_item_aabb(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rotation: f32,
    rotation_x: f32,
    rotation_y: f32,
) -> (f32, f32, f32, f32) {
    let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for (cx, cy) in corners {
        let (rx, ry) = rotate_layout_point(cx, cy, rotation_x, rotation_y, rotation);
        min_x = min_x.min(rx);
        min_y = min_y.min(ry);
        max_x = max_x.max(rx);
        max_y = max_y.max(ry);
    }
    (min_x, min_y, max_x, max_y)
}

pub(crate) fn layout_physical_key_rect(key: &PhysicalKey, geometry: LayoutGeometry) -> egui::Rect {
    let (center_x, center_y) = rotated_item_center(
        key.x,
        key.y,
        key.w,
        key.h,
        key.rotation,
        key.rotation_x,
        key.rotation_y,
    );
    egui::Rect::from_center_size(
        egui::pos2(
            geometry.offset_x + center_x * geometry.unit,
            geometry.offset_y + center_y * geometry.unit,
        ),
        Vec2::new(
            key.w * geometry.unit - geometry.padding * 2.0,
            key.h * geometry.unit - geometry.padding * 2.0,
        ),
    )
}

pub(crate) fn layout_physical_encoder_rect(
    encoder: &PhysicalEncoder,
    geometry: LayoutGeometry,
) -> egui::Rect {
    let (center_x, center_y) = rotated_item_center(
        encoder.x,
        encoder.y,
        encoder.w,
        encoder.h,
        encoder.rotation,
        encoder.rotation_x,
        encoder.rotation_y,
    );
    egui::Rect::from_center_size(
        egui::pos2(
            geometry.offset_x + center_x * geometry.unit,
            geometry.offset_y + center_y * geometry.unit,
        ),
        Vec2::new(
            encoder.w * geometry.unit - geometry.padding * 2.0,
            encoder.h * geometry.unit - geometry.padding * 2.0,
        ),
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EncoderPressKeyRect {
    pub(crate) encoder_idx: u8,
    pub(crate) key_idx: usize,
    pub(crate) press_rect: egui::Rect,
}

pub(crate) fn encoder_press_key_rects(
    layout: &KeyboardLayout,
    key_rects: &[(usize, egui::Rect)],
    encoder_group_rects: &[(u8, egui::Rect)],
    explicit_press_keys: &[(usize, u8)],
) -> Vec<EncoderPressKeyRect> {
    let allow_geometric_match = layout_uses_combined_encoder_press(layout);

    let mut press_rects = Vec::new();

    for (encoder_idx, group_rect) in encoder_group_rects {
        let center = group_rect.center();
        let radius = group_rect.width().min(group_rect.height()) * 0.5;
        let group_condition = encoder_group_layout_condition(layout, *encoder_idx);
        let mut best_key: Option<(usize, bool, f32)> = None;

        for (key_idx, key_rect) in key_rects {
            if press_rects
                .iter()
                .any(|press: &EncoderPressKeyRect| press.key_idx == *key_idx)
            {
                continue;
            }

            let distance = key_rect.center().distance(center);
            let explicit_match =
                explicit_press_keys
                    .iter()
                    .any(|(press_key_idx, press_encoder_idx)| {
                        press_key_idx == key_idx && press_encoder_idx == encoder_idx
                    });
            let condition_matches = allow_geometric_match
                && group_condition.is_some()
                && layout
                    .keys
                    .get(*key_idx)
                    .is_some_and(|key| key.layout_condition == group_condition);
            let preferred_match = explicit_match || condition_matches;
            if !preferred_match && (!allow_geometric_match || distance > radius * 0.38) {
                continue;
            }

            match best_key {
                Some((_, best_condition_matches, _))
                    if best_condition_matches && !preferred_match => {}
                Some((_, best_condition_matches, best_distance))
                    if best_condition_matches == preferred_match && distance >= best_distance => {}
                _ => best_key = Some((*key_idx, preferred_match, distance)),
            }
        }

        if let Some((key_idx, _, _)) = best_key {
            let anchor_center = key_rects
                .iter()
                .find(|(candidate_idx, _)| *candidate_idx == key_idx)
                .map(|(_, rect)| rect.center())
                .unwrap_or(center);
            let press_rect = egui::Rect::from_center_size(
                anchor_center,
                Vec2::new(
                    (radius * 0.88).min(group_rect.width() * 0.44),
                    (radius * 0.48).min(group_rect.height() * 0.22),
                ),
            );
            press_rects.push(EncoderPressKeyRect {
                encoder_idx: *encoder_idx,
                key_idx,
                press_rect,
            });
        }
    }

    press_rects
}

pub(crate) fn encoder_group_rect_with_press(
    encoder_idx: u8,
    group_rect: egui::Rect,
    press_rects: &[EncoderPressKeyRect],
) -> egui::Rect {
    press_rects
        .iter()
        .find(|press| press.encoder_idx == encoder_idx)
        .map(|press| egui::Rect::from_center_size(press.press_rect.center(), group_rect.size()))
        .unwrap_or(group_rect)
}

fn normalized_keyboard_name(name: &str) -> String {
    name.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn layout_uses_combined_encoder_press(layout: &KeyboardLayout) -> bool {
    let name = normalized_keyboard_name(&layout.name);
    matches!(
        name.as_str(),
        "ergohavenk03" | "k03" | "ergohavenimperial44" | "imperial44"
    ) || name.starts_with("macropad")
        || name.starts_with("ergohavenmacropad")
        || name.starts_with("m4cr0pad")
        || name.starts_with("ergohavenm4cr0pad")
        || name.starts_with("hpdv2")
        || name.starts_with("ergohavenhpdv2")
}

pub(crate) fn encoder_group_layout_condition(
    layout: &KeyboardLayout,
    encoder_idx: u8,
) -> Option<LayoutCondition> {
    let mut conditions = layout
        .encoders
        .iter()
        .filter(|encoder| encoder.encoder_idx == encoder_idx)
        .map(|encoder| encoder.layout_condition);
    let condition = conditions.next().flatten()?;
    conditions
        .all(|candidate| candidate == Some(condition))
        .then_some(condition)
}

pub(crate) fn paint_layout_keycap(
    painter: &egui::Painter,
    rect: egui::Rect,
    rotation: f32,
    fill: Color32,
    stroke: Stroke,
) {
    if rotation == 0.0 {
        painter.rect(rect, 6.0, fill, stroke, egui::StrokeKind::Inside);
        return;
    }

    let angle = rotation.to_radians();
    let center = rect.center();
    let rotate = |pos: egui::Pos2| {
        let dx = pos.x - center.x;
        let dy = pos.y - center.y;
        egui::pos2(
            center.x + dx * angle.cos() - dy * angle.sin(),
            center.y + dx * angle.sin() + dy * angle.cos(),
        )
    };

    let radius = 6.0_f32.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let corner_segments = 5;
    let mut points = Vec::with_capacity((corner_segments + 1) * 4);
    let corners = [
        (
            egui::pos2(rect.right() - radius, rect.top() + radius),
            -std::f32::consts::FRAC_PI_2,
            0.0,
        ),
        (
            egui::pos2(rect.right() - radius, rect.bottom() - radius),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        (
            egui::pos2(rect.left() + radius, rect.bottom() - radius),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
        (
            egui::pos2(rect.left() + radius, rect.top() + radius),
            std::f32::consts::PI,
            std::f32::consts::PI * 1.5,
        ),
    ];
    for (corner_center, start, end) in corners {
        for step in 0..=corner_segments {
            let t = step as f32 / corner_segments as f32;
            let theta = start + (end - start) * t;
            let point = egui::pos2(
                corner_center.x + radius * theta.cos(),
                corner_center.y + radius * theta.sin(),
            );
            points.push(rotate(point));
        }
    }

    painter.add(egui::Shape::convex_polygon(points, fill, stroke));
}

pub(crate) fn layout_matrix_key_pressed(
    layout: &KeyboardLayout,
    matrix_pressed: &[bool],
    row: u8,
    col: u8,
) -> bool {
    matrix_pressed
        .get(row as usize * layout.cols + col as usize)
        .copied()
        .unwrap_or(false)
}

pub(crate) fn rotated_offset(dx: f32, dy: f32, angle: f32) -> egui::Vec2 {
    egui::vec2(
        dx * angle.cos() - dy * angle.sin(),
        dx * angle.sin() + dy * angle.cos(),
    )
}

pub(crate) fn paint_centered_text_rotated(
    painter: &egui::Painter,
    center: egui::Pos2,
    text: &str,
    font_id: FontId,
    color: Color32,
    rotation: f32,
) {
    let galley = painter.layout_no_wrap(text.to_string(), font_id, color);
    paint_centered_galley(painter, center, galley, color, rotation);
}

fn paint_centered_galley(
    painter: &egui::Painter,
    center: egui::Pos2,
    galley: std::sync::Arc<egui::Galley>,
    color: Color32,
    rotation: f32,
) {
    if rotation == 0.0 {
        let rect = egui::Align2::CENTER_CENTER.anchor_size(center, galley.size());
        painter.galley(rect.min, galley, color);
        return;
    }
    let half = galley.size() * 0.5;
    let pos = center - rotated_offset(half.x, half.y, rotation);
    painter.add(egui::Shape::Text(
        egui::epaint::TextShape::new(pos, galley, color).with_angle(rotation),
    ));
}

fn keycap_label_text_scale(rect: egui::Rect) -> f32 {
    ((rect.width().min(rect.height()) / 54.0) * 0.94).clamp(0.68, 1.18)
}

fn split_keycap_label(label: &str) -> (Option<&str>, &str) {
    if let Some((top, bottom)) = label.split_once('\n') {
        return (Some(top), bottom);
    }
    if let Some((top, bottom)) = label
        .rsplit_once('+')
        .filter(|(_, bottom)| !bottom.is_empty())
    {
        return (Some(top), bottom);
    }
    if let Some((top, bottom)) = label
        .split_once('/')
        .filter(|(top, bottom)| !top.is_empty() && !bottom.is_empty())
    {
        return (Some(top), bottom);
    }
    (None, label)
}

fn draw_key_label_with_colors(
    painter: &egui::Painter,
    rect: egui::Rect,
    label: &str,
    top_color: Color32,
    bottom_color: Color32,
    rotation: f32,
    compact: bool,
) {
    let label = if compact && rect.width() < 36.0 {
        match label {
            "Page\nUp" => "PgUp",
            "Page\nDown" => "PgDn",
            "Delete" => "Del",
            "Caps\nLock" => "Caps",
            other => other,
        }
    } else {
        label
    };
    let (top, bottom) = split_keycap_label(label);
    // Keep the legibility of a single legend independent of the amount
    // of room a dual- or triple-function key would need.
    let scale = if compact {
        let line_height = match top {
            None => 19.0,
            Some(_) if bottom.contains('\n') => 43.0,
            Some(_) => 32.0,
        };
        (rect.height() / line_height).clamp(0.08, 1.12)
    } else {
        keycap_label_text_scale(rect)
    };
    let inset = if compact {
        egui::vec2((rect.width() * 0.06).min(3.0), (rect.height() * 0.04).min(2.0))
    } else {
        egui::vec2(4.0, 3.0) * scale
    };
    let clip_rect = rect.shrink2(inset);
    let available_width = clip_rect.width().max(1.0);
    // The glyphs rotate with the key, so their scissor must cover the rotated
    // inner rectangle too. Keep fitting against the original local width.
    let text_clip_rect = if rotation == 0.0 {
        clip_rect
    } else {
        let center = rect.center().to_vec2();
        clip_rect
            .translate(-center)
            .rotate_bb(egui::emath::Rot2::from_angle(rotation))
            .translate(center)
    };
    let clipped = painter.with_clip_rect(text_clip_rect);
    let center = rect.center();
    let measure = |text: &str, base: f32, min: f32, color: Color32| {
        // Reuse the measured layout when it fits. Measure every line before
        // laying out smaller glyphs to keep the font atlas order unchanged.
        let base = base * scale;
        if text.trim().is_empty() {
            return (None, base);
        }
        let galley = clipped.layout_no_wrap(text.to_owned(), FontId::proportional(base), color);
        let width = galley.size().x.max(1.0);
        if width <= available_width {
            (Some(galley), base)
        } else {
            (
                None,
                (base * available_width / width).clamp(if compact { 1.0_f32.min(base) } else { min * scale }, base),
            )
        }
    };
    let paint = |text: &str, y: f32, (galley, size): (Option<_>, f32), color: Color32| {
        let galley = galley.unwrap_or_else(|| {
            clipped.layout_no_wrap(text.to_owned(), FontId::proportional(size), color)
        });
        let pos = center + rotated_offset(0.0, y * scale, rotation);
        // A scissor change splits the mesh. Keep the row scissor if the
        // glyphs fit, allowing for pixel snapping of the text and clip edges.
        let bounds = galley.mesh_bounds.translate((pos - galley.size() * 0.5).to_vec2());
        let target = if rotation == 0.0
            && text_clip_rect.contains_rect(bounds.expand(1.5 / painter.pixels_per_point()))
        {
            painter
        } else {
            &clipped
        };
        paint_centered_galley(target, pos, galley, color, rotation);
    };
    let (top_size, bottom_size) = key_label_font_sizes(label);

    let mut lines = bottom.split('\n');
    if let (Some(top_str), Some(middle), Some(bottom_str), None) =
        (top, lines.next(), lines.next(), lines.next())
    {
        let is_symbol_line = |line: &str| {
            let trimmed = line.trim();
            !trimmed.is_empty()
                && trimmed.chars().count() <= 3
                && trimmed
                    .chars()
                    .all(|c| !c.is_alphanumeric() && !c.is_whitespace())
        };
        let top_fit = measure(top_str, top_size.unwrap_or(8.3), 5.2, top_color);
        let middle_base = if is_symbol_line(middle) { 10.2 } else { 9.2 };
        let middle_fit = measure(middle, middle_base, 5.6, top_color);
        let bottom_fit = measure(bottom_str, bottom_size, 5.8, bottom_color);
        paint(top_str, -14.0, top_fit, top_color);
        paint(middle, -1.0, middle_fit, top_color);
        paint(bottom_str, 12.0, bottom_fit, bottom_color);
    } else if let Some(top_str) = top {
        let top_fit = measure(top_str, top_size.unwrap_or(9.0), 5.8, top_color);
        let bottom_fit = measure(bottom, bottom_size, 6.4, bottom_color);
        paint(top_str, -7.0, top_fit, top_color);
        paint(bottom, 6.0, bottom_fit, bottom_color);
    } else {
        let base = if bottom == "↵" { 16.0 } else { bottom_size };
        paint(
            bottom,
            0.0,
            measure(bottom, base, 6.8, bottom_color),
            bottom_color,
        );
    }
}

pub(crate) fn inherited_key_label_color(dark: bool) -> Color32 {
    if dark {
        Color32::from_gray(104)
    } else {
        Color32::from_gray(178)
    }
}

pub(crate) fn inherited_key_label_or_marker(label: String) -> String {
    if label.is_empty() {
        "▽".to_owned()
    } else {
        label
    }
}

pub(crate) fn draw_key_label_dimmed(
    painter: &egui::Painter,
    rect: egui::Rect,
    label: &str,
    dark: bool,
    rotation: f32,
) {
    let color = inherited_key_label_color(dark);
    draw_key_label_with_colors(painter, rect, label, color, color, rotation, false);
}

pub(crate) fn number_row_shifted_label(
    label: String,
    enabled: bool,
    key_legend_layout: KeyLegendLayout,
    binding: crate::keyboard::KeyBinding,
) -> String {
    if !enabled {
        return label;
    }
    crate::key_legends::number_row_binding_label(binding, key_legend_layout).unwrap_or(label)
}

pub(crate) fn draw_key_label(
    painter: &egui::Painter,
    rect: egui::Rect,
    label: &str,
    dark: bool,
    rotation: f32,
) {
    let top_color = if dark {
        Color32::from_rgb(130, 130, 145)
    } else {
        Color32::from_rgb(130, 130, 150)
    };
    let main_color = if dark {
        Color32::from_rgb(239, 233, 232)
    } else {
        Color32::from_rgb(26, 26, 30)
    };
    draw_key_label_with_colors(painter, rect, label, top_color, main_color, rotation, false);
}

// The AK editor may fit an entire keyboard into a very small logical viewport.
// Keep its two-line legends proportional without changing other layout consumers.
pub(crate) fn draw_compact_key_label(
    painter: &egui::Painter, rect: egui::Rect, label: &str, dark: bool,
    rotation: f32, dimmed: bool,
) {
    let top = if dimmed { inherited_key_label_color(dark) } else if dark {
        Color32::from_rgb(130, 130, 145)
    } else { Color32::from_rgb(130, 130, 150) };
    let main = if dimmed { top } else if dark {
        Color32::from_rgb(239, 233, 232)
    } else { Color32::from_rgb(26, 26, 30) };
    draw_key_label_with_colors(painter, rect, label, top, main, rotation, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_dual_legends_stay_inside_small_keycaps() {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(12.0, 12.0));
        for label in ["A", "#\n3", "Ctrl", "Caps\nLock", "Page\nDown"] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                draw_compact_key_label(ui.painter(), rect, label, false, 0.0, false);
            });
            out.textures_delta.clear();
            let text: Vec<_> = out.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text),
                _ => None,
            }).collect();
            assert!(!text.is_empty(), "{label}");
            if label == "A" {
                assert!(text[0].visual_bounding_rect().height() >= 5.0);
            }
            for shape in text {
                assert!(rect.contains_rect(shape.visual_bounding_rect()), "{label}: {:?}", shape.visual_bounding_rect());
            }
        }
    }

    #[test]
    fn only_unrotated_labels_with_margin_share_the_row_clip() {
        let ctx = egui::Context::default();
        for scale in [1.0, 1.25, 1.5] {
            ctx.set_pixels_per_point(scale);
            for (text, angle, width, share) in [
                ("A", 0.0, 54.0, true),
                ("A", 0.4, 54.0, false),
                ("Long custom label", 0.0, 21.0, false),
            ] {
                let row = egui::Rect::from_min_size(egui::pos2(5., 5.), egui::vec2(220., 64.));
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let painter = ui.painter().with_clip_rect(row);
                    let rect = egui::Rect::from_center_size(row.center(), egui::vec2(width, 54.));
                    draw_key_label(&painter, rect, text, true, angle);
                });
                out.textures_delta.clear();
                let shape = out.shapes.iter().find(|item| matches!(item.shape, egui::Shape::Text(_)))
                    .expect("key label");
                assert_eq!(shape.clip_rect == row, share, "{text} at {scale}");
                assert!(row.contains_rect(shape.clip_rect));
            }
        }
    }

    #[test]
    fn label_separators_preserve_empty_lines_and_modifier_groups() {
        for (label, expected) in [
            ("Ctrl+Alt+Ж", (Some("Ctrl+Alt"), "Ж")),
            ("Hold Shift/A/B", (Some("Hold Shift"), "A/B")),
            ("A/B+C", (Some("A/B"), "C")),
            ("Ctrl+X\n!\nЖ", (Some("Ctrl+X"), "!\nЖ")),
            ("\n", (Some(""), "")),
            ("+", (None, "+")),
            ("/A", (None, "/A")),
            ("A/", (None, "A/")),
            ("", (None, "")),
        ] {
            assert_eq!(split_keycap_label(label), expected, "{label:?}");
        }
    }

    #[test]
    fn label_sizes_keep_special_symbols_and_extra_lines() {
        assert_eq!(key_label_font_sizes("↵"), (None, 16.0));
        assert_eq!(key_label_font_sizes("Ф\n!"), (Some(9.0), 12.0));
        assert_eq!(key_label_font_sizes("A\n\nЖ"), (Some(8.3), 10.4));
        assert_eq!(key_label_font_sizes("A\nB\nC\n"), (Some(9.0), 11.0));
    }

    #[test]
    fn reference_keycap_rect_preserves_unrotated_offsets_and_unclamped_sizes() {
        let geometry = LayoutGeometry {
            offset_x: 100.0,
            offset_y: -20.0,
            unit: 10.0,
            padding: 1.0,
            layout_h: 999.0,
        };
        let rect = layout_keycap_rect(geometry, 2.0, 3.0, 4.0, 2.0);
        assert_eq!(rect.min, egui::pos2(121.0, 11.0));
        assert_eq!(rect.max, egui::pos2(159.0, 29.0));
        let alternate = LayoutGeometry {
            layout_h: -999.0,
            ..geometry
        };
        assert_eq!(layout_keycap_rect(alternate, 2.0, 3.0, 4.0, 2.0), rect);
        let tiny = layout_keycap_rect(geometry, -0.5, -1.0, 0.1, 0.1);
        assert_eq!(tiny.min, egui::pos2(96.0, -29.0));
        assert_eq!(tiny.max, egui::pos2(95.0, -30.0));
    }

    fn physical_key(layout_condition: Option<LayoutCondition>) -> PhysicalKey {
        PhysicalKey {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            row: 0,
            col: 0,
            label: "0,0".to_owned(),
            rotation: 0.0,
            rotation_x: 0.0,
            rotation_y: 0.0,
            layout_condition,
        }
    }

    fn physical_encoder(
        direction: u8,
        layout_condition: Option<LayoutCondition>,
    ) -> PhysicalEncoder {
        PhysicalEncoder {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            label: format!("0,{direction}"),
            encoder_idx: 0,
            direction,
            rotation: 0.0,
            rotation_x: 0.0,
            rotation_y: 0.0,
            layout_condition,
        }
    }

    fn encoder_test_layout(
        key_conditions: &[Option<LayoutCondition>],
        encoder_condition: Option<LayoutCondition>,
    ) -> KeyboardLayout {
        KeyboardLayout {
            name: "Encoder test".to_owned(),
            rows: 1,
            cols: key_conditions.len().max(1),
            keys: key_conditions.iter().copied().map(physical_key).collect(),
            encoders: vec![
                physical_encoder(0, encoder_condition),
                physical_encoder(1, encoder_condition),
            ],
            layers: vec![vec![
                crate::keyboard::KeyBinding::default();
                key_conditions.len()
            ]],
            encoder_layers: vec![vec![0; 2]],
            native_encoder_layers: Vec::new(), native_matrix_layers: Vec::new(),
            layer_names: vec![],
            custom_keycodes: vec![],
            layout_options: vec![],
            live_features: Default::default(),
            supports_rgb: false,
            lighting_mode: None,
            firmware: crate::firmware::FirmwareProtocol::Vial,
        }
    }

    #[test]
    fn encoder_press_uses_matching_layout_option_outside_circle_center() {
        let module_condition = LayoutCondition {
            option_idx: 0,
            value: 0,
        };
        let mut layout =
            encoder_test_layout(&[None, Some(module_condition)], Some(module_condition));
        layout.name = "Ergohaven K:03".to_owned();
        let group_rect =
            egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(80.0, 80.0));
        let key_rects = vec![
            (
                0,
                egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(20.0, 20.0)),
            ),
            (
                1,
                egui::Rect::from_center_size(egui::pos2(180.0, 50.0), egui::vec2(20.0, 20.0)),
            ),
        ];

        let press_rects = encoder_press_key_rects(&layout, &key_rects, &[(0, group_rect)], &[]);

        assert_eq!(press_rects.len(), 1);
        assert_eq!(press_rects[0].key_idx, 1);
        assert_eq!(press_rects[0].press_rect.center(), key_rects[1].1.center());
    }

    #[test]
    fn encoder_press_keeps_geometric_macro_pad_matching() {
        let group_rect =
            egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(80.0, 80.0));
        let key_rects = vec![(
            0,
            egui::Rect::from_center_size(egui::pos2(52.0, 50.0), egui::vec2(20.0, 20.0)),
        )];

        for name in [
            "Ergohaven Imperial44",
            "M4CR0Pad v1",
            "M4CR0Pad v2",
            "M4CR0Pad v3",
        ] {
            let mut layout = encoder_test_layout(&[None], None);
            layout.name = name.to_owned();
            let press_rects = encoder_press_key_rects(&layout, &key_rects, &[(0, group_rect)], &[]);

            assert_eq!(press_rects.len(), 1, "{name}");
            assert_eq!(press_rects[0].key_idx, 0, "{name}");
            assert_eq!(
                press_rects[0].press_rect.center(),
                key_rects[0].1.center(),
                "{name}"
            );
        }
    }

    #[test]
    fn hpd_v2_modules_pair_each_encoder_with_its_centered_press_key() {
        for (variant, press_rows) in [
            ("enc/ball", vec![5]),
            ("ball/enc", vec![11]),
            ("enc/enc", vec![5, 11]),
            ("enc/touch", vec![5]),
            ("touch/enc", vec![11]),
            ("enc/joy", vec![5]),
        ] {
            let mut rows = vec![serde_json::json!(["0,0"])];
            for (idx, row) in press_rows.iter().enumerate() {
                // The descriptor centers the press between the direction slots.
                rows.push(serde_json::json!([
                    {"rx": if *row == 5 { 6.5 } else { 10.5 }, "ry": 2.0},
                    format!("{idx},0\n\n\n\n\n\n\n\n\ne"),
                    {"x": -1, "y": 1},
                    format!("{row},6"),
                    {"x": -1, "y": 1},
                    format!("{idx},1\n\n\n\n\n\n\n\n\ne")
                ]));
            }
            let layout = KeyboardLayout::from_vial_json(&serde_json::json!({
                "name": format!("HPD v2 {variant}"),
                "matrix": {"rows": 12, "cols": 7},
                "layouts": {"keymap": rows}
            }))
            .unwrap();
            let geometry = LayoutGeometry {
                offset_x: 0.0,
                offset_y: 0.0,
                unit: 64.0,
                padding: 3.0,
                layout_h: 384.0,
            };
            let key_rects = layout
                .keys
                .iter()
                .enumerate()
                .map(|(idx, key)| (idx, layout_physical_key_rect(key, geometry)))
                .collect::<Vec<_>>();
            let mut groups = std::collections::BTreeMap::<u8, egui::Rect>::new();
            for encoder in &layout.encoders {
                let rect = layout_physical_encoder_rect(encoder, geometry);
                groups
                    .entry(encoder.encoder_idx)
                    .and_modify(|group| *group = group.union(rect))
                    .or_insert(rect);
            }
            let group_rects = groups.into_iter().collect::<Vec<_>>();
            let presses = encoder_press_key_rects(&layout, &key_rects, &group_rects, &[]);
            assert_eq!(presses.len(), press_rows.len(), "{variant}");
            for press in presses {
                let key = &layout.keys[press.key_idx];
                assert_eq!(
                    (key.row, key.col),
                    (press_rows[press.encoder_idx as usize], 6)
                );
                let group = group_rects
                    .iter()
                    .find(|(idx, _)| *idx == press.encoder_idx)
                    .unwrap()
                    .1;
                assert_eq!(press.press_rect.center(), group.center(), "{variant}");
            }
        }
    }

    #[test]
    fn hpd_v2_does_not_capture_an_offset_module_key() {
        let mut layout = encoder_test_layout(&[None], None);
        layout.name = "HPD v2 enc/joy".to_owned();
        let group = egui::Rect::from_center_size(egui::pos2(128.0, 192.0), egui::vec2(58.0, 186.0));
        let key_rects = vec![(
            0,
            egui::Rect::from_center_size(egui::pos2(64.0, 96.0), egui::vec2(58.0, 58.0)),
        )];
        assert!(encoder_press_key_rects(&layout, &key_rects, &[(0, group)], &[]).is_empty());
    }

    #[test]
    fn encoder_press_leaves_unrelated_distant_key_separate() {
        let mut layout = encoder_test_layout(&[None], None);
        layout.name = "Ergohaven K:03".to_owned();
        let group_rect =
            egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(80.0, 80.0));
        let key_rects = vec![(
            0,
            egui::Rect::from_center_size(egui::pos2(180.0, 50.0), egui::vec2(20.0, 20.0)),
        )];

        let press_rects = encoder_press_key_rects(&layout, &key_rects, &[(0, group_rect)], &[]);

        assert!(press_rects.is_empty());
    }

    #[test]
    fn explicit_module_press_anchors_encoder_for_other_keyboards() {
        let module_condition = LayoutCondition {
            option_idx: 0,
            value: 0,
        };
        let layout = encoder_test_layout(&[Some(module_condition)], Some(module_condition));
        let group_rect =
            egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(80.0, 80.0));
        let key_rects = vec![(
            0,
            egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(20.0, 20.0)),
        )];

        let press_rects =
            encoder_press_key_rects(&layout, &key_rects, &[(0, group_rect)], &[(0, 0)]);

        assert_eq!(press_rects.len(), 1);
        assert_eq!(press_rects[0].encoder_idx, 0);
        assert_eq!(press_rects[0].key_idx, 0);
        assert_eq!(press_rects[0].press_rect.center(), key_rects[0].1.center());
        assert_eq!(
            encoder_group_rect_with_press(0, group_rect, &press_rects).center(),
            key_rects[0].1.center(),
        );
    }

    #[test]
    fn ordinary_keyboard_keeps_nearby_key_outside_encoder() {
        let layout = encoder_test_layout(&[None], None);
        let group_rect =
            egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(80.0, 80.0));
        let key_rects = vec![(
            0,
            egui::Rect::from_center_size(egui::pos2(50.0, 50.0), egui::vec2(20.0, 20.0)),
        )];

        let press_rects = encoder_press_key_rects(&layout, &key_rects, &[(0, group_rect)], &[]);

        assert!(press_rects.is_empty());
    }

    fn relative_luminance(color: Color32) -> f32 {
        let linear = |channel: u8| {
            let channel = channel as f32 / 255.0;
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }

    fn contrast_ratio(left: Color32, right: Color32) -> f32 {
        let left = relative_luminance(left);
        let right = relative_luminance(right);
        let lighter = left.max(right);
        let darker = left.min(right);
        (lighter + 0.05) / (darker + 0.05)
    }

    #[test]
    fn inherited_key_label_color_is_visibly_dimmed_in_both_themes() {
        for (dark, keycap) in [
            (true, Color32::from_rgb(48, 48, 52)),
            (false, Color32::WHITE),
        ] {
            let color = inherited_key_label_color(dark);
            let contrast = contrast_ratio(color, keycap);

            assert!(
                (1.8..=2.8).contains(&contrast),
                "inherited label should be dim but readable for dark={dark}, got {contrast}"
            );
        }
    }

    #[test]
    fn inherited_key_without_effective_label_keeps_transparent_marker() {
        assert_eq!(inherited_key_label_or_marker(String::new()), "▽");
        assert_eq!(inherited_key_label_or_marker("A".to_owned()), "A");
    }
}
