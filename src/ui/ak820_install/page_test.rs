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
    if image == ImageContract::CurrentMain {
        app.ak820_connected_image = Some(crate::app::ak820_status::ConnectedImage {
            generation: app.connection_generation,
            device: app.device_manager.devices()[0].clone(),
            image,
            saved_writes: true,
            key_behavior: Some(crate::ak820_storage::KeyboardSettings::factory().unwrap()),
        });
    }
    app.ak820_demo = false;
    app.ak820_demo_profile = None;
    app.current_device_name = "AK820".to_owned();
    app.app_settings.language = lang;
    app.vial_unlocked = Some(false);
    app.open_about_device_page();
    (app, recorder)
}

fn previous_model(
    ctx: &egui::Context,
    lang: Language,
    offline: bool,
) -> (EntropyApp, crate::hid::TestHidRecorder) {
    older_image_model(
        ctx,
        lang,
        offline,
        "cd11665942abb5dc01b3bdce0c73b1520c6e106a9cb8d754b891b12171e4f784",
    )
}

fn older_image_model(
    ctx: &egui::Context,
    lang: Language,
    offline: bool,
    code: &str,
) -> (EntropyApp, crate::hid::TestHidRecorder) {
    let (mut app, recorder) = model(ctx, lang, ImageContract::CurrentMain);
    let source = Source::pinned(code).unwrap();
    let mut offer = ak820_update::test_bundled(&source);
    offer.offline = offline;
    app.hid_device
        .as_ref()
        .unwrap()
        .as_vial()
        .unwrap()
        .test_set_update_source(source);
    app.layout = None;
    app.ak820_connected_image = None;
    app.keycode_picker.ak820_profile = false;
    discovery::simulate(&mut app, Ok(Arc::new(offer)));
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
        let (app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
        let mut h = harness(app);
        h.run();
        assert!(!update_available(h.state()));
        assert!(h.query_by_label(tr(ru, "Update firmware", "Обновить прошивку")).is_none());
        assert!(h.query_by_label(tr(ru, "Profile", "Профиль")).is_none());
        assert!(h
            .query_by_label(tr(ru, "Prepare plan", "Подготовить план"))
            .is_none());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn the_layout_update_indicator_only_identifies_a_live_offer_and_never_starts_it() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
        app.main_menu_tab = MainMenuTab::Keyboard;
        discovery::simulate(&mut app, Ok(ak820_update::test_successor(true)));
        let name = format!(
            "{} · {}",
            crate::i18n::tr(lang, crate::i18n::Key::MainTabLayout),
            crate::i18n::tr_catalog(lang, "notifications.firmware_title")
        );
        let mut h = harness(app);
        h.run();
        h.get_by_label(&name).click();
        h.run();
        assert!(!h.state().ak820_install_runtime.owns_hid());
        h.state_mut().open_about_device_page();
        h.run();
        assert!(h.query_by_label(&name).is_none());
        h.state_mut().main_menu_tab = MainMenuTab::Keyboard;
        h.state_mut().connection_generation += 1;
        h.run();
        assert!(h.query_by_label(&name).is_none());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn previous_keyboard_warns_before_the_single_action_and_cannot_reuse_a_stale_offer() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (app, recorder) = previous_model(&egui::Context::default(), lang, false);
        assert!(app.ak820_update_only());
        let mut h = harness(app);
        h.run();
        assert!(update_available(h.state()));
        let update = tr(ru, "Update firmware", "Обновить прошивку");
        assert!(!h.get_by_label(update).accesskit_node().is_disabled());
        assert!(h
            .query_by_label(SettingsEffect::Reset.message(ru).trim_end_matches('.'))
            .is_some());
        assert!(h
            .query_by_label_contains(tr(ru, "Release notes", "Что нового"))
            .is_some());
        assert!(h.query_by_label(tr(ru, "Profile", "Профиль")).is_none());
        assert!(h
            .query_by_label(tr(ru, "Kept after update", "Сохранятся"))
            .is_none());
        h.state_mut().connection_generation += 1;
        assert!(!update_available(h.state()));
        h.run();
        assert!(h.query_by_label(update).is_none());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn previous_keyboard_survives_inventory_refresh_and_esc_without_a_layout() {
    let _scope = ScopedTempConfig::new();
    let (mut app, recorder) = previous_model(&egui::Context::default(), Language::Russian, false);
    let generation = app.connection_generation;
    for _ in 0..3 {
        app.apply_device_scan_result(app.device_manager.devices().to_vec());
        assert_eq!(app.connection_generation, generation);
        assert!(app.ak820_update_only() && update_available(&app));
        assert!(matches!(app.connect_state, ConnectState::Idle));
    }
    let mut h = harness(app);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Обновить прошивку").is_some());
    assert!(h.state().layout.is_none());
    h.state_mut().apply_device_scan_result(Vec::new());
    h.run();
    assert!(!h.state().ak820_update_only());
    assert!(!update_available(h.state()));
    assert!(h.query_by_label("Обновить прошивку").is_none());
    assert!(recorder.requests().is_empty());
}

#[test]
fn finishing_an_update_releases_the_page_without_silently_reopening_a_failed_transport() {
    let _scope = ScopedTempConfig::new();
    for result in [Ok(()), Err(Failure::Cancelled), Err(Failure::Unverified)] {
        let (mut app, recorder) =
            previous_model(&egui::Context::default(), Language::Russian, false);
        app.ak820_install_runtime.active = available_for(&app);
        model_progress(&mut app, 15);
        app.ak820_install_runtime
            .simulated_sender
            .take()
            .unwrap()
            .send(result)
            .unwrap();
        app.poll_ak820_install(&egui::Context::default());
        let mut h = harness(app);
        h.run();
        assert!(h.state().ak820_install_runtime.has_result());
        assert!(h.query_by_label("Закрыть").is_some());
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(!h.state().ak820_install_runtime.has_result());
        assert!(h.state().hid_device.is_none());
        assert!(!update_available(h.state()));
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn previous_keyboard_hold_repeats_the_reset_reason_and_stays_cancellable() {
    let _scope = ScopedTempConfig::new();
    let (mut app, recorder) = previous_model(&egui::Context::default(), Language::Russian, false);
    app.ak820_install_runtime.active = available_for(&app);
    let cancel = model_progress(&mut app, 10);
    let mut h = harness(app);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h
        .query_by_label_contains("нет обратной совместимости")
        .is_some());
    assert!(h.query_by_label(update_stage(10, true)).is_some());
    h.get_by_label("Отмена").click();
    h.run();
    assert!(cancel.load(Ordering::Acquire));
    assert_ne!(h.state().ak820_install_runtime.progress(), Some(10));
    assert!(recorder.requests().is_empty());
}

#[test]
fn future_offer_stops_an_active_scene_once_and_never_uses_a_stale_returned_owner() {
    let _scope = ScopedTempConfig::new();
    let (mut app, recorder) = model(
        &egui::Context::default(),
        Language::Russian,
        ImageContract::CurrentMain,
    );
    let offer = ak820_update::test_successor(true);
    discovery::simulate(&mut app, Ok(Arc::clone(&offer)));
    app.ak820_rgb_scene_start(Default::default());
    assert!(app.ak820_rgb_scene_running());
    assert!(ready_for_click(&app));
    request_update(&mut app);
    assert!(!app.ak820_rgb_scene_running());
    assert!(idle_owner(&app));
    assert!(!app.ak820_install_runtime.owns_hid());
    app.ak820_install_runtime.waiting = Some(Waiting {
        offer,
        path: None,
        since: std::time::Instant::now(),
    });
    app.connection_generation += 1;
    let mut h = harness(app);
    h.run();
    assert!(!h.state().ak820_install_runtime.waiting_for_owner());
    assert!(h.state().ak820_install_runtime.has_result());
    assert!(!h.state().ak820_install_runtime.owns_hid());
    assert!(h.query_by_label("Обновить прошивку").is_none());
    assert!(recorder.requests().is_empty());
}

#[test]
fn future_offer_distinguishes_transfer_from_missing_proof() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        for (transfer, declared) in [(true, true), (true, false), (false, true), (false, false)] {
            let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
            let offer = ak820_update::test_successor_with_protocol(transfer, declared);
            let warning = if declared {
                tr(
                    ru,
                    "Editor · Update the app after installation",
                    "Редактор · После установки обновите приложение",
                )
            } else {
                tr(
                    ru,
                    "Editor and later updates · Update the app after installation",
                    "Редактор и обновления · После установки обновите приложение",
                )
            };
            assert_eq!(offer.effect.reset(), !transfer);
            let label = offer.effect.message(ru).trim_end_matches('.');
            discovery::simulate(&mut app, Ok(offer));
            let mut h = harness(app);
            h.run();
            assert!(h.query_by_label(label).is_some());
            assert!(h.query_by_label(warning).is_some(), "{warning}");
            assert!(h.query_by_label(tr(ru, "Update firmware", "Обновить прошивку")).is_some());
            assert!(recorder.requests().is_empty());
        }
    }
}

#[test]
fn check_failure_is_never_displayed_as_up_to_date() {
    let _scope = ScopedTempConfig::new();
    for issue in [
        Issue::Offline,
        Issue::Withdrawn,
        Issue::Invalid,
        Issue::Conflict,
        Issue::NewApp,
    ] {
        let (mut app, recorder) = model(
            &egui::Context::default(),
            Language::Russian,
            ImageContract::CurrentMain,
        );
        discovery::simulate(&mut app, Err(issue));
        let mut h = harness(app);
        h.run();
        assert!(!update_available(h.state()));
        assert!(h.query_by_label("Обновить прошивку").is_none());
        let next = if issue == Issue::NewApp {
            "О приложении"
        } else {
            "Повторить"
        };
        assert!(h.query_by_label(next).is_some());
        assert!(h.query_by_label_contains(issue.message(true)).is_some());
        assert!(h
            .query_by_label_contains(Issue::Current.message(true))
            .is_none());
        if issue == Issue::NewApp {
            h.get_by_label(next).click();
            h.run();
            assert!(h.state().settings_tab == SettingsTab::AboutEntropy);
        }
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn an_editor_or_installer_that_needs_a_newer_app_links_to_the_app_updater() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        for preflight in [true, false] {
            let (mut app, recorder) = previous_model(&egui::Context::default(), lang, false);
            if preflight {
                app.ak820_install_runtime.active = available_for(&app);
                model_progress(&mut app, 0);
                app.ak820_install_runtime
                    .simulated_sender
                    .take()
                    .unwrap()
                    .send(Err(Failure::Release(Issue::NewApp)))
                    .unwrap();
                app.poll_ak820_install(&egui::Context::default());
            } else {
                // Display fixture only. No package or connection is opened.
                let mut source = Source::current();
                source.tag = "v0.6.0-beta.8".into();
                app.hid_device
                    .as_ref()
                    .unwrap()
                    .as_vial()
                    .unwrap()
                    .test_set_update_source(source);
                discovery::simulate(&mut app, Err(Issue::Current));
            }
            let mut h = harness(app);
            h.run();
            assert!(h.query_by_label(tr(ru, "Update firmware", "Обновить прошивку")).is_none());
            h.get_by_label(tr(ru, "About the app", "О приложении"))
                .click();
            h.run();
            assert!(h.state().settings_tab == SettingsTab::AboutEntropy);
            assert!(!h.state().ak820_install_runtime.has_result());
            assert!(recorder.requests().is_empty());
        }
    }
}

#[test]
fn one_update_action_respects_connection_and_never_authenticates_from_ui_state() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
        assert!(selected_verified(&app).is_some());
        app.ak820_install_runtime.simulated_offer = true;
        let mut h = harness(app);
        h.run();
        let label = tr(ru, "Update firmware", "Обновить прошивку");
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
        let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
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
            let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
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
                    h.query_all_by_label(label)
                        .find_map(|node| node.accesskit_node().toggled()),
                    Some(egui::accesskit::Toggled::True),
                    "{label}"
                );
                assert!(h.query_by_label(status).is_none());
                assert!(h
                    .state()
                    .hid_device
                    .as_ref()
                    .unwrap()
                    .ak820_saved_writes_allowed());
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
                .query_by_label(tr(ru, "Set up GNOME", "Настроить GNOME"))
                .is_none());
            assert!(h
                .get_by_label(tr(ru, "Start", "Включить"))
                .accesskit_node()
                .is_disabled());
        }
    });
}

#[cfg(target_os = "linux")]
#[test]
fn gnome_lighting_setup_requires_a_deliberate_choice_and_never_touches_usb() {
    use crate::app_discovery::{
        with_test_application_discovery, ApplicationDiscoverySnapshot,
        GnomeIntegrationInstallReport, GNOME_FILES_CONFLICT, GNOME_FOCUS_BACKEND,
    };
    let _scope = ScopedTempConfig::new();
    let mut snapshot = ApplicationDiscoverySnapshot::default();
    snapshot.foreground_status.backend = GNOME_FOCUS_BACKEND.to_owned();
    with_test_application_discovery(snapshot.clone(), || {
        for lang in [Language::Russian, Language::English] {
            let ru = lang == Language::Russian;
            let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
            app.settings_tab = SettingsTab::Rgb;
            let mut h = harness(app);
            h.run_steps(3);
            h.get_by_label(tr(ru, "Apps", "Программы")).click();
            h.run_steps(4);
            let install = tr(ru, "Install and enable", "Установить и включить");
            assert!(h.query_by_label(install).is_none());
            h.get_by_label(tr(ru, "Set up GNOME", "Настроить GNOME"))
                .click();
            h.run_steps(10);
            assert!(h.state().gnome_integration_install_result.is_none());
            assert!(h.state().gnome_integration_install_task.is_none());
            assert!(h.state().gnome_confirmation_open);
            h.get_by_label(tr(ru,
                "On GNOME Wayland the Entropy extension lets other apps on the session bus (D-Bus) read titles, app IDs and process IDs for open windows, including windows in the background.",
                "С расширением Entropy другие приложения в этом сеансе GNOME смогут через D-Bus получать заголовки открытых окон, включая фоновые, идентификаторы программ и номера процессов."
            ));
            h.get_by_label(tr(ru, "Cancel", "Отмена")).click();
            h.run_steps(4);
            assert!(!h.state().gnome_confirmation_open);
            assert!(h.state().gnome_integration_install_task.is_none());
            assert!(h.state().gnome_integration_install_result.is_none());
            let setup = tr(ru, "Set up GNOME", "Настроить GNOME");
            h.get_by_label(setup).click();
            h.run_steps(4);
            h.key_press(egui::Key::Escape);
            h.run_steps(4);
            assert!(!h.state().gnome_confirmation_open);
            assert!(h.state().gnome_integration_install_result.is_none());
            h.get_by_label(setup).click();
            h.run_steps(4);
            h.get_by_label(install).click();
            h.run_steps(4);
            // The test process must reject the launch before querying the real desktop.
            assert!(matches!(
                h.state().gnome_integration_install_result,
                Some(Err(_))
            ));
            h.state_mut().gnome_integration_install_result =
                Some(Err(crate::app_discovery::GNOME_EXTENSIONS_DISABLED.into()));
            h.run_steps(4);
            h.get_by_label(tr(
                ru,
                "Allow user extensions in GNOME Extensions.",
                "Разрешите пользовательские расширения в «Расширениях» GNOME.",
            ));
            assert!(h.query_by_label(setup).is_some());
            h.state_mut().gnome_integration_install_result = Some(Err(GNOME_FILES_CONFLICT.into()));
            h.run_steps(4);
            assert!(h.query_by_label(install).is_none());
            assert!(h
                .query_by_label(tr(
                    ru,
                    "A different version is already installed. Check it in GNOME Extensions.",
                    "Уже установлена другая версия. Проверьте её в «Расширениях» GNOME.",
                ))
                .is_some());
            h.state_mut().gnome_integration_install_result =
                Some(Ok(GnomeIntegrationInstallReport {
                    message: String::new(),
                    enabled: true,
                    active: false,
                    restart_required: true,
                }));
            h.run_steps(4);
            assert!(h
                .query_by_label(tr(
                    ru,
                    "Installed. Sign out and sign back in",
                    "Установлено. Выйдите из сеанса и войдите снова",
                ))
                .is_some());
            assert!(h.query_by_label(install).is_none());
            let mut active = snapshot.clone();
            active.foreground_status.backend = format!("{GNOME_FOCUS_BACKEND} (events)");
            active.foreground_status.state = crate::app_discovery::ForegroundState::NoFocusedWindow;
            with_test_application_discovery(active, || {
                h.run_steps(3);
                assert!(h.state().gnome_integration_install_result.is_none());
                assert!(h
                    .query_by_label(tr(ru, "Set up GNOME", "Настроить GNOME"))
                    .is_none());
            });
            h.run_steps(3);
            assert!(h
                .query_by_label(tr(ru, "Set up GNOME", "Настроить GNOME"))
                .is_some());
            assert!(recorder.requests().is_empty());
        }
    });
}

#[test]
fn demo_redo_shortcut_obeys_layout_scope() {
    let _scope = ScopedTempConfig::new();
    let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
    let before = app.layout.as_ref().unwrap().get_key_binding(0, 0);
    let after = if before == 4u16.into() { 5u16.into() } else { 4u16.into() };
    assert!(app.assign_key_binding(&egui::Context::default(), 0, 0, after));
    let mut h = harness(app);
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(h.state().layout.as_ref().unwrap().get_key_binding(0, 0), before);
    h.state_mut().main_menu_tab = MainMenuTab::Settings;
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(h.state().layout.as_ref().unwrap().get_key_binding(0, 0), before);
    h.state_mut().main_menu_tab = MainMenuTab::Keyboard;
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(h.state().layout.as_ref().unwrap().get_key_binding(0, 0), after);
}

#[test]
fn layout_undo_shortcut_respects_editor_scope_and_never_treats_redo_as_undo() {
    use crate::app::UndoAction;
    use crate::keyboard::KeyBinding;
    let _scope = ScopedTempConfig::new();
    let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
    let saved = app.layout.as_ref().unwrap().get_key_binding(0, 0);
    app.layout.as_mut().unwrap().layers[0][0] = KeyBinding::Vial(4);
    app.undo_stack.push(UndoAction::Key { layer: 0, key_idx: 0, old_binding: saved });
    let mut h = harness(app);
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(h.state().undo_stack.len(), 1);
    h.state_mut().main_menu_tab = MainMenuTab::Settings;
    h.state_mut().settings_tab = SettingsTab::Rgb;
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(h.state().undo_stack.len(), 1);
    h.state_mut().main_menu_tab = MainMenuTab::Keyboard;
    h.run_steps(3);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    assert!(h.state().undo_stack.is_empty());
    assert_eq!(h.state().layout.as_ref().unwrap().get_key_binding(0, 0), saved);
    assert!(h.state().hid_device.is_none());
}

#[test]
fn lighting_library_reveals_comparison_in_the_small_inspector() {
    let _scope = ScopedTempConfig::new();
    use crate::ak820_rgb_apps::Look;
    use crate::ak820_rgb_library::Library;
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
        app.app_settings.language = lang;
        let mut library = Library::default();
        library.add_scene("Dusk", &Look::Game.scene()).unwrap();
        app.app_settings.ak820_library = Some(Arc::new(library));
        let mut h = harness(app);
        h.run_steps(3);
        for button in [tr(ru, "Lighting", "Подсветка"), tr(ru, "Scenes", "Сцены"), tr(ru, "Library", "Библиотека")] {
            h.get_by_role_and_label(egui::accesskit::Role::Button, button).click();
            h.run_steps(4);
        }
        // A shelf can contain many rows. Scroll to the name only, then
        // clicking it must reveal the comparison and its action by itself.
        h.get_by_label("Dusk").scroll_to_me();
        h.run_steps(16);
        let row = h.get_by_label("Dusk").rect();
        let toolbar = h.get_by_label(tr(ru, "Pin color", "Закрепить")).rect();
        assert!(row.center().y < toolbar.top(), "scene {row:?}, controls {toolbar:?}");
        h.get_by_label("Dusk").click();
        h.run_steps(16);
        assert_eq!(h.get_by_label("Dusk").accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True), "scene {row:?}, controls {toolbar:?}");
        let open = h.get_by_role_and_label(
            egui::accesskit::Role::Button,
            tr(ru, "Open in editor", "Открыть в редакторе"),
        );
        assert!(!open.accesskit_node().is_disabled());
        assert!(open.rect().bottom() <= toolbar.top(), "{:?} below {toolbar:?}", open.rect());
        open.click();
        h.run_steps(4);
        h.get_by_label(tr(ru, "Layers · 5", "Слои · 5"));
        assert!(!h.state().ak820_rgb_scene_running());
        assert!(h.state().hid_device.is_none());
    }
}

#[test]
fn lighting_preview_supports_paint_undo_and_advanced_tools_at_minimum_size() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let mut app = EntropyApp::new_ak820_demo_for_context(&egui::Context::default());
        app.app_settings.language = lang;
        let mut h = harness(app);
        h.run_steps(3);
        h.get_by_role_and_label(egui::accesskit::Role::Button, tr(ru, "Lighting", "Подсветка")).click();
        h.run_steps(3);
        assert!(h.state().main_menu_tab == MainMenuTab::Settings);
        assert!(h.state().settings_tab == SettingsTab::Rgb);
        h.get_by_label(tr(ru, "Scenes", "Сцены")).click();
        h.run_steps(3);
        let shade = tr(ru, "Mint", "Мята");
        // The palette always edits the active layer. Pinning needs a selection.
        let pin = tr(ru, "Pin color", "Закрепить");
        assert!(!h.get_by_label(shade).accesskit_node().is_disabled());
        assert!(h.get_by_label(pin).accesskit_node().is_disabled());
        h.get_by_label("W").click();
        h.run_steps(3);
        assert_eq!(
            h.get_by_label("W").accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        assert!(!h.get_by_label(pin).accesskit_node().is_disabled());
        let dropper = tr(ru, "Eyedropper · Sample a key", "Пипетка · Взять цвет с клавиши");
        let cancel = tr(ru, "Eyedropper · Cancel (Esc)", "Пипетка · Отменить (Esc)");
        h.get_by_label(dropper).click();
        h.run_steps(3);
        h.get_by_label(cancel);
        h.get_by_label("E").click();
        h.run_steps(3);
        h.get_by_label(dropper);
        for (key, selected) in [("W", true), ("E", false)] {
            assert_eq!(h.get_by_label(key).accesskit_node().toggled(),
                Some(if selected { egui::accesskit::Toggled::True } else { egui::accesskit::Toggled::False }));
        }
        h.get_by_label(shade).click();
        h.run_steps(3);
        assert!(!h.get_by_label(tr(ru, "Undo scene edit", "Отменить правку сцены")).accesskit_node().is_disabled());
        h.get_by_label(tr(ru, "Undo scene edit", "Отменить правку сцены")).click();
        h.run_steps(3);
        assert!(!h.get_by_label(tr(ru, "Redo scene edit", "Повторить правку сцены")).accesskit_node().is_disabled());
        h.get_by_label(tr(ru, "Redo scene edit", "Повторить правку сцены")).click();
        h.run_steps(3);
        let layers = tr(ru, "Layers · 1", "Слои · 1");
        h.get_by_label(layers);
        h.get_by_label(pin).click();
        h.run_steps(3);
        h.get_by_label(tr(ru, "Layers · 2", "Слои · 2"));
        h.get_by_label(tr(ru, "Undo scene edit", "Отменить правку сцены")).click();
        h.run_steps(3);
        use egui::accesskit::Role;
        for (label, role, action) in [
            (layers, Role::Button, tr(ru, "Select layer keys", "Выбрать клавиши слоя")),
            (tr(ru, "Quiet hours", "Ночной режим"), Role::Switch, tr(ru, "Dim lighting", "Приглушать свет")),
            (tr(ru, "Files", "Файлы"), Role::Label, tr(ru, "Scene with effects", "Сцена с эффектами")),
        ] {
            h.get_by_role_and_label(Role::Button, label).click();
            h.run_steps(3);
            if label == layers {
                // Compact view opens the stack first, with properties on demand.
                h.get_by_role_and_label(Role::Button, tr(ru, "Properties", "Свойства")).click();
                h.run_steps(3);
            }
            h.get_by_role_and_label(role, action);
            let toolbar = h.get_by_label(pin).rect();
            assert!(toolbar.bottom() < 417., "toolbar below the page in {label}: {toolbar:?}");
            assert!(!h.state().ak820_rgb_scene_running());
            assert!(h.state().hid_device.is_none());
        }
        h.get_by_label(tr(ru, "Preview Fn", "Примерить Fn")).click();
        h.run_steps(3);
        h.get_by_label(tr(ru, "Hide Fn", "Скрыть Fn"));
        h.get_by_label(tr(ru, "Preview only", "Только на экране"));
        assert!(!h.state().ak820_rgb_scene_running());
        assert!(h.state().hid_device.is_none());
    }
}

#[test]
fn confirmation_prompt_and_cancellation_follow_the_worker_stage() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        for progress in [10, 15, 20, 92] {
            let ru = lang == Language::Russian;
            let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
            let cancel = model_progress(&mut app, progress);
            let mut h = harness(app);
            h.run();
            let button = tr(ru, "Cancel", "Отмена");
            assert!(h.query_by_label(tr(ru, "Update firmware", "Обновить прошивку")).is_none());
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
        gnome: bool,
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
                if self.frames == 3 || (self.gnome && self.frames == 5) {
                    let pos = if self.frames == 3 {
                        egui::pos2(90. + 132. * tab as f32, 78.)
                    } else {
                        // Only open the GNOME disclosure. Never select Install.
                        egui::pos2(64., 116.)
                    };
                    input.events.push(egui::Event::PointerMoved(pos));
                    for pressed in [true, false] {
                        input.events.push(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        });
                    }
                } else if self.frames == 4 || (self.gnome && self.frames == 6) {
                    input.events.push(egui::Event::PointerGone);
                }
            }
        }
        fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
            if self.gnome {
                ui.ctx()
                    .global_style_mut(|style| style.animation_time = 0.0);
                let mut snapshot = crate::app_discovery::ApplicationDiscoverySnapshot::default();
                snapshot.foreground_status.backend =
                    crate::app_discovery::GNOME_FOCUS_BACKEND.to_owned();
                crate::app_discovery::with_test_application_discovery(snapshot, || {
                    eframe::App::ui(&mut self.app, ui, frame);
                });
            } else {
                eframe::App::ui(&mut self.app, ui, frame);
            }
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
            let image = ImageContract::CurrentMain;
            let (mut app, recorder) = if matches!(
                scene.as_str(),
                "previous" | "previous-offline" | "previous-hold" | "previous-done"
            ) {
                previous_model(ctx, lang, scene == "previous-offline")
            } else if scene == "beta6" {
                older_image_model(
                    ctx,
                    lang,
                    false,
                    "2753259a729a92f0a47745a93c7b89cd356af16fb5ee0795889411f9a4a64c00",
                )
            } else {
                model(ctx, lang, image)
            };
            app.dark_mode = std::env::var_os("AK820_RENDER_DARK").is_some();
            app.app_settings.theme_preference = if app.dark_mode {
                egui::ThemePreference::Dark
            } else {
                egui::ThemePreference::Light
            };
            let lighting_tab = ["builtin", "scenes", "music", "bridge", "games"]
                .iter()
                .position(|&tab| tab == scene || (scene == "gnome" && tab == "games"));
            match scene.as_str() {
                _ if lighting_tab.is_some() => app.settings_tab = SettingsTab::Rgb,
                "key-tester" => crate::app::ak820_key_tester::open(ctx),
                "report" => crate::app::ak820_report_ui::open(ctx, None),
                "tour" | "tour-practice" | "tour-layers" | "tour-backup" | "tour-finish" => {
                    app.start_onboarding_tour(ctx);
                    app.tour_state.step = match scene.as_str() {
                        "tour-practice" => 1,
                        "tour-layers" => 2,
                        "tour-backup" => 3,
                        "tour-finish" => 4,
                        _ => 0,
                    };
                }
                "app-settings" => {
                    app.main_menu_tab = crate::app::MainMenuTab::Settings;
                    app.settings_tab = SettingsTab::AppSettings;
                }
                "backups" => crate::app::ak820_backup_inspection::open(&mut app, ctx),
                "reset" => {
                    crate::app::ak820_backup_inspection::open(&mut app, ctx);
                    crate::app::ak820_backup_inspection::test_reset_preview(
                        ctx,
                        app.connection_generation,
                    );
                }
                "os-indicator" => {
                    app.main_menu_tab = crate::app::MainMenuTab::Settings;
                    app.settings_tab = SettingsTab::OsIndicator;
                }
                "mouse" | "wheel" | "magic" | "modifiers" => {
                    app.main_menu_tab = crate::app::MainMenuTab::Settings;
                    let mouse = matches!(scene.as_str(), "mouse" | "wheel");
                    app.settings_tab = if mouse {
                        SettingsTab::MouseKeys
                    } else {
                        SettingsTab::Magic
                    };
                    let id = egui::Id::unique(if mouse {
                        "ak820_mouse_group"
                    } else {
                        "ak820_magic_group"
                    });
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            id,
                            usize::from(matches!(scene.as_str(), "wheel" | "modifiers")),
                        )
                    });
                }
                "alt-repeat" | "combo" | "tap-dance" | "override" => {
                    app.app_settings.feature_tutorials_seen = None;
                    app.app_settings.guided_settings_enabled = false;
                    app.main_menu_tab = crate::app::MainMenuTab::Advanced;
                    app.settings_tab = match scene.as_str() {
                        "combo" => SettingsTab::Combo,
                        "tap-dance" => SettingsTab::TapDance,
                        "override" => SettingsTab::KeyOverrides,
                        _ => SettingsTab::AltRepeat,
                    };
                }
                "behavior" | "hold-keys" | "auto-shift" | "esc" | "layers" => {
                    let group = match scene.as_str() {
                        "hold-keys" => 1usize,
                        "auto-shift" => 2,
                        "esc" => 3,
                        "layers" => 4,
                        _ => 0,
                    };
                    ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::unique("ak820_key_behavior_group"), group)
                    });
                    app.main_menu_tab = crate::app::MainMenuTab::Advanced;
                    app.settings_tab = SettingsTab::KeyBehavior;
                }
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
                "available" => {
                    app.main_menu_tab = MainMenuTab::Keyboard;
                    discovery::simulate(&mut app, Ok(ak820_update::test_successor(true)));
                }
                "preserve" | "uncertain" => discovery::simulate(
                    &mut app,
                    Ok(ak820_update::test_successor(scene == "preserve")),
                ),
                "upgrade-app" => discovery::simulate(&mut app, Err(Issue::NewApp)),
                "current" => discovery::simulate(&mut app, Err(Issue::Current)),
                "failed" => discovery::simulate(&mut app, Err(Issue::Offline)),
                "previous" | "previous-offline" | "beta6" => {}
                "undeclared" => discovery::simulate(
                    &mut app,
                    Ok(ak820_update::test_successor_with_protocol(false, false)),
                ),
                "previous-hold" | "previous-done" => {
                    app.ak820_install_runtime.active = available_for(&app);
                    if scene == "previous-hold" {
                        model_progress(&mut app, 10);
                    } else {
                        app.ak820_install_runtime.result = Some(Ok(()));
                    }
                }
                _ => panic!("unknown test scene"),
            }
            Ok(Box::new(Fixture {
                app,
                recorder,
                lighting_tab,
                gnome: scene == "gnome",
                frames: 0,
                path,
            }))
        }),
    )
    .unwrap();
}

#[test]
fn current_keyboard_offers_native_backups_and_reset_without_opening_a_device() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
        let mut h = Harness::builder()
            .with_context_setup(crate::install_editor_fonts)
            .with_size(egui::vec2(1400., 900.))
            .build_ui_state(
                |ui, app: &mut EntropyApp| {
                    eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
                },
                app,
            );
        h.run();
        h.get_by_label(tr(ru, "Layout", "Раскладка")).hover();
        h.run();
        let menu = h.get_by_label(crate::app::ak820_backup_inspection::title(lang, true));
        assert!(!menu.accesskit_node().is_disabled());
        menu.click();
        h.run();
        assert!(h.state().settings_tab == SettingsTab::Backups);
        assert!(h
            .query_by_label(tr(ru, "Reset keyboard…", "Сбросить настройки…"))
            .is_some());
        assert!(h
            .query_by_label(tr(ru, "Save backup", "Сохранить копию"))
            .is_some());
        assert!(h
            .query_by_label(tr(ru, "Read complete snapshot", "Прочитать полный снимок"))
            .is_none());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn current_key_behavior_drops_drafts_after_reconnect_and_replaced_owners() {
    let _scope = ScopedTempConfig::new();
    for change in ["generation", "selection", "owner"] {
        let ctx = egui::Context::default();
        let (mut app, recorder) = model(&ctx, Language::English, ImageContract::CurrentMain);
        app.debounce_key_behavior(&ctx, crate::ak820_storage::LEADER_TIMEOUT, 300, 450);
        match change {
            "generation" => app.connection_generation += 1,
            "selection" => {
                let mut other = app.device_manager.devices()[0].clone();
                other.instance_token.push('2');
                app.device_manager.replace_devices(vec![other]);
            }
            _ => {
                let mut other = app.device_manager.devices()[0].clone();
                other.path.push('2');
                recorder.bind_device(other);
            }
        }
        app.flush_pending_qmk_setting_writes();
        assert!(!app.hid_write_task_active());
        assert!(recorder.requests().is_empty());
        assert!(!app.can_capture_ak820_backup());
    }
}

#[cfg(all(feature = "mcp", target_os = "linux"))]
#[test]
#[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
fn private_current_ui_reset_cycle() {
    maintenance_cycle(false);
}

#[cfg(all(feature = "mcp", target_os = "linux"))]
#[test]
#[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
fn private_current_ui_interrupted_macros() {
    maintenance_cycle(true);
}

#[cfg(all(feature = "mcp", target_os = "linux"))]
fn maintenance_cycle(interrupted: bool) {
    use std::os::unix::fs::PermissionsExt;
    let _scope = ScopedTempConfig::new();
    let (mut app, _) = model(
        &egui::Context::default(),
        Language::Russian,
        ImageContract::CurrentMain,
    );
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    app.app_settings.ak820_backup_folder = Some(root.clone());
    let device = app.device_manager.devices()[0].clone();
    let sessions = crate::hid::hid_ak820::factory_tests::modeled_sessions(interrupted);
    let (hid, log) = sessions();
    log.bind_device(device.clone());
    if interrupted {
        app.hid_device = None;
        app.layout = None;
        app.ak820_connected_image = None;
        app.connect_hid = Some(hid);
        app.start_connect(0);
    } else {
        hid.ak820_diagnostic_bootstrap(&AtomicBool::new(false))
            .unwrap();
        let (hid, _) = crate::app::ak820_snapshot::load(&device, hid, false, || Ok(())).unwrap();
        app.hid_device = Some(hid.into());
    }
    let (reload, reload_log) = sessions();
    reload_log.bind_device(device.clone());
    app.connect_hid = Some(reload);
    let mut opened = interrupted;
    let mut h = Harness::builder()
        .with_context_setup(crate::install_editor_fonts)
        .with_size(egui::vec2(800., 500.))
        .build_ui_state(
            move |ui, app: &mut EntropyApp| {
                if !opened {
                    crate::app::ak820_backup_inspection::open(app, ui.ctx());
                    opened = true;
                }
                app.poll_connect(ui.ctx());
                // build_ui_state runs only the UI callback. Deliver the same
                // worker completions as the desktop logic loop, without discovery.
                app.poll_vial_hid_task(ui.ctx());
                eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
            },
            app,
        );
    h.run_steps(4);
    let next = |h: &mut Harness<'_, EntropyApp>, label: &str| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            h.run_steps(1);
            if h.query_by_label(label)
                .is_some_and(|node| !node.accesskit_node().is_disabled())
            {
                return;
            }
            assert!(std::time::Instant::now() < until,
                "missing enabled action {label} (packets {}, busy {}, can read {}, preview {}, reset {})",
                log.requests().len(), h.state().vial_hid_task_active(), h.state().can_capture_ak820_backup(),
                h.query_by_label("Вернуть заводские настройки?").is_some(),
                h.query_by_label("Сбросить настройки…").is_some());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let reloaded =
        |h: &mut Harness<'_, EntropyApp>, reload_log: &crate::hid::TestHidRecorder, effect: u16| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
            loop {
                h.run_steps(1);
                if h.state().can_capture_ak820_backup() && !reload_log.requests().is_empty() {
                    break;
                }
                assert!(
                    std::time::Instant::now() < until,
                    "maintenance did not reload editor after {} reads",
                    reload_log.requests().len()
                );
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            let reads = reload_log.requests();
            assert!(reads
                .iter()
                .all(|p| !matches!(p[0], 5 | 6 | 7 | 9 | 15 | 16)));
            assert!(h.state().layout.is_some());
            assert_eq!(h.state().rgb_settings.effect, effect);
            assert!(h.state().interrupted_macro_plan().is_none());
        };
    if interrupted {
        next(&mut h, "Очистить макросы…");
        assert!(!h.state().can_capture_ak820_backup());
        assert!(h.query_by_label("Сбросить настройки…").is_none());
        assert!(std::fs::read_dir(&root).unwrap().next().is_none());
        h.get_by_label("Очистить макросы…").click();
        next(&mut h, "Остановить");
        next(
            &mut h,
            "Отпустите клавиши, затем удерживайте Esc и левый Ctrl 3 секунды.",
        );
        let copies = crate::ak820_backup_files::scan_backup_history(&root).unwrap();
        assert_eq!(copies.entries.len(), 1);
        assert!(copies.entries[0].interrupted_macros);
        assert!(!log.requests().iter().any(|p| p[0] == 16));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
        while h.state().vial_hid_task_active() {
            h.run_steps(1);
            assert!(std::time::Instant::now() < until, "reset did not complete");
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let packets = log.requests();
        assert_eq!(packets.iter().filter(|p| p[0] == 16).count(), 1);
        assert_eq!(packets.iter().filter(|p| p[0] == 6).count(), 0);
        assert_eq!(packets.iter().filter(|p| p[..2] == [0xfe, 8]).count(), 2);
        reloaded(&mut h, &reload_log, 31);
        return;
    }
    next(&mut h, "Сбросить настройки…");
    h.get_by_label("Сбросить настройки…").click();
    next(&mut h, "Сбросить");
    assert!(std::fs::read_dir(&root).unwrap().next().is_none());
    assert!(log
        .requests()
        .iter()
        .all(|p| p[0] != 6 && p[..2] != [0xfe, 6]));
    h.get_by_label("Сбросить").click();
    next(&mut h, "Остановить");
    let cancel_deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while !log.requests().iter().any(|p| p[..2] == [0xfe, 7]) {
        h.run_steps(1);
        assert!(std::time::Instant::now() < cancel_deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.get_by_label("Остановить").click();
    next(&mut h, "Отменено. Настройки клавиатуры не изменились.");
    assert!(h.state().can_capture_ak820_backup());
    assert_eq!(h.state().vial_unlocked, Some(false));
    assert!(log.requests().iter().all(|p| p[0] != 6 && p[0] != 16));
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    next(&mut h, "Сбросить настройки…");
    h.get_by_label("Сбросить настройки…").click();
    next(&mut h, "Сбросить");
    h.get_by_label("Сбросить").click();
    next(&mut h, "Остановить");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut held = false;
    while h.state().vial_hid_task_active() {
        h.run_steps(1);
        if !held && h.query_by_label_contains("левый Ctrl").is_some() {
            held = true;
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
            h.key_press(egui::Key::Escape);
            h.run_steps(1);
            assert!(h.state().settings_tab == SettingsTab::Backups);
            assert!(h.query_by_label("Остановить").is_some());
        }
        assert!(std::time::Instant::now() < until, "reset did not complete");
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(held);
    let packets = log.requests();
    assert_eq!(packets.iter().filter(|p| p[0] == 6).count(), 1);
    assert_eq!(packets.iter().filter(|p| p[0] == 16).count(), 1);
    assert_eq!(packets.iter().filter(|p| p[..2] == [0xfe, 6]).count(), 2);
    assert_eq!(packets.iter().filter(|p| p[..2] == [0xfe, 8]).count(), 4);
    reloaded(&mut h, &reload_log, 2);
    assert_eq!(
        h.state().ak820_key_behavior_snapshot().unwrap(),
        &crate::ak820_storage::KeyboardSettings::factory().unwrap()
    );
    assert_eq!(
        crate::ak820_backup_files::scan_backup_history(&root)
            .unwrap()
            .entries
            .len(),
        2
    );

    let (restored, restored_log) = sessions();
    restored_log.bind_device(device);
    h.state_mut().connect_hid = Some(restored);
    let ctx = h.ctx.clone();
    crate::app::ak820_backup_inspection::open(h.state_mut(), &ctx);
    // The first frame schedules a history scan. An enabled button here
    // would lose a click when the worker takes ownership in the same frame.
    let undo = "Вернуть прежние настройки…";
    h.run_steps(1);
    assert!(crate::app::ak820_backup_inspection::page_busy(&ctx));
    assert!(h.get_by_label(undo).accesskit_node().is_disabled());
    next(&mut h, undo);
    assert!(!crate::app::ak820_backup_inspection::page_busy(&ctx));
    h.get_by_label(undo).click();
    next(&mut h, "Восстановить");
    assert!(reload_log.requests().iter().all(|p| p[..2] != [0xfe, 6]));
    h.get_by_label("Восстановить").click();
    next(&mut h, "Остановить");
    next(
        &mut h,
        "Отпустите клавиши, затем удерживайте Esc и левый Ctrl 3 секунды.",
    );
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 3);
    reloaded(&mut h, &restored_log, 31);
    assert_eq!(
        h.state().ak820_key_behavior_snapshot().unwrap(),
        &crate::hid::hid_ak820::factory_tests::personal_settings()
    );
    let writes = reload_log.requests();
    assert_eq!(writes.iter().filter(|p| p[..2] == [0xfe, 6]).count(), 1);
    assert_eq!(writes.iter().filter(|p| p[..2] == [0xfe, 8]).count(), 2);
    crate::hid::hid_ak820::factory_tests::assert_restored_fields(&writes);
}

#[path = "editor_writes_test.rs"]
mod editor_writes;

#[test]
fn setting_help_is_visible_across_all_groups_in_a_compact_window() {
    use crate::app::MainMenuTab;
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let marker = tr(lang == Language::Russian, "Help · ", "Справка · ");
        for (page, tab, key, counts) in [
            (
                MainMenuTab::Advanced,
                SettingsTab::KeyBehavior,
                "ak820_key_behavior_group",
                &[4, 8, 8, 5, 4][..],
            ),
            (
                MainMenuTab::Settings,
                SettingsTab::MouseKeys,
                "ak820_mouse_group",
                &[5, 4][..],
            ),
            (
                MainMenuTab::Settings,
                SettingsTab::Magic,
                "ak820_magic_group",
                &[5, 5][..],
            ),
            (
                MainMenuTab::Settings,
                SettingsTab::OsIndicator,
                "",
                if crate::ak820_current::CAPS_WORD_SYNC { &[4][..] } else { &[3][..] },
            ),
        ] {
            let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
            app.main_menu_tab = page;
            app.settings_tab = tab;
            let mut h = harness(app);
            for (group, &count) in counts.iter().enumerate() {
                if !key.is_empty() {
                    h.ctx
                        .data_mut(|d| d.insert_temp(egui::Id::unique(key), group));
                }
                h.run_steps(4);
                let rectangles: Vec<_> = h
                    .query_all_by_label_contains(marker)
                    .map(|node| node.rect())
                    .collect();
                assert_eq!(rectangles.len(), count, "{key} group {group}");
                for (i, rect) in rectangles.iter().enumerate() {
                    assert!(
                        rect.is_positive() && h.ctx.content_rect().contains_rect(*rect),
                        "{key} {group} {rect:?}"
                    );
                    assert!(rectangles[..i].iter().all(|other| !rect.intersects(*other)));
                }
                assert!(recorder.requests().is_empty());
            }
        }
    }
}

#[test]
fn setting_help_supports_keyboard_and_pointer_without_writes() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (mut app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
        app.main_menu_tab = crate::app::MainMenuTab::Advanced;
        app.settings_tab = SettingsTab::KeyBehavior;
        let mut h = harness(app);
        h.run_steps(4);
        let hint = tr(ru, "Help · Combo interval", "Справка · Интервал комбо");
        for _ in 0..32 {
            if h.get_by_label(hint).is_focused() {
                break;
            }
            h.key_press(egui::Key::Tab);
            h.run_steps(2);
        }
        assert!(h.get_by_label(hint).is_focused());
        h.run_steps(3);
        h.get_by_label(tr(
            ru,
            "Press all keys in the combo within this interval.",
            "За это время нужно нажать все клавиши комбинации.",
        ));
        h.key_press(egui::Key::Enter);
        h.run_steps(5);
        let article = |id| {
            crate::ak820_help::topics(lang)
                .iter()
                .find(|topic| topic.id == id)
                .unwrap()
                .body
                .split("\n\n")
                .next()
                .unwrap()
        };
        h.get_by_label(article("macros-combo"));
        let close = tr(ru, "Close", "Закрыть");
        h.get_by_label(close).click();
        h.run_steps(5);
        h.get_by_label(tr(ru, "Layers", "Слои")).click();
        h.run_steps(4);
        h.get_by_label(tr(
            ru,
            "Help · Saved default layer",
            "Справка · Сохранённый основной слой",
        ))
        .click();
        h.run_steps(5);
        h.get_by_label(article("layers-modules"));
        h.get_by_label(close).click();
        h.run_steps(5);
        h.get_by_label(tr(
            ru,
            "Help · Apply to the next key",
            "Справка · Применять к следующей клавише",
        ))
        .focus();
        h.run_steps(2);
        h.key_press(egui::Key::Space);
        h.run_steps(5);
        h.get_by_label(article("feature-one-shot"));
        assert!(!h.state().qmk_settings_write_pending());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn saved_layer_click_reapplies_the_layer_but_repaint_and_translation_do_not() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let (mut app, _) = model(&ctx, Language::Russian, ImageContract::CurrentMain);
    app.settings_tab = crate::app::SettingsTab::KeyBehavior;
    app.vial_unlocked = Some(true);
    let initial = crate::ak820_update::current_defaults().unwrap().to_vec();
    let (hid, recorder) = crate::hid::hid_ak820::qsid_transaction(initial, |_, _| Ok(()));
    recorder.bind_device(app.device_manager.devices()[0].clone());
    app.hid_device = Some(hid.into());
    let mut h = Harness::builder()
        .with_context_setup(crate::install_editor_fonts)
        .with_size(egui::vec2(800., 500.))
        .build_ui_state(
            |ui, app: &mut EntropyApp| {
                let rect = ui.available_rect_before_wrap();
                crate::app::ak820_offline_extensions::show_page(app, ui, rect);
            },
            app,
        );
    h.run();
    h.get_by_label("Слои").click();
    h.run();
    h.state_mut().app_settings.language = Language::English;
    h.run();
    h.get_by_label("Layers");
    let id = crate::ak820_storage::DEFAULT_LAYER_MASK;
    assert!(!h.state().qmk_settings_write_pending());
    assert!(recorder.requests().is_empty());
    h.get_by_label("0").click();
    h.run();
    assert_eq!(h.state().pending_qmk_settings_write_value(id), Some(1));
    let app = h.state_mut();
    app.flush_pending_qmk_setting_writes();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.hid_write_task_active() {
        assert!(std::time::Instant::now() < deadline);
        app.poll_settings_write(&ctx);
        app.continue_pending_settings_writes(&ctx);
        std::thread::yield_now();
    }
    h.run();
    assert!(!h.state().qmk_settings_write_pending());
    let packet = ImageContract::CurrentMain.setting_set(id, 1).unwrap();
    let sent = recorder.requests();
    assert_eq!(sent.iter().filter(|p| p[1] == 11).count(), 1);
    assert_eq!(sent.iter().filter(|p| p[..6] == packet).count(), 1);
}

#[test]
fn current_key_behavior_coalesces_drag_and_confirms_all_fields_on_the_owner() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let (mut app, _) = model(&ctx, Language::Russian, ImageContract::CurrentMain);
    let initial = crate::ak820_update::current_defaults().unwrap().to_vec();
    let (hid, recorder) = crate::hid::hid_ak820::qsid_transaction(initial, |_, _| Ok(()));
    recorder.bind_device(app.device_manager.devices()[0].clone());
    app.hid_device = Some(hid.into());
    let values = [
        (1, 15),
        (2, 75),
        (3, 127),
        (4, 199),
        (6, 4000),
        (7, 310),
        (18, 100),
        (19, 90),
        (5, 8),
        (9, 100),
        (10, 200),
        (11, 300),
        (12, 400),
        (13, 500),
        (14, 600),
        (15, 700),
        (16, 800),
        (17, 900),
        (20, 6),
        (21, 1023),
        (22, 1),
        (23, 1),
        (24, 1),
        (25, 420),
        (26, 1),
        (27, 80),
        (crate::ak820_storage::CAPS_WORD_LANGUAGE, 0),
        (crate::ak820_storage::LEADER_TIMEOUT, 410),
        (crate::ak820_storage::DEFAULT_LAYER_MASK, 8),
        (crate::ak820_storage::ONE_SHOT_ENABLED, 0),
    ];
    app.debounce_key_behavior(&ctx, crate::ak820_storage::LEADER_TIMEOUT, 300, 390);
    for &(id, value) in &values {
        let old = app.ak820_key_behavior_snapshot().unwrap().get(id).unwrap();
        app.debounce_key_behavior(&ctx, id, old, value);
    }
    assert!(recorder.requests().is_empty());
    app.flush_pending_qmk_setting_writes();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.hid_write_task_active() {
        assert!(std::time::Instant::now() < deadline);
        app.poll_settings_write(&ctx);
        app.continue_pending_settings_writes(&ctx);
        std::thread::yield_now();
    }
    let settings = app.ak820_key_behavior_snapshot().unwrap();
    let sent = recorder.requests();
    assert_eq!(values.len(), crate::ak820_storage::SETTING_IDS.len());
    assert_eq!(sent.iter().filter(|p| p[1] == 11).count(), values.len());
    for &(id, value) in &values {
        assert_eq!(settings.get(id).unwrap(), value);
        let packet = ImageContract::CurrentMain.setting_set(id, value).unwrap();
        assert_eq!(sent.iter().filter(|p| p[..6] == packet).count(), 1);
    }
    assert_eq!(app.combo_term, Some(75));
    assert_eq!(app.one_shot_settings.timeout, 4000);
    assert_eq!(app.one_shot_settings.tap_toggle, 8);
    assert_eq!(app.magic_settings.bits, 1023);
    assert_eq!(app.mouse_keys_settings.move_delta, 300);
    assert_eq!(app.mouse_keys_settings.wheel_time_to_max, 900);
    assert!(
        app.tap_hold_settings.permissive_hold
            && app.tap_hold_settings.chordal_hold
            && app.tap_hold_settings.hold_on_other_key_press
            && app.tap_hold_settings.retro_tapping
    );
    assert_eq!(app.tap_hold_settings.quick_tap_term, 420);
    assert_eq!(app.tap_hold_settings.flow_tap, 80);
    assert_eq!(app.tap_hold_settings.tapping_term, 310);
    assert_eq!(app.grave_escape_settings.bits, 15);
}

#[test]
fn report_and_focused_key_tester_never_access_the_selected_transport() {
    let _dir = crate::app::app_storage::ScopedTempConfig::new();
    for (lang, menu, title) in [
        (Language::English, "Config", "Key tester"),
        (Language::Russian, "Настройки", "Проверка клавиш"),
    ] {
        let ctx = egui::Context::default();
        let (mut app, recorder) = model(&ctx, lang, ImageContract::CurrentMain);
        app.main_menu_tab = MainMenuTab::Keyboard;
        let mut h = Harness::builder()
            .with_context_setup(crate::install_editor_fonts)
            .with_size(egui::vec2(800.0, 500.0))
            .build_ui_state(
                |ui, app: &mut EntropyApp| {
                    eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest())
                },
                app,
            );
        h.run();
        h.get_by_label(menu).hover();
        h.run();
        h.get_by_label(title).click();
        h.run_steps(4);
        h.key_press(egui::Key::A);
        h.run_steps(3);
        h.get_by_label(if lang == Language::Russian {
            "Последняя клавиша: A"
        } else {
            "Last key: A"
        });
        h.get_by_label(if lang == Language::Russian {
            "Очистить"
        } else {
            "Clear"
        })
        .click();
        h.run_steps(3);
        h.get_by_label(if lang == Language::Russian {
            "Последняя клавиша: —"
        } else {
            "Last key: —"
        });
        h.key_press(egui::Key::B);
        h.run_steps(3);
        h.get_by_label(if lang == Language::Russian {
            "Последняя клавиша: B"
        } else {
            "Last key: B"
        });
        h.get_by_label(if lang == Language::Russian {
            "Закрыть"
        } else {
            "Close"
        })
        .click();
        h.run_steps(3);
        assert!(h.query_by_label(title).is_none());
        crate::app::ak820_report_ui::open(&h.ctx, None);
        h.run_steps(4);
        h.get_by_label(if lang == Language::Russian {
            "Сообщить об ошибке"
        } else {
            "Report an issue"
        });
        h.get_by_label(if lang == Language::Russian {
            "Копировать"
        } else {
            "Copy"
        })
        .click();
        h.run_steps(3);
        h.get_by_label(if lang == Language::Russian {
            "Отчёт скопирован."
        } else {
            "Report copied."
        });
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn ak820_tour_can_be_traversed_and_closed_without_touching_the_layout_or_device() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ctx = egui::Context::default();
        let (mut app, recorder) = model(&ctx, lang, ImageContract::CurrentMain);
        let layer = app.selected_layer;
        app.start_onboarding_tour(&ctx);
        let steps = crate::app::onboarding_tour::ak820_tour_steps(lang);
        let mut h = harness(app);
        h.run_steps(4);
        for (i, (title, _)) in steps.iter().enumerate() {
            assert_eq!(h.state().tour_state.step, i);
            h.get_by_label(title);
            if i == 1 {
                h.key_press(egui::Key::ArrowLeft);
                h.run_steps(3);
                h.get_by_label(steps[0].0);
                h.key_press(egui::Key::ArrowRight);
                h.run_steps(3);
                h.get_by_label(title);
            }
            h.key_press(egui::Key::ArrowRight);
            h.run_steps(3);
        }
        assert!(!h.state().tour_state.active);
        assert_eq!(h.state().selected_layer, layer);
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn tour_practice_picker_assigns_esc_to_the_sample_only() {
    use egui::accesskit::Role;
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ctx = egui::Context::default();
        let (mut app, recorder) = model(&ctx, lang, ImageContract::CurrentMain);
        let layer = app.selected_layer;
        app.start_onboarding_tour(&ctx);
        app.tour_state.step = 1;
        let mut h = harness(app);
        h.run_steps(4);
        let caps = crate::keycode::keycode_label(0x0039);
        h.get_by_role_and_label(Role::Button, &caps).click();
        h.run_steps(5);
        assert!(h.state().tour_state.practice_picker.is_some());
        h.get_by_role(Role::TextInput).click();
        h.run_steps(2);
        h.get_by_role(Role::TextInput).type_text("Esc");
        h.run_steps(3);
        h.get_by_role_and_label(Role::Button, "Esc").click();
        h.run_steps(5);
        assert!(h.state().tour_state.practice_picker.is_none());
        assert!(h.state().tour_state.practice_assigned);
        h.get_by_label(crate::i18n::tr_catalog(
            lang,
            "onboarding_tour.ak_practice_success",
        ));
        assert!(!h.state().keycode_picker.is_open());
        assert_eq!(h.state().selected_layer, layer);
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(!h.state().tour_state.active);
        assert!(recorder.requests().is_empty());
    }
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_sharing_keeps_the_editor_connected_in_both_languages() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let (app, recorder) = model(&egui::Context::default(), lang, ImageContract::CurrentMain);
        let generation = app.connection_generation;
        let mut h = harness(app);
        h.run();
        let label = tr(lang == Language::Russian, "Shared editing", "Совместное редактирование");
        assert!(h.query_by_label_contains(label).is_some());
        let app = h.state();
        assert_eq!(generation, app.connection_generation);
        assert!(app.hid_device.is_some() && app.ak820_connected_image.is_some());
        assert!(recorder.requests().is_empty());
    }
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_loan_never_interrupts_dirty_settings_unlock_or_firmware() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let (mut app, recorder) = model(&ctx, Language::English, ImageContract::CurrentMain);
    assert!(can_share_with_mcp(&app, &ctx));
    app.combo_dirty = true;
    assert!(!can_share_with_mcp(&app, &ctx));
    app.combo_dirty = false;
    app.unlock_open = true;
    assert!(!can_share_with_mcp(&app, &ctx));
    app.unlock_open = false;
    let cancel = model_progress(&mut app, 10);
    assert!(!can_share_with_mcp(&app, &ctx));
    assert!(!cancel.load(Ordering::SeqCst));
    assert!(app.ak820_install_runtime.owns_hid());
    assert!(recorder.requests().is_empty());
}

#[cfg(feature = "mcp")]
#[test]
fn shared_loan_serializes_desktop_access_and_rejects_stale_returns() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let (mut app, recorder) = model(&ctx, Language::English, ImageContract::CurrentMain);
    let device = app.device_manager.devices()[0].clone();
    let generation = app.connection_generation;
    let mut other = device.clone();
    other.instance_token.push('2');
    assert!(app.lend_to_mcp(&ctx, &other, None).is_none());
    assert!(app.lend_to_mcp(&ctx, &device, Some(generation.wrapping_add(1))).is_none());
    app.combo_dirty = true;
    assert!(app.lend_to_mcp(&ctx, &device, None).is_none());
    app.combo_dirty = false;
    let loan = app.lend_to_mcp(&ctx, &device, None).unwrap();
    assert_eq!(loan.generation, generation);
    assert!(app.hid_device.is_none() && app.hid_user_action_busy());
    assert!(app.hid_write_task_owner_active());
    assert!(app.lend_to_mcp(&ctx, &device, None).is_none());
    app.poll_mcp_loan(&ctx);
    assert!(app.hid_device.is_none());
    loan.completion.finish(loan.hid);
    app.poll_mcp_loan(&ctx);
    assert!(app.hid_device.is_some() && !app.hid_user_action_busy());
    assert_eq!(app.connection_generation, generation);
    let loan = app.lend_to_mcp(&ctx, &device, Some(generation)).unwrap();
    app.connection_generation = generation.wrapping_add(1);
    loan.completion.finish(loan.hid);
    app.poll_mcp_loan(&ctx);
    assert!(app.hid_device.is_none() && !app.hid_write_task_owner_active());
    assert!(recorder.requests().is_empty());
}

#[cfg(feature = "mcp")]
#[test]
fn desktop_reclaims_the_same_handle_from_a_worker_without_reopening_usb() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let (mut app, recorder) = model(&ctx, Language::English, ImageContract::CurrentMain);
    let device = app.device_manager.devices()[0].clone();
    let owner = app.mcp_owner(&ctx);
    let worker = std::thread::spawn(move || {
        let loan = owner.acquire(&device, None).unwrap();
        assert!(loan.hid.is_bound_to(&device));
        loan.completion.finish(loan.hid);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !worker.is_finished() {
        assert!(std::time::Instant::now() < deadline);
        app.poll_mcp_requests(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    worker.join().unwrap();
    app.poll_mcp_requests(&ctx);
    assert!(app.hid_device.is_some());
    assert!(!app.hid_write_task_owner_active());
    assert!(recorder.requests().is_empty());
}

#[cfg(all(feature = "mcp", target_os = "linux"))]
#[test]
fn shared_mcp_process_uses_the_desktop_owner_and_verified_readback() {
    let _scope = ScopedTempConfig::new();
    for control in [false, true] {
        let ctx = egui::Context::default();
        let (mut app, _) = model(&ctx, Language::English, ImageContract::CurrentMain);
        let device = app.device_manager.devices()[0].clone();
        let (hid, recorder) = crate::app::ak820_snapshot::shared_fixture(&device);
        app.hid_device = Some(hid.into());
        app.combo_term = None;
        app.auto_shift_timeout = None;
        app.auto_shift_timeout_text = "stale".into();
        let owner = app.mcp_owner(&ctx);
        let worker = std::thread::spawn(move || crate::mcp::ipc::run_peer(owner, control));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut edited = false;
        let mut stopped_scene = false;
        let mut saw_frame_gap = false;
        while !worker.is_finished() {
            assert!(std::time::Instant::now() < deadline);
            if control && !edited && app.mcp_pending.is_some() {
                app.poll_mcp_loan(&ctx);
                if let Some(hid) = app.hid_device.as_ref() {
                    // A desktop write after open and before the next MCP loan.
                    hid.set_keycode(0, 0, 0, 8).unwrap();
                    let layout = app.layout.as_mut().unwrap();
                    let key = layout.keys.iter().position(|k| k.row == 0 && k.col == 0).unwrap();
                    layout.layers[0][key] = crate::keyboard::KeyBinding::Vial(8);
                    app.ak820_rgb_scene_start(Default::default());
                    assert!(app.ak820_rgb_continuous());
                    edited = true;
                }
            } else {
                app.poll_mcp_loan(&ctx);
                if control && app.hid_device.is_some() {
                    let sent = recorder.requests();
                    if !stopped_scene && sent.iter().filter(|p| p[0] == 5).count() == 2 {
                        assert!(app.ak820_rgb_continuous());
                        app.ak820_rgb_scene_stop();
                        stopped_scene = true;
                    }
                    if sent.iter().filter(|p| p[..2] == [7, 0x44]).count() == 11 {
                        assert_eq!(app.rgb_settings.effect, 1);
                        saw_frame_gap = true;
                    }
                }
                app.poll_mcp_requests(&ctx);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        worker.join().unwrap();
        app.poll_mcp_requests(&ctx);
        assert!(app.hid_device.is_some());
        let behavior = app.ak820_key_behavior_snapshot().unwrap();
        assert_eq!(app.combo_term, Some(behavior.get(2).unwrap()));
        assert_eq!(app.auto_shift_timeout, Some(behavior.get(4).unwrap()));
        assert_eq!(app.auto_shift_timeout_text, behavior.get(4).unwrap().to_string());
        assert_eq!(recorder.requests().iter().filter(|p| p[0] == 5).count(), 2 * usize::from(control));
        if control {
            assert!(stopped_scene && saw_frame_gap);
            assert_eq!(app.rgb_settings.effect, 2);
            let layout = app.layout.as_ref().unwrap();
            let index = layout.keys.iter().position(|k| k.row == 0 && k.col == 0).unwrap();
            assert_eq!(layout.layers[0][index].vial_keycode(), 7);
        }
    }
}

#[cfg(feature = "mcp")]
#[test]
fn shared_lock_and_preview_return_without_replacing_saved_settings() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let (mut app, recorder) = model(&ctx, Language::English, ImageContract::CurrentMain);
    let device = app.device_manager.devices()[0].clone();
    let generation = app.connection_generation;
    let loan = app.lend_to_mcp(&ctx, &device, None).unwrap();
    loan.completion.publish(loan.hid, crate::app::ak820_shared::Updates {
        settings: None,
        lock: Some((true, vec![(0, 0), (0, 5)])),
        preview: Some(crate::ak820_edit::Edit::Rgb {
            effect: 2, speed: 20, hue: 30, saturation: 40, brightness: 50, save: false,
        }),
    });
    app.poll_mcp_requests(&ctx);
    assert_eq!(app.vial_unlocked, Some(true));
    assert_eq!(app.vial_unlock_keys, [(0, 0), (0, 5)]);
    assert_eq!(app.rgb_settings.effect, 2);
    assert_eq!(app.rgb_settings.brightness, 50);
    assert_eq!(app.connection_generation, generation);
    assert!(app.ak820_connected_image.as_ref().unwrap().key_behavior.is_some());
    assert!(recorder.requests().is_empty());
}

#[test]
fn reset_offers_save_as_and_explicit_skip_without_implicitly_starting() {
    let _scope = ScopedTempConfig::new();
    for lang in [Language::Russian, Language::English] {
        let ru = lang == Language::Russian;
        let (app, recorder) = previous_model(&egui::Context::default(), lang, false);
        let mut h = harness(app);
        let save = tr(ru, "Save settings as…", "Сохранить настройки как…");
        let skip = tr(ru, "Continue without a copy", "Продолжить без копии");
        let cancel = tr(ru, "Cancel", "Отмена");
        let update = tr(ru, "Update firmware", "Обновить прошивку");
        h.run();
        h.get_by_label(update).click();
        h.run();
        assert!(h.state().ak820_install_runtime.copy.pending());
        assert!(h.state().ak820_install_runtime.pending_offer.is_some());
        assert!(h.query_by_label(skip).is_some());
        assert!(h
            .query_by_label_contains(tr(ru, "Macros may contain", "В макросах может быть"))
            .is_some());
        h.get_by_label(save).click();
        h.run();
        // Offline fixtures always use the local browser.
        assert!(h.query_by_label(skip).is_none());
        h.get_by_label(cancel).click();
        h.run();
        assert!(h.query_by_label(save).is_some());
        assert!(h.query_by_label(skip).is_some());
        assert!(!h.state().ak820_install_runtime.owns_hid());
        h.get_by_label(cancel).click();
        h.run();
        assert!(!h.state().ak820_install_runtime.waiting_for_owner());
        assert!(!h.state().ak820_install_runtime.copy.pending());
        h.get_by_label(update).click();
        h.run();
        h.get_by_label(skip).click();
        h.run();
        assert!(!h.state().ak820_install_runtime.waiting_for_owner());
        assert!(!h.state().ak820_install_runtime.owns_hid());
        assert!(recorder.requests().is_empty());
    }
}

#[test]
fn changing_the_connection_closes_the_pre_reset_prompt() {
    let _scope = ScopedTempConfig::new();
    let (app, recorder) = previous_model(&egui::Context::default(), Language::English, true);
    let mut h = harness(app);
    h.run();
    h.get_by_label("Update firmware").click();
    h.run();
    assert!(h.query_by_label("Save settings as…").is_some());
    h.state_mut().connection_generation += 1;
    h.run();
    assert!(!h.state().ak820_install_runtime.copy.pending());
    assert!(h.state().ak820_install_runtime.pending_offer.is_none());
    assert!(h.query_by_label("Continue without a copy").is_none());
    assert!(recorder.requests().is_empty());
}

#[test]
fn optional_copy_decision_is_retained_and_never_accepted_for_a_second_offer() {
    let _scope = ScopedTempConfig::new();
    let (mut app, recorder) = previous_model(&egui::Context::default(), Language::English, false);
    request_update(&mut app);
    let pinned = app.ak820_install_runtime.pending_offer.clone().unwrap();
    let source = pinned.source.clone();
    discovery::simulate(&mut app, Ok(Arc::new(ak820_update::test_bundled(&source))));
    assert!(!Arc::ptr_eq(&pinned, &available_for(&app).unwrap()));
    let mut h = harness(app);
    h.run();
    assert!(h.state().ak820_install_runtime.pending_offer.is_none());
    assert!(!h.state().ak820_install_runtime.owns_hid());
    assert!(recorder.requests().is_empty());
}
