use super::super::ak820_rgb_palette::tools::{lighting_switch, percent, percent_control};
use super::*;
use crate::ak820_rgb::{rgb_to_hsv, LED_COUNT, RGB_MAX_BRIGHTNESS};
use crate::ak820_rgb_builtin::{label, Builtin};
use crate::ui_style::modern_dropdown_select_sized;

fn model(value: &RgbSettingsState) -> Builtin {
    Builtin {
        effect: value.effect,
        hue: value.hue,
        saturation: value.saturation,
        brightness: value.brightness,
        speed: value.speed,
    }
}

fn picker_rgb(fx: Builtin) -> [u8; 3] {
    crate::ak820_rgb_builtin::hsv([fx.hue, fx.saturation, fx.brightness])
        .map(|v| (u16::from(v) * 255 / u16::from(RGB_MAX_BRIGHTNESS)) as u8)
}

fn picker_edit(value: &mut RgbSettingsState, rgb: [u8; 3]) {
    let [h, s, v] = rgb_to_hsv(rgb);
    // A black swatch should not lose the old hue when brightness returns.
    if v != 0 {
        if s != 0 {
            value.hue = h;
        }
        value.saturation = s;
    }
    value.brightness = ((u16::from(v) * u16::from(value.max_brightness) + 127) / 255) as u8;
}

impl EntropyApp {
    /// Switch on a visible effect in one request. A palette owns its own colors.
    fn ak820_select_builtin(&mut self, ctx: &egui::Context, mode: u16) {
        let state = self.ak820_rgb_display_value();
        if mode == state.effect {
            return;
        }
        let light_up = mode > 1 && state.brightness == 0 && state.effect == 0;
        if light_up && !self.ak820_demo {
            self.queue_ak820_rgb(ctx, |value| {
                value.effect = mode;
                value.brightness = 96;
            });
        } else {
            self.set_rgb_effect(ctx, mode);
            if light_up {
                self.set_rgb_brightness(ctx, 96);
            }
        }
    }

    fn ak820_rgb_display_value(&self) -> &RgbSettingsState {
        self.rgb_draft
            .as_ref()
            .or_else(|| self.active_rgb_request())
            .filter(|request| request.generation == self.connection_generation)
            .map(|r| &r.value)
            .or_else(|| self.deferred_builtin())
            .unwrap_or(&self.rgb_settings)
    }
    pub(super) fn draw_ak820_builtin_lighting(
        &mut self,
        ui: &mut egui::Ui,
        can_write: bool,
        ru: bool,
    ) {
        let key = ui.make_persistent_id(("ak820-built-in", self.connection_generation));
        let running = self.ak820_rgb_scene_running();
        let state = self.ak820_rgb_display_value().clone();
        let mut fx = model(&state);
        let mut enabled = fx.effect != 0;
        let active = if enabled {
            fx.effect
        } else {
            state.last_enabled_effect
        };
        // Direct is a separate palette. Users reach it by starting a scene
        // or reading the keyboard palette, rather than a blank effect.
        let mut modes: Vec<u16> = crate::ak820_current::RGB_MODES
            .iter()
            .copied()
            .filter(|m| *m != 0 && (*m != 1 || active == 1) && state.supported_effects.contains(m))
            .collect();
        if modes.is_empty() {
            modes.push(2);
        }
        let current = modes.iter().position(|m| *m == active).unwrap_or(0);
        let labels: Vec<_> = modes.iter().map(|m| label(*m, ru).to_string()).collect();
        let w = ui.available_width();
        let narrow = w < 500.;
        ui.add_space(if narrow { 2. } else { 6. });
        ui.add_enabled_ui(can_write && !running, |ui| {
            ui.horizontal_wrapped(|ui| {
                if narrow { ui.spacing_mut().item_spacing.x = 4.; }
                ui.set_min_height(34.);
                lighting_switch(
                    ui,
                    key.with("on"),
                    &mut enabled,
                    egui::vec2(44., 24.),
                    if ru {
                        "Включить подсветку"
                    } else {
                        "Enable lighting"
                    },
                );
                if enabled != (fx.effect != 0) {
                    let next = if enabled { modes[current] } else { 0 };
                    self.ak820_select_builtin(ui.ctx(), next);
                }
                if let Some(i) = modern_dropdown_select_sized(
                    ui,
                    key.with("mode"),
                    &labels,
                    current,
                    (w * 0.30).clamp(if narrow { 112. } else { 150. }, 236.),
                    34.,
                    13.,
                )
                .1
                {
                    self.ak820_select_builtin(ui.ctx(), modes[i]);
                }
                if active != 1 {
                    ui.add_space(4.);
                    ui.add_enabled_ui(enabled, |ui| {
                        ui.horizontal(|ui| {
                            let mut rgb = picker_rgb(fx);
                            if ui
                                .color_edit_button_srgb(&mut rgb)
                                .on_hover_text(if ru {
                                    "Выбрать цвет"
                                } else {
                                    "Choose a color"
                                })
                                .changed()
                            {
                                if self.ak820_demo {
                                    picker_edit(&mut self.rgb_settings, rgb);
                                } else {
                                    self.queue_ak820_rgb(ui.ctx(), |v| picker_edit(v, rgb));
                                }
                            }
                            let before = fx.brightness;
                            percent_control(
                                ui,
                                if ru { "Яркость" } else { "Brightness" },
                                &mut fx.brightness,
                                RGB_MAX_BRIGHTNESS,
                                if narrow { (w * 0.7 - 206.).clamp(46., 130.) }
                                else { (w * 0.7 - 291.).clamp(76., 280.) },
                                narrow,
                            );
                            if fx.brightness != before {
                                self.set_rgb_brightness(ui.ctx(), fx.brightness);
                            }
                        });
                    });
                }
            });
        });
        ui.add_space(7.);
        let elapsed_ms = ui.input(|i| (i.time * 1000.) as u64);
        let tap_id = key.with("pulses");
        let mut taps = ui
            .ctx()
            .data(|d| d.get_temp::<[Option<u64>; LED_COUNT]>(tap_id))
            .unwrap_or([None; LED_COUNT]);
        let reactive = !running && fx.effect == 31;
        let preview = if running {
            self.ak820_rgb_scene_preview()
        } else if fx.effect == 1 {
            self.ak820_rgb_current_capture()
                .map(|s| s.hsv.map(crate::ak820_rgb_builtin::hsv))
        } else {
            fx.frame(elapsed_ms, &taps).ok()
        };
        if let Some(i) = self.ak820_paint_keyboard(ui, key, preview, reactive.then_some(&[])) {
            taps[i] = Some(elapsed_ms);
            ui.ctx().data_mut(|d| d.insert_temp(tap_id, taps));
            ui.ctx().request_repaint();
        }
        let fading = reactive
            && taps
                .into_iter()
                .flatten()
                .any(|at| elapsed_ms.saturating_sub(at) < fx.reactive_duration());
        if !running && (matches!(fx.effect, 6 | 13 | 14) || fading) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(if fading {
                    32
                } else {
                    65
                }));
        }
        ui.add_space(7.);
        if running {
            ui.weak(if ru {
                "Остановите сцену, чтобы выбрать встроенный эффект."
            } else {
                "Stop the scene to choose a built-in effect."
            });
            return;
        }
        if fx.effect == 1 {
            if self.ak820_demo {
                ui.weak(if ru {
                    "Для отдельных клавиш выберите «Сцены»."
                } else {
                    "Open Scenes to color individual keys."
                });
            } else {
                ui.weak(if ru {
                    "Видны цвета последнего чтения. Для редактирования откройте «Сцены»."
                } else {
                    "Shows the last colors read. Open Scenes to edit per-key lighting."
                });
                if crate::ui_style::icon_button(
                    ui, crate::ui_icons::Icon::RefreshCw,
                    if ru {
                        "Прочитать цвета"
                    } else {
                        "Read colors"
                    },
                    egui::vec2(160., 32.),
                    self.ak820_rgb_controls_ready(),
                )
                .clicked()
                {
                    self.ak820_rgb_palette_request(ui.ctx(), None);
                }
            }
        } else if matches!(fx.effect, 6 | 13 | 14 | 31) {
            ui.add_enabled_ui(can_write, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if reactive {
                        ui.label(if ru {
                            "Затухание"
                        } else {
                            "Fade time"
                        });
                        let names = if ru {
                            ["2 с", "1 с", "0,5 с", "0,25 с"]
                        } else {
                            ["2 s", "1 s", "0.5 s", "0.25 s"]
                        }
                        .map(String::from);
                        if let Some(i) = crate::ui_style::settings_segmented_control(
                            ui,
                            key.with("fade"),
                            &names,
                            usize::from(fx.speed >> 6),
                            egui::vec2(246., 32.),
                        ) {
                            self.set_rgb_speed(ui.ctx(), (i as u8) << 6);
                        }
                        ui.weak(if ru {
                            "Нажмите на клавиши на экране."
                        } else {
                            "Click keys to preview."
                        });
                    } else {
                        let before = fx.speed;
                        percent(
                            ui,
                            if ru { "Скорость" } else { "Speed" },
                            &mut fx.speed,
                            255,
                            (w * 0.33).clamp(92., 245.),
                        );
                        if fx.speed != before {
                            self.set_rgb_speed(ui.ctx(), fx.speed);
                        }
                    }
                });
            });
        }
        if !self.ak820_demo && !self.ak820_read_only_for_display() {
            ui.add_space(6.);
            let ready = can_write
                && self.active_rgb_request().is_none()
                && self.rgb_draft.is_none()
                && self.ak820_rgb_controls_ready();
            if crate::ui_style::icon_button(
                ui, crate::ui_icons::Icon::Save,
                if ru {
                    "Сохранить в клавиатуре"
                } else {
                    "Save to keyboard"
                },
                egui::vec2(198., 32.),
                ready,
            )
            .clicked()
            {
                self.queue_ak820_builtin(ui.ctx(), true, |_| {});
            }
            if active == 1 {
                ui.weak(if ru {
                    "Цвета отдельных клавиш хранятся в сцене на компьютере."
                } else {
                    "Per-key colors belong to the scene on this computer."
                });
            }
            return;
        }
        let note = match (ru, self.ak820_demo, enabled) {
            (true, _, false) => "Подсветка выключена.",
            (false, _, false) => "Lighting is off.",
            (true, true, _) => "В примере изменения видны только на экране.",
            (false, true, _) => "In this demo, changes appear only on screen.",
            (true, false, _) => "Эффект действует до отключения клавиатуры.",
            (false, false, _) => "The effect lasts until the keyboard is disconnected.",
        };
        ui.weak(note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brightness_and_color_are_applied_together_and_black_preserves_the_hue() {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut s = EntropyApp::new_ak820_demo(&cc).rgb_settings.clone();
        picker_edit(&mut s, [0, 255, 0]);
        assert_eq!((s.brightness, s.saturation), (160, 255));
        assert!(picker_rgb(model(&s))[1] > 250);
        let hue = s.hue;
        picker_edit(&mut s, [0; 3]);
        assert_eq!((s.brightness, s.hue), (0, hue));
        picker_edit(&mut s, [128; 3]);
        assert_eq!((s.brightness, s.saturation), (80, 0));
    }
}
