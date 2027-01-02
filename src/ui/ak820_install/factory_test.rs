// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::app::{ConnectState, MainMenuTab, ScopedTempConfig};
use crate::i18n::Language;
use egui_kittest::{kittest::Queryable, Harness};

fn model(ru: bool, presence: Presence) -> EntropyApp {
    let ctx = egui::Context::default();
    let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
    app.clear_connected_keyboard_state("");
    app.device_manager.replace_devices(vec![]);
    app.selected_device = None;
    app.hid_device = None;
    app.ak820_demo = false;
    app.ak820_demo_profile = None;
    app.main_menu_tab = MainMenuTab::Keyboard;
    app.connect_state = if ru {
        ConnectState::SelectingDevice
    } else {
        ConnectState::Idle
    };
    app.app_settings.language = if ru {
        Language::Russian
    } else {
        Language::English
    };
    app.last_device_scan_at = 200.;
    app.last_full_device_scan_at = 200.;
    #[cfg(target_os = "linux")]
    {
        app.test_device_scan_udev_access = Some(crate::app::app_settings_ui::UdevAccess {
            vial: true,
            rynk: false,
        });
    }
    let state = &mut app.ak820_install_runtime.factory;
    state.begin_probe().send(presence).unwrap();
    state.finish_probe(true);
    app
}

fn harness(app: EntropyApp) -> Harness<'static, EntropyApp> {
    Harness::builder()
        .with_context_setup(crate::install_editor_fonts)
        .with_size(egui::vec2(800., 500.))
        .build_ui_state(
            |ui, app: &mut EntropyApp| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()),
            app,
        )
}

#[test]
fn factory_prompt_cancelling_the_picker_is_neither_install_nor_skip() {
    let _scope = ScopedTempConfig::new();
    for ru in [true, false] {
        let app = model(ru, Presence::Available(Selection::simulated()));
        let mut h = harness(app);
        let install = tr(ru, "Install firmware", "Установить прошивку");
        let save = tr(
            ru,
            "Save original firmware as…",
            "Сохранить заводскую прошивку как…",
        );
        let skip = tr(ru, "Continue without a copy", "Продолжить без копии");
        let cancel = tr(ru, "Cancel", "Отмена");
        h.run();
        h.get_by_label(install).click();
        h.run();
        assert!(h.state().ak820_install_runtime.factory.pending.is_some());
        h.get_by_label(save).click();
        h.run();
        assert!(h.query_by_label(skip).is_none());
        h.get_by_label(cancel).click();
        h.run();
        assert!(h.query_by_label(save).is_some());
        assert!(h.query_by_label(skip).is_some());
        assert!(!h.state().ak820_install_runtime.blocks_exit());
        h.get_by_label(cancel).click();
        h.run();
        assert!(!h.state().ak820_install_runtime.factory.active());
        h.get_by_label(install).click();
        h.run();
        h.state_mut().ak820_install_runtime.factory.presence = Presence::Incomplete;
        h.step();
        h.run();
        assert!(h.query_by_label(skip).is_none());
        let state = &h.state().ak820_install_runtime.factory;
        assert_eq!(state.result, Some(Err(Failure::Changed)));
        assert!(!state.busy());
    }
}

#[test]
fn factory_probe_never_makes_loader_unknown_or_stale_inventory_installable() {
    let _scope = ScopedTempConfig::new();
    for presence in [Presence::Loader, Presence::Incomplete, Presence::Absent] {
        let mut h = harness(model(false, presence));
        h.run();
        assert!(h.query_by_label("Install firmware").is_none());
        assert!(h.state().device_manager.devices().is_empty());
    }
    let mut state = State::default();
    let stale = state.begin_probe();
    state.begin_probe().send(Presence::Loader).unwrap();
    assert!(stale
        .send(Presence::Available(Selection::simulated()))
        .is_err());
    state.finish_probe(true);
    assert!(matches!(state.presence, Presence::Loader));
    state
        .begin_probe()
        .send(Presence::Available(Selection::simulated()))
        .unwrap();
    state.finish_probe(false);
    assert!(matches!(state.presence, Presence::Absent));
}

#[test]
fn confirmation_only_for_prepared_install_blocks_exit_and_cancel_until_handoff() {
    let _scope = ScopedTempConfig::new();
    for ru in [true, false] {
        for cancel in [true, false] {
            let mut app = model(ru, Presence::Available(Selection::simulated()));
            let state = &mut app.ak820_install_runtime.factory;
            let progress = Arc::new(Progress::default());
            progress.stage.store(CONFIRM, Ordering::Release);
            let (done, result) = mpsc::channel();
            let (tx, prompt) = mpsc::channel();
            let (token, accepted) = Approval::simulated();
            state.worker = Some(Worker {
                progress: progress.clone(),
                result,
                prompt,
                approval: None,
            });
            state
                .copy
                .start(None)
                .save(&std::sync::atomic::AtomicBool::new(false), || {
                    panic!("skip")
                })
                .unwrap();
            state.poll(&egui::Context::default());
            let mut h = harness(app);
            let confirm = tr(
                ru,
                "Install and reset settings",
                "Установить и сбросить настройки",
            );
            let stop = tr(ru, "Cancel", "Отмена");
            h.run();
            assert!(h.state().ak820_install_runtime.blocks_exit());
            assert!(h.query_by_label(confirm).is_none());
            tx.send(token).unwrap();
            h.state_mut()
                .ak820_install_runtime
                .factory
                .poll(&egui::Context::default());
            h.step();
            h.run();
            assert!(h.query_by_label(confirm).is_some());
            h.get_by_label(if cancel { stop } else { confirm }).click();
            h.run();
            assert_eq!(accepted.try_recv().is_ok(), !cancel);
            assert_eq!(cancelling(progress.stage.load(Ordering::Acquire)), cancel);
            if !cancel {
                progress.stage.store(HANDOFF, Ordering::Release);
                h.step();
                h.run();
                assert!(h.query_by_label(stop).is_none());
                assert!(h.state().ak820_install_runtime.blocks_exit());
            }
            done.send(if cancel {
                Err(Failure::Cancelled)
            } else {
                Ok(())
            })
            .unwrap();
            h.state_mut()
                .ak820_install_runtime
                .factory
                .poll(&egui::Context::default());
            h.step();
            h.run();
            assert!(!h.state().ak820_install_runtime.blocks_exit());
            assert!(h.query_by_label(tr(ru, "Done", "Готово")).is_some());
        }
    }
}

#[test]
fn explicit_skip_starts_a_check_without_confirming_or_opening_a_device() {
    let _scope = ScopedTempConfig::new();
    for ru in [false, true] {
        let mut h = harness(model(ru, Presence::Available(Selection::simulated())));
        h.run();
        h.get_by_label(tr(ru, "Install firmware", "Установить прошивку"))
            .click();
        h.run();
        h.get_by_label(tr(ru, "Continue without a copy", "Продолжить без копии"))
            .click();
        h.run();
        let state = &mut h.state_mut().ak820_install_runtime.factory;
        assert!(state.pending.is_none(), "skip must consume the prompt");
        assert!(!state.copy.pending());
        if let Some(worker) = &state.worker {
            // Test builds refuse every native open. Any saved decision must
            // still reach that preflight before an approval can appear.
            assert_eq!(
                worker.result.recv_timeout(Duration::from_secs(2)).unwrap(),
                Err(Failure::Connection)
            );
            assert!(worker.approval.is_none());
        } else {
            assert_eq!(state.result, Some(Err(Failure::Connection)));
        }
    }
}

#[test]
fn factory_recovery_is_available_offline_and_links_to_its_matching_guide() {
    let _scope = ScopedTempConfig::new();
    for (ru, doc, section, path, prompt) in [
        (
            false,
            include_str!("../../../docs/KEYBOARD-UPDATE.md"),
            "## Recovery",
            "KEYBOARD-UPDATE.md#recovery",
            "Leave the cable connected.",
        ),
        (
            true,
            include_str!("../../../docs/ru/KEYBOARD-UPDATE.md"),
            "## Восстановление",
            "ru/KEYBOARD-UPDATE.md#восстановление",
            "Не отключайте кабель.",
        ),
    ] {
        assert!(doc.lines().any(|line| line == section));
        for (version, reference) in [
            ("0.2.0-beta.1", "desktop-dev"),
            ("0.2.0-beta.2", "v0.2.0-beta.2"),
        ] {
            assert_eq!(
                recovery_url(version, ru),
                format!("https://github.com/dvino/ak-configurator/blob/{reference}/docs/{path}")
            );
        }
        let mut h = harness(model(ru, Presence::Loader));
        h.run();
        assert!(h.query_by_label_contains(prompt).is_some());
        assert!(h
            .query_by_label(tr(
                ru,
                "Recovery instructions",
                "Инструкция по восстановлению"
            ))
            .is_some());
        assert!(h
            .query_by_label(tr(ru, "Install firmware", "Установить прошивку"))
            .is_none());
    }
}
