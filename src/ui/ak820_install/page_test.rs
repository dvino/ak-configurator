// SPDX-License-Identifier: GPL-3.0-or-later
//! Native editor with an in-process test transport. No USB operations, image
//! bytes or stored user settings are needed to exercise these views.
use super::*;
use crate::i18n::Language;
use egui_kittest::{
    kittest::{NodeT, Queryable},
    Harness,
};
use std::path::PathBuf;

fn model(
    ctx: &egui::Context,
    lang: Language,
    image: ImageContract,
) -> (EntropyApp, crate::hid::TestHidRecorder) {
    assert!(crate::isolated_runtime());
    let mut app = EntropyApp::new_ak820_demo_for_context(ctx);
    let mut device = app.device_manager.devices()[0].clone();
    device.path = "offline-transport".into();
    device.instance_token = "offline-1".into();
    device.name = "AK820".into();
    let (hid, recorder) = crate::hid::HidDevice::test_loaded_ak820_image(image);
    recorder.bind_device(device.clone());
    app.device_manager.replace_devices(vec![device]);
    app.hid_device = Some(hid.into());
    app.ak820_demo = false;
    app.ak820_demo_profile = None;
    app.current_device_name = "AK820".to_owned();
    app.app_settings.language = lang;
    app.vial_unlocked = Some(false);
    app.open_about_device_page();
    (app, recorder)
}

fn model_progress(app: &mut EntropyApp, value: u32) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    let runtime = &mut app.ak820_install_runtime;
    app.hid_device = None;
    runtime.target = Some(tr(
        app.app_settings.language == Language::Russian,
        "Test build",
        "Тестовая версия",
    ));
    let (tx, result) = mpsc::channel();
    runtime.simulated_sender = Some(tx);
    runtime.worker = Some(Worker {
        result,
        cancel: Arc::clone(&cancel),
        progress: Arc::new(AtomicU32::new(value)),
        hold: Arc::new(ak820_update::HoldProgress::default()),
    });
    cancel
}

fn harness(app: EntropyApp) -> Harness<'static, EntropyApp> {
    Harness::builder()
        .with_context_setup(crate::install_editor_fonts)
        .with_size(egui::vec2(800.0, 500.0))
        .build_ui_state(
            |ui, app: &mut EntropyApp| {
                eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
            },
            app,
        )
}

#[test]
fn current_image_never_offers_a_legacy_update_or_profile_picker() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (app, recorder) = model(&egui::Context::default(), lang, ImageContract::Beta6);
        let mut h = harness(app);
        h.run();
        assert!(!update_available(h.state()));
        assert!(h.query_by_label(tr(ru, "Update", "Обновить")).is_none());
        assert!(h.query_by_label(tr(ru, "Profile", "Профиль")).is_none());
        assert!(h
            .query_by_label(tr(ru, "Prepare plan", "Подготовить план"))
            .is_none());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn one_update_action_respects_connection_and_never_authenticates_from_ui_state() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::Beta6);
        assert!(selected_verified(&app).is_some());
        app.ak820_install_runtime.simulated_offer = true;
        let mut h = harness(app);
        h.run();
        let label = tr(ru, "Update", "Обновить");
        assert!(!h.get_by_label(label).accesskit_node().is_disabled());
        h.get_by_label(label).click();
        h.run();
        assert!(!h.state().ak820_install_runtime.owns_hid());
        h.state_mut().combo_dirty = true;
        h.run();
        assert!(h.get_by_label(label).accesskit_node().is_disabled());
        h.state_mut().combo_dirty = false;
        h.state_mut().selected_device = None;
        assert!(selected_verified(h.state()).is_none());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn hold_hint_tracks_the_keyboard_when_a_key_is_released_early() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::Beta6);
        let cancel = model_progress(&mut app, 10);
        let hold = Arc::clone(&app.ak820_install_runtime.worker.as_ref().unwrap().hold);
        let mut h = harness(app);
        let mut sample = [0; 32];
        let hint = tr(
            ru,
            "Keep holding · 1.7 s left",
            "Не отпускайте клавиши · осталось 1,7 с",
        );
        for ticks in [30u8, 17, 30, 17, 0] {
            sample[..3].copy_from_slice(&[u8::from(ticks == 0), u8::from(ticks != 0), ticks]);
            hold.record(&sample).unwrap();
            h.run();
            assert_eq!(h.query_by_label(hint).is_some(), ticks == 17);
            assert_eq!(
                h.query_by_label(tr(ru, "Confirmed", "Подтверждено"))
                    .is_some(),
                ticks == 0
            );
            assert!(!h
                .get_by_label(tr(ru, "Cancel", "Отмена"))
                .accesskit_node()
                .is_disabled());
        }
        assert!(!cancel.load(Ordering::Acquire));
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn lighting_tabs_allow_preview_without_writes_or_a_foreground_window() {
    let _scope = ScopedTempConfig::new();
    crate::app_discovery::with_test_application_discovery(Default::default(), || {
        for lang in [Language::Russian, Language::English] {
            let ru = lang == Language::Russian;
            let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::Beta6);
            app.settings_tab = SettingsTab::Rgb;
            let mut h = harness(app);
            h.run_steps(3);
            let status = tr(
                ru,
                "AK820 · no changes saved to device",
                "AK820 · без записи в память",
            );
            for label in [
                tr(ru, "Scenes", "Сцены"),
                tr(ru, "Music", "Музыка"),
                "OpenRGB",
                tr(ru, "Apps", "Программы"),
            ] {
                h.get_by_label(label).click();
                h.run_steps(4);
                assert_eq!(
                    h.get_by_label(label).accesskit_node().toggled(),
                    Some(egui::accesskit::Toggled::True),
                    "{label}"
                );
                assert!(h.query_by_label(status).is_some());
                if label == tr(ru, "Music", "Музыка") {
                    h.get_by_label(tr(ru, "Sensitivity", "Чувствительность"))
                        .click();
                    h.run_steps(3);
                    assert!(h
                        .query_by_label(tr(ru, "Smoothing", "Сглаживание"))
                        .is_some());
                }
                assert!(recorder.requests().is_empty());
                assert!(!h.state().ak820_rgb_scene_running());
            }
            assert!(h.query_by_label(tr(ru,
                "Active window unavailable. You can edit and preview scenes without automatic switching.",
                "Система не сообщает активное окно. Можно настроить и посмотреть сцену без автопереключения."
            )).is_some());
            assert!(h
                .get_by_label(tr(ru, "Start", "Включить"))
                .accesskit_node()
                .is_disabled());
        }
    });
}

#[test]
fn lighting_preview_supports_paint_undo_and_advanced_tools_at_minimum_size() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
        app.app_settings.language = lang;
        app.main_menu_tab = MainMenuTab::Settings;
        app.settings_tab = SettingsTab::Rgb;
        let mut h = harness(app);
        h.run_steps(3);
        h.get_by_label(tr(ru, "Scenes", "Сцены")).click();
        h.run_steps(3);
        let shade = tr(ru, "Mint", "Мята");
        assert!(h.get_by_label(shade).accesskit_node().is_disabled());
        h.get_by_label("W").click();
        h.run_steps(3);
        assert_eq!(
            h.get_by_label("W").accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        assert!(!h.get_by_label(shade).accesskit_node().is_disabled());
        h.get_by_label(shade).click();
        h.run_steps(3);
        assert!(!h.get_by_label("↶").accesskit_node().is_disabled());
        h.get_by_label("↶").click();
        h.run_steps(3);
        assert!(!h.get_by_label("↷").accesskit_node().is_disabled());
        h.get_by_label("↷").click();
        h.run_steps(3);
        for label in [
            tr(ru, "Layers · 1  ⌄", "Слои · 1  ⌄"),
            tr(ru, "Quiet hours  ⌄", "Ночной режим  ⌄"),
            tr(ru, "Files  ⌄", "Файлы  ⌄"),
        ] {
            h.get_by_label(label).click();
            h.run_steps(3);
            assert!(!h.state().ak820_rgb_scene_running());
            assert!(h.state().hid_device.is_none());
        }
    }
}

#[test]
fn confirmation_prompt_and_cancellation_follow_the_worker_stage() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        for progress in [10, 15, 20, 92] {
            let ru = lang == Language::Russian;
            let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::Beta6);
            let cancel = model_progress(&mut app, progress);
            let mut h = harness(app);
            h.run();
            let button = tr(ru, "Cancel", "Отмена");
            assert!(h.query_by_label(tr(ru, "Update", "Обновить")).is_none());
            assert_eq!(
                h.query_by_label(update_stage(10, ru)).is_some(),
                progress == 10
            );
            if progress < 20 {
                h.get_by_label(button).click();
                h.run();
            } else {
                assert!(h.query_by_label(button).is_none());
            }
            assert_eq!(cancel.load(Ordering::Acquire), progress < 20);
            assert!(recorder.requests().is_empty());
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an isolated X11 display and AK820_RENDER_OUTPUT"]
fn render_native_update_states() {
    use winit::platform::x11::EventLoopBuilderExtX11;
    let _scope = ScopedTempConfig::new();
    struct Fixture {
        app: EntropyApp,
        recorder: crate::hid::TestHidRecorder,
        frames: usize,
        lighting_tab: Option<usize>,
        path: PathBuf,
    }
    impl eframe::App for Fixture {
        fn persist_egui_memory(&self) -> bool {
            false
        }
        fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
            // Use the compact window's actual tab hit targets. No device,
            // audio or network action is invoked by switching pages.
            if let Some(tab) = self.lighting_tab {
                if self.frames == 3 {
                    let pos = egui::pos2(90. + 132. * tab as f32, 78.);
                    input.events.push(egui::Event::PointerMoved(pos));
                    for pressed in [true, false] {
                        input.events.push(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        });
                    }
                } else if self.frames == 4 {
                    input.events.push(egui::Event::PointerGone);
                }
            }
        }
        fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
            eframe::App::ui(&mut self.app, ui, frame);
            assert!(self.recorder.requests().is_empty());
            self.frames += 1;
            let ctx = ui.ctx();
            if self.frames == 8 {
                let (path, close) = (self.path.clone(), ctx.clone());
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |image| {
                        let rgba: Vec<u8> = image
                            .pixels
                            .iter()
                            .flat_map(|pixel| pixel.to_array())
                            .collect();
                        image::save_buffer(
                            &path,
                            &rgba,
                            image.size[0] as u32,
                            image.size[1] as u32,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                        close.send_viewport_cmd(egui::ViewportCommand::Close);
                    }),
                ));
            }
            ctx.request_repaint();
        }
    }
    let path = PathBuf::from(std::env::var_os("AK820_RENDER_OUTPUT").expect("output path"));
    let scene = std::env::var("AK820_RENDER_SCENE").unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([800.0, 500.0]),
        renderer: eframe::Renderer::Glow,
        persist_window: false,
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..Default::default()
    };
    eframe::run_native(
        "AK820 isolated UI test",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            crate::install_editor_fonts(ctx);
            let lang = if std::env::var("AK820_RENDER_LANGUAGE").as_deref() == Ok("en") {
                Language::English
            } else {
                Language::Russian
            };
            let image = ImageContract::Beta6;
            let (mut app, recorder) = model(ctx, lang, image);
            app.dark_mode = std::env::var_os("AK820_RENDER_DARK").is_some();
            app.app_settings.theme_preference = if app.dark_mode {
                egui::ThemePreference::Dark
            } else {
                egui::ThemePreference::Light
            };
            let lighting_tab = ["builtin", "scenes", "music", "bridge", "games"]
                .iter()
                .position(|&tab| tab == scene);
            match scene.as_str() {
                _ if lighting_tab.is_some() => app.settings_tab = SettingsTab::Rgb,
                "ready" => app.ak820_install_runtime.simulated_offer = true,
                "hold" | "holding" => {
                    model_progress(&mut app, 10);
                    if scene == "holding" {
                        let mut sample = [0; 32];
                        sample[..3].copy_from_slice(&[0, 1, 17]);
                        app.ak820_install_runtime
                            .worker
                            .as_ref()
                            .unwrap()
                            .hold
                            .record(&sample)
                            .unwrap();
                    }
                }
                "install" => {
                    model_progress(&mut app, 52);
                }
                "connected" => app.main_menu_tab = MainMenuTab::Keyboard,
                "current" => {}
                _ => panic!("unknown test scene"),
            }
            Ok(Box::new(Fixture {
                app,
                recorder,
                lighting_tab,
                frames: 0,
                path,
            }))
        }),
    )
    .unwrap();
}
