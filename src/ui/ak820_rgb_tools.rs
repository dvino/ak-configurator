use super::*;
use crate::ak820_rgb::RGB_MAX_BRIGHTNESS;
use crate::ui_style::{
    modern_button, modern_dropdown_select_sized, modern_primary_button_with_font,
    settings_switch_sized_stable,
};

pub(in crate::app) fn button(ui: &mut egui::Ui, text: &str, w: f32, enabled: bool) -> bool {
    modern_button(ui, text, egui::vec2(w, 32.), enabled).clicked()
}

pub(in crate::app) fn lighting_primary(
    ui: &mut egui::Ui,
    text: &str,
    w: f32,
    enabled: bool,
) -> bool {
    modern_primary_button_with_font(ui, text, egui::vec2(w, 34.), w, 13., enabled).clicked()
}

pub(in crate::app) fn lighting_switch(
    ui: &mut egui::Ui,
    id: egui::Id,
    checked: &mut bool,
    size: egui::Vec2,
    label: &str,
) {
    let resp = settings_switch_sized_stable(ui, id, checked, size);
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *checked, label)
    });
    resp.on_hover_text(label);
}

pub(in crate::app) fn percent(ui: &mut egui::Ui, label: &str, val: &mut u8, limit: u8, width: f32) {
    let mut percent = (f32::from(*val) * 100. / f32::from(limit)).round();
    ui.horizontal(|ui| {
        let caption = ui.label(label);
        ui.spacing_mut().slider_width = width;
        if ui
            .add(
                egui::Slider::new(&mut percent, 0.0..=100.0)
                    .step_by(1.)
                    .show_value(false)
                    .trailing_fill(true),
            )
            .labelled_by(caption.id)
            .changed()
        {
            *val = (percent * f32::from(limit) / 100.).round() as u8;
        }
        ui.add_sized([43., 28.], egui::Label::new(format!("{percent:.0}%")));
    });
}

fn group_slots() -> [Vec<usize>; 6] {
    base_key_groups().map(|g| {
        g.iter()
            .filter_map(|&(row, col)| slot_for_matrix(row, col))
            .collect()
    })
}

impl Editor {
    pub(super) fn choose_key(&mut self, index: usize, mods: egui::Modifiers) {
        if index >= LED_COUNT {
            return;
        }
        if let Some(anchor) = self.anchor.filter(|_| mods.shift) {
            // The mapping follows the physical rows left to right.
            self.selected = (anchor.min(index)..=anchor.max(index)).collect();
        } else {
            if mods.ctrl || mods.command {
                if self.selected.contains(&index) {
                    self.selected.retain(|i| *i != index);
                } else {
                    self.selected.push(index);
                    self.selected.sort_unstable();
                }
            } else if self.selected == [index] {
                self.selected.clear();
            } else {
                self.selected = vec![index];
            }
            self.anchor = Some(index);
        }
    }

    fn group_picker(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool, width: f32) {
        let groups = group_slots();
        let mut labels = if ru {
            [
                "Все клавиши",
                "WASD",
                "Стрелки",
                "F1 – F12",
                "Цифры",
                "Модификаторы",
                "Навигация",
                "Снять выбор",
            ]
        } else {
            [
                "All keys",
                "WASD",
                "Arrows",
                "F1 – F12",
                "Number row",
                "Modifiers",
                "Navigation",
                "Clear selection",
            ]
        }
        .map(String::from)
        .to_vec();
        let current = if self.selected.len() == LED_COUNT {
            0
        } else if let Some(i) = groups
            .iter()
            .position(|g| !g.is_empty() && normalized_mask(g) == self.selected)
        {
            i + 1
        } else {
            labels.push(match (ru, self.selected.len()) {
                (true, 0) => "Группа клавиш".into(),
                (false, 0) => "Select keys".into(),
                (true, n) => format!("Выбрано  ·  {n}"),
                (false, n) => format!("Selected  ·  {n}"),
            });
            labels.len() - 1
        };
        if let Some(i) = modern_dropdown_select_sized(ui, id, &labels, current, width, 34., 13.).1 {
            self.selected = match i {
                0 => (0..LED_COUNT).collect(),
                1..=6 => normalized_mask(&groups[i - 1]),
                7 => Vec::new(),
                _ => return,
            };
            self.anchor = self.selected.first().copied();
        }
    }

    pub(super) fn paint_bar(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool) -> bool {
        let mut history = false;
        let width = ui.available_width();
        let compact = width < 630.;
        let mut brush = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 34.;
            ui.spacing_mut().item_spacing.x = if compact { 4. } else { 7. };
            self.group_picker(ui, id.with("select"), ru, (width * 0.24).clamp(136., 190.));
            // Paint with one click. The custom picker has no alpha channel.
            let has_selection = !self.selected.is_empty();
            let colors = [
                ([252, 77, 107], "Красный", "Red"),
                ([255, 151, 35], "Оранжевый", "Orange"),
                ([255, 218, 49], "Жёлтый", "Yellow"),
                ([24, 212, 159], "Мята", "Mint"),
                ([50, 155, 255], "Синий", "Blue"),
                ([140, 90, 255], "Фиолетовый", "Violet"),
                ([253, 253, 255], "Белый", "White"),
                (
                    [0, 0, 0],
                    "Погасить выбранные клавиши",
                    "Turn off selected keys",
                ),
            ];
            let side = if compact { 22. } else { 26. };
            ui.add_enabled_ui(has_selection, |ui| {
                ui.horizontal(|ui| {
                    for (rgb, russian, english) in colors {
                        let (r, resp) =
                            ui.allocate_exact_size(egui::vec2(side, 34.), egui::Sense::click());
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::Button,
                                ui.is_enabled(),
                                if ru { russian } else { english },
                            )
                        });
                        let radius = if resp.hovered() {
                            side * 0.49
                        } else {
                            side * 0.424
                        };
                        let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        ui.painter().circle(
                            r.center(),
                            radius,
                            fill,
                            Stroke::new(1., ui.visuals().widgets.noninteractive.bg_stroke.color),
                        );
                        if resp.hovered() || resp.has_focus() {
                            ui.painter().circle_stroke(
                                r.center(),
                                radius + 1.5,
                                Stroke::new(1., ui.visuals().text_color()),
                            );
                        }
                        if resp.clicked() {
                            brush = Some(rgb);
                        }
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(if ru { russian } else { english });
                    }
                    if ui
                        .color_edit_button_srgb(&mut self.draft)
                        .on_hover_text(if ru {
                            "Свой цвет"
                        } else {
                            "Custom color"
                        })
                        .changed()
                    {
                        brush = Some(self.draft);
                    }
                });
            });
            let remaining = ui.available_size_before_wrap().x;
            if remaining > 92. {
                ui.add_space(remaining - 92.);
            }
            for (redo, text, label) in [
                (false, "↶", if ru { "Отменить" } else { "Undo" }),
                (true, "↷", if ru { "Повторить" } else { "Redo" }),
            ] {
                let enabled = if redo {
                    !self.redo.is_empty()
                } else {
                    !self.undo.is_empty()
                };
                if modern_button(ui, text, egui::vec2(38., 32.), enabled)
                    .on_hover_text(label)
                    .clicked()
                {
                    history = if redo {
                        self.redo_scene()
                    } else {
                        self.undo_scene()
                    };
                }
            }
        });
        if let Some(rgb) = brush {
            if self.scene.paint(&self.selected, Rgb(rgb)).is_ok() {
                self.draft = rgb;
            }
        }
        history
    }
    pub(super) fn choose_look(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool, width: f32) {
        let mut labels: Vec<_> = Look::ALL.iter().map(|l| l.label(ru).to_string()).collect();
        labels.push(
            if ru {
                "Без эффектов"
            } else {
                "No effects"
            }
            .into(),
        );
        let index = Look::ALL
            .iter()
            .position(|l| l.with_limits(&self.scene) == self.scene)
            .unwrap_or_else(|| {
                if !self.scene.layers.is_empty() {
                    labels.push(
                        if ru {
                            "Своя сцена"
                        } else {
                            "Custom scene"
                        }
                        .into(),
                    );
                }
                labels.len() - 1
            });
        if let Some(i) = modern_dropdown_select_sized(ui, id, &labels, index, width, 34., 13.).1 {
            if let Some(look) = Look::ALL.get(i) {
                self.scene = look.with_limits(&self.scene);
            } else if i == Look::ALL.len() {
                self.scene.layers.clear();
            }
            self.active_layer = 0;
        }
    }

    pub(super) fn scenes_header(
        &mut self,
        app: &mut EntropyApp,
        ui: &mut egui::Ui,
        id: egui::Id,
        ru: bool,
    ) {
        let w = ui.available_width();
        let look = (w * 0.28).clamp(146., 224.);
        ui.horizontal(|ui| {
            self.choose_look(ui, id.with("look"), ru, look);
            ui.add_space(6.);
            let playing = app.ak820_rgb_scene_running();
            let offset = if playing { 0. } else { 130. };
            percent(
                ui,
                if ru { "Яркость" } else { "Brightness" },
                &mut self.scene.base.brightness,
                RGB_MAX_BRIGHTNESS,
                (w - look - offset - 160.).clamp(88., 340.),
            );
            if !playing {
                let remaining = ui.available_size_before_wrap().x;
                if remaining > 124. {
                    ui.add_space(remaining - 124.);
                }
                if app.ak820_demo {
                    super::pause_button(ui, ru);
                } else if lighting_primary(
                    ui,
                    if ru { "Включить" } else { "Start" },
                    116.,
                    app.ak820_rgb_controls_ready() && self.scene.validate().is_ok(),
                ) {
                    app.ak820_rgb_scene_start(self.scene.clone());
                }
            }
        });
    }
}

/// Keep the second row small. Opening one tool closes the previous one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Detail {
    Layers,
    Schedule,
    Files,
}

impl Editor {
    pub(super) fn details(
        &mut self,
        app: &mut EntropyApp,
        ui: &mut egui::Ui,
        id: egui::Id,
        ru: bool,
    ) {
        use Detail::*;
        ui.horizontal_wrapped(|ui| {
            let tools = [
                (
                    Layers,
                    if ru {
                        format!("Слои · {}", self.scene.layers.len())
                    } else {
                        format!("Layers · {}", self.scene.layers.len())
                    },
                ),
                (
                    Schedule,
                    if ru {
                        "Ночной режим"
                    } else {
                        "Quiet hours"
                    }
                    .to_owned(),
                ),
                (Files, if ru { "Файлы" } else { "Files" }.to_owned()),
            ];
            let locked = self.file.is_some();
            for (p, name) in tools {
                let active = self.detail == Some(p);
                let label = format!("{name}  {}", if active { "⌃" } else { "⌄" });
                if button(ui, &label, if p == Schedule { 142. } else { 104. }, !locked) {
                    self.detail = if active { None } else { Some(p) };
                }
            }
            if !app.ak820_demo && !app.ak820_rgb_scene_running() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(
                        ui,
                        if ru { "Погасить" } else { "Lights off" },
                        102.,
                        app.ak820_rgb_controls_ready() && !locked,
                    ) {
                        app.ak820_rgb_scene_off();
                    }
                });
            }
        });
        if let Some(detail) = self.detail {
            ui.add_space(5.);
            match detail {
                Layers => self.layer_panel(ui, id, ru),
                Schedule => self.schedule_panel(ui, id, ru),
                Files => self.files_panel(app, ui, ru),
            }
        }
    }

    fn layer_panel(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool) {
        self.normalize_active_layer();
        let n = self.scene.layers.len();
        let names: Vec<_> = self
            .scene
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{} · {}", i + 1, l.name))
            .collect();
        ui.horizontal_wrapped(|ui| {
            if n > 0 {
                if let Some(i) = modern_dropdown_select_sized(
                    ui,
                    id.with("layer"),
                    &names,
                    self.active_layer,
                    (ui.available_width() * 0.32).clamp(136., 244.),
                    34.,
                    13.,
                )
                .1
                {
                    self.active_layer = i;
                }
                let layer = &mut self.scene.layers[self.active_layer];
                lighting_switch(
                    ui,
                    id.with("enabled"),
                    &mut layer.enabled,
                    egui::vec2(40., 22.),
                    if ru {
                        "Включить слой"
                    } else {
                        "Enable this layer"
                    },
                );
                if modern_button(ui, "↑", egui::vec2(36., 32.), self.active_layer > 0)
                    .on_hover_text(if ru {
                        "Рисовать раньше"
                    } else {
                        "Draw earlier"
                    })
                    .clicked()
                {
                    self.move_active_layer(-1);
                }
                if modern_button(ui, "↓", egui::vec2(36., 32.), self.active_layer + 1 < n)
                    .on_hover_text(if ru {
                        "Рисовать позже"
                    } else {
                        "Draw later"
                    })
                    .clicked()
                {
                    self.move_active_layer(1);
                }
                if button(ui, if ru { "Удалить" } else { "Remove" }, 90., true) {
                    self.scene.layers.remove(self.active_layer);
                    self.normalize_active_layer();
                }
            }
            if button(
                ui,
                if ru {
                    "+ Добавить слой"
                } else {
                    "+ New layer"
                },
                142.,
                n < 16,
            ) {
                let name = if ru {
                    format!("Слой {}", n + 1)
                } else {
                    format!("Layer {}", n + 1)
                };
                self.active_layer = self.scene.layers.len();
                self.scene.layers.push(Layer {
                    name,
                    mask: if self.selected.is_empty() {
                        (0..LED_COUNT).collect()
                    } else {
                        normalized_mask(&self.selected)
                    },
                    color: Rgb(self.draft),
                    color2: Rgb([28, 201, 187]),
                    period_ms: 3500,
                    ..Layer::default()
                });
            }
        });
        let Some(layer) = self.scene.layers.get_mut(self.active_layer) else {
            ui.weak(if ru {
                "Выберите клавиши и добавьте первый эффект."
            } else {
                "Select keys and add the first effect."
            });
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let effects = [
                Effect::Solid,
                Effect::Gradient,
                Effect::Wave,
                Effect::Breathing,
                Effect::Rain,
            ];
            let labels = effects.map(|effect| effect_label(effect, ru).to_string());
            let i = effects.iter().position(|v| *v == layer.effect).unwrap_or(0);
            if let Some(i) =
                modern_dropdown_select_sized(ui, id.with("fx"), &labels, i, 146., 34., 13.).1
            {
                layer.effect = effects[i];
            }
            ui.color_edit_button_srgb(&mut layer.color.0)
                .on_hover_text(if ru {
                    "Первый цвет"
                } else {
                    "First color"
                });
            if matches!(layer.effect, Effect::Gradient | Effect::Rain | Effect::Wave) {
                ui.color_edit_button_srgb(&mut layer.color2.0)
                    .on_hover_text(if ru {
                        "Второй цвет"
                    } else {
                        "Second color"
                    });
                let axes = [Axis::Horizontal, Axis::Vertical];
                let labels = axes.map(|a| axis_label(a, ru).to_string());
                if let Some(i) = modern_dropdown_select_sized(
                    ui,
                    id.with("axis"),
                    &labels,
                    usize::from(layer.axis == Axis::Vertical),
                    166.,
                    34.,
                    13.,
                )
                .1
                {
                    layer.axis = axes[i];
                }
            }
            if matches!(
                layer.effect,
                Effect::Wave | Effect::Rain | Effect::Breathing
            ) {
                let cycle = ui.label(if ru { "Цикл" } else { "Cycle" });
                let mut secs = layer.period_ms as f32 / 1000.;
                if ui
                    .add(
                        egui::DragValue::new(&mut secs)
                            .range(0.25..=60.)
                            .speed(0.05)
                            .suffix(if ru { " с" } else { " s" }),
                    )
                    .labelled_by(cycle.id)
                    .changed()
                {
                    layer.period_ms = (secs * 1000.).round() as u32;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            percent(
                ui,
                if ru { "Плотность" } else { "Opacity" },
                &mut layer.opacity,
                255,
                110.,
            );
            ui.label(if ru {
                format!("Клавиш · {}", layer.mask.len())
            } else {
                format!("Keys · {}", layer.mask.len())
            });
            if button(
                ui,
                if ru {
                    "По выбору"
                } else {
                    "Use selection"
                },
                116.,
                !self.selected.is_empty(),
            ) {
                layer.mask = normalized_mask(&self.selected);
            }
            if button(ui, if ru { "Все" } else { "All" }, 58., true) {
                layer.mask = (0..LED_COUNT).collect();
            }
        });
        ui.horizontal_wrapped(|ui| {
            let name = ui.label(if ru { "Название" } else { "Layer name" });
            ui.add(
                egui::TextEdit::singleline(&mut layer.name)
                    .char_limit(64)
                    .desired_width(200.),
            )
            .labelled_by(name.id);
            if let Some((i, _)) = layer
                .name
                .char_indices()
                .find(|(i, c)| *i + c.len_utf8() > 64)
            {
                layer.name.truncate(i);
            }
            layer.name.retain(|c| !c.is_control());
        });
    }

    fn schedule_panel(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool) {
        let mut enabled = self.scene.quiet_hours.is_some();
        let mut q = self.scene.quiet_hours.clone().unwrap_or(QuietHours {
            start_minute: 22 * 60,
            end_minute: 7 * 60,
            brightness: 32,
        });
        ui.horizontal_wrapped(|ui| {
            let label = if ru {
                "Приглушать свет"
            } else {
                "Dim lighting"
            };
            lighting_switch(
                ui,
                id.with("quiet"),
                &mut enabled,
                egui::vec2(40., 22.),
                label,
            );
            ui.label(label);
            if enabled {
                for (m, local, english) in [
                    (&mut q.start_minute, "с", "from"),
                    (&mut q.end_minute, "до", "to"),
                ] {
                    ui.label(if ru { local } else { english });
                    let (mut h, mut min) = (*m / 60, *m % 60);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        ui.add(
                            egui::DragValue::new(&mut h)
                                .range(0..=23)
                                .custom_formatter(|n, _| format!("{n:02.0}")),
                        )
                        .on_hover_text(if ru {
                            format!("Часы · {local}")
                        } else {
                            format!("Hours · {english}")
                        });
                        ui.label(":");
                        ui.add(
                            egui::DragValue::new(&mut min)
                                .range(0..=59)
                                .custom_formatter(|n, _| format!("{n:02.0}")),
                        )
                        .on_hover_text(if ru {
                            format!("Минуты · {local}")
                        } else {
                            format!("Minutes · {english}")
                        });
                    });
                    *m = h * 60 + min;
                }
            }
        });
        if enabled {
            percent(
                ui,
                if ru {
                    "Предел яркости"
                } else {
                    "Brightness limit"
                },
                &mut q.brightness,
                RGB_MAX_BRIGHTNESS,
                172.,
            );
            if q.start_minute == q.end_minute {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    if ru {
                        "Укажите разное время начала и окончания."
                    } else {
                        "Start and end times must be different."
                    },
                );
            }
        }
        self.scene.quiet_hours = enabled.then_some(q);
    }
}
