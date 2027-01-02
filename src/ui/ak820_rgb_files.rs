//! Scene files and base colors are local. Only a separate, explicit
//! confirmation can copy a validated Direct snapshot to the same keyboard.
use super::super::file_browser::{
    read_sized_file, write_new_file, BrowserMode, BrowserResult, FileBrowser,
};
use super::*;
use crate::ak820_rgb::direct::Snapshot;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use tools::tool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Scene,
    Colors,
    Direct,
    Preview,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Scene => "ak820-scene.json",
            Self::Colors => "ak820-colors.json",
            Self::Direct => "direct-ram.json",
            Self::Preview => "ak820-preview.json",
        }
    }
}
enum Outcome {
    Saved,
    Scene(Scene),
    Accepted(Scene),
    Stale,
    Palette(Palette),
    Direct(Snapshot),
    Invalid,
    Occupied,
    IoError,
}
enum Stage {
    Pick(FileBrowser),
    Wait(mpsc::Receiver<Outcome>),
    Review(Scene),
}

#[derive(Clone)]
pub(super) struct Pending {
    stage: Arc<Mutex<Stage>>,
    kind: Kind,
    bytes: Option<String>,
    generation: u64,
    scene: Scene,
}

fn io(kind: Kind, path: &Path, bytes: Option<&str>) -> Outcome {
    if let Some(text) = bytes {
        return match write_new_file(path, text.as_bytes()) {
            Ok(()) => Outcome::Saved,
            Err(_) if path.exists() => Outcome::Occupied,
            Err(_) => Outcome::IoError,
        };
    }
    let limit = if kind == Kind::Scene {
        MAX_SCENE_BYTES
    } else {
        16 * 1024
    };
    let Ok(data) = read_sized_file(path, limit as u64) else {
        return Outcome::IoError;
    };
    let Ok(text) = std::str::from_utf8(&data) else {
        return Outcome::Invalid;
    };
    match kind {
        Kind::Scene => Scene::decode_preset(text)
            .map(Outcome::Scene)
            .unwrap_or(Outcome::Invalid),
        Kind::Colors | Kind::Preview => Palette::decode_preset(text)
            .map(Outcome::Palette)
            .unwrap_or(Outcome::Invalid),
        Kind::Direct => Snapshot::decode(text)
            .map(Outcome::Direct)
            .unwrap_or(Outcome::Invalid),
    }
}

fn preview_palette(frame: Frame) -> Option<Palette> {
    Palette::from_frame(frame).ok()
}

impl Pending {
    fn poll(
        &self,
        ui: &mut egui::Ui,
        ru: bool,
        scene: &Scene,
        generation: u64,
        unsaved: bool,
    ) -> Option<Option<Outcome>> {
        let Ok(mut stage) = self.stage.lock() else {
            return Some(Some(Outcome::IoError));
        };
        match &mut *stage {
            Stage::Pick(picker) => {
                let path = match picker.show(ui, ru)? {
                    BrowserResult::Selected(path) => path,
                    BrowserResult::Directory(path) if self.bytes.is_some() => {
                        path.join(self.kind.name())
                    }
                    _ => return Some(None),
                };
                let (tx, rx) = mpsc::channel();
                let (kind, bytes, ctx) = (self.kind, self.bytes.clone(), ui.ctx().clone());
                let worker = std::thread::Builder::new()
                    .name("lighting-file".into())
                    .spawn(move || {
                        let _ = tx.send(io(kind, &path, bytes.as_deref()));
                        ctx.request_repaint();
                    });
                if worker.is_err() {
                    return Some(Some(Outcome::IoError));
                }
                *stage = Stage::Wait(rx);
                None
            }
            Stage::Review(next) => {
                if *scene != self.scene || generation != self.generation {
                    return Some(Some(Outcome::Stale));
                }
                ui.label(if ru {
                    "Проверка импорта"
                } else {
                    "Review import"
                });
                if self.kind == Kind::Colors && scene.quiet_hours.is_some() {
                    let mut keep = next.quiet_hours.is_some();
                    if ui
                        .checkbox(
                            &mut keep,
                            if ru {
                                "Сохранить ночной режим"
                            } else {
                                "Keep quiet hours"
                            },
                        )
                        .changed()
                    {
                        next.quiet_hours = if keep {
                            scene.quiet_hours.clone()
                        } else {
                            None
                        };
                    }
                    if keep {
                        ui.weak(if ru {
                            "В ночном режиме сохранённый кадр может стать темнее."
                        } else {
                            "Quiet hours can dim a saved frame again."
                        });
                    }
                }
                let changed = scene
                    .base
                    .colors
                    .iter()
                    .zip(&next.base.colors)
                    .filter(|(a, b)| a != b)
                    .count();
                let (from, to) = (scene.layers.len(), next.layers.len());
                let (old, new) = (scene.base.brightness, next.base.brightness);
                let quiet = match (
                    ru,
                    scene.quiet_hours == next.quiet_hours,
                    next.quiet_hours.is_some(),
                ) {
                    (true, true, _) => "без изменений",
                    (true, false, false) => "отключится",
                    (true, false, true) => "изменится",
                    (false, true, _) => "unchanged",
                    (false, false, false) => "disabled",
                    (false, false, true) => "changed",
                };
                ui.label(if ru {
                    format!("Изменится базовых цветов {changed} из 82. Слоёв {from} → {to}. Яркость {old} → {new} из 160. Ночной режим {quiet}.")
                } else {
                    format!("{changed} of 82 base colors will change. Layers {from} → {to}. Brightness {old} → {new} of 160. Quiet hours {quiet}.")
                });
                ui.weak(match (unsaved, ru) {
                    (true, true) => "Текущая сцена не сохранена. Отмените импорт, чтобы сохранить её, или замените черновик. Отмена правки вернёт его в редактор.",
                    (true, false) => "The current scene is unsaved. Cancel the import to save it, or replace the draft. Undo will restore the draft in the editor.",
                    (false, true) => "Импорт заменит сцену в редакторе. Изменение можно отменить.",
                    (false, false) => "Import replaces the scene in the editor. You can undo the change.",
                });
                let mut result = None;
                ui.horizontal_wrapped(|ui| {
                    if tool(ui, Icon::Replace,
                        match (unsaved, ru) {
                            (true, true) => "Заменить черновик",
                            (true, false) => "Replace draft",
                            (false, true) => "Заменить сцену",
                            (false, false) => "Replace scene",
                        },
                        if unsaved { 184. } else { 150. },
                        true,
                    ) {
                        result = Some(Some(Outcome::Accepted(next.clone())));
                    }
                    if tool(ui, Icon::X, if ru { "Отмена" } else { "Cancel" }, 100., true) {
                        result = Some(None);
                    }
                });
                result
            }
            Stage::Wait(rx) => {
                ui.spinner();
                match rx.try_recv() {
                    Ok(x) => Some(Some(x)),
                    Err(mpsc::TryRecvError::Disconnected) => Some(Some(Outcome::IoError)),
                    Err(mpsc::TryRecvError::Empty) => None,
                }
            }
        }
    }
}

impl Editor {
    fn begin_file(&mut self, app: &mut EntropyApp, ui: &mut egui::Ui, kind: Kind, save: bool) {
        if self.file.is_some() || app.pending_file_dialog.is_some() {
            return;
        }
        let bytes = if save {
            let Some(text) = (match kind {
                Kind::Scene => self.scene.encode_preset().ok(),
                Kind::Colors => self.scene.base.encode_preset().ok(),
                Kind::Direct => app.ak820_rgb_direct_capture().and_then(|s| s.encode().ok()),
                Kind::Preview => self
                    .visible_frame
                    .and_then(preview_palette)
                    .and_then(|p| p.encode_preset().ok()),
            }) else {
                return;
            };
            Some(text)
        } else {
            None
        };
        let directory = dirs::home_dir().unwrap_or_else(|| ".".into());
        let picker = if save {
            FileBrowser::save(app, directory, kind.name(), ui.ctx())
        } else {
            FileBrowser::pick(app, directory, BrowserMode::File, ui.ctx())
        };
        self.file = Some(Pending {
            stage: Arc::new(Mutex::new(Stage::Pick(picker))),
            kind,
            bytes,
            generation: app.connection_generation,
            scene: self.scene.clone(),
        });
        self.loaded_direct = None;
        self.file_note = None;
    }

    pub(super) fn files_panel(&mut self, app: &mut EntropyApp, ui: &mut egui::Ui, ru: bool) {
        if let Some(mut job) = self.file.take() {
            let Some(result) = job.poll(
                ui, ru, &self.scene, app.connection_generation, self.pending_save || self.save_error,
            ) else {
                self.file = Some(job);
                return;
            };
            let Some(result) = result else {
                return;
            };
            let text = match result {
                Outcome::Saved => {
                    if job.kind == Kind::Scene && job.scene == self.scene && app.connection_generation == job.generation {
                        app.acknowledge_demo_scene(&job.scene);
                    }
                    ("Файл сохранён.", "File saved.")
                },
                Outcome::Occupied => (
                    "Файл уже есть. Выберите другое имя.",
                    "File already exists. Choose another name.",
                ),
                Outcome::IoError => (
                    "Не удалось открыть или сохранить файл. Проверьте путь и размер.",
                    "Could not read or save the file. Check its location and size.",
                ),
                Outcome::Invalid => (
                    "Файл не подходит. Проверьте тип и содержимое.",
                    "Wrong file type or invalid contents.",
                ),
                Outcome::Stale => (
                    "Клавиатура или сцена изменилась. Откройте файл заново.",
                    "Keyboard or scene changed. Open the file again.",
                ),
                _ if job.scene != self.scene || app.connection_generation != job.generation => (
                    "Клавиатура или сцена изменилась. Откройте файл заново.",
                    "Keyboard or scene changed. Open the file again.",
                ),
                _ if app.ak820_rgb_scene_running() => (
                    "Для импорта остановите показ сцены.",
                    "Stop scene playback before importing.",
                ),
                Outcome::Accepted(scene) => {
                    // Explicit draft replacement authorizes saving the new scene once.
                    // The surrounding editor records the outgoing draft for Undo.
                    if scene != self.scene {
                        self.save_error = false;
                    }
                    self.scene = scene;
                    self.reset_selection();
                    ("Сцена загружена.", "Scene loaded.")
                }
                Outcome::Scene(scene) => {
                    job.stage = Arc::new(Mutex::new(Stage::Review(scene)));
                    self.file = Some(job);
                    ui.ctx().request_repaint();
                    return;
                }
                Outcome::Palette(base) => {
                    let scene = Scene {
                        base,
                        quiet_hours: self.scene.quiet_hours.clone(),
                        layers: Vec::new(),
                    };
                    job.stage = Arc::new(Mutex::new(Stage::Review(scene)));
                    self.file = Some(job);
                    ui.ctx().request_repaint();
                    return;
                }
                Outcome::Direct(p) => {
                    self.loaded_direct = Some((job.generation, p));
                    (
                        "Палитра проверена. Её можно перенести на клавиатуру.",
                        "Palette checked and ready to apply.",
                    )
                }
            };
            self.file_note = Some(if ru { text.0 } else { text.1 }.into());
        }
        let ready = app.pending_file_dialog.is_none();
        let can_open = ready && !app.ak820_rgb_scene_running();
        let direct_ready = can_open
            && !app.ak820_demo
            && app.ak820_rgb_controls_ready()
            && app
                .ak820_display_image()
                .is_some_and(|i| i.direct_protocol() == Some(1) && i.volatile_rgb());
        let valid = self.scene.validate().is_ok();
        if app.ak820_rgb_scene_running() {
            ui.weak(if ru {
                "Сцена и основа относятся к рабочему столу. Видимый кадр учитывает текущую программу и источники. Для импорта остановите показ."
            } else {
                "Scene and base exports use the desktop editor. The visible frame includes the current app and inputs. Stop playback to import."
            });
        }
        let mut start = None;
        for (kind, label) in [
            (
                Kind::Scene,
                if ru {
                    "Сцена с эффектами"
                } else {
                    "Scene with effects"
                },
            ),
            (
                Kind::Colors,
                if ru {
                    "Базовые цвета"
                } else {
                    "Base colors only"
                },
            ),
            (
                Kind::Preview,
                if ru {
                    "Видимый кадр"
                } else {
                    "Visible frame"
                },
            ),
            (
                Kind::Direct,
                if ru {
                    "Direct в памяти"
                } else {
                    "Direct in RAM"
                },
            ),
        ] {
            if kind == Kind::Direct && app.ak820_demo {
                continue;
            }
            let palette = kind == Kind::Direct;
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([168., 34.], egui::Label::new(label));
                if kind != Kind::Preview
                    && tool(ui, Icon::FolderOpen,
                        if ru { "Открыть…" } else { "Open…" },
                        106.,
                        if palette { direct_ready } else { can_open },
                    )
                {
                    start = Some((kind, false));
                }
                if tool(ui, Icon::Save,
                    if ru {
                        "Сохранить…"
                    } else {
                        "Save…"
                    },
                    116.,
                    ready
                        && if kind == Kind::Preview {
                            self.visible_frame.as_ref().is_some_and(|frame| {
                                crate::ak820_rgb::validate_frame(frame).is_ok()
                            })
                        } else if palette {
                            app.ak820_rgb_direct_capture().is_some()
                        } else {
                            valid
                        },
                ) {
                    start = Some((kind, true));
                }
                if palette && tool(ui, Icon::RefreshCw, if ru { "Считать" } else { "Read" }, 100., direct_ready)
                {
                    self.file_note = None;
                    app.ak820_rgb_palette_request(ui.ctx(), None);
                }
                if kind == Kind::Colors
                    && !app.ak820_demo
                    && tool(ui, Icon::Eye,
                        if ru { "Показать" } else { "Show" },
                        100.,
                        direct_ready && valid,
                    )
                {
                    if let Ok(frame) = self.scene.base.rgb_frame() {
                        app.ak820_rgb_apply_base(frame);
                    }
                }
            });
        }
        ui.weak(if ru {
            "Видимый кадр включает эффекты и текущую яркость. Откройте снимок как базовые цвета."
        } else {
            "The visible frame includes effects and current brightness. Open the snapshot as base colors."
        });
        if let Some((kind, save)) = start {
            self.begin_file(app, ui, kind, save);
        }
        if let Some(note) = &self.file_note {
            ui.weak(note);
        }
        if let Some((generation, _)) = self.loaded_direct.as_ref() {
            if *generation != app.connection_generation || app.ak820_demo {
                self.loaded_direct = None;
                self.file_note = None;
            } else if tool(ui, Icon::Check,
                if ru {
                    "Применить до отключения"
                } else {
                    "Apply until disconnected"
                },
                220.,
                direct_ready,
            ) {
                if let Some((_, palette)) = self.loaded_direct.take() {
                    self.file_note = None;
                    app.ak820_rgb_palette_request(ui.ctx(), Some(palette));
                }
            }
        }
        if app.ak820_rgb_direct_capture().is_some() && !app.ak820_demo {
            ui.weak(if ru {
                "Сохранится последний считанный снимок. Постоянные настройки в него не входят."
            } else {
                "Saves the last captured palette. It excludes persistent settings."
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_frame_palette_round_trips_every_bounded_channel() {
        let frame = std::array::from_fn(|i| [i as u8, (160 - i) as u8, 160]);
        let palette = preview_palette(frame).unwrap();
        let decoded = Palette::decode_preset(&palette.encode_preset().unwrap()).unwrap();
        assert_eq!(decoded.rgb_frame().unwrap(), frame);
        for channel in 0..=160 {
            let frame = [[channel; 3]; LED_COUNT];
            assert_eq!(preview_palette(frame).unwrap().rgb_frame().unwrap(), frame);
        }
        assert!(preview_palette([[161; 3]; LED_COUNT]).is_none());
    }

    use egui_kittest::{kittest::Queryable, Harness};

    fn file_review(current: Scene, outcome: Outcome) -> Harness<'static, EntropyApp> {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = EntropyApp::new_ak820_demo(&cc);
        app.app_settings.language = crate::i18n::Language::English;
        let (tx, rx) = mpsc::channel();
        let kind = match outcome {
            Outcome::Palette(_) => Kind::Colors,
            Outcome::Scene(_) => Kind::Scene,
            _ => panic!("test requires a local import"),
        };
        tx.send(outcome).unwrap();
        let mut initial = Some(Editor {
            detail: Some(tools::Detail::Files),
            file: Some(Pending {
                kind,
                stage: Arc::new(Mutex::new(Stage::Wait(rx))),
                generation: app.connection_generation,
                bytes: None,
                scene: current.clone(),
            }),
            scene: current,
            ..Default::default()
        });
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1024., 820.))
            .with_context_setup(crate::install_editor_fonts)
            .build_ui_state(
                move |ui, app: &mut EntropyApp| {
                    if let Some(editor) = initial.take() {
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(app.ak820_editor_id(), editor));
                    }
                    app.draw_ak820_rgb_palette(ui, RgbSection::Scenes);
                },
                app,
            );
        harness.run_steps(4);
        harness.get_by_label("Review import");
        harness
    }

    fn editor(h: &Harness<'_, EntropyApp>) -> Editor {
        h.ctx
            .data(|d| d.get_temp(h.state().ak820_editor_id()))
            .unwrap()
    }

    #[test]
    fn cancelling_or_changing_connection_discards_the_staged_import() {
        for cancel in [true, false] {
            let original = Look::Game.scene();
            let mut h = file_review(original.clone(), Outcome::Scene(Scene::default()));
            assert_eq!(editor(&h).scene, original);
            if cancel {
                h.get_by_label("Cancel").click();
            } else {
                h.state_mut().connection_generation += 1;
            }
            h.run_steps(4);
            let e = editor(&h);
            assert!(e.file.is_none());
            assert_eq!(e.scene, original);
            assert!(e.undo.is_empty() && e.redo.is_empty() && !e.pending_save);
            assert_eq!(e.file_note.is_some(), !cancel);
        }
    }

    #[test]
    fn replacing_an_unsaved_scene_needs_a_draft_choice_and_keeps_undo() {
        for replace in [false, true] {
            let original = Look::Game.scene();
            let next = Scene::default();
            let mut h = file_review(original.clone(), Outcome::Scene(next.clone()));
            let mut draft = editor(&h);
            draft.save_error = true;
            draft.pending_save = true;
            h.ctx.data_mut(|d| d.insert_temp(h.state().ak820_editor_id(), draft));
            h.run_steps(3);
            h.get_by_label("Replace draft");
            if replace {
                h.get_by_label("Replace draft").click();
            } else {
                h.get_by_label("Cancel").click();
            }
            h.run_steps(3);
            let mut after = editor(&h);
            if replace {
                assert_eq!(after.scene, next);
                assert!(after.undo_scene());
            } else {
                assert!(after.save_error && after.pending_save);
            }
            assert_eq!(after.scene, original);
        }
    }

    #[test]
    fn accepting_a_scene_creates_exactly_one_history_entry_with_keyboard_undo_and_redo() {
        let original = Look::Game.scene();
        let next = Scene::default();
        let mut h = file_review(original.clone(), Outcome::Scene(next.clone()));
        h.get_by_label("Replace scene").click();
        h.run_steps(4);
        assert!(editor(&h).file.is_none());
        assert_eq!(editor(&h).scene, next);
        assert_eq!(editor(&h).undo, [original.clone()]);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(3);
        assert_eq!(editor(&h).scene, original);
        assert!(editor(&h).undo.is_empty());
        assert_eq!(editor(&h).redo, [next.clone()]);
        h.key_press_modifiers(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::Z,
        );
        h.run_steps(3);
        assert_eq!(editor(&h).scene, next);
        assert_eq!(editor(&h).undo, [original]);
        assert!(editor(&h).redo.is_empty());
    }

    #[test]
    fn palette_import_keeps_the_schedule_by_default_or_reproduces_the_frame_exactly() {
        let mut current = Look::Game.scene();
        current.quiet_hours = Some(QuietHours {
            start_minute: 1200,
            end_minute: 480,
            brightness: 32,
        });
        let frame = current.render(900, 0).unwrap();
        for keep in [true, false] {
            let mut h = file_review(
                current.clone(),
                Outcome::Palette(preview_palette(frame).unwrap()),
            );
            if !keep {
                h.get_by_label("Keep quiet hours").click();
                h.run_steps(4);
            }
            assert_eq!(editor(&h).scene, current);
            h.get_by_label("Replace scene").click();
            h.run_steps(4);
            let e = editor(&h);
            assert_eq!(e.scene.quiet_hours.is_some(), keep);
            assert!(e.scene.layers.is_empty());
            assert_eq!(e.scene.render(0, 600).unwrap(), frame);
            if !keep {
                assert_eq!(e.scene.render(0, 0).unwrap(), frame);
            }
            assert_eq!(e.undo, [current.clone()]);
        }
    }

    #[test]
    fn local_formats_are_bounded_distinct_and_never_overwrite_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("colors.json");
        let s = Look::Game.scene();
        let contents = s.encode_preset().unwrap();
        assert!(matches!(
            io(Kind::Scene, &path, Some(&contents)),
            Outcome::Saved
        ));
        assert!(matches!(io(Kind::Scene,&path,None),Outcome::Scene(v) if v==s));
        assert!(matches!(io(Kind::Colors, &path, None), Outcome::Invalid));
        assert!(matches!(io(Kind::Direct, &path, None), Outcome::Invalid));
        assert!(matches!(
            io(Kind::Scene, &path, Some("changed")),
            Outcome::Occupied
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        std::fs::write(&path, s.base.encode_preset().unwrap()).unwrap();
        assert!(matches!(io(Kind::Colors,&path,None),Outcome::Palette(p) if p==s.base));
        std::fs::write(&path, vec![0; MAX_SCENE_BYTES + 1]).unwrap();
        assert!(matches!(io(Kind::Scene, &path, None), Outcome::IoError));
        assert!(matches!(
            io(Kind::Scene, dir.path(), None),
            Outcome::IoError
        ));
    }
}
