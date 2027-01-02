use super::*;
use crate::ak820_rgb_apps::{Binding, Rules, Target, MAX_RULES};
use crate::ui_style::{icon_button, icon_segmented_control, modern_dropdown_select_sized};

#[derive(Clone, Default)]
struct Choices {
    selected: Option<Target>,
    manual: bool,
    name: String,
    scene: SceneChoice,
    shelf: library_ui::Shelf,
    desktop: bool,
    error: Option<String>,
    preview: Option<std::sync::Arc<PreviewCache>>,
}

// Keep only one immutable decoded binding across repaints. The full binding is
// the key because identity validation is part of Binding::scene.
struct PreviewCache {
    binding: Binding,
    scene: Result<Scene, &'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SceneChoice {
    Preset(Look),
    Library(usize),
    Shared(usize),
    Editor,
    Saved,
}

impl Default for SceneChoice {
    fn default() -> Self {
        Self::Preset(Look::Game)
    }
}

impl SceneChoice {
    fn stored(binding: &Binding) -> Self {
        binding.look.map(Self::Preset).unwrap_or(Self::Saved)
    }

    #[cfg(test)]
    fn preview(self, binding: Option<&Binding>, desktop: &Scene) -> Option<Scene> {
        match self {
            Self::Preset(look) => Some(look.scene()),
            Self::Editor => Some(desktop.clone()),
            Self::Saved => binding?.scene().ok(),
            Self::Library(_) | Self::Shared(_) => None,
        }
    }

    fn differs(self, binding: Option<&Binding>, desktop: &Scene, decoded: Option<&Scene>) -> bool {
        match self {
            Self::Saved => false,
            Self::Editor | Self::Library(_) => binding.is_none_or(|b| {
                b.look.is_some() || b.shared_scene.is_some() || decoded != Some(desktop)
            }),
            Self::Shared(_) => true,
            Self::Preset(look) => binding.is_none_or(|b| b.look != Some(look)),
        }
    }
}

pub(super) fn reset_selection(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.remove::<Choices>(id));
}

impl Choices {
    fn decoded(&mut self, binding: Option<&Binding>) -> Option<&Scene> {
        let Some(binding) = binding else {
            self.preview = None;
            return None;
        };
        if self
            .preview
            .as_ref()
            .is_none_or(|cached| cached.binding != *binding)
        {
            self.preview = Some(std::sync::Arc::new(PreviewCache {
                binding: binding.clone(),
                scene: binding.scene(),
            }));
        }
        self.preview.as_ref()?.scene.as_ref().ok()
    }

    fn active(&self, rules: &Rules) -> Option<usize> {
        let target = self.selected.as_ref()?;
        rules
            .entries
            .iter()
            .position(|binding| binding.target.same(target))
    }

    fn choose(&mut self, rules: &Rules, target: Option<Target>) {
        self.preview = None;
        self.manual = target.is_none();
        self.selected = target;
        self.error = None;
        self.desktop = false;
        self.scene = self
            .active(rules)
            .map(|index| SceneChoice::stored(&rules.entries[index]))
            .unwrap_or_default();
    }

    fn sync_library(
        &mut self,
        current: Option<&std::sync::Arc<crate::ak820_rgb_library::Library>>,
        rules: &Rules,
    ) {
        if self.shelf.sync(current)
            && matches!(self.scene, SceneChoice::Library(_) | SceneChoice::Shared(_))
        {
            // A deletion or a new favorite can move every index. Do not select
            // another item under a stale index.
            self.scene = self
                .active(rules)
                .map(|i| SceneChoice::stored(&rules.entries[i]))
                .unwrap_or_default();
            self.preview = None;
        }
    }

    fn assign(
        &self,
        rules: &mut Rules,
        target: Target,
        desktop: &Scene,
    ) -> Result<(), &'static str> {
        let (look, source) = match self.scene {
            SceneChoice::Preset(look) => (Some(look), desktop),
            SceneChoice::Editor => (None, desktop),
            SceneChoice::Library(i) | SceneChoice::Shared(i) => (
                None,
                &self.shelf.scenes().get(i).ok_or("missing saved scene")?.1,
            ),
            SceneChoice::Saved => return Err("select a new scene before saving"),
        };
        if let SceneChoice::Shared(i) = self.scene {
            rules.bind_shared(
                target,
                &self.shelf.scenes().get(i).ok_or("missing saved scene")?.0,
            )?;
        } else {
            rules.bind(target, look, source)?;
        }
        rules.compile()?;
        rules.desktop = Some(desktop.encode_preset()?);
        Ok(())
    }
}

fn choose_scene(
    ui: &mut egui::Ui,
    id: egui::Id,
    ru: bool,
    choices: &mut Choices,
    binding: Option<&Binding>,
    width: f32,
) {
    let mut labels: Vec<_> = Look::ALL.iter().map(|l| l.label(ru).to_string()).collect();
    let mut options = Look::ALL.map(SceneChoice::Preset).to_vec();
    labels.push(
        if ru {
            "Из редактора"
        } else {
            "From editor"
        }
        .into(),
    );
    options.push(SceneChoice::Editor);
    for (i, (item, _)) in choices.shelf.scenes().iter().enumerate() {
        let prefix = match (item.favorite(), ru) {
            (true, true) => "Копия · избранное",
            (true, false) => "Copy · favorite",
            (false, true) => "Копия · библиотека",
            (false, false) => "Copy · library",
        };
        labels.push(format!("{prefix} · {}", item.name()));
        options.push(SceneChoice::Library(i));
        labels.push(format!(
            "{} · {}",
            if ru {
                "Связать со сценой"
            } else {
                "Link scene"
            },
            item.name()
        ));
        options.push(SceneChoice::Shared(i));
    }
    if binding.is_some_and(|b| b.look.is_none()) {
        labels.push(
            if ru {
                if binding.is_some_and(|b| b.shared_scene.is_some()) {
                    "Связанная сцена"
                } else {
                    "Сохранённая"
                }
            } else {
                if binding.is_some_and(|b| b.shared_scene.is_some()) {
                    "Linked scene"
                } else {
                    "Saved scene"
                }
            }
            .into(),
        );
        options.push(SceneChoice::Saved);
    }
    let selected = options
        .iter()
        .position(|c| *c == choices.scene)
        .unwrap_or(0);
    choices.scene = options[selected];
    if let Some(i) = modern_dropdown_select_sized(ui, id, &labels, selected, width, 34., 13.).1 {
        choices.scene = options[i];
        choices.preview = None;
        choices.desktop = false;
        choices.error = None;
    }
}

pub(super) fn save_rules(app: &mut EntropyApp, rules: Rules, ru: bool) -> Result<(), String> {
    let mut settings = app.app_settings.clone();
    settings.ak820_lighting =
        (rules.desktop.is_some() || !rules.entries.is_empty()).then_some(rules);
    super::save_lighting_settings(app, settings, ru)
}

#[cfg(target_os = "linux")]
fn gnome_setup(
    app: &mut EntropyApp,
    ui: &mut egui::Ui,
    ru: bool,
    unavailable: bool,
    playing: bool,
) -> bool {
    app.poll_gnome_integration_install(ui.ctx());
    let busy = app.gnome_integration_install_task.is_some();
    if !busy && !unavailable {
        // A later disable must offer setup again.
        app.gnome_integration_install_result = None;
        return false;
    }
    let result = app.gnome_integration_install_result.as_ref();
    let conflict =
        matches!(result, Some(Err(error)) if error == crate::app_discovery::GNOME_FILES_CONFLICT);
    let feedback = busy || result.is_some();
    let retry = !busy && !conflict && !result.is_some_and(|value| value.is_ok());
    ui.horizontal_wrapped(|ui| {
        if retry
            && ui
                .link(if ru {
                    "Настроить GNOME"
                } else {
                    "Set up GNOME"
                })
                .clicked()
        {
            app.gnome_confirmation_open = true;
        }
        if feedback {
            let (message, color) = app.gnome_integration_install_feedback(
                app.app_settings.language,
                ui.visuals().dark_mode,
            );
            ui.colored_label(color, message);
        } else {
            ui.label(match (playing, ru) {
                (true, true) => "Активное окно недоступно. Включена подсветка рабочего стола.",
                (true, false) => "No active window is available. Using desktop lighting.",
                (false, true) => "Для автопереключения сцен нужно расширение Entropy.",
                (false, false) => "Automatic scene switching needs the Entropy extension.",
            });
        }
    });
    true
}

pub(super) fn apps_page(
    app: &mut EntropyApp,
    ui: &mut egui::Ui,
    id: egui::Id,
    desktop: &Scene,
    ru: bool,
    minute: u16,
) {
    let mut choices = ui
        .ctx()
        .data(|d| d.get_temp::<Choices>(id))
        .unwrap_or_default();
    let empty = Rules::default();
    let rules = app.app_settings.ak820_lighting.as_ref().unwrap_or(&empty);
    choices.sync_library(app.app_settings.ak820_library.as_ref(), rules);
    let running = app.ak820_rgb_scene_running();
    let playing = app.ak820_rgb_apps_running();
    let mut apps: Vec<_> = rules.entries.iter().map(|b| b.target.clone()).collect();
    if let Some(saved) = choices
        .selected
        .as_ref()
        .filter(|s| !apps.iter().any(|a| a.same(s)))
    {
        apps.push(saved.clone());
    }
    #[cfg(target_os = "linux")]
    let mut gnome = false;
    let unavailable = if app.ak820_demo {
        for name in if ru {
            ["Пример игры", "Редактор"]
        } else {
            ["Example game", "Editor"]
        } {
            let item = Target::named(name).unwrap();
            if !apps.iter().any(|a| a.same(&item)) {
                apps.push(item);
            }
        }
        false
    } else {
        let snapshot = crate::app_discovery::application_discovery_snapshot();
        #[cfg(target_os = "linux")]
        {
            gnome = snapshot.foreground_status.backend == crate::app_discovery::GNOME_FOCUS_BACKEND;
        }
        let running_apps = crate::app_discovery::running_application_choices(&snapshot.available);
        for item in Target::choices(&running_apps).into_iter().take(128) {
            if !apps.iter().any(|a| a.same(&item)) {
                apps.push(item);
            }
        }
        matches!(
            snapshot.foreground_status.state,
            crate::app_discovery::ForegroundState::BackendUnavailable(_)
        )
    };
    if choices.selected.is_none() && !choices.manual {
        choices.choose(rules, apps.first().cloned());
    }
    let manual_label = if ru {
        "Указать вручную…"
    } else {
        "Enter a name…"
    };
    let labels: Vec<_> = apps
        .iter()
        .map(Target::display_label)
        .chain(std::iter::once(manual_label.into()))
        .collect();
    let selected = choices
        .selected
        .as_ref()
        .and_then(|a| apps.iter().position(|v| v.same(a)))
        .unwrap_or(apps.len());
    if apps.is_empty() {
        choices.manual = true;
    }
    if unavailable {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
    }
    #[cfg(target_os = "linux")]
    let setup_shown = !app.ak820_demo
        && (gnome
            || app.gnome_integration_install_task.is_some()
            || (!unavailable && app.gnome_integration_install_result.is_some()))
        && gnome_setup(app, ui, ru, unavailable, playing);
    #[cfg(not(target_os = "linux"))]
    let setup_shown = false;
    let rules = app.app_settings.ak820_lighting.as_ref().unwrap_or(&empty);
    if !setup_shown {
        ui.label(match (unavailable, playing, ru) {
            (true,true,true) => "Активное окно недоступно. Включена подсветка рабочего стола.",
            (true,true,false) => "No active window is available. Using desktop lighting.",
            (true,false,true) => "Система не сообщает активное окно. Можно настроить и посмотреть сцену без автопереключения.",
            (true,false,false) => "Active window unavailable. You can edit and preview scenes without automatic switching.",
            (false,_,true) => "Назначьте сцену игре или программе. Программы без своей сцены используют подсветку рабочего стола.",
            (false,_,false) => "Assign a scene to a game or app. Apps without a scene use the desktop lighting.",
        });
    }
    ui.add_space(6.);
    let width = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let scene_width = (width * 0.32).clamp(130., 240.);
    let button_width = if ru { 112. } else { 90. };
    let app_width = (width - scene_width - button_width - 2. * gap).max(130.);
    let mut save = false;
    ui.add_enabled_ui(!running, |ui| {
        ui.horizontal_wrapped(|ui| {
            if let Some(i) = modern_dropdown_select_sized(
                ui,
                id.with("target"),
                &labels,
                selected,
                app_width,
                34.,
                13.,
            )
            .1
            {
                choices.choose(rules, apps.get(i).cloned());
            }
            let binding = choices.active(rules).and_then(|i| rules.entries.get(i));
            choose_scene(ui, id.with("scene"), ru, &mut choices, binding, scene_width);
            let replace = binding.is_some();
            let scene_choice = choices.scene;
            let shelf = choices.shelf.clone();
            let source = match scene_choice {
                SceneChoice::Library(i) | SceneChoice::Shared(i) => &shelf.scenes()[i].1,
                _ => desktop,
            };
            let decoded = if matches!(
                scene_choice,
                SceneChoice::Editor | SceneChoice::Library(_) | SceneChoice::Shared(_)
            ) && binding.is_some_and(|b| b.look.is_none())
            {
                choices.decoded(binding)
            } else {
                None
            };
            let changed = scene_choice.differs(binding, source, decoded);
            let caption = if !changed {
                if ru {
                    "Сохранено"
                } else {
                    "Saved"
                }
            } else {
                match (replace, ru) {
                    (true, true) => "Сохранить",
                    (true, false) => "Save",
                    (false, true) => "Назначить",
                    (false, false) => "Assign",
                }
            };
            save = icon_button(
                ui,
                Icon::Save,
                caption,
                Vec2::new(button_width, 34.),
                changed && (choices.selected.is_some() || !choices.name.trim().is_empty()),
            )
            .clicked();
        });
        if choices.manual {
            ui.add(
                egui::TextEdit::singleline(&mut choices.name)
                    .desired_width(app_width)
                    .hint_text(if ru {
                        "Имя процесса, например game.exe"
                    } else {
                        "Process name, e.g. game.exe"
                    })
                    .char_limit(512),
            )
            .on_hover_text(if ru {
                "Имя процесса"
            } else {
                "Process name"
            });
        }
    });
    if save {
        let target = choices
            .selected
            .clone()
            .or_else(|| Target::named(&choices.name).ok());
        if let Some(target) = target {
            let mut next = rules.clone();
            if choices.assign(&mut next, target.clone(), desktop).is_ok() {
                choices.error = save_rules(app, next, ru).err();
                let rules = app.app_settings.ak820_lighting.as_ref().unwrap_or(&empty);
                if choices.error.is_none() {
                    choices.choose(rules, Some(target));
                    choices.name.clear();
                }
            } else if rules.entries.len() >= MAX_RULES {
                choices.error = Some(
                    if ru {
                        "Можно назначить до 16 программ."
                    } else {
                        "Up to 16 apps."
                    }
                    .into(),
                );
            } else {
                choices.error = Some(
                    if ru {
                        "Проверьте параметры сцены."
                    } else {
                        "Check the scene settings."
                    }
                    .into(),
                );
            }
        } else {
            choices.error = Some(
                if ru {
                    "Проверьте имя приложения."
                } else {
                    "Check the application name."
                }
                .into(),
            );
        }
    }
    ui.add_space(8.);
    let rules = app.app_settings.ak820_lighting.as_ref().unwrap_or(&empty);
    let active = choices.active(rules);
    let mut start = false;
    let mut focus = None;
    let preview_only = app.ak820_demo || !running;
    ui.horizontal_wrapped(|ui| {
        if preview_only {
            let tabs: Vec<_> = if ru {
                ["В программе", "Рабочий стол"]
            } else {
                ["In the app", "Desktop"]
            }
            .map(String::from)
            .to_vec();
            if let Some(i) = icon_segmented_control(
                ui,
                "ak820-preview-app",
                &tabs,
                &[Icon::AppWindow, Icon::Monitor],
                usize::from(choices.desktop),
                Vec2::new(254., 32.),
            ) {
                choices.desktop = i == 1;
                if app.ak820_demo && playing {
                    focus = Some(if choices.desktop { None } else { active });
                }
            }
        }
        if app.ak820_demo && !running {
            super::pause_button(ui, ru);
        } else if !running {
            let label = if ru { "Включить" } else { "Start" };
            if icon_button(
                ui,
                Icon::Play,
                label,
                Vec2::new(116., 32.),
                !unavailable && !rules.entries.is_empty() && app.ak820_rgb_controls_ready(),
            )
            .clicked()
            {
                start = true;
            }
        }
    });
    if start {
        match rules.compile() {
            Ok(book) => {
                let active = if choices.desktop { None } else { active };
                app.request_rgb_playback(ui.ctx(), desktop.clone(), Some(book), active);
            }
            Err(_) => {
                choices.error = Some(
                    if ru {
                        "Проверьте сохранённые сцены."
                    } else {
                        "Check saved scenes."
                    }
                    .into(),
                )
            }
        }
    }
    let rules = app.app_settings.ak820_lighting.as_ref().unwrap_or(&empty);
    if let Some(error) = &choices.error {
        ui.label(error);
    }
    let elapsed = super::preview_time(ui);
    let frame = if running {
        app.ak820_rgb_scene_preview()
    } else if choices.desktop {
        super::schedule_preview(ui, super::animated(desktop), &[desktop]);
        desktop.render(elapsed, minute).ok()
    } else {
        let choice = choices.scene;
        let scene = match choice {
            SceneChoice::Preset(look) => tools::preset(look),
            SceneChoice::Editor => desktop,
            SceneChoice::Library(i) | SceneChoice::Shared(i) => &choices.shelf.scenes()[i].1,
            SceneChoice::Saved => choices
                .decoded(active.and_then(|i| rules.entries.get(i)))
                .unwrap_or(desktop),
        };
        super::schedule_preview(ui, super::animated(scene), &[scene, desktop]);
        scene
            .render_capped(elapsed, minute, desktop.brightness_at(minute))
            .ok()
    };
    app.ak820_paint_keyboard(ui, id, frame, None);
    if app.ak820_demo {
        ui.weak(if ru {
            "В примере переключайте окна кнопками над клавиатурой."
        } else {
            "In this demo, use the buttons above the keyboard to switch windows."
        });
    } else if rules.entries.is_empty() && !unavailable {
        ui.weak(if ru {
            "Назначьте сцену и включите переключение. Настройки останутся на этом компьютере."
        } else {
            "Assign a scene and start switching. Your choices stay on this computer."
        });
    }
    let mut remove = None;
    for (i, binding) in rules.entries.iter().enumerate() {
        let text = binding.caption(ru);
        let visible = playing && app.ak820_rgb_visible_rule() == Some(i);
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                if icon_button(
                    ui,
                    Icon::Trash2,
                    if ru { "Убрать" } else { "Remove" },
                    Vec2::new(86., 30.),
                    !running,
                )
                .clicked()
                {
                    remove = Some(i);
                }
                if ui
                    .selectable_label(active == Some(i), binding.target.display_label())
                    .clicked()
                {
                    choices.choose(rules, Some(binding.target.clone()));
                    if app.ak820_demo && playing {
                        focus = Some(Some(i));
                    }
                }
                if visible {
                    ui.strong(if ru { "В кадре" } else { "On screen" });
                }
                let kind = if binding.shared_scene.is_some() {
                    if ru { "Общая · " } else { "Shared · " }
                } else { "" };
                ui.add(egui::Label::new(format!("{kind}{text}")).truncate()).on_hover_text(text);
            });
        });
    }
    if let Some(i) = remove {
        let mut next = rules.clone();
        if next.remove(i).is_ok() {
            choices.error = save_rules(app, next, ru).err();
            if choices.error.is_none() && remove == active {
                choices.scene = SceneChoice::default();
            }
        }
    }
    if let Some(target) = focus {
        app.ak820_rgb_demo_focus(target);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, choices));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_can_be_linked_or_assigned_as_an_independent_copy() {
        let desktop = Look::Game.scene();
        let mut library = crate::ak820_rgb_library::Library::default();
        library.add_scene("Dusk", &Look::Sunset.scene()).unwrap();
        let mut choices = Choices::default();
        choices
            .shelf
            .sync(Some(&std::sync::Arc::new(library.clone())));
        let mut rules = Rules::default();
        choices.scene = SceneChoice::Shared(0);
        choices
            .assign(&mut rules, Target::named("one").unwrap(), &desktop)
            .unwrap();
        assert_eq!(rules.entries[0].shared_scene.as_deref(), Some("Dusk"));
        choices.scene = SceneChoice::Library(0);
        choices
            .assign(&mut rules, Target::named("two").unwrap(), &desktop)
            .unwrap();
        assert_eq!(rules.entries[1].shared_scene, None);
        assert!(rules.validate_shared(Some(&library)).is_ok());
    }

    #[test]
    fn assigning_a_library_snapshot_preserves_desktop_and_is_independent_of_favorite_order() {
        let desktop = Look::Game.scene();
        let other = Look::Sunset.scene();
        let mut library = crate::ak820_rgb_library::Library::default();
        library.add_scene("Custom", &other).unwrap();
        library.add_scene("Another", &Look::Rain.scene()).unwrap();
        let mut choices = Choices::default();
        let mut rules = Rules::default();
        let target = Target::named("test-app").unwrap();
        let first = std::sync::Arc::new(library.clone());
        choices.sync_library(Some(&first), &rules);
        choices.choose(&rules, Some(target.clone()));
        choices.scene = SceneChoice::Library(0);
        choices
            .assign(&mut rules, target.clone(), &desktop)
            .unwrap();
        assert_eq!(rules.desktop_scene().as_ref(), Some(&desktop));
        assert_eq!(rules.entries[0].scene().unwrap(), other);
        library
            .toggle_favorite(&choices.shelf.scenes()[0].0)
            .unwrap();
        choices.sync_library(Some(&std::sync::Arc::new(library)), &rules);
        assert_eq!(choices.scene, SceneChoice::Saved);
        assert_eq!(rules.entries[0].scene().unwrap(), other);
        choices.sync_library(None, &rules);
        choices.scene = SceneChoice::Library(0);
        let before = rules.clone();
        assert!(choices.assign(&mut rules, target, &desktop).is_err());
        assert_eq!(rules, before);
    }

    #[test]
    fn preview_cache_reuses_only_exact_binding() {
        let mut rules = Rules::default();
        let target = Target::named("game.exe").unwrap();
        let first = Look::Sunset.scene();
        let second = Look::Tide.scene();
        rules.bind(target, None, &first).unwrap();
        let mut choices = Choices::default();
        assert_eq!(choices.decoded(rules.entries.first()), Some(&first));
        let cached = choices.preview.as_ref().unwrap().clone();
        assert_eq!(choices.decoded(rules.entries.first()), Some(&first));
        assert!(std::sync::Arc::ptr_eq(
            &cached,
            choices.preview.as_ref().unwrap()
        ));
        rules.set_scene(0, &second).unwrap();
        assert_eq!(choices.decoded(rules.entries.first()), Some(&second));
        assert!(!std::sync::Arc::ptr_eq(
            &cached,
            choices.preview.as_ref().unwrap()
        ));
        assert!(choices.decoded(None).is_none());
        assert!(choices.preview.is_none());
    }

    #[test]
    fn editor_preview_matches_what_will_be_saved_and_preserves_a_snapshot() {
        let mut rules = Rules::default();
        let target = Target::named("game.exe").unwrap();
        let old = Look::Sunset.scene();
        let edited = Look::Tide.scene();
        rules.bind(target.clone(), None, &old).unwrap();
        let mut choices = Choices::default();
        choices.choose(&rules, Some(target.clone()));
        let current = rules.entries.first();
        assert_eq!(choices.scene, SceneChoice::Saved);
        assert_eq!(choices.scene.preview(current, &edited), Some(old.clone()));
        assert!(!choices.scene.differs(current, &edited, None));
        assert!(choices.assign(&mut rules, target.clone(), &edited).is_err());
        choices.scene = SceneChoice::Editor;
        assert!(choices
            .scene
            .differs(rules.entries.first(), &edited, Some(&old)));
        let displayed = choices
            .scene
            .preview(rules.entries.first(), &edited)
            .unwrap();
        assert_eq!(displayed, edited);
        choices.assign(&mut rules, target.clone(), &edited).unwrap();
        assert_eq!(rules.entries.len(), 1);
        choices.choose(&rules, Some(target));
        assert_eq!(
            choices
                .scene
                .preview(rules.entries.first(), &Look::Game.scene()),
            Some(displayed)
        );
        assert!(!SceneChoice::Editor.differs(rules.entries.first(), &edited, Some(&edited)));
        choices.choose(&rules, None);
        assert_eq!(choices.scene, SceneChoice::Preset(Look::Game));
        assert!(choices.active(&rules).is_none());
    }
}
