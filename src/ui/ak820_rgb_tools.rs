use super::*;
use crate::ak820_rgb::RGB_MAX_BRIGHTNESS;
use crate::ak820_rgb_compositor::MAX_LAYERS;
use crate::ui_style::{
    icon_button, icon_only_button, modern_dropdown_select_sized, primary_icon_button,
    settings_switch_sized_stable,
};
use std::sync::LazyLock;
#[path = "ak820_rgb_colors.rs"]
mod colors;
#[path = "ak820_rgb_effect_controls.rs"]
mod effect_controls;
#[path = "ak820_rgb_stack.rs"]
mod stack;
pub(super) use stack::label as layer_label;

pub(in crate::app) fn tool(
    ui: &mut egui::Ui,
    icon: Icon,
    text: &str,
    w: f32,
    enabled: bool,
) -> bool {
    icon_button(ui, icon, text, egui::vec2(w, 32.), enabled).clicked()
}

pub(in crate::app) fn lighting_primary(
    ui: &mut egui::Ui,
    text: &str,
    w: f32,
    enabled: bool,
) -> bool {
    primary_icon_button(ui, Icon::Play, text, egui::vec2(w, 34.), enabled).clicked()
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
    percent_control(ui, label, val, limit, width, false);
}

pub(in crate::app) fn percent_control(ui: &mut egui::Ui, label: &str, val: &mut u8, limit: u8, width: f32, compact_brightness: bool) {
    let mut percent = (f32::from(*val) * 100. / f32::from(limit)).round();
    ui.horizontal(|ui| {
        let caption = if compact_brightness {
            let (rect, r) = ui.allocate_exact_size(egui::vec2(18., 24.), egui::Sense::hover());
            Icon::Sun.paint(ui, rect.center(), 16., ui.visuals().text_color());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
            r.on_hover_text(label)
        } else {
            ui.label(label)
        };
        ui.spacing_mut().slider_width = width;
        let dark = ui.visuals().dark_mode;
        ui.visuals_mut().selection.bg_fill = crate::ui_style::focus_color_for_accent(dark, app_accent());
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

// These groups describe the fixed factory legends. User edits and layer
// assignments do not move the physical key positions.
static GROUPS: LazyLock<[Vec<usize>; 6]> = LazyLock::new(|| {
    base_key_groups().map(|g| {
        let mut leds: Vec<_> = g
            .into_iter()
            .filter_map(|(row, col)| slot_for_matrix(row, col))
            .collect();
        leds.sort_unstable();
        leds
    })
});

static LOOKS: LazyLock<[Scene; Look::ALL.len()]> = LazyLock::new(|| Look::ALL.map(Look::scene));

pub(super) fn preset(look: Look) -> &'static Scene {
    &LOOKS[Look::ALL.iter().position(|&item| item == look).expect("complete preset list")]
}

pub(super) fn matching_look(scene: &Scene) -> Option<usize> {
    // with_limits() adopts the user's brightness and quiet hours.
    LOOKS
        .iter()
        .position(|look| look.base.colors == scene.base.colors && look.layers == scene.layers)
}

// A color edit changes only the chosen layer, including disabled or animated layers.
fn set_layer_color(scene: &mut Scene, active: usize, color: Rgb) -> bool {
    let Some(layer) = scene.layers.get_mut(active) else {
        return false;
    };
    if layer.effect == Effect::OpenRgb {
        return false;
    }
    layer.color = color;
    true
}

fn paint_base(scene: &mut Scene, keys: &[usize], color: Rgb) -> bool {
    if keys.is_empty() || keys.iter().any(|&key| key >= LED_COUNT)
        || keys.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return false;
    }
    for &key in keys { scene.base.colors[key] = color; }
    // Empty masks are valid. Keep every layer so its saved colors, blend, effects
    // and name survive when the whole selection is explicitly moved to the base.
    for layer in &mut scene.layers {
        layer.mask.retain(|key| keys.binary_search(key).is_err());
    }
    true
}

// Pinning is deliberately separate from editing: the new top layer can be
// removed or undone without changing the base or any existing layer masks.
fn pin_selection(
    scene: &mut Scene,
    selected: &[usize],
    color: Rgb,
    ru: bool,
) -> Result<usize, &'static str> {
    scene.pin(selected, color, ru)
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
        self.select_group_layer();
    }

    // One key follows the top visible layer. A group must match the entire
    // mask, or its next swatch only prepares a color for a new pinned layer.
    pub(super) fn select_group_layer(&mut self) {
        if self.selected.is_empty() {
            self.normalize_active_layer();
            return;
        }
        self.active_layer = self.scene.layers.iter().rposition(|layer| {
            layer.enabled
                && layer.opacity != 0
                && match self.selected.as_slice() {
                    [key] => layer.mask.contains(key),
                    keys => {
                        layer.mask.len() == keys.len()
                            && layer.mask.iter().all(|i| keys.binary_search(i).is_ok())
                    }
                }
        });
    }

    pub(super) fn sample_key(&mut self, ctx: &egui::Context, id: egui::Id, index: usize, cap: u8) {
        self.sampling = false;
        if let Some(rgb) = self
            .visible_frame
            .as_ref()
            .and_then(|frame| frame.get(index))
            .and_then(|&rgb| colors::tone(rgb, cap))
        {
            self.choose_color(rgb);
            colors::record(ctx, id.with("color-controls"), rgb);
        }
    }

    fn choose_color(&mut self, rgb: [u8; 3]) {
        self.sampling = false;
        self.draft = rgb;
        if let Some(index) = self.active_layer {
            set_layer_color(&mut self.scene, index, Rgb(rgb));
        }
    }

    fn color_target(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool, width: f32) {
        self.normalize_active_layer();
        if self.scene.layers.is_empty() {
            ui.add_sized(
                [width, 33.],
                egui::Label::new(if ru {
                    "Новый слой"
                } else {
                    "New layer"
                }),
            );
            return;
        }
        let mut labels: Vec<_> = self
            .scene
            .layers
            .iter()
            .enumerate()
            .rev()
            .map(|(i, layer)| {
                let state = match (layer.enabled, ru) {
                    (true, _) => "",
                    (false, true) => "выкл. ",
                    (false, false) => "off ",
                };
                let label = layer_label(layer, ru);
                format!("{} · {state}{label}", i + 1)
            })
            .collect();
        let top = labels.len() - 1;
        let selected = match self.active_layer {
            Some(i) => top - i,
            None => {
                labels.push(
                    if ru {
                        "Для закрепления"
                    } else {
                        "For pinning"
                    }
                    .to_owned(),
                );
                labels.len() - 1
            }
        };
        let (control, choice) =
            modern_dropdown_select_sized(ui, id, &labels, selected, width, 34., 13.);
        if let Some(choice) = choice {
            self.active_layer = top.checked_sub(choice);
        }
        let Some(active) = self.active_layer else {
            control.on_hover_text(if ru {
                "Свой слой для этого набора не найден. Закрепите цвет или выберите слой для правки."
            } else {
                "No layer matches these keys. Pin a color or choose a layer to edit."
            });
            return;
        };
        let layer = &self.scene.layers[active];
        control.on_hover_text(if ru {
            format!(
                "{} · Клавиш {}. Палитра меняет первый цвет этого слоя.",
                layer.name,
                layer.mask.len()
            )
        } else {
            format!(
                "{} · {} keys. Swatches change the first color of this layer.",
                layer.name,
                layer.mask.len()
            )
        });
    }

    fn group_picker(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool, width: f32) {
        let groups = &*GROUPS;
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
            .position(|g| !g.is_empty() && g == &self.selected)
        {
            i + 1
        } else {
            labels.push(match (ru, self.selected.len()) {
                (true, 0) => "Группы".into(),
                (false, 0) => "Select keys".into(),
                (true, n) => format!("Выбрано  ·  {n}"),
                (false, n) => format!("Selected  ·  {n}"),
            });
            labels.len() - 1
        };
        if let Some(i) = modern_dropdown_select_sized(ui, id, &labels, current, width, 34., 13.).1 {
            self.selected = match i {
                0 => (0..LED_COUNT).collect(),
                1..=6 => groups[i - 1].clone(),
                7 => Vec::new(),
                _ => return,
            };
            self.anchor = self.selected.first().copied();
            self.select_group_layer();
        }
    }

    fn history_buttons(&mut self, ui: &mut egui::Ui, ru: bool) -> bool {
        let mut history = false;
        let remaining = ui.available_size_before_wrap().x;
        if remaining > 96. {
            ui.add_space(remaining - 96.);
        }
        for (redo, icon, label) in [
            (
                false,
                Icon::Undo2,
                if ru {
                    "Отменить правку сцены"
                } else {
                    "Undo scene edit"
                },
            ),
            (
                true,
                Icon::Redo2,
                if ru {
                    "Повторить правку сцены"
                } else {
                    "Redo scene edit"
                },
            ),
        ] {
            let enabled = if redo {
                !self.redo.is_empty()
            } else {
                !self.undo.is_empty()
            };
            if icon_only_button(ui, icon, label, egui::vec2(36., 32.), enabled).clicked() {
                history = if redo {
                    self.redo_scene()
                } else {
                    self.undo_scene()
                };
            }
        }
        history
    }

    pub(super) fn paint_bar(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool, cap: u8) -> bool {
        let mut history = false;
        let width = ui.available_width();
        let compact = width < 910.;
        // The swatches and custom color popup form one indivisible row. egui
        // does not know its width when it begins an inner horizontal layout.
        let two_rows = width < 664.;
        let mut brush = None;
        let mut remember_brush = true;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 34.;
            ui.spacing_mut().item_spacing.x = 4.;
            self.group_picker(ui, id.with("select"), ru, if compact { 112. } else { 124. });
            self.color_target(
                ui,
                id.with("color-layer"),
                ru,
                if compact { 130. } else { 149. },
            );
            if two_rows {
                history = self.history_buttons(ui, ru);
                ui.end_row();
            }
            let custom_color = self
                .active_layer
                .and_then(|i| self.scene.layers.get(i))
                .filter(|layer| layer.effect != Effect::OpenRgb)
                .map_or(self.draft, |layer| layer.color.0);
            let colors = [
                ([252, 77, 107], "Красный", "Red"),
                ([255, 151, 35], "Оранжевый", "Orange"),
                ([255, 218, 49], "Жёлтый", "Yellow"),
                ([24, 212, 159], "Мята", "Mint"),
                ([50, 155, 255], "Синий", "Blue"),
                ([140, 90, 255], "Фиолетовый", "Violet"),
                ([253, 253, 255], "Белый", "White"),
                ([0, 0, 0], "Чёрный", "Black"),
            ];
            let side = ((width - 584.) / 8.).clamp(15., 20.);
            ui.horizontal(|ui| {
                for (rgb, russian, english) in colors {
                    let (r, resp) =
                        ui.allocate_exact_size(egui::vec2(side, 34.), egui::Sense::click());
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            ui.is_enabled(),
                            rgb == custom_color,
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
                    if rgb == custom_color {
                        Icon::Check.paint(
                            ui,
                            r.center(),
                            side * 0.72,
                            crate::ui_style::contrast_ink(fill),
                        );
                    }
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
                let pipette = if self.sampling {
                    if ru {
                        "Пипетка · Отменить (Esc)"
                    } else {
                        "Eyedropper · Cancel (Esc)"
                    }
                } else if ru {
                    "Пипетка · Взять цвет с клавиши"
                } else {
                    "Eyedropper · Sample a key"
                };
                let response = icon_only_button(
                    ui,
                    Icon::Pipette,
                    pipette,
                    egui::vec2(34., 32.),
                    self.visible_frame.is_some() && cap != 0,
                );
                if response.clicked() {
                    self.sampling = !self.sampling;
                    self.board_gesture = None;
                }
                if self.sampling {
                    ui.painter().rect_stroke(
                        response.rect.shrink(1.),
                        8.,
                        egui::Stroke::new(1.7, crate::ui_style::accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                let sample = match self.selected.as_slice() {
                    [key] => self
                        .visible_frame
                        .as_ref()
                        .and_then(|frame| frame.get(*key))
                        .and_then(|&rgb| colors::tone(rgb, cap)),
                    _ => None,
                };
                if let Some((rgb, remember)) =
                    colors::controls(ui, id.with("color-controls"), ru, custom_color, sample)
                {
                    brush = Some(rgb);
                    remember_brush = remember;
                }
            });
            let valid_selection = !self.selected.is_empty()
                && self.selected.last().is_some_and(|&last| last < LED_COUNT)
                && self.selected.windows(2).all(|pair| pair[0] < pair[1]);
            let can_pin = valid_selection && self.scene.layers.len() < MAX_LAYERS;
            let action = |ui: &mut egui::Ui, icon, label, size, enabled| {
                if compact {
                    icon_only_button(ui, icon, label, egui::vec2(34., 32.), enabled)
                } else {
                    icon_button(ui, icon, label, egui::vec2(size, 32.), enabled)
                }
            };
            if action(ui, Icon::Pin, if ru { "Закрепить" } else { "Pin color" }, 104., can_pin)
            .on_hover_text(if self.selected.is_empty() {
                if ru {
                    "Сначала выберите клавиши"
                } else {
                    "Select keys first"
                }
            } else if !valid_selection {
                if ru {
                    "Недопустимый выбор клавиш"
                } else {
                    "Invalid key selection"
                }
            } else if self.scene.layers.len() >= MAX_LAYERS {
                if ru {
                    "Уже есть 16 слоёв"
                } else {
                    "The scene already has 16 layers"
                }
            } else if ru {
                "Добавить сплошной слой поверх остальных. Действие можно отменить"
            } else {
                "Add a solid layer above the others. Remove it or undo to revert"
            })
            .clicked()
            {
                if let Ok(index) = pin_selection(
                    &mut self.scene,
                    &self.selected,
                    Rgb(brush.unwrap_or(custom_color)),
                    ru,
                ) {
                    self.active_layer = Some(index);
                }
            }
            let action_id = id.with("paint-base-confirm");
            if action(
                ui, Icon::Paintbrush, if ru { "В основу…" } else { "Paint base…" },
                112., valid_selection,
            ).on_hover_text(if ru {
                "Изменить основу и убрать выбранные клавиши из масок слоёв"
            } else {
                "Paint the base and remove selected keys from layer masks"
            }).clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(action_id, (self.scene.clone(), self.selected.clone(), brush.unwrap_or(custom_color))));
            }
            if !two_rows {
                history = self.history_buttons(ui, ru);
            }
        });
        if self.scene.layers.len() >= MAX_LAYERS {
            let text = if let Some(layer) = self.active_layer.and_then(|i| self.scene.layers.get(i)) {
                if layer.effect == Effect::OpenRgb {
                    if ru { "Лимит 16 слоёв. Выберите слой без OpenRGB для правки цвета.".to_owned() }
                    else { "16-layer limit. Choose a layer without OpenRGB to edit its color.".to_owned() }
                } else if ru { format!("Лимит 16 слоёв. Палитра меняет весь слой «{1}» · клавиш {0}.", layer.mask.len(), layer_label(layer, ru)) }
                else { format!("16-layer limit. Swatches change the whole layer “{1}” · {0} keys.", layer.mask.len(), layer_label(layer, ru)) }
            } else if ru {
                "Лимит 16 слоёв. Выберите существующий слой для правки его цвета.".to_owned()
            } else {
                "16-layer limit. Choose an existing layer to edit its color.".to_owned()
            };
            ui.label(egui::RichText::new(text).small());
        }
        let action_id = id.with("paint-base-confirm");
        let pending = ui.ctx().data(|d| d.get_temp::<(Scene, Vec<usize>, [u8; 3])>(action_id));
        if let Some((snapshot, keys, color)) = pending {
            if !ui.is_enabled() || snapshot != self.scene || keys != self.selected {
                ui.ctx().data_mut(|d| d.remove_temp::<(Scene, Vec<usize>, [u8; 3])>(action_id));
            } else {
                let modal = egui::Modal::new(action_id).show(ui.ctx(), |ui| {
                    ui.set_max_width(390.);
                    ui.heading(if ru { "Изменить основу?" } else { "Paint the base?" });
                    let rgb = format!("#{:02X}{:02X}{:02X}",color[0],color[1],color[2]);
                    ui.label(if ru {
                        format!("Клавиш выбрано {} · цвет {rgb}", keys.len())
                    } else {
                        format!("{} keys selected · {rgb}", keys.len())
                    });
                    ui.label(if ru {
                        "Из этих слоёв будут убраны выбранные клавиши"
                    } else {
                        "These layers will lose the selected keys"
                    });
                    egui::ScrollArea::vertical().max_height(150.).show(ui, |ui| {
                        let mut any = false;
                        for (i, layer) in snapshot.layers.iter().enumerate().rev() {
                            let count = layer.mask.iter().filter(|key| keys.binary_search(key).is_ok()).count();
                            if count == 0 { continue; }
                            any = true;
                            let total = layer.mask.len();
                            let change = match (ru, count == total) {
                                (true, true) => format!("все {total} · слой останется пустым"),
                                (false, true) => format!("all {total} · layer will be empty"),
                                (true, false) => format!("{count} из {total}"),
                                (false, false) => format!("{count} of {total}"),
                            };
                            ui.label(format!("{} · {} · {change}", i + 1, layer_label(layer, ru)));
                        }
                        if !any { ui.label(if ru { "Слои не изменятся" } else { "Layers will stay unchanged" }); }
                    });
                    ui.weak(if ru {
                        "Все изменения можно отменить одним действием."
                    } else {
                        "Undo restores all the changes in one step."
                    });
                    ui.horizontal_wrapped(|ui| (
                        tool(ui, Icon::X, if ru { "Отмена" } else { "Cancel" }, 106., true),
                        tool(ui, Icon::Paintbrush, if ru { "Изменить основу" } else { "Paint base" }, 168., true),
                    )).inner
                });
                if modal.inner.1 {
                    if paint_base(&mut self.scene, &keys, Rgb(color)) {
                        self.select_group_layer();
                    }
                }
                if modal.inner.0 || modal.inner.1 || modal.should_close() {
                    ui.ctx().data_mut(|d| d.remove_temp::<(Scene, Vec<usize>, [u8; 3])>(action_id));
                }
            }
        }
        if let Some(rgb) = brush {
            if remember_brush {
                colors::record(ui.ctx(), id.with("color-controls"), rgb);
            }
            self.choose_color(rgb);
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
        let index = matching_look(&self.scene).unwrap_or_else(|| {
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
        if let Some(i) = crate::ui_style::preset_dropdown(ui, id, &labels, index, width) {
            if let Some(look) = Look::ALL.get(i) {
                self.scene = look.with_limits(&self.scene);
            } else if i == Look::ALL.len() {
                self.scene.layers.clear();
            }
            self.reset_selection();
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
        let compact = w < 616.;
        let playing = app.ak820_rgb_scene_running();
        let look = (w * 0.31).clamp(112., 224.);
        let buttons = if playing { 0. } else if compact { 78. } else { 166. };
        ui.horizontal(|ui| {
            if compact {
                ui.spacing_mut().item_spacing.x = 4.;
            }
            self.choose_look(ui, id.with("look"), ru, look);
            let remaining = ui.available_size_before_wrap().x;
            let reserved = if compact { 82. } else { 146. };
            percent_control(
                ui,
                if ru { "Яркость" } else { "Brightness" },
                &mut self.scene.base.brightness,
                RGB_MAX_BRIGHTNESS,
                (remaining - buttons - reserved).clamp(52., 340.),
                compact,
            );
            if !playing {
                let remaining = ui.available_size_before_wrap().x;
                if remaining > buttons {
                    ui.add_space(remaining - buttons);
                }
                timeline::controls(ui, self, id, ru);
                if app.ak820_demo {
                    timeline::pause_control(ui, ru, compact);
                } else {
                    let enabled = self.preview_layers == 0
                        && !self.solo
                        && app.ak820_rgb_controls_ready()
                        && self.scene.validate().is_ok();
                    let title = if ru { "Включить" } else { "Start" };
                    let start = if compact {
                        icon_only_button(ui, Icon::Play, title, egui::vec2(34., 32.), enabled).clicked()
                    } else {
                        lighting_primary(ui, title, 116., enabled)
                    };
                    if start {
                        app.request_rgb_playback(ui.ctx(), self.scene.clone(), None, None);
                    }
                }
            }
        });
    }
}

/// Keep the second row small. Opening one tool closes the previous one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Detail {
    Stack,
    Layers,
    Library,
    Schedule,
    Files,
}

impl Editor {
    pub(super) fn details(&mut self, app: &mut EntropyApp, ui: &mut egui::Ui, ru: bool, stack_visible: bool) {
        use Detail::*;
        ui.horizontal_wrapped(|ui| {
            let supports_hints = !app.ak820_demo && app.ak820_display_image().is_some_and(|image| image.layer_status());
            let compact = ui.available_width() < if supports_hints { 810. } else if app.ak820_demo { 630. } else { 735. };
            if compact { ui.spacing_mut().item_spacing.x = 5.; }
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
                (Library, if ru { "Библиотека" } else { "Library" }.to_owned()),
                (Files, if ru { "Файлы" } else { "Files" }.to_owned()),
            ];
            let locked = self.file.is_some();
            for (p, name) in tools {
                let active = self.detail == Some(p) || (p == Layers && self.detail == Some(Stack));
                let icon = match p { Layers | Stack => Icon::Layers, Schedule => Icon::Moon, Files => Icon::FolderOpen, Library => Icon::Library };
                let size=egui::vec2(match p { Schedule => 136., Library => 120., Files => 90., Layers | Stack => 104. },32.);
                let response = if compact {
                    crate::ui_style::icon_only_toggle(ui, icon, &name, active, !locked)
                } else if active {
                    primary_icon_button(ui, icon, &name, size, !locked)
                } else {
                    icon_button(ui, icon, &name, size, !locked)
                };
                if response.clicked() {
                    self.detail = if active {
                        None
                    } else if p == Layers && !stack_visible && !self.scene.layers.is_empty() {
                        Some(Stack)
                    } else {
                        Some(p)
                    };
                }
            }
            if !app.ak820_rgb_scene_running() {
                let active = self.preview_layers != 0;
                let label = match (ru, active) {
                    (true, false) => "Примерить Fn",
                    (true, true) => "Скрыть Fn",
                    (false, false) => "Preview Fn",
                    (false, true) => "Hide Fn",
                };
                let icon=if active { Icon::EyeOff } else { Icon::Eye };
                let toggle = if compact {
                    crate::ui_style::icon_only_toggle(ui, icon, label, active, !locked).clicked()
                } else {
                    tool(ui, icon, label, 130., !locked)
                };
                if toggle {
                    self.solo = false;
                    self.preview_layers = if active { 0 } else { 1 << 1 };
                    ui.ctx().request_repaint();
                }
            }
            if supports_hints {
                let ready = app.ak820_rgb_hints_ready();
                let mut enabled = app.ak820_rgb_hint_enabled();
                let raw = app.ak820_rgb_sampled_layers();
                let label = if let Some(bits) = raw {
                    let layers = (0..6).filter(|i| bits & (1 << i) != 0)
                        .map(|i| i.to_string()).collect::<Vec<_>>().join("+");
                    format!("Fn · {}", if layers.is_empty() { "–" } else { &layers })
                } else if ru { "Авто Fn".into() } else { "Auto Fn".into() };
                let response = ui.add_enabled(ready && !locked, egui::Checkbox::new(&mut enabled, label));
                if response.changed() {
                    app.ak820_rgb_set_hints(enabled);
                }
                response.on_hover_text(match (ready, ru) {
                    (true, true) => "При передаче с ПК подсвечивать действия активных слоёв. Настройка действует до переподключения.",
                    (true, false) => "Highlight active layers during PC playback until the keyboard is reconnected.",
                    (false, true) => "Сначала прочитайте все шесть слоёв раскладки.",
                    (false, false) => "Read all six keymap layers first.",
                });
            }
            if !app.ak820_demo && !app.ak820_rgb_scene_running() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let title = if ru { "Погасить" } else { "Lights off" };
                    let ready = app.ak820_rgb_controls_ready() && !locked;
                    let off = if supports_hints || compact {
                        icon_only_button(ui, Icon::Power, title, egui::vec2(34., 32.), ready).clicked()
                    } else {
                        tool(ui, Icon::Power, title, 102., ready)
                    };
                    if off {
                        app.ak820_rgb_scene_off();
                    }
                });
            }
        });
        if self.preview_layers != 0 {
            ui.add_enabled_ui(self.file.is_none(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(if ru {
                        "Слои раскладки"
                    } else {
                        "Keymap layers"
                    });
                    for layer in 1..=5 {
                        let bit = 1 << layer;
                        let on = self.preview_layers & bit != 0;
                        if ui.selectable_label(on, layer.to_string()).clicked() {
                            self.preview_layers ^= bit;
                            ui.ctx().request_repaint();
                        }
                    }
                    ui.weak(if ru {
                        "Только на экране"
                    } else {
                        "Preview only"
                    });
                    if self.visible_frame.is_none() {
                        ui.weak(if ru {
                            "Нет полной раскладки для предпросмотра."
                        } else {
                            "A complete keymap is needed for this preview."
                        });
                    } else {
                        for (color, caption) in [
                            (
                                [0, 205, 215],
                                if ru {
                                    "Система и медиа"
                                } else {
                                    "System and media"
                                },
                            ),
                            ([214, 87, 226], "RGB"),
                            (
                                [169, 169, 169],
                                if ru {
                                    "Другие действия"
                                } else {
                                    "Other actions"
                                },
                            ),
                        ] {
                            let (area, _) =
                                ui.allocate_exact_size(egui::vec2(11., 15.), egui::Sense::hover());
                            ui.painter().circle_filled(
                                area.center(),
                                4.5,
                                egui::Color32::from_rgb(color[0], color[1], color[2]),
                            );
                            ui.label(caption);
                        }
                    }
                });
            });
        }
    }

    pub(super) fn properties(
        &mut self,
        app: &mut EntropyApp,
        ui: &mut egui::Ui,
        id: egui::Id,
        ru: bool,
        height: f32,
    ) {
        use Detail::*;
        if let Some(detail) = self.detail {
            if detail == Stack {
                self.layer_stack(ui, id, ru, height, app.ak820_rgb_scene_running());
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt(id.with(("properties", detail as u8)))
                .min_scrolled_height(78.)
                .max_height(height.max(78.))
                .auto_shrink([false, true])
                .show(ui, |ui| match detail {
                    Layers => self.layer_panel(ui, id, ru),
                    Stack => unreachable!("the layer list has its own scroll area"),
                    Schedule => self.schedule_panel(ui, id, ru),
                    Files => self.files_panel(app, ui, ru),
                    Library => library_ui::show(self, app, ui, id.with("library"), ru),
                });
        }
    }

    fn layer_panel(&mut self, ui: &mut egui::Ui, id: egui::Id, ru: bool) {
        self.normalize_active_layer();
        let n = self.scene.layers.len();
        ui.horizontal_wrapped(|ui| {
            ui.label(if ru {
                "Кисть слоя"
            } else {
                "Layer brush"
            });
            for (mode, icon, label) in [
                (
                    keyboard::MembershipMode::Select,
                    Icon::SquareDashedMousePointer,
                    if ru { "Выбор" } else { "Select" },
                ),
                (
                    keyboard::MembershipMode::Add,
                    Icon::Paintbrush,
                    if ru { "Добавить" } else { "Add" },
                ),
                (
                    keyboard::MembershipMode::Remove,
                    Icon::Eraser,
                    if ru { "Убрать" } else { "Remove" },
                ),
            ] {
                let available =
                    mode == keyboard::MembershipMode::Select || self.active_layer.is_some();
                if crate::ui_style::icon_toggle_button(
                    ui,
                    icon,
                    label,
                    self.membership_mode == mode,
                    available,
                )
                .on_hover_text(if ru {
                    "Проведите по клавишам. В режиме выбора можно обвести их рамкой."
                } else {
                    "Drag across keys. Select mode also supports a rectangle."
                })
                .clicked()
                {
                    self.membership_mode = mode;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if let Some(active) = self.active_layer {
                let current = &self.scene.layers[active];
                if tool(
                    ui,
                    Icon::Lasso,
                    if ru {
                        "Выбрать клавиши слоя"
                    } else {
                        "Select layer keys"
                    },
                    191.,
                    !current.mask.is_empty(),
                ) {
                    self.selected = normalized_mask(&current.mask);
                    self.anchor = self.selected.first().copied();
                }
                let layer = &mut self.scene.layers[active];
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
                // The selector lists the last painted layer at the top.
                if icon_only_button(
                    ui,
                    Icon::ArrowUp,
                    if ru {
                        "Поднять слой"
                    } else {
                        "Raise layer"
                    },
                    egui::vec2(36., 32.),
                    active + 1 < n,
                )
                .clicked()
                {
                    self.move_active_layer(1);
                }
                if icon_only_button(
                    ui,
                    Icon::ArrowDown,
                    if ru {
                        "Опустить слой"
                    } else {
                        "Lower layer"
                    },
                    egui::vec2(36., 32.),
                    active > 0,
                )
                .clicked()
                {
                    self.move_active_layer(-1);
                }
                if tool(
                    ui,
                    Icon::Copy,
                    if ru {
                        "Дублировать"
                    } else {
                        "Duplicate"
                    },
                    112.,
                    n < MAX_LAYERS,
                ) {
                    self.duplicate_layer();
                }
                if tool(
                    ui,
                    Icon::Trash2,
                    if ru { "Удалить" } else { "Remove" },
                    90.,
                    true,
                ) {
                    self.scene.layers.remove(active);
                    self.select_group_layer();
                }
            }
            if tool(
                ui,
                Icon::LayersPlus,
                if ru {
                    "Добавить слой"
                } else {
                    "New layer"
                },
                142.,
                n < MAX_LAYERS,
            ) {
                self.add_layer(ru);
            }
        });
        let Some(layer) = self.active_layer.and_then(|i| self.scene.layers.get_mut(i)) else {
            ui.weak(if ru {
                "Выберите слой для правки или добавьте новый."
            } else {
                "Select a layer to edit or add a new one."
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
                Effect::Spectrum,
                Effect::Bass,
                Effect::OpenRgb,
            ];
            let labels = effects.map(|effect| effect_label(effect, ru).to_string());
            let i = effects.iter().position(|v| *v == layer.effect).unwrap_or(0);
            if let Some(i) =
                modern_dropdown_select_sized(ui, id.with("fx"), &labels, i, 146., 34., 13.).1
            {
                effect_controls::set_effect(layer, effects[i]);
            }
            if layer.effect != Effect::OpenRgb {
                ui.color_edit_button_srgb(&mut layer.color.0).on_hover_text(
                    match (layer.effect.feeds().audio, ru) {
                        (true, true) => "Цвет на пике",
                        (true, false) => "Peak color",
                        (false, true) => "Первый цвет",
                        (false, false) => "First color",
                    },
                );
            }
            if matches!(
                layer.effect,
                Effect::Gradient | Effect::Rain | Effect::Wave | Effect::Bass | Effect::Spectrum
            ) {
                ui.color_edit_button_srgb(&mut layer.color2.0)
                    .on_hover_text(match (layer.effect.feeds().audio, ru) {
                        (true, true) => "Цвет при низком уровне; в тишине виден нижний слой",
                        (true, false) => "Low-level color; silence reveals the layer below",
                        (false, true) => "Второй цвет",
                        (false, false) => "Second color",
                    });
            }
            if matches!(
                layer.effect,
                Effect::Gradient | Effect::Rain | Effect::Wave | Effect::Spectrum
            ) {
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
                if ru {
                    "Непрозрачность"
                } else {
                    "Opacity"
                },
                &mut layer.opacity,
                255,
                110.,
            );
            ui.label(if ru {
                format!("Клавиш · {}", layer.mask.len())
            } else {
                format!("Keys · {}", layer.mask.len())
            });
            if tool(
                ui,
                Icon::SquareDashed,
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
            if tool(ui, Icon::Grid3x3, if ru { "Все" } else { "All" }, 58., true) {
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
        effect_controls::panel(ui, id.with(("parameters", self.active_layer)), layer, ru);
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

#[cfg(test)]
mod color_edit_tests {
    use super::*;

    #[test]
    fn paint_controls_fit_short_and_full_width_scenes_in_both_languages() {
        use egui_kittest::{Harness, kittest::Queryable};
        for ru in [false, true] {
            for width in [360., 372., 466., 600., 664., 752., 910., 1120.] {
                let mut h = Harness::builder()
                    .with_size(egui::vec2(width, 120.))
                    .with_context_setup(crate::install_editor_fonts)
                    .build_ui_state(
                        |ui, e: &mut Editor| {
                            e.paint_bar(ui, egui::Id::new("tools"), ru, 100);
                        },
                        Editor::default(),
                    );
                h.run();
                let labels = if ru {
                    ["Пипетка · Взять цвет с клавиши", "Свой цвет · HEX и недавние цвета",
                        "Отменить правку сцены", "Повторить правку сцены", "В основу…"]
                } else {
                    ["Eyedropper · Sample a key", "Custom color · HEX and recent colors",
                        "Undo scene edit", "Redo scene edit", "Paint base…"]
                };
                let rects = labels.map(|label| h.get_by_label(label).rect());
                for (i, &rect) in rects.iter().enumerate() {
                    assert!(rect.is_positive() && h.ctx.content_rect().contains_rect(rect),
                        "{} · {width} {rect:?}", labels[i]);
                    assert!(rects[..i].iter().all(|other| !other.intersects(rect)),
                        "{} · {width} {rects:?}", labels[i]);
                }
            }
        }
    }

    #[test]
    fn paint_base_changes_only_selected_keys_and_is_one_undoable_edit() {
        let mut editor = Editor::default();
        editor.scene.layers = vec![Layer { mask: vec![1, 2, 3], ..Layer::default() }, Layer { mask: vec![2, 4], enabled: false, ..Layer::default() }];
        let original = editor.scene.clone();
        assert!(paint_base(&mut editor.scene, &[1, 2], Rgb([9, 8, 7])));
        assert_eq!(editor.scene.layers[0].mask, vec![3]);
        assert_eq!(editor.scene.layers[1].mask, vec![4]);
        assert_eq!(editor.scene.base.colors[1], Rgb([9, 8, 7]));
        assert_eq!(editor.scene.base.colors[3], original.base.colors[3]);
        editor.push_undo(original.clone());
        assert!(editor.undo_scene());
        assert_eq!(editor.scene, original);
    }

    #[test]
    fn paint_base_preserves_emptied_layers_and_rejects_invalid_selection() {
        let mut scene = Scene::default();
        scene.layers = vec![Layer { mask: vec![1, 2], ..Layer::default() }];
        let original = scene.clone();
        for keys in [&[][..], &[1, 1][..], &[2, 1][..], &[LED_COUNT][..]] {
            assert!(!paint_base(&mut scene, keys, Rgb([1, 2, 3])));
            assert_eq!(scene, original);
        }
        assert!(paint_base(&mut scene, &[1, 2], Rgb([1, 2, 3])));
        let mut layer = original.layers[0].clone();
        layer.mask.clear();
        assert_eq!(scene.layers, [layer]);
        assert!(scene.validate().is_ok());
        let mut game = Look::Game.scene();
        let wasd = &GROUPS[0];
        let count = game.layers.len();
        assert!(paint_base(&mut game, wasd, Rgb([20, 40, 60])));
        assert_eq!(game.layers.len(), count);
        assert!(game.layers.iter().all(|l| l.mask.iter().all(|k| !wasd.contains(k))));
        assert!(game.validate().is_ok());
    }

    #[test]
    fn selecting_keys_finds_the_top_visible_layer_and_preserves_every_mask() {
        let mut editor = Editor {
            scene: Look::Game.scene(),
            ..Default::default()
        };
        let original = editor.scene.clone();
        let wasd = GROUPS[0].clone();
        assert_eq!(wasd.len(), 4);
        editor.choose_key(wasd[1], egui::Modifiers::NONE);
        assert_eq!(editor.active_layer, Some(1));
        editor.active_layer = Some(0);
        editor.selected = wasd.clone();
        editor.select_group_layer();
        assert_eq!(editor.active_layer, Some(1));
        assert_eq!(editor.scene, original);
        let pin = pin_selection(&mut editor.scene, &wasd, Rgb([100; 3]), false).unwrap();
        editor.select_group_layer();
        assert_eq!(editor.active_layer, Some(pin));
        editor.scene.layers[pin].enabled = false;
        editor.select_group_layer();
        assert_eq!(editor.active_layer, Some(1));
    }

    #[test]
    fn unmatched_selection_edits_only_the_pending_pin_color() {
        let mut editor = Editor {
            scene: Look::Game.scene(),
            active_layer: Some(1),
            ..Default::default()
        };
        let original = editor.scene.clone();
        editor.selected = GROUPS[2].clone();
        editor.select_group_layer();
        assert_eq!(editor.active_layer, None);
        editor.choose_color([222, 11, 33]);
        assert_eq!(editor.draft, [222, 11, 33]);
        assert_eq!(editor.scene, original);
        let pin = pin_selection(
            &mut editor.scene,
            &editor.selected,
            Rgb(editor.draft),
            false,
        )
        .unwrap();
        editor.active_layer = Some(pin);
        editor.push_undo(original.clone());
        assert!(editor.undo_scene());
        assert_eq!(editor.active_layer, None);
        editor.choose_color([0, 0, 0]);
        assert_eq!(editor.scene, original);
        assert!(editor.redo_scene());
        assert_eq!(editor.active_layer, Some(pin));
        assert_eq!(editor.scene.layers[pin].color, Rgb([222, 11, 33]));
        editor.scene.layers[0].enabled = false;
        editor.choose_key(0, egui::Modifiers::NONE);
        assert_eq!(editor.active_layer, None);
        let before = editor.scene.clone();
        editor.choose_color([15; 3]);
        assert_eq!(editor.scene, before);
    }

    #[test]
    fn cached_looks_ignore_only_brightness_and_schedule() {
        for (index, look) in Look::ALL.into_iter().enumerate() {
            let mut scene = look.scene();
            scene.base.brightness = 42;
            scene.quiet_hours = Some(QuietHours {
                start_minute: 1200,
                end_minute: 600,
                brightness: 19,
            });
            assert_eq!(matching_look(&scene), Some(index));
            scene.base.colors[0] = Rgb([127, 123, 47]);
            assert_eq!(matching_look(&scene), None);
            scene = look.scene();
            scene.layers[0].mask.pop();
            assert_eq!(matching_look(&scene), None);
        }
        for (group, leds) in base_key_groups().into_iter().zip(GROUPS.iter()) {
            let expected = group
                .into_iter()
                .filter_map(|(r, c)| slot_for_matrix(r, c))
                .collect::<Vec<_>>();
            assert_eq!(normalized_mask(&expected), *leds);
        }
    }

    #[test]
    fn edits_preserve_all_masks_and_other_layer_properties() {
        let mut scene = Scene::default();
        scene.layers = vec![
            Layer::default(),
            Layer {
                enabled: false,
                effect: Effect::Gradient,
                mask: vec![1, 2, 3, 4],
                ..Layer::default()
            },
        ];
        let original = scene.clone();
        assert!(set_layer_color(&mut scene, 1, Rgb([255, 0, 0])));
        assert!(set_layer_color(&mut scene, 1, Rgb([0, 0, 255])));
        assert_eq!(scene.layers[0], original.layers[0]);
        let mut expected = original.layers[1].clone();
        expected.color = Rgb([0, 0, 255]);
        assert_eq!(scene.layers[1], expected);
        assert_eq!(scene.base, original.base);
        assert!(!set_layer_color(&mut scene, 2, Rgb([0; 3])));
    }

    #[test]
    fn pin_adds_reversible_top_layer_without_touching_existing_masks() {
        let mut scene = Scene::default();
        scene.layers.push(Layer {
            effect: Effect::Wave,
            ..Layer::default()
        });
        scene.layers.push(Layer {
            enabled: false,
            mask: vec![1, 2],
            ..Layer::default()
        });
        let original = scene.clone();
        assert_eq!(
            pin_selection(&mut scene, &[4, 1], Rgb([9, 8, 7]), false),
            Ok(2)
        );
        assert_eq!(&scene.layers[..2], &original.layers);
        assert_eq!(scene.layers[2].mask, vec![1, 4]);
        assert_eq!(scene.layers[2].effect, Effect::Solid);
        assert_eq!(scene.layers[2].color, Rgb([9, 8, 7]));
        scene.layers.pop();
        assert_eq!(scene, original);
        assert!(pin_selection(&mut scene, &[], Rgb([0; 3]), false).is_err());
        assert!(pin_selection(&mut scene, &[1, 1], Rgb([0; 3]), false).is_err());
        assert!(pin_selection(&mut scene, &[LED_COUNT], Rgb([0; 3]), false).is_err());
        assert_eq!(scene, original);
        scene.layers = vec![Layer::default(); 16];
        let full = scene.clone();
        assert!(pin_selection(&mut scene, &[1], Rgb([0; 3]), false).is_err());
        assert_eq!(scene, full);
    }
}
