use egui::{Button, Id, RichText, Ui};

// Keep the first and current segment visible; hidden ancestors remain reachable.
fn collapse_middle(count: usize, needed: f32, available: f32) -> bool {
    count > 2 && needed > available
}

/// Returns the index of the activated ancestor; the last segment is current.
pub(super) fn path(ui: &mut Ui, id: Id, segments: &[&str], ru: bool) -> Option<usize> {
    if segments.is_empty() {
        return None;
    }
    let mut selected = None;
    let enabled = ui.is_enabled();
    let available = ui.available_width().max(0.0);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let widths: Vec<f32> = segments
        .iter()
        .map(|label| {
            ui.painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), ui.visuals().text_color())
                .size()
                .x
                + 16.0
        })
        .collect();
    let gap = ui.spacing().item_spacing.x;
    let needed =
        widths.iter().sum::<f32>() + (segments.len().saturating_sub(1) as f32) * (14.0 + 2.0 * gap);
    let collapsed = collapse_middle(segments.len(), needed, available);
    let visible_count = if collapsed { 3 } else { segments.len() };
    let room = (available - (visible_count.saturating_sub(1) as f32) * (14.0 + 2.0 * gap)).max(0.);
    // The ellipsis only needs one compact button. Give the rest to the two
    // endpoints and return unused space from short ancestors to the leaf.
    let label_width = if collapsed {
        ((room - 26.) / 2.).max(0.)
    } else {
        room / visible_count as f32
    };
    let ancestor_width = if collapsed { 26. + widths[0].min(label_width) } else {
        widths[..segments.len() - 1].iter().map(|w| w.min(label_width)).sum()
    };
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            for (index, label) in segments.iter().enumerate() {
                if collapsed && index > 0 && index < segments.len() - 1 {
                    if index == 1 {
                        ui.label("›");
                        let (response, _) =
                            egui::containers::menu::MenuButton::new("…").ui(ui, |ui| {
                                for (hidden, text) in
                                    segments.iter().enumerate().take(segments.len() - 1).skip(1)
                                {
                                    if ui.button(*text).clicked() && enabled && ui.is_enabled() {
                                        selected = Some(hidden);
                                        ui.close();
                                    }
                                }
                            });
                        response.on_hover_text(if ru {
                            "Показать родительские страницы"
                        } else {
                            "Show parent pages"
                        });
                    }
                    continue;
                }
                if index > 0 {
                    ui.label("›");
                }
                let current = index == segments.len() - 1;
                let width = if current {
                    widths[index].min((room - ancestor_width).max(0.))
                } else {
                    widths[index].min(label_width)
                };
                if current {
                    ui.add_sized(
                        [width, ui.spacing().interact_size.y],
                        egui::Label::new(RichText::new(*label).strong()).truncate(),
                    )
                    .on_hover_text(*label);
                } else {
                    let response = ui
                        .add_sized(
                            [width, ui.spacing().interact_size.y],
                            Button::new(*label).frame(false).truncate(),
                        )
                        .on_hover_text(*label);
                    if response.clicked() && enabled && ui.is_enabled() {
                        selected = Some(index);
                    }
                }
            }
        });
    });
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_only_hides_middle_ancestors_when_needed() {
        assert!(!collapse_middle(2, 200.0, 100.0));
        assert!(!collapse_middle(3, 100.0, 100.0));
        assert!(collapse_middle(3, 101.0, 100.0));
    }

    #[test]
    fn empty_path_never_activates() {
        let ctx = egui::Context::default();
        let _ = crate::app::discard_texture_deltas(ctx.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(path(ui, Id::unique("empty"), &[], false), None);
        }));
    }
}
