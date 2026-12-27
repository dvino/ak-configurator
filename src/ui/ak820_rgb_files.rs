//! Scene files and base colors are local. Only a separate, explicit
//! confirmation can copy a validated Direct snapshot to the same keyboard.
use super::super::file_browser::{
    read_sized_file, write_new_file, BrowserMode, BrowserResult, FileBrowser,
};
use super::*;
use crate::ak820_rgb::direct::Snapshot;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use tools::button;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Scene,
    Colors,
    Direct,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Scene => "ak820-scene.json",
            Self::Colors => "ak820-colors.json",
            Self::Direct => "direct-ram.json",
        }
    }
}
enum Outcome {
    Saved,
    Scene(Scene),
    Palette(Palette),
    Direct(Snapshot),
    Invalid,
    Occupied,
    IoError,
}
enum Stage {
    Pick(FileBrowser),
    Wait(mpsc::Receiver<Outcome>),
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
        Kind::Colors => Palette::decode_preset(text)
            .map(Outcome::Palette)
            .unwrap_or(Outcome::Invalid),
        Kind::Direct => Snapshot::decode(text)
            .map(Outcome::Direct)
            .unwrap_or(Outcome::Invalid),
    }
}

impl Pending {
    fn poll(&self, ui: &mut egui::Ui, ru: bool) -> Option<Option<Outcome>> {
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
        if let Some(job) = self.file.clone() {
            let Some(result) = job.poll(ui, ru) else {
                return;
            };
            self.file = None;
            let Some(result) = result else {
                return;
            };
            let text = match result {
                Outcome::Saved => ("Файл сохранён.", "File saved."),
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
                _ if job.scene != self.scene || app.connection_generation != job.generation => (
                    "Клавиатура или сцена изменилась. Откройте файл заново.",
                    "Keyboard or scene changed. Open the file again.",
                ),
                Outcome::Scene(scene) => {
                    self.scene = scene;
                    self.active_layer = 0;
                    ("Сцена загружена.", "Scene loaded.")
                }
                Outcome::Palette(p) => {
                    self.scene.base = p;
                    self.scene.layers.clear();
                    self.active_layer = 0;
                    (
                        "Цвета загружены без эффектов.",
                        "Colors loaded without effects.",
                    )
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
        let direct_ready = ready
            && !app.ak820_demo
            && !app.ak820_rgb_scene_running()
            && app.ak820_rgb_controls_ready()
            && app
                .ak820_display_image()
                .is_some_and(|i| i.direct_protocol() == Some(1) && i.volatile_rgb());
        let valid = self.scene.validate().is_ok();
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
                    "Цвета без эффектов"
                } else {
                    "Base colors only"
                },
            ),
            (
                Kind::Direct,
                if ru {
                    "Палитра клавиатуры"
                } else {
                    "Keyboard palette"
                },
            ),
        ] {
            if kind == Kind::Direct && app.ak820_demo {
                continue;
            }
            let palette = kind == Kind::Direct;
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([168., 34.], egui::Label::new(label));
                if button(
                    ui,
                    if ru { "Открыть…" } else { "Open…" },
                    106.,
                    if palette { direct_ready } else { ready },
                ) {
                    start = Some((kind, false));
                }
                if button(
                    ui,
                    if ru {
                        "Сохранить…"
                    } else {
                        "Save…"
                    },
                    116.,
                    ready
                        && if palette {
                            app.ak820_rgb_direct_capture().is_some()
                        } else {
                            valid
                        },
                ) {
                    start = Some((kind, true));
                }
                if palette && button(ui, if ru { "Считать" } else { "Read" }, 100., direct_ready)
                {
                    self.file_note = None;
                    app.ak820_rgb_palette_request(ui.ctx(), None);
                }
                if kind == Kind::Colors
                    && !app.ak820_demo
                    && button(
                        ui,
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
            } else if button(
                ui,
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
