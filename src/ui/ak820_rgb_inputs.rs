//! The preview never starts a capture or listens on a port. Each external
//! source requires a separate, visible action and uses the same scene limit.
use super::ak820_rgb_palette::tools::{lighting_primary, lighting_switch};
use super::*;
use crate::ak820_rgb_audio::{self as audio, Colors, Display, Options};
use crate::ak820_rgb_compositor::Scene;
use crate::ui_style::{modern_dropdown_select_sized, settings_segmented_control};
use chrono::Timelike;

#[derive(Clone)]
struct Controls {
    options: Options,
    test: bool,
    port: u16,
    advanced: bool,
    dirty: bool,
    save_error: bool,
    input_rgb: [u8; 3],
    input_colors: crate::ak820_rgb_scheduler::Frame,
    input_single: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RgbInputSection {
    Music,
    OpenRgb,
}

impl Controls {
    fn new(app: &EntropyApp) -> Self {
        let options = app
            .app_settings
            .ak820_music
            .clone()
            .filter(|v| v.validate().is_ok())
            .unwrap_or_else(|| Options {
                colors: Colors::Aurora,
                ..Options::default()
            });
        Self {
            options,
            test: app.ak820_demo,
            port: crate::ak820_openrgb_bridge::DEFAULT_PORT,
            advanced: false,
            dirty: false,
            save_error: false,
            input_rgb: [221, 87, 180],
            input_colors: [[31, 134, 190]; crate::ak820_rgb::LED_COUNT],
            input_single: false,
        }
    }

    fn music(
        &mut self,
        app: &mut EntropyApp,
        ui: &mut egui::Ui,
        id: egui::Id,
        scene: &Scene,
        ru: bool,
    ) {
        let running = app.ak820_rgb_scene_running();
        let music = app.ak820_rgb_music_running();
        let old = self.options.clone();
        let ready = !running && app.ak820_rgb_controls_ready() && scene.validate().is_ok();
        let w = ui.available_width();
        let width = (w - 420.).clamp(218., 330.);
        let mut start = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 34.;
            ui.add_enabled_ui(!running || music, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let displays = [Display::Spectrum, Display::Pulse, Display::Bass];
                    let names = displays.map(|d| display_label(d, ru).to_string());
                    let selected = displays
                        .iter()
                        .position(|v| *v == self.options.display)
                        .unwrap_or(0);
                    if let Some(i) = settings_segmented_control(
                        ui,
                        id.with("display"),
                        &names,
                        selected,
                        egui::vec2(width, 34.),
                    ) {
                        self.options.display = displays[i];
                    }
                    let colors = [Colors::Aurora, Colors::Fire, Colors::Ice, Colors::Solid];
                    let names = if ru {
                        ["Сияние", "Огонь", "Лёд", "Свой цвет"]
                    } else {
                        ["Aurora", "Fire", "Ice", "Custom color"]
                    }
                    .map(String::from);
                    let selected = colors
                        .iter()
                        .position(|v| *v == self.options.colors)
                        .unwrap_or(0);
                    if let Some(i) = modern_dropdown_select_sized(
                        ui,
                        id.with("colors"),
                        &names,
                        selected,
                        146.,
                        34.,
                        13.,
                    )
                    .1
                    {
                        self.options.colors = colors[i];
                    }
                    if self.options.colors == Colors::Solid {
                        ui.color_edit_button_srgb(&mut self.options.color)
                            .on_hover_text(if ru {
                                "Цвет подсветки"
                            } else {
                                "Lighting color"
                            });
                    }
                });
            });
            if !running {
                let text = match (ru, self.test) {
                    (true, true) => "Проверить",
                    (true, false) => "Включить",
                    (false, true) => "Try it",
                    (false, false) => "Start",
                };
                let space = ui.available_size_before_wrap().x;
                if space > 126. {
                    ui.add_space(space - 126.);
                }
                if app.ak820_demo {
                    super::ak820_rgb_palette::pause_button(ui, ru);
                } else {
                    start = lighting_primary(ui, text, 116., ready);
                }
            }
        });
        if start {
            app.ak820_rgb_music_start(scene.clone(), self.options.clone(), self.test);
        }
        ui.add_space(7.);
        let preview = if app.ak820_rgb_scene_running() {
            app.ak820_rgb_scene_preview()
        } else {
            let now = chrono::Local::now();
            let minute = (now.hour() * 60 + now.minute()) as u16;
            super::ak820_rgb_palette::schedule_preview(ui, true, &[scene]);
            let ms = super::ak820_rgb_palette::preview_time(ui);
            Some(audio::render(
                &audio::demo_bars(ms),
                &self.options,
                scene.brightness_at(minute),
            ))
        };
        app.ak820_paint_keyboard(ui, id, preview, None);
        ui.add_space(6.);
        if app.ak820_demo {
            ui.weak(if ru {
                "Для примера используется тестовый сигнал. Звук компьютера не захватывается."
            } else {
                "The demo uses a test signal. No system audio is captured."
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                let names = if ru {
                    ["Системный звук", "Тестовый сигнал"]
                } else {
                    ["System audio", "Test signal"]
                }
                .map(String::from);
                ui.add_enabled_ui(!app.ak820_rgb_scene_running(), |ui| {
                    if let Some(i) = settings_segmented_control(
                        ui,
                        id.with("source"),
                        &names,
                        usize::from(self.test),
                        egui::vec2(294., 32.),
                    ) {
                        self.test = i == 1;
                    }
                });
                if !self.test {
                    let text = if ru {
                        "Чувствительность"
                    } else {
                        "Sensitivity"
                    };
                    if crate::ui_style::icon_button(
                        ui,
                        crate::ui_icons::Icon::SlidersHorizontal,
                        text,
                        egui::vec2(160., 32.),
                        !app.ak820_rgb_scene_running(),
                    )
                    .clicked()
                    {
                        self.advanced = !self.advanced;
                    }
                }
            });
            if !app.ak820_rgb_scene_running() {
                ui.weak(match (ru,self.test){
                    (true,false)=>"На экране тестовый сигнал. «Включить» подключит звук компьютера без записи и передачи.",
                    (false,false)=>"Preview uses a test signal. Start uses system audio without recording or sharing it.",
                    (true,true)=>"Тестовый сигнал работает без доступа к звуку.",
                    (false,true)=>"The test signal does not access audio.",
                });
            }
            if self.advanced && !self.test && !app.ak820_rgb_scene_running() {
                ui.horizontal_wrapped(|ui| {
                    let gain = if ru {
                        "Автоусиление"
                    } else {
                        "Auto gain"
                    };
                    ui.label(gain);
                    lighting_switch(
                        ui,
                        id.with("gain"),
                        &mut self.options.automatic_gain,
                        egui::vec2(42., 22.),
                        gain,
                    );
                    let sensitivity = ui.label(if ru {
                        "Чувствительность"
                    } else {
                        "Sensitivity"
                    });
                    ui.add(
                        egui::DragValue::new(&mut self.options.sensitivity)
                            .range(1..=300)
                            .suffix("%"),
                    )
                    .labelled_by(sensitivity.id);
                    // CAVA uses 0 to 95 percent noise reduction.
                    let smoothing = ui.label(if ru {
                        "Сглаживание"
                    } else {
                        "Smoothing"
                    });
                    ui.add(
                        egui::DragValue::new(&mut self.options.smoothing)
                            .range(0..=95)
                            .suffix("%"),
                    )
                    .labelled_by(smoothing.id);
                });
            }
        }
        if old != self.options {
            app.ak820_rgb_music_visuals(&self.options);
            self.dirty = true;
        }
        if self.dirty && !ui.input(|i| i.pointer.primary_down()) {
            self.dirty = false;
            let prior = app.app_settings.ak820_music.replace(self.options.clone());
            self.save_error = !app.ak820_demo && try_save_app_settings(&app.app_settings).is_err();
            if self.save_error {
                app.app_settings.ak820_music = prior;
            }
        }
        if self.save_error {
            ui.weak(if ru {
                "Параметры музыки не сохранены."
            } else {
                "Music preferences could not be saved."
            });
        }
    }

    fn openrgb(
        &mut self,
        app: &mut EntropyApp,
        ui: &mut egui::Ui,
        id: egui::Id,
        scene: &Scene,
        ru: bool,
    ) {
        use crate::ak820_openrgb_bridge::Status;
        if app.ak820_demo || crate::isolated_runtime() {
            let now = chrono::Local::now();
            let minute = (now.hour() * 60 + now.minute()) as u16;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = 34.;
                let names = if ru {
                    ["Вся клавиатура", "Одна клавиша"]
                } else {
                    ["Whole keyboard", "Single key"]
                }
                .map(String::from);
                if let Some(i) = settings_segmented_control(
                    ui,
                    id.with("client-destination"),
                    &names,
                    usize::from(self.input_single),
                    egui::vec2(260., 34.),
                ) {
                    self.input_single = i == 1;
                }
                ui.color_edit_button_srgb(&mut self.input_rgb)
                    .on_hover_text(if ru {
                        "Цвет для примера"
                    } else {
                        "Sample color"
                    });
                if !self.input_single
                    && lighting_primary(
                        ui,
                        if ru {
                            "Передать цвет"
                        } else {
                            "Send color"
                        },
                        148.,
                        true,
                    )
                {
                    self.input_colors.fill(self.input_rgb);
                }
                if super::ak820_rgb_palette::tools::tool(
                    ui,
                    crate::ui_icons::Icon::Eraser,
                    if ru { "Очистить" } else { "Clear" },
                    102.,
                    true,
                ) {
                    self.input_colors.fill([0; 3]);
                }
            });
            ui.add_space(7.);
            let preview = crate::ak820_rgb_source::scale_input(
                self.input_colors,
                scene.brightness_at(minute),
            );
            if let Some(i) =
                app.ak820_paint_keyboard(ui, id, Some(preview), self.input_single.then_some(&[]))
            {
                self.input_colors[i] = self.input_rgb;
                ui.ctx().request_repaint();
            }
            ui.add_space(6.);
            ui.label(match(ru,self.input_single){
                (true,true)=>"Нажмите на клавишу, чтобы отправить ей цвет.",
                (false,true)=>"Click a key to send it a color.",
                (true,false)=>"Внешняя программа может передавать цвета всей клавиатуре или отдельным клавишам.",
                (false,false)=>"An external app can send colors to the whole keyboard or individual keys.",
            });
            ui.weak(if ru {
                "В примере порт OpenRGB остаётся закрытым."
            } else {
                "This demo keeps the OpenRGB port closed."
            });
            return;
        }
        let running = app.ak820_rgb_scene_running();
        let ready = !running && app.ak820_rgb_controls_ready() && scene.validate().is_ok();
        let state = app.ak820_openrgb_status();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 34.;
            ui.label(if ru { "Адрес" } else { "Address" });
            ui.monospace("127.0.0.1");
            ui.add_space(10.);
            let port = ui.label(if ru { "Порт" } else { "Port" });
            ui.add_enabled(
                !running,
                egui::DragValue::new(&mut self.port).range(1024..=65535),
            )
            .labelled_by(port.id);
            if !running {
                let space = ui.available_size_before_wrap().x;
                if space > 198. {
                    ui.add_space(space - 198.);
                }
                if lighting_primary(
                    ui,
                    if ru {
                        "Принимать цвета"
                    } else {
                        "Receive colors"
                    },
                    186.,
                    ready,
                ) {
                    app.ak820_rgb_openrgb_start(scene.clone(), self.port);
                }
            }
        });
        ui.add_space(7.);
        let preview = app.ak820_rgb_scene_preview().filter(|_| running);
        app.ak820_paint_keyboard(ui, id, preview, None);
        ui.add_space(6.);
        ui.label(match (ru, &state) {
            (true, Some(Status::Connected)) => {
                "Клиент подключён. Цветами управляет внешняя программа."
            }
            (false, Some(Status::Connected)) => "Connected. An external app controls the colors.",
            (true, Some(Status::Listening)) => {
                "Укажите этот адрес и порт в программе с поддержкой OpenRGB SDK."
            }
            (false, Some(Status::Listening)) => {
                "Enter this address and port in an OpenRGB SDK client."
            }
            (true, _) if running => "Остановите текущий эффект, чтобы подключить OpenRGB.",
            (false, _) if running => "Stop the current effect to connect OpenRGB.",
            (true, _) => {
                "Принимайте цвета из программы с поддержкой OpenRGB SDK на этом компьютере."
            }
            (false, _) => "Receive colors from an OpenRGB SDK client running on this computer.",
        });
        ui.weak(if ru {
            "Локальный порт открывается только по кнопке. Доступен один клиент за раз."
        } else {
            "The local port opens only when requested. One client at a time."
        });
    }
}
#[derive(Clone)]
struct LayeredRequest {
    scene: Scene,
    apps: Option<crate::ak820_rgb_apps::Playback>,
    grants: crate::ak820_rgb_source::Grants,
    generation: u64,
    seen: u64,
}

fn request_id() -> egui::Id {
    egui::Id::unique("ak820-layered-input-confirmation")
}

impl EntropyApp {
    /// Invoked by an explicit Start in Scenes or Apps. All data is frozen for
    /// the confirmation. Importing or previewing a scene cannot reach here.
    pub(super) fn request_rgb_playback(
        &mut self,
        ctx: &egui::Context,
        scene: Scene,
        apps: Option<crate::ak820_rgb_apps::Playback>,
        preview: Option<usize>,
    ) {
        let feeds = apps
            .as_ref()
            .map_or_else(|| scene.feeds(), |rules| rules.feeds(&scene));
        if !feeds.any() || self.ak820_demo {
            if let Some(apps) = apps {
                self.ak820_rgb_apps_start(scene, apps, preview);
            } else if !feeds.any() {
                self.ak820_rgb_scene_start(scene);
            }
            return;
        }
        if self.headless || !self.ak820_rgb_controls_ready() || scene.validate().is_err() {
            return;
        }
        let controls = ctx
            .data(|d| d.get_temp::<Controls>(self.ak820_music_preferences_id()))
            .unwrap_or_else(|| Controls::new(self));
        let request = LayeredRequest {
            scene,
            apps,
            grants: crate::ak820_rgb_source::Grants {
                audio: feeds.audio.then_some(controls.options),
                port: feeds.openrgb.then_some(controls.port),
            },
            generation: self.connection_generation,
            seen: ctx.cumulative_frame_nr(),
        };
        ctx.data_mut(|d| d.insert_temp(request_id(), Some(request)));
        ctx.request_repaint();
    }

    pub(super) fn confirm_rgb_playback(&mut self, ctx: &egui::Context, ru: bool, apps: bool) {
        let id = request_id();
        let Some(mut pending) = ctx
            .data_mut(|d| d.remove_temp::<Option<LayeredRequest>>(id))
            .flatten()
        else {
            return;
        };
        let frame = ctx.cumulative_frame_nr();
        if self.ak820_demo
            || self.headless
            || pending.generation != self.connection_generation
            || self.ak820_rgb_scene_running()
            || !self.ak820_rgb_controls_ready()
            || apps != pending.apps.is_some()
            || frame.saturating_sub(pending.seen) > 1
        {
            return;
        }
        pending.seen = frame;
        let modal = egui::Modal::new(id).show(ctx, |ui| {
            ui.set_max_width(408.);
            ui.heading(if ru { "Включить источники сцены?" } else { "Start scene inputs?" });
            if pending.apps.is_some() {
                ui.label(if ru {
                    "Источники нужны для рабочего стола и правил программ. Они останутся включены при смене окна."
                } else {
                    "These inputs serve the desktop and application rules. They stay active when you switch windows."
                });
            }
            if pending.grants.audio.is_some() {
                ui.label(if ru {
                    "CAVA получит системный звук. Записи и отправки звука нет."
                } else {
                    "CAVA will read system audio. Audio is never recorded or transmitted."
                });
            }
            if let Some(port) = pending.grants.port {
                ui.label(if ru {
                    format!("OpenRGB примет цвета от локальной программы на 127.0.0.1:{port}.")
                } else {
                    format!("OpenRGB will accept colors from a local application on 127.0.0.1:{port}.")
                });
            }
            ui.weak(if ru {
                "Изменить параметры можно в разделах «Музыка» и OpenRGB. «Остановить» отключит источники."
            } else {
                "Change input settings in Music and OpenRGB. Stop closes all inputs."
            });
            ui.horizontal(|ui| (
                ui.button(if ru { "Отмена" } else { "Cancel" }).clicked(),
                lighting_primary(ui, if ru { "Включить" } else { "Start" }, 124., true),
            )).inner
        });
        if modal.inner.0 || modal.should_close() {
            return;
        }
        if modal.inner.1 {
            self.ak820_rgb_layered_start(pending.scene, pending.apps, pending.grants);
        } else {
            ctx.data_mut(|d| d.insert_temp(id, Some(pending)));
        }
    }

    fn ak820_music_preferences_id(&self) -> egui::Id {
        egui::Id::unique(("ak820_rgb_input_controls", self.ak820_demo))
    }

    pub(super) fn ak820_music_preferences_busy(&self, ctx: &egui::Context) -> bool {
        ctx.data(|d| d.get_temp::<Controls>(self.ak820_music_preferences_id()))
            .is_some_and(|controls| controls.dirty || controls.save_error)
    }

    pub(super) fn reload_ak820_music_preferences(&self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.remove::<Controls>(self.ak820_music_preferences_id()));
    }

    pub(super) fn draw_ak820_rgb_inputs(
        &mut self,
        ui: &mut egui::Ui,
        scene: &Scene,
        section: RgbInputSection,
    ) {
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let id = self.ak820_music_preferences_id();
        let mut controls = ui
            .ctx()
            .data(|d| d.get_temp::<Controls>(id))
            .unwrap_or_else(|| Controls::new(self));
        match section {
            RgbInputSection::Music => controls.music(self, ui, id, scene, ru),
            RgbInputSection::OpenRgb => controls.openrgb(self, ui, id, scene, ru),
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, controls));
    }
}

fn display_label(display: Display, ru: bool) -> &'static str {
    match (display, ru) {
        (Display::Spectrum, true) => "Спектр",
        (Display::Pulse, true) => "Пульсация",
        (Display::Bass, true) => "Бас",
        (Display::Spectrum, false) => "Spectrum",
        (Display::Pulse, false) => "Pulse",
        (Display::Bass, false) => "Bass",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ak820_profile::ProfileId;

    #[test]
    fn input_controls_render_in_both_languages_with_no_device() {
        for language in [
            crate::i18n::Language::Russian,
            crate::i18n::Language::English,
        ] {
            let mut app = EntropyApp::new_inert_for_test();
            app.ak820_demo = true;
            app.ak820_demo_profile = Some(ProfileId::Main);
            app.app_settings.language = language;
            let mut harness = egui_kittest::Harness::new_ui(|ui| {
                app.draw_ak820_rgb_inputs(ui, &Scene::default(), RgbInputSection::Music)
            });
            harness.run();
            drop(harness);
            assert!(app.hid_device.is_none());
            assert!(!app.ak820_rgb_scene_running());
        }
    }
}
