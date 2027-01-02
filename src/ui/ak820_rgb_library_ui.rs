//! Local snapshots and groups. A rule keeps a copy if a library entry is removed.
use super::*;
use crate::ak820_rgb_library::{Contents, Group, Library, SavedScene, MAX_GROUPS, MAX_SCENES};
use crate::ui_style::{icon_button, icon_only_button};
use std::sync::Arc;

/// Decoding up to twelve presets on every animation tick is unnecessary.
/// The desktop and portable-import paths replace the immutable Arc on a change.
#[derive(Clone, Default)]
pub(super) struct Shelf {
    source: Option<Arc<Library>>,
    items: Option<Arc<Contents>>,
}
impl Shelf {
    pub(super) fn sync(&mut self, current: Option<&Arc<Library>>) -> bool {
        match (self.source.as_ref(), current) {
            (Some(old), Some(new)) if Arc::ptr_eq(old, new) => return false,
            (None, None) => return false,
            _ => {}
        }
        self.source = current.cloned();
        self.items = current.and_then(|lib| lib.contents().ok()).map(Arc::new);
        true
    }
    pub(super) fn scenes(&self) -> &[(SavedScene, Scene)] {
        self.items.as_ref().map_or(&[], |items| &items.scenes)
    }
    pub(super) fn groups(&self) -> &[Group] {
        self.items.as_ref().map_or(&[], |items| &items.groups)
    }
    fn invalid(&self) -> bool {
        self.source.is_some() && self.items.is_none()
    }
    fn copy_for_edit(&self) -> Library {
        self.source.as_deref().cloned().unwrap_or_default()
    }
}

#[derive(Clone)]
enum Removal {
    Group(Group),
    Scene(SavedScene),
    Update(SavedScene, Scene),
}

#[derive(Clone, Default)]
struct State {
    shelf: Shelf,
    group_name: String,
    scene_name: String,
    selected: Option<SavedScene>,
    removal: Option<Removal>,
    expected_rules: Option<Option<crate::ak820_rgb_apps::Rules>>,
    error: Option<String>,
    only_favorites: bool,
    counts: Option<Arc<Matches>>,
}

struct Matches {
    item: SavedScene,
    rules: Option<crate::ak820_rgb_apps::Rules>,
    desktop: bool,
    linked: Vec<String>,
    apps: Vec<String>,
}

impl Matches {
    fn new(item: &SavedScene, app: &EntropyApp) -> Self {
        let rules = app.app_settings.ak820_lighting.clone();
        let mut desktop = false;
        let mut linked = Vec::new();
        let mut apps = Vec::new();
        if let (Ok(scene), Some(rules)) = (item.scene(), &rules) {
            desktop = rules.desktop_scene().as_ref() == Some(&scene);
            for binding in &rules.entries {
                if binding.shared_scene.as_deref() == Some(item.name()) {
                    linked.push(binding.target.choice_name());
                } else if binding.shared_scene.is_none() && binding.scene().as_ref() == Ok(&scene) {
                    apps.push(binding.target.choice_name());
                }
            }
        }
        Self {
            item: item.clone(),
            rules,
            desktop,
            linked,
            apps,
        }
    }
}

fn save(
    app: &mut EntropyApp,
    next: Library,
    rules: Option<crate::ak820_rgb_apps::Rules>,
    ru: bool,
) -> Result<(), String> {
    next.validate().map_err(|_| {
        if ru {
            "Проверьте библиотеку."
        } else {
            "Check the library."
        }
    })?;
    let mut settings = app.app_settings.clone();
    if let Some(rules) = &rules {
        rules.validate_shared(Some(&next)).map_err(str::to_owned)?;
    }
    settings.ak820_library = Some(Arc::new(next));
    settings.ak820_lighting = rules;
    super::save_lighting_settings(app, settings, ru)
}

/// Display all positions using the same geometry, time, brightness and color
/// conversion as the large preview. A sparse sampling can hide a one-key change.
fn samples(ui: &mut egui::Ui, frame: &Frame) {
    let width = ui.available_width().clamp(115., 238.);
    let scale = width / 232.;
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, scale * 76.), egui::Sense::hover());
    if !ui.is_rect_visible(area) {
        return;
    }
    for (&(x, y), &rgb) in crate::ak820_rgb_compositor::LED_POINTS.iter().zip(frame) {
        let center = area.min + egui::vec2(x as f32, y as f32 + 6.) * scale;
        ui.painter().rect_filled(
            egui::Rect::from_center_size(center, egui::Vec2::splat(9. * scale)),
            2.,
            keyboard::preview_color(rgb),
        );
    }
}

fn compare(ui: &mut egui::Ui, current: &Scene, other: &Scene, ru: bool) -> bool {
    let now = chrono::Local::now();
    let minute = (now.hour() * 60 + now.minute()) as u16;
    let elapsed = preview_time(ui);
    schedule_preview(ui, animated(current) || animated(other), &[current, other]);
    if let (Ok(a), Ok(b)) = (
        current.render(elapsed, minute),
        other.render(elapsed, minute),
    ) {
        let n = a
            .iter()
            .zip(&b)
            .filter(|(left, right)| left != right)
            .count();
        ui.columns(2, |cols| {
            cols[0].label(if ru {
                "В редакторе"
            } else {
                "In editor"
            });
            samples(&mut cols[0], &a);
            cols[1].label(if ru {
                "В библиотеке"
            } else {
                "In library"
            });
            samples(&mut cols[1], &b);
        });
        ui.weak(match (ru, n) {
            (true, 0) => "В этом кадре все цвета совпадают.".to_owned(),
            (false, 0) => "All colors match in this frame.".to_owned(),
            (true, _) => format!("Различия в этом кадре · {n} из {LED_COUNT} клавиш"),
            (false, _) => format!("{n} of {LED_COUNT} keys differ in this frame."),
        });
    }
    icon_button(
        ui,
        Icon::FolderOpen,
        if ru {
            "Открыть в редакторе"
        } else {
            "Open in editor"
        },
        egui::vec2(180., 32.),
        current != other,
    )
    .clicked()
}

fn confirm(ui: &mut egui::Ui, app: &EntropyApp, state: &mut State, ru: bool) -> Option<Removal> {
    let item = state.removal.as_ref()?;
    let updating = matches!(item, Removal::Update(_, _));
    ui.separator();
    match item {
        Removal::Group(g) => {
            ui.label(if ru {
                format!("Удалить группу «{}»?", g.name())
            } else {
                format!("Delete group “{}”?", g.name())
            });
        }
        Removal::Scene(s) | Removal::Update(s, _) => {
            if state
                .counts
                .as_ref()
                .is_none_or(|c| c.item != *s || c.rules != app.app_settings.ak820_lighting)
            {
                state.counts = Some(Arc::new(Matches::new(s, app)));
            }
            let matches = state.counts.as_ref().unwrap();
            let count = matches.linked.len();
            match item {
                Removal::Update(_, _) => {
                    ui.label(if ru {
                        format!("Обновить сцену «{}»? Связанных правил: {count}.", s.name())
                    } else {
                        format!("Update scene “{}”? Linked rules: {count}.", s.name())
                    });
                }
                _ => {
                    ui.label(if ru { format!("Удалить сцену «{}»? Связанных правил: {count}. Они станут независимыми копиями.", s.name()) } else { format!("Delete scene “{}”? Linked rules: {count}. They will become independent copies.", s.name()) });
                }
            }
            for name in &matches.linked {
                ui.label(name);
            }
            if matches.desktop || !matches.apps.is_empty() {
                ui.label(if ru {
                    "Эти копии сохранятся"
                } else {
                    "These copies will remain"
                });
                if matches.desktop {
                    ui.weak(if ru {
                        "Рабочий стол"
                    } else {
                        "Desktop"
                    });
                }
                for name in &matches.apps {
                    ui.weak(name);
                }
            } else {
                ui.weak(if ru {
                    "Совпадающих копий в правилах и на рабочем столе нет."
                } else {
                    "No matching desktop or app copies."
                });
            }
        }
    }
    let mut remove = false;
    ui.horizontal_wrapped(|ui| {
        if icon_button(
            ui,
            Icon::X,
            if ru { "Отмена" } else { "Cancel" },
            egui::vec2(98., 32.),
            true,
        )
        .clicked()
        {
            state.removal = None;
        }
        remove = icon_button(
            ui,
            if updating { Icon::Save } else { Icon::Trash2 },
            if updating {
                if ru {
                    "Обновить"
                } else {
                    "Update"
                }
            } else if ru {
                "Удалить"
            } else {
                "Delete"
            },
            egui::vec2(104., 32.),
            true,
        )
        .clicked();
    });
    if remove {
        state.removal.take()
    } else {
        None
    }
}

pub(super) fn reset(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.remove::<State>(id));
}

enum Edit {
    NewGroup,
    NewScene,
    Star(SavedScene),
    Delete(Removal),
}

impl State {
    fn apply(
        &mut self,
        edit: Edit,
        e: &Editor,
        app: &mut EntropyApp,
        ru: bool,
    ) -> Result<(), String> {
        if matches!(edit, Edit::Delete(_))
            && self.expected_rules.as_ref() != Some(&app.app_settings.ak820_lighting)
        {
            return Err(if ru {
                "Правила изменились. Подтвердите действие снова."
            } else {
                "Rules changed. Confirm the action again."
            }
            .into());
        }
        let mut next = self.shelf.copy_for_edit();
        let mut rules = app.app_settings.ak820_lighting.clone();
        if let Some(r) = &rules {
            r.validate_shared(Some(&next)).map_err(str::to_owned)?;
        }
        let result = match &edit {
            Edit::NewGroup => next.add_group(&self.group_name, &normalized_mask(&e.selected)),
            Edit::NewScene => next.add_scene(&self.scene_name, &e.scene),
            Edit::Star(s) => next.toggle_favorite(s),
            Edit::Delete(Removal::Scene(s)) => {
                if let Some(r) = &mut rules {
                    r.detach_shared(s.name());
                }
                next.remove_scene(s)
            }
            Edit::Delete(Removal::Update(s, scene)) => next.update_scene(s, scene).and_then(|()| {
                if let Some(r) = &mut rules {
                    r.update_shared(s.name(), scene)?;
                }
                Ok(())
            }),
            Edit::Delete(Removal::Group(g)) => next.remove_group(g),
        };
        result.map_err(|_| match edit {
            Edit::NewScene | Edit::NewGroup => {
                if ru {
                    "Укажите уникальное имя до 48 байт без косых черт."
                } else {
                    "Use a unique name up to 48 bytes with no slashes."
                }
            }
            _ => {
                if ru {
                    "Элемент изменился. Выберите его снова."
                } else {
                    "The item changed. Select it again."
                }
            }
        })?;
        save(app, next, rules, ru)?;
        self.removal = None;
        self.expected_rules = None;
        self.counts = None;
        match edit {
            Edit::NewGroup => self.group_name.clear(),
            Edit::NewScene => self.scene_name.clear(),
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn show(
    e: &mut Editor,
    app: &mut EntropyApp,
    ui: &mut egui::Ui,
    id: egui::Id,
    ru: bool,
) {
    let mut state = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<State>(id))
        .unwrap_or_default();
    if state.shelf.sync(app.app_settings.ak820_library.as_ref()) {
        state.removal = None;
        state.counts = None;
        if state
            .selected
            .as_ref()
            .is_some_and(|s| !state.shelf.scenes().iter().any(|(item, _)| item == s))
        {
            state.selected = None;
        }
    }
    if state.shelf.invalid() {
        ui.colored_label(
            ui.visuals().error_fg_color,
            if ru {
                "Библиотека повреждена или имеет неподдерживаемую версию."
            } else {
                "The library is invalid or has an unsupported version."
            },
        );
        ui.ctx().data_mut(|d| d.insert_temp(id, state));
        return;
    }
    let busy = app.ak820_rgb_local_edit_busy() || e.pending_save || e.file.is_some();
    let mut edit = None;
    if busy {
        ui.weak(if ru {
            "Дождитесь завершения операции или остановите воспроизведение."
        } else {
            "Wait for the current operation or stop playback."
        });
    }
    ui.add_enabled_ui(!busy, |ui| {
        if state.removal.is_some() {
            if let Some(item) = confirm(ui, app, &mut state, ru) {
                edit = Some(Edit::Delete(item));
            }
            return;
        }
        let groups = state.shelf.groups();
        let title = if ru {
            "Группы клавиш"
        } else {
            "Key groups"
        };
        ui.strong(format!("{title} · {} / {MAX_GROUPS}", groups.len()));
        ui.horizontal_wrapped(|ui| {
            let placeholder = if ru {
                "Название группы"
            } else {
                "Group name"
            };
            ui.add(
                egui::TextEdit::singleline(&mut state.group_name)
                    .hint_text(placeholder)
                    .id(id.with("group-name"))
                    .char_limit(48)
                    .desired_width(140.),
            );
            if icon_button(
                ui,
                Icon::Save,
                if ru {
                    "Сохранить выбор"
                } else {
                    "Save selection"
                },
                egui::vec2(152., 32.),
                groups.len() < MAX_GROUPS
                    && !e.selected.is_empty()
                    && !state.group_name.trim().is_empty(),
            )
            .clicked()
            {
                edit = Some(Edit::NewGroup);
            }
        });
        if e.selected.is_empty() && groups.is_empty() {
            ui.weak(if ru {
                "Выберите клавиши на схеме и назовите группу."
            } else {
                "Select keys on the keyboard and name the group."
            });
        }
        for g in groups {
            ui.push_id(("group", g.name()), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let w = (ui.available_width() - 112.).clamp(128., 310.);
                    let label = format!("{} · {}", g.name(), g.leds().len());
                    let response = crate::ui_style::icon_choice(
                        ui,
                        Icon::SquareDashed,
                        &label,
                        w,
                        e.selected == g.leds(),
                    );
                    if response.clicked() {
                        e.sampling = false;
                        e.selected = g.leds().to_vec();
                        e.anchor = e.selected.first().copied();
                        e.select_group_layer();
                    }
                    let remove = if ru {
                        format!("Удалить группу «{}»", g.name())
                    } else {
                        format!("Delete group “{}”", g.name())
                    };
                    if icon_only_button(ui, Icon::Trash2, &remove, egui::vec2(32., 30.), true)
                        .clicked()
                    {
                        state.removal = Some(Removal::Group(g.clone()));
                        state.expected_rules = Some(app.app_settings.ak820_lighting.clone());
                    }
                })
            });
        }
        ui.separator();
        let scenes = state.shelf.scenes();
        ui.horizontal_wrapped(|ui| {
            let title = if ru { "Сцены" } else { "Scenes" };
            ui.strong(format!("{title} · {} / {MAX_SCENES}", scenes.len()));
            if !scenes.is_empty() {
                ui.checkbox(
                    &mut state.only_favorites,
                    if ru {
                        "Только избранные"
                    } else {
                        "Favorites only"
                    },
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.scene_name)
                    .id(id.with("scene-name"))
                    .hint_text(if ru {
                        "Название сцены"
                    } else {
                        "Scene name"
                    })
                    .char_limit(48)
                    .desired_width(140.),
            );
            if icon_button(
                ui,
                Icon::Save,
                if ru {
                    "Сохранить сцену"
                } else {
                    "Save scene"
                },
                egui::vec2(152., 32.),
                scenes.len() < MAX_SCENES && !state.scene_name.trim().is_empty(),
            )
            .clicked()
            {
                edit = Some(Edit::NewScene);
            }
        });
        for (item, scene) in scenes {
            if state.only_favorites && !item.favorite() {
                continue;
            }
            let mut active = state.selected.as_ref() == Some(item);
            ui.push_id(("scene", item.name()), |ui| {
                let mut reveal = false;
                ui.horizontal_wrapped(|ui| {
                    let star = match (ru, item.favorite()) {
                        (true, true) => "Убрать из избранного",
                        (true, false) => "В избранное",
                        (false, true) => "Remove from favorites",
                        (false, false) => "Add to favorites",
                    };
                    let star = format!("{star} · {}", item.name());
                    let res = icon_only_button(ui, Icon::Star, &star, egui::vec2(32., 30.), true);
                    if item.favorite() {
                        ui.painter().rect_stroke(
                            res.rect.shrink(1.),
                            7.,
                            egui::Stroke::new(1.5, crate::ui_style::accent()),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if res.clicked() {
                        edit = Some(Edit::Star(item.clone()));
                    }
                    let w = (ui.available_width() - 54.).clamp(105., 268.);
                    let res =
                        crate::ui_style::icon_choice(ui, Icon::Layers, item.name(), w, active);
                    if res.clicked() {
                        active = !active;
                        state.selected = active.then(|| item.clone());
                        reveal = active;
                    }
                    let remove = if ru {
                        format!("Удалить сцену «{}»", item.name())
                    } else {
                        format!("Delete scene “{}”", item.name())
                    };
                    if icon_only_button(ui, Icon::Trash2, &remove, egui::vec2(32., 30.), true)
                        .clicked()
                    {
                        state.removal = Some(Removal::Scene(item.clone()));
                        state.expected_rules = Some(app.app_settings.ak820_lighting.clone());
                    }
                });
                if active {
                    let panel = ui.scope(|ui| compare(ui, &e.scene, scene, ru));
                    if reveal {
                        // Only on explicit selection. Do not steal the scroll
                        // position again during playback or after a resize.
                        panel.response.scroll_to_me(None);
                    }
                    if icon_button(
                        ui,
                        Icon::Save,
                        if ru {
                            "Обновить из редактора"
                        } else {
                            "Update from editor"
                        },
                        egui::vec2(180., 32.),
                        e.scene != *scene,
                    )
                    .clicked()
                    {
                        state.removal = Some(Removal::Update(item.clone(), e.scene.clone()));
                        state.expected_rules = Some(app.app_settings.ak820_lighting.clone());
                    }
                    if panel.inner {
                        // The surrounding editor records one undo entry and saves the desktop scene.
                        e.scene = scene.clone();
                        e.reset_selection();
                        e.preview_layers = 0;
                    }
                }
            });
        }
    });
    let edited = edit.is_some();
    if let Some(edit) = edit {
        state.error = state.apply(edit, e, app, ru).err();
    }
    if let Some(error) = &state.error {
        let message = ui.colored_label(ui.visuals().error_fg_color, error);
        if edited {
            message.scroll_to_me(None);
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820_rgb_apps::{Look, Rules, Target};
    #[test]
    fn shelf_decodes_once_and_never_uses_a_stale_or_invalid_entry() {
        let mut shelf = Shelf::default();
        let mut lib = Library::default();
        lib.add_scene("Saved", &Look::Tide.scene()).unwrap();
        let source = Arc::new(lib);
        assert!(shelf.sync(Some(&source)));
        assert_eq!(shelf.scenes()[0].1, Look::Tide.scene());
        assert!(!shelf.sync(Some(&source)));
        let malformed = Arc::new(
            serde_json::from_str::<Library>(r#"{"version":2,"groups":[],"scenes":[]}"#).unwrap(),
        );
        assert!(shelf.sync(Some(&malformed)) && shelf.invalid());
        assert!(shelf.scenes().is_empty());
        assert!(shelf.sync(None) && !shelf.invalid());
    }
    #[test]
    fn library_deletion_preserves_desktop_and_app_copies() {
        let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
        let scene = Look::Game.scene();
        let mut lib = Library::default();
        lib.add_scene("Test", &scene).unwrap();
        save(&mut app, lib.clone(), None, false).unwrap();
        let mut rules = Rules::default();
        rules.desktop = Some(scene.encode_preset().unwrap());
        rules
            .bind(Target::named("game").unwrap(), None, &scene)
            .unwrap();
        let item = lib.contents().unwrap().scenes[0].0.clone();
        rules
            .bind_shared(Target::named("player").unwrap(), &item)
            .unwrap();
        lib.add_scene("Other", &scene).unwrap();
        let other = lib.find_scene("Other").unwrap();
        rules
            .bind_shared(Target::named("mail").unwrap(), other)
            .unwrap();
        app.app_settings.ak820_lighting = Some(rules.clone());
        let matches = Matches::new(&item, &app);
        assert!(matches.desktop);
        assert_eq!(matches.apps, ["game"]);
        assert_eq!(matches.linked, ["player"]);
        assert_eq!(Matches::new(other, &app).linked, ["mail"]);
        lib.remove_scene(&item).unwrap();
        rules.detach_shared(item.name());
        save(&mut app, lib, Some(rules.clone()), false).unwrap();
        assert_eq!(app.app_settings.ak820_lighting, Some(rules));
    }
}
