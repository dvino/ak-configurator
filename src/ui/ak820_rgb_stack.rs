//! Topmost layer first, in the same order as the color target selector.
//! Selection, solo and navigation are view state. Visibility edits the scene.
use super::*;

pub(in crate::app::ak820_rgb_palette) fn label(layer: &Layer, ru: bool) -> &str {
    // Match bundled layer names *and* masks. Never rewrite user data when
    // switching the UI language or saving/importing an example.
    let translated = match (layer.name.as_str(), ru) {
        ("Game · WASD", true) => "Фон",
        ("Game · WASD", false) => "Background",
        ("Arrows", true) => "Стрелки",
        ("Modifiers", true) => "Модификаторы",
        ("Space", true) => "Пробел",
        ("Aurora", true) => "Сияние",
        ("Sunset", true) => "Закат",
        ("Tide", true) => "Прилив",
        ("Rain", true) => "Дождь",
        ("Спокойный фон", false) => "Soft background",
        ("Буквы", false) => "Letters",
        ("Цифры", false) => "Numbers",
        ("Опорные F и J", false) => "Home keys F and J",
        ("Пробел и Enter", false) => "Space and Enter",
        ("Навигация", false) => "Navigation",
        ("Сочетания", false) => "Shortcuts",
        ("Выход", false) => "Escape",
        ("Глубокая ночь", false) => "Deep night",
        ("Северное сияние", false) => "Northern lights",
        ("Блики", false) => "Highlights",
        ("Стрелки", false) => "Arrows",
        ("Пробел", false) => "Space",
        ("Esc и Enter", false) => "Esc and Enter",
        _ => return &layer.name,
    };
    if LOOKS.iter().any(|look| {
        look.layers
            .iter()
            .any(|item| item.name == layer.name && item.mask == layer.mask)
    }) {
        translated
    } else {
        &layer.name
    }
}

impl Editor {
    pub(super) fn add_layer(&mut self, ru: bool) {
        let n = self.scene.layers.len();
        if n >= MAX_LAYERS {
            return;
        }
        self.active_layer = Some(n);
        self.scene.layers.push(Layer {
            name: if ru {
                format!("Слой {}", n + 1)
            } else {
                format!("Layer {}", n + 1)
            },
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

    pub(super) fn duplicate_layer(&mut self) {
        if self.scene.layers.len() >= MAX_LAYERS {
            return;
        }
        let Some(active) = self.active_layer.filter(|&i| i < self.scene.layers.len()) else {
            return;
        };
        let copy = self.scene.layers[active].clone();
        self.scene.layers.insert(active + 1, copy);
        self.active_layer = Some(active + 1);
    }

    pub(in crate::app::ak820_rgb_palette) fn layer_stack(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        ru: bool,
        height: f32,
        running: bool,
    ) {
        self.normalize_active_layer();
        let count = self.scene.layers.len();
        let active = self.active_layer;
        let heading = if ru {
            format!("Слои · {count}")
        } else {
            format!("Layers · {count}")
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.strong(heading);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut button = |icon, caption, enabled| {
                    icon_only_button(ui, icon, caption, egui::vec2(29., 28.), enabled).clicked()
                };
                if button(
                    Icon::LayersPlus,
                    if ru {
                        "Добавить слой"
                    } else {
                        "New layer"
                    },
                    count < MAX_LAYERS,
                ) {
                    self.add_layer(ru);
                    self.detail = Some(Detail::Layers);
                }
                if button(
                    Icon::Copy,
                    if ru {
                        "Дублировать слой"
                    } else {
                        "Duplicate layer"
                    },
                    active.is_some() && count < MAX_LAYERS,
                ) {
                    self.duplicate_layer();
                }
                if button(
                    Icon::ArrowDown,
                    if ru {
                        "Опустить слой"
                    } else {
                        "Lower layer"
                    },
                    active.is_some_and(|i| i > 0),
                ) {
                    self.move_active_layer(-1);
                }
                if button(
                    Icon::ArrowUp,
                    if ru {
                        "Поднять слой"
                    } else {
                        "Raise layer"
                    },
                    active.is_some_and(|i| i + 1 < count),
                ) {
                    self.move_active_layer(1);
                }
            });
        });
        if self.scene.layers.is_empty() {
            ui.weak(if ru {
                "Добавьте слой для всех клавиш или для выделения."
            } else {
                "Add a layer for all keys or the selection."
            });
            return;
        }
        let available = (height - 72.).max(40.);
        let row_height = (available / self.scene.layers.len() as f32 - 3.).clamp(28., 39.);
        egui::ScrollArea::vertical()
            .id_salt(id.with("scene-stack"))
            .auto_shrink([false, true])
            .min_scrolled_height(32.)
            .max_height(available)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                for i in (0..self.scene.layers.len()).rev() {
                    let layer = &mut self.scene.layers[i];
                    let selected = self.active_layer == Some(i);
                    let dark = ui.visuals().dark_mode;
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), row_height),
                        egui::Sense::hover(),
                    );
                    let eye = egui::Rect::from_min_size(rect.min, egui::vec2(30., row_height));
                    let edit = egui::Rect::from_min_size(
                        egui::pos2(rect.right() - 33., rect.top()),
                        egui::vec2(33., row_height),
                    );
                    let mut main = rect;
                    main.min.x = eye.right();
                    main.max.x = edit.left();
                    let base = id.with(("scene-row", i));
                    let select = ui.interact(main, base.with("select"), egui::Sense::click());
                    let visibility = ui.interact(eye, base.with("visible"), egui::Sense::click());
                    let inspector = ui.interact(edit, base.with("edit"), egui::Sense::click());
                    let fill = if selected {
                        crate::ui_style::selected_fill_for_accent(dark, app_accent())
                    } else if select.hovered() {
                        crate::ui_style::hover_fill(dark)
                    } else {
                        crate::ui_style::surface_fill(dark)
                    };
                    let foreground = if layer.enabled {
                        ui.visuals().text_color()
                    } else {
                        crate::ui_style::muted_text(dark)
                    };
                    let accent = crate::ui_style::focus_color_for_accent(dark, app_accent());
                    ui.painter().rect_filled(rect, 7., fill);
                    for r in [&select, &visibility, &inspector] {
                        if r.has_focus() {
                            ui.painter().rect_stroke(
                                r.rect,
                                6.,
                                Stroke::new(1.5, accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                    }
                    let name = label(layer, ru);
                    let title = format!("{} · {name}", i + 1);
                    let action = match (layer.enabled, ru) {
                        (true, true) => "Скрыть",
                        (false, true) => "Показать",
                        (true, false) => "Hide",
                        (false, false) => "Show",
                    };
                    let show = format!("{action} · {title}");
                    let properties = if ru {
                        format!("Изменить слой · {title}")
                    } else {
                        format!("Edit layer · {title}")
                    };
                    select.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            ui.is_enabled(),
                            selected,
                            &title,
                        )
                    });
                    visibility.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &show)
                    });
                    inspector.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &properties)
                    });
                    let icon = if layer.enabled {
                        Icon::Eye
                    } else {
                        Icon::EyeOff
                    };
                    icon.paint(
                        ui,
                        eye.center(),
                        15.,
                        if visibility.hovered() {
                            accent
                        } else {
                            foreground
                        },
                    );
                    Icon::SlidersHorizontal.paint(
                        ui,
                        edit.center(),
                        15.,
                        if inspector.hovered() {
                            accent
                        } else {
                            foreground
                        },
                    );
                    let x = main.left() + 10.;
                    let y = main.center().y;
                    let color = |Rgb([r, g, b])| Color32::from_rgb(r, g, b);
                    if layer.effect == Effect::OpenRgb {
                        Icon::Cable.paint(ui, egui::pos2(x, y), 15., foreground);
                    } else {
                        ui.painter().circle(
                            egui::pos2(x, y),
                            6.5,
                            color(layer.color),
                            Stroke::new(1., crate::ui_style::border_color(dark)),
                        );
                    }
                    let summary =
                        format!("{} · {}", effect_label(layer.effect, ru), layer.mask.len());
                    let effect = ui.painter().text(
                        egui::pos2(main.right() - 4., y),
                        egui::Align2::RIGHT_CENTER,
                        summary,
                        egui::FontId::proportional(11.),
                        crate::ui_style::muted_text(dark),
                    );
                    let text_width = (effect.left() - x - 19.).max(1.);
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        title.clone(),
                        egui::FontId::proportional(12.5),
                        foreground,
                    );
                    job.wrap.max_width = text_width;
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let galley = ui.painter().layout_job(job);
                    ui.painter().galley(
                        egui::pos2(x + 13., y - galley.size().y * 0.5),
                        galley,
                        foreground,
                    );
                    let opacity = (u16::from(layer.opacity) * 100 + 127) / 255;
                    select.clone().on_hover_text(if ru {
                        format!(
                            "{title} · клавиш {} · непрозрачность {opacity}%",
                            layer.mask.len()
                        )
                    } else {
                        format!("{title} · {} keys · opacity {opacity}%", layer.mask.len())
                    });
                    if select.clicked() || inspector.clicked() {
                        self.active_layer = Some(i);
                        if inspector.clicked() {
                            self.detail = Some(Detail::Layers);
                        }
                    }
                    inspector.on_hover_text(properties);
                    if visibility.clicked() {
                        layer.enabled = !layer.enabled;
                    }
                    visibility.on_hover_text(show);
                }
            });
        ui.horizontal_wrapped(|ui| {
            if tool(
                ui,
                Icon::SlidersHorizontal,
                if ru { "Свойства" } else { "Properties" },
                121.,
                self.active_layer.is_some(),
            ) {
                self.detail = Some(Detail::Layers);
            }
            if !running {
                ui.add_enabled(
                    self.active_layer.is_some() && self.preview_layers == 0,
                    egui::Checkbox::new(
                        &mut self.solo,
                        if ru {
                            "Только слой"
                        } else {
                            "Solo layer"
                        },
                    ),
                );
            }
        });
    }
}
