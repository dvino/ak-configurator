//! Top-level lighting navigation shares the same editor state as the scene
//! controls. Moving up the path never replaces a scene or starts playback.
use super::tools::Detail;
use super::*;

struct Trail {
    parts: Vec<String>,
    locked: bool,
    state: &'static str,
    simulated: bool,
}

fn brief(ru: bool, a: &'static str, b: &'static str) -> &'static str {
    if ru {
        a
    } else {
        b
    }
}

impl Editor {
    fn scene_trail(&self, ru: bool, mut parts: Vec<String>) -> Trail {
        let name = tools::matching_look(&self.scene)
            .map(|i| Look::ALL[i].label(ru))
            .unwrap_or_else(|| {
                if self.scene.layers.is_empty() {
                    brief(ru, "Без эффектов", "No effects")
                } else {
                    brief(ru, "Своя сцена", "Custom scene")
                }
            });
        parts.push(name.into());
        if let Some(detail) = self.detail {
            let item = match detail {
                Detail::Stack => brief(ru, "Слои", "Layers").into(),
                Detail::Layers => match self.active_layer.and_then(|i| self.scene.layers.get(i)) {
                    Some(layer) if !layer.name.trim().is_empty() => {
                        format!("{} {}", brief(ru, "Слой", "Layer"), tools::layer_label(layer, ru))
                    }
                    _ => brief(ru, "Слои", "Layers").into(),
                },
                Detail::Library => brief(ru, "Библиотека", "Library").into(),
                Detail::Schedule => brief(ru, "Ночной режим", "Quiet hours").into(),
                Detail::Files => brief(ru, "Файлы", "Files").into(),
            };
            parts.push(item);
        }
        let state = if self.save_error {
            brief(ru, "Не сохранено", "Save failed")
        } else if self.pending_save {
            brief(ru, "Изменения…", "Editing…")
        } else {
            brief(ru, "На компьютере", "On this computer")
        };
        Trail {
            parts,
            locked: self.file.is_some(),
            state,
            simulated: !self.save_error && !self.pending_save && if self.solo {
                self.active_layer.and_then(|i| self.scene.layers.get(i))
                    .is_some_and(|l| l.opacity > 0 && !l.mask.is_empty() && l.effect.feeds().any())
            } else {
                self.scene.feeds().any()
            },
        }
    }

    fn up(&mut self, parent: usize) {
        if self.file.is_some() || !matches!(parent, 1 | 2) {
            return;
        }
        // The Scenes tab opens the canvas. Its library is a separate tool,
        // never an implicit destination of a parent breadcrumb.
        self.detail = None;
        self.sampling = false;
        self.solo = false;
        self.board_gesture = None;
        self.membership_mode = keyboard::MembershipMode::Select;
    }
}

impl EntropyApp {
    /// Returns true while a file dialog has captured the current view.
    pub(in crate::app) fn lighting_path(
        &self,
        ui: &mut egui::Ui,
        section: &mut usize,
        labels: &[String],
        ru: bool,
    ) -> bool {
        let id = self.ak820_editor_id();
        let key = egui::util::id_type_map::RawKey::new::<Editor>(id);
        let mut trail = ui.ctx().data(|d| {
            let editor = d.get_temp_raw(key).and_then(|v| v.downcast_ref::<Editor>());
            let base = vec![
                brief(ru, "Подсветка", "Lighting").to_owned(),
                labels[*section].clone(),
            ];
            match (*section, editor) {
                (1, Some(e)) => e.scene_trail(ru, base),
                _ => Trail {
                    parts: base,
                    locked: false,
                    simulated: false,
                    state: match *section {
                        0 => brief(ru, "В клавиатуре", "Keyboard settings"),
                        3 => brief(ru, "Локальный вход", "Local input"),
                        _ => brief(ru, "На компьютере", "On this computer"),
                    },
                },
            }
        });
        let simulated = trail.simulated && !self.ak820_rgb_scene_running();
        if simulated {
            trail.state = if self.ak820_demo {
                brief(ru, "Демо · имитация", "Demo · simulated")
            } else {
                brief(ru, "На ПК · имитация", "Local · simulated")
            };
        } else if self.ak820_demo {
            trail.state = brief(ru, "Демо · в памяти", "Demo · in memory");
        }
        let path: Vec<_> = trail.parts.iter().map(String::as_str).collect();
        let popup = id.with("lighting-navigation-popup");
        let viewport = crate::ui_style::ResponsiveViewport::from_ctx(ui.ctx());
        let crumbs = ui.horizontal(|ui| {
            if viewport.short() {
                ui.spacing_mut().item_spacing.x = 3.;
                let menu = brief(ru, "Разделы подсветки", "Lighting sections");
                if crate::ui_style::icon_only_button(ui, Icon::ChevronDown, menu,
                    egui::vec2(27., 25.), !trail.locked).clicked()
                {
                    egui::Popup::toggle_id(ui.ctx(), popup);
                }
            }
            let w = (ui.available_width() - if viewport.short() { 124. } else { 153. }).max(60.);
            let row = ui.allocate_ui_with_layout(egui::vec2(w, 26.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_width(w);
                if trail.locked { ui.disable(); }
                super::super::ak820_breadcrumbs::path(ui, id.with("lighting-path"), &path, ru)
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if viewport.short() && crate::ui_style::icon_only_button(ui, Icon::CircleHelp,
                    brief(ru, "Справка", "Help"), egui::vec2(27., 25.), !trail.locked).clicked()
                {
                    super::super::ak820_help_ui::open_section(ui.ctx(), "lighting-palettes");
                }
                ui.add(egui::Label::new(egui::RichText::new(trail.state).small()).truncate())
                    .on_hover_text(if simulated {
                        brief(ru,
                            "Предпросмотр использует тестовые данные. Захват звука и OpenRGB не запущены.",
                            "The preview uses simulated inputs. Audio capture and OpenRGB are off.")
                    } else if self.ak820_demo {
                        brief(ru, "Изменения подсветки действуют до выхода. Экспортируйте сцену в файл.", "Demo lighting lasts until exit. Export the scene to keep it.")
                    } else if *section == 0 {
                        brief(ru, "Встроенные эффекты сохраняются отдельной командой после проверки.", "Use the separate save action to persist a built-in effect and verify it.")
                    } else {
                        brief(ru, "Настройки хранятся на ПК. Кадры Direct в памяти клавиатуры исчезнут после отключения питания.", "Preferences stay on this computer. Direct frames in keyboard RAM are lost on power-off.")
                    });
            });
            row
        }).inner;
        if !trail.locked {
            match crumbs.inner {
                Some(0) => egui::Popup::toggle_id(ui.ctx(), popup),
                Some(i) if *section == 1 => {
                    ui.ctx()
                        .data_mut(|d| d.get_temp_mut_or_default::<Editor>(id).up(i));
                    ui.ctx().request_repaint();
                }
                _ => {}
            }
            crate::ui_style::popup_below_widget_with_width(
                ui,
                popup,
                &crumbs.response,
                egui::PopupCloseBehavior::CloseOnClick,
                196.,
                |ui| {
                    egui::ScrollArea::vertical()
                        .max_height((ui.ctx().content_rect().height() - 108.).max(68.))
                        .show(ui, |ui| {
                            for (i, label) in labels.iter().enumerate() {
                                if ui.selectable_label(*section == i, label).clicked() {
                                    *section = i;
                                }
                            }
                        });
                },
            );
        }
        trail.locked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn going_up_keeps_all_edits_and_never_uses_an_imported_label_as_a_command() {
        let mut editor = Editor {
            scene: Look::Game.scene(),
            active_layer: Some(1),
            detail: Some(Detail::Layers),
            solo: true,
            ..Default::default()
        };
        let state = editor.scene_trail(true, vec!["Подсветка".into(), "Сцены".into()]);
        assert_eq!(
            state.parts,
            ["Подсветка", "Сцены", "Игра · WASD", "Слой WASD"]
        );
        editor.scene.layers[1].name = "› [Other] / ../…".into();
        let prior = editor.scene.clone();
        editor.up(2);
        assert!(editor.detail.is_none() && !editor.solo);
        for page in [Detail::Layers, Detail::Stack, Detail::Schedule, Detail::Files, Detail::Library] {
            editor.detail = Some(page);
            editor.up(1);
            assert!(editor.detail.is_none());
        }
        assert_eq!(editor.scene, prior);
        assert!(editor.undo.is_empty());
    }
}
