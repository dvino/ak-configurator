use super::*;
use crate::ak820_rgb_apps::{Binding, Rules, Target, MAX_RULES};
use crate::ui_style::{modern_button, modern_dropdown_select_sized, settings_segmented_control};

#[derive(Clone, Default)]
struct Choices {
    selected: Option<Target>,
    manual: bool,
    name: String,
    scene: SceneChoice,
    desktop: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SceneChoice {
    Preset(Look),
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

    fn preview(self, binding: Option<&Binding>, desktop: &Scene) -> Option<Scene> {
        match self {
            Self::Preset(look) => Some(look.scene()),
            Self::Editor => Some(desktop.clone()),
            Self::Saved => binding?.scene().ok(),
        }
    }

    fn differs(self, binding: Option<&Binding>, desktop: &Scene) -> bool {
        match self {
            Self::Saved => false,
            Self::Editor => {
                binding.is_none_or(|b| b.look.is_some() || b.scene().as_ref() != Ok(desktop))
            }
            Self::Preset(look) => binding.is_none_or(|b| b.look != Some(look)),
        }
    }
}

pub(super) fn reset_selection(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.remove::<Choices>(id));
}

impl Choices {
    fn active(&self, rules: &Rules) -> Option<usize> {
        let target = self.selected.as_ref()?;
        rules
            .entries
            .iter()
            .position(|binding| binding.target.same(target))
    }

    fn choose(&mut self, rules: &Rules, target: Option<Target>) {
        self.manual = target.is_none();
        self.selected = target;
        self.error = None;
        self.desktop = false;
        self.scene = self
            .active(rules)
            .map(|index| SceneChoice::stored(&rules.entries[index]))
            .unwrap_or_default();
    }

    fn assign(
        &self,
        rules: &mut Rules,
        target: Target,
        desktop: &Scene,
    ) -> Result<(), &'static str> {
        let look = match self.scene {
            SceneChoice::Preset(look) => Some(look),
            SceneChoice::Editor => None,
            SceneChoice::Saved => return Err("select a new scene before saving"),
        };
        rules.bind(target, look, desktop)?;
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
    if binding.is_some_and(|b| b.look.is_none()) {
        labels.push(
            if ru {
                "Сохранённая"
            } else {
                "Saved scene"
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
        choices.desktop = false;
        choices.error = None;
    }
}

pub(super) fn save_rules(app: &mut EntropyApp, rules: Rules, ru: bool) -> Result<(), String> {
    let previous = app.app_settings.ak820_lighting.take();
    if rules.desktop.is_some() || !rules.entries.is_empty() {
        app.app_settings.ak820_lighting = Some(rules);
    }
    if !app.ak820_demo && try_save_app_settings(&app.app_settings).is_err() {
        app.app_settings.ak820_lighting = previous;
        return Err(if ru {
            "Не удалось сохранить привязки."
        } else {
            "Could not save app lighting."
        }
        .into());
    }
    Ok(())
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
    let mut rules = app.app_settings.ak820_lighting.clone().unwrap_or_default();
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
        choices.choose(&rules, apps.first().cloned());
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
                choices.choose(&rules, apps.get(i).cloned());
            }
            let binding = choices.active(&rules).and_then(|i| rules.entries.get(i));
            choose_scene(ui, id.with("scene"), ru, &mut choices, binding, scene_width);
            let replace = binding.is_some();
            let changed = choices.scene.differs(binding, desktop);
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
            save = modern_button(
                ui,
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
                choices.error = save_rules(app, next.clone(), ru).err();
                if choices.error.is_none() {
                    rules = next;
                    choices.choose(&rules, Some(target));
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
    let active = choices.active(&rules);
    let focus_id = if choices.desktop { None } else { active };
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
            if let Some(i) = settings_segmented_control(
                ui,
                "ak820-preview-app",
                &tabs,
                usize::from(choices.desktop),
                Vec2::new(254., 32.),
            ) {
                choices.desktop = i == 1;
                if app.ak820_demo && playing {
                    app.ak820_rgb_demo_focus(if choices.desktop { None } else { active });
                }
            }
        }
        if app.ak820_demo && !running {
            super::pause_button(ui, ru);
        } else if !running {
            let label = if ru { "Включить" } else { "Start" };
            if modern_button(
                ui,
                label,
                Vec2::new(116., 32.),
                !unavailable && !rules.entries.is_empty() && app.ak820_rgb_controls_ready(),
            )
            .clicked()
            {
                if let Ok(book) = rules.compile() {
                    app.ak820_rgb_apps_start(desktop.clone(), book, focus_id);
                } else {
                    choices.error = Some(
                        if ru {
                            "Проверьте сохранённые сцены."
                        } else {
                            "Check saved scenes."
                        }
                        .into(),
                    );
                }
            }
        }
    });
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
        let selected = choices
            .scene
            .preview(active.and_then(|i| rules.entries.get(i)), desktop);
        let scene = selected.as_ref().unwrap_or(desktop);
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
        let text = binding.look.map(|l| l.label(ru)).unwrap_or(if ru {
            "Своя сцена"
        } else {
            "Custom scene"
        });
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                if modern_button(
                    ui,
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
                    choices.choose(&rules, Some(binding.target.clone()));
                    if app.ak820_demo && playing {
                        app.ak820_rgb_demo_focus(Some(i));
                    }
                }
                ui.weak(text);
            });
        });
    }
    if remove.is_some_and(|i| rules.remove(i).is_ok()) {
        choices.error = save_rules(app, rules, ru).err();
        if choices.error.is_none() && remove == active {
            choices.scene = SceneChoice::default();
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, choices));
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(choices.scene.preview(current, &edited), Some(old));
        assert!(!choices.scene.differs(current, &edited));
        assert!(choices.assign(&mut rules, target.clone(), &edited).is_err());
        choices.scene = SceneChoice::Editor;
        assert!(choices.scene.differs(rules.entries.first(), &edited));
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
        assert!(!SceneChoice::Editor.differs(rules.entries.first(), &edited));
        choices.choose(&rules, None);
        assert_eq!(choices.scene, SceneChoice::Preset(Look::Game));
        assert!(choices.active(&rules).is_none());
    }
}
