use super::*;

const RECENT_LIMIT: usize = 6;

#[derive(Clone, Default)]
struct ColorState {
    hex: String,
    invalid: bool,
    recent: Vec<[u8; 3]>,
    picker_pending: Option<[u8; 3]>,
}

/// Recover the lightest quantization step that reproduces the visible
/// value after the same brightness is applied. Zero has no inverse and
/// a pending brightness edit may no longer correspond to this frame.
pub(super) fn tone(rgb: [u8; 3], cap: u8) -> Option<[u8; 3]> {
    if cap == 0 || rgb.iter().any(|&v| v > cap) {
        return None;
    }
    Some(rgb.map(|v| (u16::from(v) * 255).div_ceil(u16::from(cap)) as u8))
}

fn as_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut rgb = [0; 3];
    for (i, channel) in rgb.iter_mut().enumerate() {
        *channel = u8::from_str_radix(&digits[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(rgb)
}

fn remember(recent: &mut Vec<[u8; 3]>, rgb: [u8; 3]) {
    recent.retain(|color| *color != rgb);
    recent.insert(0, rgb);
    recent.truncate(RECENT_LIMIT);
}

pub(super) fn record(ctx: &egui::Context, id: egui::Id, rgb: [u8; 3]) {
    ctx.data_mut(|data| {
        let mut state = data.get_temp::<ColorState>(id).unwrap_or_default();
        remember(&mut state.recent, rgb);
        data.insert_temp(id, state);
    });
}

pub(super) fn controls(
    ui: &mut egui::Ui,
    id: egui::Id,
    ru: bool,
    current: [u8; 3],
    sample: Option<[u8; 3]>,
) -> Option<([u8; 3], bool)> {
    let [r, g, b] = current;
    let label = if ru {
        "Свой цвет · HEX и недавние цвета"
    } else {
        "Custom color · HEX and recent colors"
    };
    let response = crate::ui_style::color_sample_button(ui, Color32::from_rgb(r, g, b), label)
        .on_hover_ui(|ui| {
            ui.monospace(as_hex(current));
        });
    let popup_id = id.with("popup");
    let mut state = ui
        .ctx()
        .data_mut(|data| data.remove_temp::<ColorState>(id))
        .unwrap_or_default();
    if response.clicked() {
        egui::Popup::toggle_id(ui.ctx(), popup_id);
        state.invalid = false;
        state.hex = as_hex(current);
    }
    let mut chosen = None;
    crate::ui_style::popup_below_widget_with_width(
        ui,
        popup_id,
        &response,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        250.,
        |ui| {
            ui.set_min_width(250.);
            let mut custom = current;
            ui.horizontal(|ui| {
                ui.label(if ru {
                    "Свой цвет"
                } else {
                    "Custom color"
                });
                if ui.color_edit_button_srgb(&mut custom).changed() {
                    chosen = Some((custom, false));
                    state.picker_pending = Some(custom);
                }
            });
            ui.horizontal(|ui| {
                let label = ui.label("HEX");
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut state.hex)
                            .desired_width(90.)
                            .char_limit(16),
                    )
                    .labelled_by(label.id);
                if edit.changed() {
                    state.invalid = false;
                }
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if icon_button(
                    ui,
                    Icon::Check,
                    if ru { "Применить" } else { "Apply" },
                    egui::vec2(110., 29.),
                    true,
                )
                .clicked()
                    || enter
                {
                    if let Some(rgb) = parse_hex(&state.hex) {
                        chosen = Some((rgb, true));
                        state.invalid = false;
                    } else {
                        state.invalid = true;
                    }
                }
            });
            if state.invalid {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    if ru {
                        "Введите 6 шестнадцатеричных цифр, например #12AB34"
                    } else {
                        "Enter 6 hexadecimal digits, e.g. #12AB34"
                    },
                );
            }
            if crate::ui_style::icon_button(ui, Icon::Pipette, if ru {
                    "Взять цвет выбранной клавиши"
                } else {
                    "Sample selected key"
                },egui::vec2(245.,30.),sample.is_some())
                .on_hover_text(if ru {
                    "Выберите одну клавишу при ненулевой яркости. Пипетка берёт оттенок из кадра на экране."
                } else {
                    "Select one key with brightness above zero. The eyedropper samples the preview frame."
                })
                .clicked()
            {
                chosen = sample.map(|rgb| (rgb, true));
            }
            ui.small(if ru {
                "Пипетка учитывает яркость сцены."
            } else {
                "The eyedropper accounts for scene brightness."
            });
            ui.label(if ru {
                "Недавние цвета"
            } else {
                "Recent colors"
            });
            ui.horizontal_wrapped(|ui| {
                for rgb in state.recent.iter().copied() {
                    let label = as_hex(rgb);
                    let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(&label).color(crate::ui_style::contrast_ink(fill)),
                            )
                            .fill(fill),
                        )
                        .on_hover_text(&label)
                        .clicked()
                    {
                        chosen = Some((rgb, true));
                    }
                }
            });
        },
    );
    if let Some((rgb, _)) = chosen {
        state.hex = as_hex(rgb);
        state.invalid = false;
    }
    if !ui.input(|i| i.pointer.any_down()) {
        if let Some(rgb) = state.picker_pending.take() {
            remember(&mut state.recent, rgb);
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, state));
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eyedropper_recovers_every_possible_channel_at_each_ceiling() {
        for cap in 1..=RGB_MAX_BRIGHTNESS {
            for c in 0..=cap {
                let sampled = tone([c; 3], cap).unwrap();
                assert_eq!(
                    sampled.map(|v| (u16::from(v) * u16::from(cap) / 255) as u8),
                    [c; 3]
                );
            }
        }
        assert_eq!(tone([0; 3], 0), None);
        assert_eq!(tone([31; 3], 30), None);
    }

    #[test]
    fn strict_hex_input() {
        assert_eq!(parse_hex("#12aB34"), Some([0x12, 0xab, 0x34]));
        assert_eq!(parse_hex("0000FF"), Some([0, 0, 255]));
        for invalid in [
            "",
            "#fff",
            "1234567",
            " 123456",
            "##123456",
            "１２３４５６",
            "12345g",
        ] {
            assert_eq!(parse_hex(invalid), None);
        }
    }
    #[test]
    fn recent_is_unique_and_bounded() {
        let mut recent = Vec::new();
        for n in 0..8 {
            remember(&mut recent, [n, 0, 0]);
        }
        assert_eq!(recent.len(), RECENT_LIMIT);
        remember(&mut recent, [4, 0, 0]);
        assert_eq!(recent[0], [4, 0, 0]);
        assert_eq!(recent.iter().filter(|c| **c == [4, 0, 0]).count(), 1);
    }
}
