//! Scene v3 controls. Leave plain layers on the v2 path until a control changes.
use super::*;
use crate::ak820_rgb_compositor::{Advanced, BlendMode};

fn store(layer: &mut Layer, advanced: Advanced) {
    layer.advanced = (advanced != Advanced::default()).then_some(advanced);
}

pub(super) fn set_effect(layer: &mut Layer, effect: Effect) {
    if layer.effect != effect {
        layer.effect = effect;
        if let Some(previous) = layer.advanced.take() {
            store(
                layer,
                Advanced {
                    blend: previous.blend,
                    ..Default::default()
                },
            );
        }
    }
}

/// Keep release positive even when the attack grows past the old end of the hold.
fn envelope(attack: u8, hold: u8) -> [u8; 3] {
    let attack = attack.clamp(1, 254);
    let hold = hold.min(254 - attack);
    [attack, hold, 255 - attack - hold]
}

fn wave(ui: &mut egui::Ui, v: &mut Advanced, ru: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(
            &mut v.wave_reverse,
            if ru {
                "В обратную сторону"
            } else {
                "Reverse direction"
            },
        );
        let name = ui.label(if ru { "Фаза" } else { "Phase" });
        ui.spacing_mut().slider_width = 132.;
        ui.add(
            egui::Slider::new(&mut v.wave_phase, 0..=511)
                .custom_formatter(|n, _| format!("{:.1}°", n * 360. / 512.))
                .custom_parser(|s| {
                    let degrees = s
                        .trim()
                        .trim_end_matches('°')
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()?;
                    degrees
                        .is_finite()
                        .then_some((degrees * 512. / 360.).round().rem_euclid(512.))
                }),
        )
        .labelled_by(name.id);
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().slider_width = 115.;
        let mut angle = v.wave_angle.unwrap_or(0);
        let mut width = v.wave_width.unwrap_or(100);
        let caption = ui.label(if ru { "Угол" } else { "Angle" });
        if ui
            .add(egui::Slider::new(&mut angle, -180..=180).suffix("°"))
            .labelled_by(caption.id)
            .changed()
        {
            v.wave_angle = (angle != 0).then_some(angle);
        }
        let caption = ui.label(if ru { "Ширина" } else { "Width" });
        if ui
            .add(egui::Slider::new(&mut width, 25..=400).suffix("%"))
            .labelled_by(caption.id)
            .changed()
        {
            v.wave_width = (width != 100).then_some(width);
        }
    });
}

fn insert_stop(v: &mut Advanced, layer: &Layer) {
    if v.gradient_colors.len() >= 3 {
        return;
    }
    if v.gradient_positions.is_empty() {
        let from = v.gradient_colors.last().copied().unwrap_or(layer.color.0);
        v.gradient_colors
            .push(std::array::from_fn(|i| from[i].midpoint(layer.color2.0[i])));
        return;
    }
    // Preserve existing positions by splitting the widest gap.
    let mut points = vec![0];
    points.extend_from_slice(&v.gradient_positions);
    points.push(255);
    let i = points
        .windows(2)
        .enumerate()
        .max_by_key(|(_, p)| p[1] - p[0])
        .unwrap()
        .0;
    let left = if i == 0 {
        layer.color.0
    } else {
        v.gradient_colors[i - 1]
    };
    let right = v.gradient_colors.get(i).copied().unwrap_or(layer.color2.0);
    v.gradient_colors
        .insert(i, std::array::from_fn(|c| left[c].midpoint(right[c])));
    v.gradient_positions
        .insert(i, points[i].midpoint(points[i + 1]));
}

fn gradient(ui: &mut egui::Ui, v: &mut Advanced, layer: &Layer, ru: bool) {
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(if ru {
            "Между крайними цветами"
        } else {
            "Intermediate stops"
        });
        for (index, stop) in v.gradient_colors.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.color_edit_button_srgb(stop).on_hover_text(if ru {
                    format!("Цвет {}", index + 2)
                } else {
                    format!("Color {}", index + 2)
                });
                let label = if ru {
                    format!("Удалить цвет {}", index + 2)
                } else {
                    format!("Remove color {}", index + 2)
                };
                if icon_only_button(ui, Icon::X, &label, egui::vec2(26., 26.), true).clicked() {
                    remove = Some(index);
                }
            });
        }
        if tool(
            ui,
            Icon::Plus,
            if ru { "Ещё цвет" } else { "Add stop" },
            112.,
            v.gradient_colors.len() < 3,
        ) {
            insert_stop(v, layer);
        }
    });
    if let Some(i) = remove {
        v.gradient_colors.remove(i);
        if !v.gradient_positions.is_empty() {
            v.gradient_positions.remove(i);
        }
    }
    if !v.gradient_colors.is_empty() {
        let mut custom = !v.gradient_positions.is_empty();
        if ui
            .checkbox(
                &mut custom,
                if ru {
                    "Положения цветов"
                } else {
                    "Custom positions"
                },
            )
            .changed()
        {
            let count = v.gradient_colors.len();
            v.gradient_positions = if custom {
                (1..=count).map(|i| (255 * i / (count + 1)) as u8).collect()
            } else {
                Vec::new()
            };
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().slider_width = 96.;
            for i in 0..v.gradient_positions.len() {
                let left = if i == 0 {
                    1
                } else {
                    v.gradient_positions[i - 1] + 1
                };
                let right = v.gradient_positions.get(i + 1).copied().unwrap_or(255) - 1;
                let label = ui.label(if ru {
                    format!("Цвет {}", i + 2)
                } else {
                    format!("Color {}", i + 2)
                });
                ui.add(
                    egui::Slider::new(&mut v.gradient_positions[i], left..=right)
                        .custom_formatter(|n, _| format!("{:.1}%", n * 100. / 255.))
                        .custom_parser(|s| {
                            let n = s
                                .trim()
                                .trim_end_matches('%')
                                .replace(',', ".")
                                .parse::<f64>()
                                .ok()?;
                            n.is_finite().then_some((n * 255. / 100.).round())
                        }),
                )
                .labelled_by(label.id);
            }
        });
    }
}

fn rain(ui: &mut egui::Ui, v: &mut Advanced, ru: bool) {
    ui.horizontal_wrapped(|ui| {
        let mut separate = v.rain_density.is_some();
        let name = if ru { "Полосы" } else { "Separate lanes" };
        if ui.checkbox(&mut separate, name).changed() {
            v.rain_density = separate.then_some(8);
        }
        if let Some(value) = v.rain_density.as_mut() {
            let caption = ui.label(if ru {
                "Число полос"
            } else {
                "Lane count"
            });
            ui.add(egui::DragValue::new(value).range(1..=16))
                .labelled_by(caption.id);
        }
        let mut length = v.rain_trail.unwrap_or(48);
        let caption = ui.label(if ru {
            "Длина следа"
        } else {
            "Trail length"
        });
        ui.spacing_mut().slider_width = 105.;
        if ui
            .add(egui::Slider::new(&mut length, 1..=255))
            .labelled_by(caption.id)
            .changed()
        {
            v.rain_trail = (length != 48).then_some(length);
        }
        let mut fade = v.rain_fade.unwrap_or(0);
        let caption = ui.label(if ru { "Затухание" } else { "Fade" });
        if ui
            .add(egui::Slider::new(&mut fade, 0..=100).suffix("%"))
            .labelled_by(caption.id)
            .changed()
        {
            v.rain_fade = (fade != 0).then_some(fade);
        }
    });
}

fn breathing(ui: &mut egui::Ui, v: &mut Advanced, period_ms: u32, ru: bool) {
    let mut custom = v.breathing.is_some();
    if ui
        .checkbox(
            &mut custom,
            if ru {
                "Настроить фазы"
            } else {
                "Custom envelope"
            },
        )
        .changed()
    {
        v.breathing = custom.then_some([96, 63, 96]);
    }
    let Some([mut rise, mut hold, _]) = v.breathing else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().slider_width = 115.;
        let ms = |value: u8| (u32::from(value) * period_ms + 127) / 255;
        let unit = if ru { "мс" } else { "ms" };
        let mut slider = |caption: &str, value: &mut u8, range| {
            let name = ui.label(format!("{caption} · {} {unit}", ms(*value)));
            ui.add(
                egui::Slider::new(value, range)
                    .show_value(false)
                    .trailing_fill(true),
            )
            .labelled_by(name.id);
        };
        slider(if ru { "Нарастание" } else { "Attack" }, &mut rise, 1..=254);
        hold = hold.min(254 - rise);
        slider(
            if ru { "Удержание" } else { "Hold" },
            &mut hold,
            0..=254 - rise,
        );
        let mut release = envelope(rise, hold)[2];
        slider(
            if ru { "Затухание" } else { "Release" },
            &mut release,
            1..=255 - rise,
        );
        v.breathing = Some([rise, 255 - rise - release, release]);
    });
}

pub(super) fn panel(ui: &mut egui::Ui, id: egui::Id, layer: &mut Layer, ru: bool) {
    egui::CollapsingHeader::new(if ru {
        "Смешивание и параметры эффекта"
    } else {
        "Blending and effect options"
    })
    .id_salt(id)
    .default_open(layer.advanced.is_some())
    .show(ui, |ui| {
        let mut v = layer.advanced.clone().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            use BlendMode::*;
            let modes = [Normal, Additive, Multiply, Screen];
            let labels = if ru {
                ["Обычный", "Сложение", "Умножение", "Экран"]
            } else {
                ["Normal", "Additive", "Multiply", "Screen"]
            }
            .map(String::from);
            ui.label(if ru { "Смешивание" } else { "Blend" });
            let current = modes.iter().position(|&b| b == v.blend).unwrap_or_default();
            if let Some(i) =
                modern_dropdown_select_sized(ui, id.with("blend"), &labels, current, 132., 32., 13.)
                    .1
            {
                v.blend = modes[i];
            }
            let reset = if ru {
                "Сбросить параметры эффекта"
            } else {
                "Reset effect options"
            };
            if icon_only_button(
                ui,
                Icon::RotateCcw,
                reset,
                egui::vec2(32., 32.),
                layer.advanced.is_some(),
            )
            .clicked()
            {
                v = Advanced::default();
            }
        });
        match layer.effect {
            Effect::Wave => wave(ui, &mut v, ru),
            Effect::Gradient => gradient(ui, &mut v, layer, ru),
            Effect::Rain => rain(ui, &mut v, ru),
            Effect::Breathing => breathing(ui, &mut v, layer.period_ms, ru),
            Effect::Solid | Effect::OpenRgb | Effect::Spectrum | Effect::Bass => {}
        }
        if layer.advanced.as_ref() != Some(&v) {
            store(layer, v);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insert_stop_preserves_placed_colors_and_splits_an_available_gap() {
        let mut a = Advanced {
            gradient_colors: vec![[25; 3], [47; 3]],
            gradient_positions: vec![1, 254],
            ..Default::default()
        };
        insert_stop(&mut a, &Layer::default());
        assert_eq!(a.gradient_positions, vec![1, 127, 254]);
        assert_eq!(a.gradient_colors, vec![[25; 3], [36; 3], [47; 3]]);
        let saved = a.clone();
        insert_stop(&mut a, &Layer::default());
        assert_eq!(a, saved);
    }
    #[test]
    fn change_effect_retains_only_blending_and_plain_layers_return_to_v2() {
        let mut layer = Layer {
            effect: Effect::Wave,
            ..Layer::default()
        };
        store(
            &mut layer,
            Advanced {
                wave_phase: 124,
                blend: BlendMode::Screen,
                ..Default::default()
            },
        );
        set_effect(&mut layer, Effect::Wave);
        assert_eq!(layer.advanced.as_ref().unwrap().wave_phase, 124);
        set_effect(&mut layer, Effect::Gradient);
        assert_eq!(
            layer.advanced,
            Some(Advanced {
                blend: BlendMode::Screen,
                ..Default::default()
            })
        );
        store(
            &mut layer,
            Advanced {
                gradient_colors: vec![[1, 2, 3]],
                ..Default::default()
            },
        );
        set_effect(&mut layer, Effect::Rain);
        assert!(layer.advanced.is_none());
        let scene = Scene {
            layers: vec![layer],
            ..Default::default()
        };
        assert!(scene.encode_preset().unwrap().contains("\"version\":2"));
    }

    #[test]
    fn every_envelope_edit_has_a_nonzero_attack_and_release() {
        for rise in 0..=255 {
            for hold in 0..=255 {
                let [a, h, r] = envelope(rise, hold);
                assert!(a > 0 && r > 0);
                assert_eq!(u16::from(a) + u16::from(h) + u16::from(r), 255);
            }
        }
    }
}
