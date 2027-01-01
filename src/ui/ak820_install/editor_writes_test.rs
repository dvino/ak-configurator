// SPDX-License-Identifier: GPL-3.0-or-later
//! Confirmed changes, local undo and failures on the isolated editor transport.
use super::*;

fn table_model(
    ctx: &egui::Context,
    fault: impl Fn(&[u8; 32], &mut [u8; 32]) -> Result<(), String> + Send + 'static,
) -> (EntropyApp, crate::hid::TestHidRecorder) {
    let (mut app, _) = model(ctx, Language::English, ImageContract::CurrentMain);
    let initial = crate::ak820_update::current_defaults().unwrap().to_vec();
    let (hid, recorder) = crate::hid::hid_ak820::qsid_transaction(initial, fault);
    recorder.bind_device(app.device_manager.devices()[0].clone());
    app.hid_device = Some(hid.into());
    app.vial_unlocked = Some(true);
    app.keycode_picker.tap_dance_synced_entries = app.keycode_picker.tap_dance_entries.clone();
    app.remember_ak820_tables();
    assert!(app.ak820_table_owner_current());
    (app, recorder)
}

fn drain_table_writes(app: &mut EntropyApp, ctx: &egui::Context) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.vial_hid_task_active() || app.ak820_tables_pending() {
        assert!(std::time::Instant::now() < until, "{}", app.status_msg);
        app.poll_vial_hid_task(ctx);
        app.start_ak820_table_write(ctx);
        std::thread::yield_now();
    }
}

#[test]
fn beta7_tables_use_one_worker_and_preserve_partial_or_disabled_rows() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let ui_thread = std::thread::current().id();
    let (mut app, recorder) = table_model(&ctx, move |_, _| {
        assert_ne!(std::thread::current().id(), ui_thread);
        Ok(())
    });
    app.combo_entries[0].keys[0] = 4.into();
    app.mark_combo_dirty();
    app.keycode_picker.tap_dance_entries[7].on_tap = 0xcd.into();
    app.keycode_picker.tap_dance_dirty = true;
    app.key_override_entries[0].replacement = 4.into();
    app.key_override_entries[0].layers = 0x8001;
    assert!(app.write_key_override(0));
    app.alt_repeat_entries[1].keycode = 4;
    app.write_alt_repeat_entry(1);
    assert!(recorder.requests().is_empty());
    app.start_ak820_table_write(&ctx);
    assert!(
        app.vial_hid_task_active() && app.hid_device.is_none(),
        "{}",
        app.status_msg
    );
    drain_table_writes(&mut app, &ctx);
    let mut setters: Vec<_> = recorder
        .requests()
        .into_iter()
        .filter(|p| p[..2] == [0xfe, 13] && p[2] % 2 == 0)
        .map(|p| (p[2], p[3]))
        .collect();
    setters.sort();
    assert_eq!(
        setters,
        [(2, 7), (4, 0), (6, 0), (8, 1)],
        "{}",
        app.status_msg
    );
    assert!(!app.alt_repeat_entries[1].options.enabled);
    assert!(!app.key_override_entries[0].options.enabled);
    assert_eq!(app.key_override_entries[0].layers, 0x8001);
    assert_eq!(app.combo_synced_entries[0].keys[0].vial_keycode(), 4);
    assert_eq!(
        app.keycode_picker.tap_dance_synced_entries[7]
            .on_tap
            .vial_keycode(),
        0xcd
    );
}

#[test]
fn beta7_failed_alternate_repeat_restores_only_unconfirmed_rows_without_retry() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let (mut app, recorder) = table_model(&ctx, |p, reply| {
        if p[..4] == [0xfe, 13, 7, 1] {
            reply[1] ^= 1;
        }
        Ok(())
    });
    let before = app.alt_repeat_entries.clone();
    for slot in 0..3 {
        app.alt_repeat_entries[slot].keycode = 4 + slot as u16;
        app.write_alt_repeat_entry(slot);
    }
    drain_table_writes(&mut app, &ctx);
    assert_eq!(app.alt_repeat_entries[0].keycode, 4);
    assert_eq!(app.alt_repeat_entries[1..], before[1..]);
    assert!(app.ak820_persistent_edits_blocked());
    assert!(app.status_msg.contains("last confirmed"));
    let sent = recorder.requests();
    assert_eq!(sent.iter().filter(|p| p[..3] == [0xfe, 13, 8]).count(), 2);
    app.start_ak820_table_write(&ctx);
    assert_eq!(sent, recorder.requests());
}

#[test]
fn beta7_tap_dance_name_and_undo_follow_the_acknowledged_row() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    for failure in ["clear", "undo", "none"] {
        let fail = Arc::new(AtomicBool::new(false));
        let inject = fail.clone();
        let (mut app, recorder) = table_model(&ctx, move |p, reply| {
            if p[..4] == [0xfe, 13, 1, 0] && inject.load(Ordering::Acquire) {
                reply[1] ^= 1;
            }
            Ok(())
        });
        let empty = app.keycode_picker.tap_dance_entries[0].clone();
        let mut row = empty.clone();
        row.on_tap = 4.into();
        let picker = &mut app.keycode_picker;
        picker.edit_tap_dance_slot(0, row.clone(), "Shortcut".into(), None);
        assert!(picker.tap_dance_undo_stack.is_empty());
        assert!(picker.tap_dance_names[0].is_empty());
        drain_table_writes(&mut app, &ctx);
        let picker = &mut app.keycode_picker;
        assert_eq!(picker.tap_dance_undo_stack.len(), 1);
        assert_eq!(picker.tap_dance_names[0], "Shortcut");
        picker.tap_dance_metadata_dirty = false;
        fail.store(failure == "clear", Ordering::Release);
        picker.edit_tap_dance_slot(0, empty.clone(), String::new(), None);
        picker.edit_tap_dance_slot(0, row.clone(), "Stale".into(), None);
        assert_eq!(picker.tap_dance_entries[0], empty);
        assert_eq!(picker.tap_dance_names[0], "Shortcut");
        assert!(!picker.tap_dance_metadata_dirty);
        drain_table_writes(&mut app, &ctx);
        let picker = &mut app.keycode_picker;
        if failure != "clear" {
            assert_eq!(picker.tap_dance_undo_stack.len(), 2);
            assert!(picker.tap_dance_names[0].is_empty() && picker.tap_dance_metadata_dirty);
            picker.tap_dance_metadata_dirty = false;
            let (slot, restored, name) = picker.tap_dance_undo_stack[1].clone();
            fail.store(failure == "undo", Ordering::Release);
            picker.edit_tap_dance_slot(slot, restored, name, Some(1));
            assert_eq!(picker.tap_dance_undo_stack.len(), 2);
            assert!(picker.tap_dance_names[0].is_empty() && !picker.tap_dance_metadata_dirty);
            drain_table_writes(&mut app, &ctx);
        }
        let picker = &app.keycode_picker;
        assert_eq!(
            picker.tap_dance_undo_stack.len(),
            if failure == "undo" { 2 } else { 1 }
        );
        assert_eq!(
            picker.tap_dance_names[0],
            if failure == "undo" { "" } else { "Shortcut" }
        );
        assert_eq!(
            picker.tap_dance_entries[0],
            if failure == "undo" { empty } else { row }
        );
        assert_eq!(picker.tap_dance_metadata_dirty, failure == "none");
        assert_eq!(app.ak820_persistent_edits_blocked(), failure != "none");
        let sent = recorder.requests();
        app.start_ak820_table_write(&ctx);
        assert_eq!(sent, recorder.requests());
    }
}

#[test]
fn beta7_new_overrides_work_in_either_order_and_respect_disabled_rows() {
    use crate::app::KeyOverridePickField::{Replacement, Trigger};
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    for actions in [
        [(Replacement, 0x104u16), (Trigger, 4u16)],
        [(Trigger, 4u16), (Replacement, 0x104u16)],
    ] {
        let (mut app, recorder) = table_model(&ctx, |_, _| Ok(()));
        let select = |app: &mut EntropyApp, field, value: u16| {
            app.key_override_pick_target = Some(field);
            app.keycode_picker.result = Some(value.into());
            app.apply_picker_results(&ctx);
            drain_table_writes(app, &ctx);
        };
        for (field, value) in actions {
            select(&mut app, field, value);
        }
        let row = &app.key_override_entries[0];
        assert_eq!(row.trigger.vial_keycode(), 4);
        assert_eq!(row.replacement.vial_keycode(), 0x104);
        assert_eq!(row.layers, 0x3f);
        assert_eq!(row.options.bits(), 0x87);
        assert_eq!(app.key_override_undo_stack.len(), 2);

        // A saved partial rule with the enabled flag, events and layers
        // explicitly cleared must not be reactivated when a key is chosen.
        let row = &mut app.key_override_entries[0];
        row.trigger = 0u16.into();
        row.layers = 0;
        row.options = Default::default();
        assert!(app.write_key_override(0));
        drain_table_writes(&mut app, &ctx);
        select(&mut app, Trigger, 5);
        let row = &app.key_override_entries[0];
        assert_eq!(row.trigger.vial_keycode(), 5);
        assert_eq!(row.layers, 0);
        assert_eq!(row.options.bits(), 0);
        let writes: Vec<_> = recorder
            .requests()
            .into_iter()
            .filter(|p| p[..4] == [0xfe, 13, 6, 0])
            .collect();
        assert_eq!(writes.len(), 4);
        assert_eq!(&writes[1][4..14], &[4, 0, 4, 1, 0x3f, 0, 0, 0, 0, 0x87]);
        assert_eq!(&writes[3][4..14], &[5, 0, 4, 1, 0, 0, 0, 0, 0, 0]);
        assert!(!app.ak820_persistent_edits_blocked());
    }
}

#[test]
fn beta7_only_confirmed_table_edits_enter_undo_history() {
    use crate::app::{
        AltRepeatPickField, ComboPickField, KeyOverridePickField, RuleMetadataFeature::*,
    };
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    for (feature, getter) in [(AltRepeat, 7), (KeyOverride, 5), (Combo, 3)] {
        for failure in ["preflight", "readback", "none"] {
            let (mut app, recorder) = table_model(&ctx, move |p, reply| {
                if failure == "readback" && p[..4] == [0xfe, 13, getter, 0] {
                    reply[1] ^= 1;
                }
                Ok(())
            });
            let select = |app: &mut EntropyApp, value: u16| {
                match feature {
                    AltRepeat => app.alt_repeat_pick_target = Some(AltRepeatPickField::LastKey),
                    KeyOverride => {
                        app.key_override_pick_target = Some(KeyOverridePickField::Trigger)
                    }
                    Combo => app.combo_pick_target = Some((0, ComboPickField::Trigger(0))),
                }
                app.keycode_picker.result = Some(value.into());
                app.apply_picker_results(&ctx);
            };
            let state = |app: &EntropyApp| match feature {
                AltRepeat => (
                    app.alt_repeat_entries[0].keycode,
                    app.alt_repeat_undo_stack.len(),
                ),
                KeyOverride => (
                    app.key_override_entries[0].trigger.vial_keycode(),
                    app.key_override_undo_stack.len(),
                ),
                Combo => (
                    app.combo_entries[0].keys[0].vial_keycode(),
                    app.combo_undo_stack.len(),
                ),
            };
            assert_eq!(state(&app), (0, 0));
            select(&mut app, 4);
            assert!(
                app.rule_edit_pending(feature),
                "{feature:?} {}",
                app.status_msg
            );
            assert_eq!(state(&app), (4, 0));
            select(&mut app, 5);
            assert_eq!(state(&app), (4, 0));
            if failure == "preflight" {
                app.keycode_picker.tap_dance_entries[7].on_tap = 0x10df.into();
                app.keycode_picker.tap_dance_dirty = true;
            }
            drain_table_writes(&mut app, &ctx);
            assert!(!app.rule_edit_pending(feature));
            if failure == "none" {
                assert_eq!(state(&app), (4, 1));
                select(&mut app, 5);
                assert_eq!(state(&app), (5, 1));
                drain_table_writes(&mut app, &ctx);
                assert_eq!(state(&app), (5, 2));
            } else {
                assert_eq!(state(&app), (0, 0));
            }
            let sent = recorder.requests();
            match feature {
                AltRepeat => app.undo_alt_repeat_edit(),
                KeyOverride => app.undo_key_override_edit(),
                Combo => app.undo_combo_edit(),
            }
            drain_table_writes(&mut app, &ctx);
            if failure == "none" {
                assert_eq!(state(&app), (4, 1));
            } else {
                assert_eq!(state(&app), (0, 0));
                assert_eq!(sent, recorder.requests());
                assert_eq!(sent.is_empty(), failure == "preflight");
            }
        }
    }
}

#[test]
fn beta7_pending_clear_holds_rule_fields_and_rejects_late_picker_results() {
    use crate::app::{
        AltRepeatPickField, ComboPickField, KeyOverridePickField, RuleMetadataFeature::*,
    };
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    for feature in [AltRepeat, KeyOverride, Combo] {
        let (mut app, recorder) = table_model(&ctx, |_, _| Ok(()));
        app.app_settings.guided_settings_enabled = false;
        app.app_settings.ui_scale = 1.0;
        app.supported_qmk_settings = vec![2];
        app.set_rule_metadata(feature, 0, false, "Shortcut".into());
        app.set_rule_metadata(feature, 0, true, "Description".into());
        match feature {
            AltRepeat => {
                app.alt_repeat_entries[0].keycode = 4;
                app.write_alt_repeat_entry(0);
            }
            KeyOverride => {
                app.key_override_entries[0].replacement = 4.into();
                assert!(app.write_key_override(0));
            }
            Combo => {
                app.combo_entries[0].keys[0] = 4.into();
                app.mark_combo_dirty();
            }
        }
        drain_table_writes(&mut app, &ctx);
        match feature {
            AltRepeat => {
                app.clear_alt_repeat_slot(0);
                app.alt_repeat_pick_target = Some(AltRepeatPickField::LastKey);
            }
            KeyOverride => {
                app.clear_key_override_slot(0);
                app.key_override_pick_target = Some(KeyOverridePickField::Trigger);
            }
            Combo => {
                app.clear_combo_slot(0);
                app.combo_pick_target = Some((1, ComboPickField::Output));
            }
        }
        assert!(app.rule_edit_pending(feature));
        for other in [AltRepeat, KeyOverride, Combo] {
            assert_eq!(app.rule_edits_blocked(other), feature == other);
        }
        let sent = recorder.requests();
        app.keycode_picker.result = Some(5.into());
        app.apply_picker_results(&ctx);
        assert!(app.keycode_picker.result.is_none());
        assert!(app.combo_pick_target.is_none());
        assert!(app.alt_repeat_pick_target.is_none());
        assert!(app.key_override_pick_target.is_none());
        assert!(
            app.combo_undo_stack.is_empty()
                && app.alt_repeat_undo_stack.is_empty()
                && app.key_override_undo_stack.is_empty()
        );
        assert_eq!(app.combo_entries[1].output.vial_keycode(), 0);
        assert_eq!(app.alt_repeat_entries[0].keycode, 0);
        assert_eq!(app.key_override_entries[0].trigger.vial_keycode(), 0);

        let mut h = Harness::builder()
            .with_context_setup(crate::install_editor_fonts)
            .with_size(egui::vec2(1_400.0, 1_100.0))
            .build_ui_state(
                move |ui, app: &mut EntropyApp| {
                    let rect = ui.available_rect_before_wrap();
                    match feature {
                        AltRepeat => app.draw_alt_repeat_settings_page(ui, rect),
                        KeyOverride => app.draw_key_override_settings_page(ui, rect),
                        Combo => {
                            app.draw_combo_settings_page(ui, &ui.ctx().clone(), rect);
                        }
                    }
                },
                app,
            );
        h.run();
        let fields = |h: &Harness<'_, EntropyApp>| {
            h.get_all_by_role(egui::accesskit::Role::TextInput)
                .map(|node| node.accesskit_node().is_disabled())
                .collect::<Vec<_>>()
        };
        let blocked = fields(&h);
        assert!(
            blocked.len() >= 2 && blocked.iter().all(|v| *v),
            "{feature:?} {blocked:?}"
        );
        assert_eq!(sent, recorder.requests());
        drain_table_writes(h.state_mut(), &ctx);
        h.run();
        let active = fields(&h);
        assert!(
            active.len() >= 2 && active.iter().all(|v| !*v),
            "{feature:?} {active:?}"
        );
        assert!(!h.state().rule_edit_pending(feature));
        assert_eq!(h.state().rule_metadata_value(feature, 0, false), "");
    }
}

#[test]
fn beta7_clear_and_undo_commit_local_files_colors_and_history_only_after_readback() {
    use crate::app::{load_rule_descriptions, RuleMetadataFeature::*};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    for (feature, getter) in [(AltRepeat, 7), (KeyOverride, 5), (Combo, 3)] {
        for fail_at in ["clear", "undo", "none"] {
            let fail = Arc::new(AtomicBool::new(false));
            let inject = fail.clone();
            let (mut app, recorder) = table_model(&ctx, move |p, reply| {
                if p[..4] == [0xfe, 13, getter, 0] && inject.load(Ordering::Acquire) {
                    reply[1] ^= 1;
                }
                Ok(())
            });
            app.current_device_name = format!("AK820 {feature:?} {fail_at}");
            app.set_rule_metadata(feature, 0, false, "Shortcut".into());
            app.set_rule_metadata(feature, 0, true, "Keep this note".into());
            app.set_rule_metadata(feature, 1, true, "Other slot".into());
            app.combo_colors = vec![0x012345; 8];
            match feature {
                AltRepeat => {
                    app.alt_repeat_entries[0].keycode = 4;
                    app.write_alt_repeat_entry(0);
                }
                KeyOverride => {
                    app.key_override_entries[0].replacement = 4.into();
                    assert!(app.write_key_override(0));
                }
                Combo => {
                    app.combo_entries[0].keys[0] = 4.into();
                    app.mark_combo_dirty();
                }
            }
            drain_table_writes(&mut app, &ctx);
            let check_local = |app: &EntropyApp, cleared: bool| {
                let name = if cleared { "" } else { "Shortcut" };
                let note = if cleared { "" } else { "Keep this note" };
                assert_eq!(app.rule_metadata_value(feature, 0, false), name);
                assert_eq!(app.rule_metadata_value(feature, 0, true), note);
                let device = &app.current_device_name;
                let notes = load_rule_descriptions(feature, device);
                assert_eq!(&notes[..2], [note, "Other slot"]);
                assert!(notes[2..].iter().all(String::is_empty));
                let (names, history) = match feature {
                    AltRepeat => (
                        crate::app::load_alt_repeat_names(device),
                        app.alt_repeat_undo_stack.len(),
                    ),
                    KeyOverride => (
                        crate::app::load_key_override_names(device),
                        app.key_override_undo_stack.len(),
                    ),
                    Combo => (
                        crate::app::load_combo_names(device),
                        app.combo_undo_stack.len(),
                    ),
                };
                assert_eq!(names[0], name);
                assert_eq!(history, usize::from(cleared));
                assert_eq!(
                    app.combo_colors[0],
                    if feature == Combo && cleared {
                        0
                    } else {
                        0x012345
                    }
                );
            };
            fail.store(fail_at == "clear", Ordering::Release);
            match feature {
                AltRepeat => app.clear_alt_repeat_slot(0),
                KeyOverride => app.clear_key_override_slot(0),
                Combo => app.clear_combo_slot(0),
            }
            assert!(app.rule_edit_pending(feature));
            check_local(&app, false);
            drain_table_writes(&mut app, &ctx);
            assert!(!app.rule_edit_pending(feature));
            check_local(&app, fail_at != "clear");
            if fail_at != "clear" {
                fail.store(fail_at == "undo", Ordering::Release);
                match feature {
                    AltRepeat => app.undo_alt_repeat_edit(),
                    KeyOverride => app.undo_key_override_edit(),
                    Combo => app.undo_combo_edit(),
                }
                assert!(app.rule_edit_pending(feature));
                check_local(&app, true);
                drain_table_writes(&mut app, &ctx);
                assert!(!app.rule_edit_pending(feature));
                check_local(&app, fail_at == "undo");
            }
            let value = match feature {
                AltRepeat => app.alt_repeat_entries[0].keycode,
                KeyOverride => app.key_override_entries[0].replacement.vial_keycode(),
                Combo => app.combo_entries[0].keys[0].vial_keycode(),
            };
            assert_eq!(value, if fail_at == "undo" { 0 } else { 4 });
            assert_eq!(app.ak820_persistent_edits_blocked(), fail_at != "none");
            let sent = recorder.requests();
            app.start_ak820_table_write(&ctx);
            assert_eq!(sent, recorder.requests());
        }
    }
}

#[test]
fn beta7_combo_interval_history_tracks_verified_writes_and_leaves_other_settings_alone() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    let finish = |app: &mut EntropyApp| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.hid_write_task_active() {
            assert!(std::time::Instant::now() < deadline);
            app.poll_settings_write(&ctx);
            app.continue_pending_settings_writes(&ctx);
            std::thread::yield_now();
        }
    };
    for fault in ["set", "undo", "changed-owner", "none"] {
        let fail = Arc::new(AtomicBool::new(fault == "set"));
        let inject = fail.clone();
        let (mut app, recorder) = table_model(&ctx, move |p, reply| {
            if p[..3] == [0xfe, 10, 2] && inject.load(Ordering::Acquire) {
                reply[0] ^= 1;
            }
            Ok(())
        });
        app.supported_qmk_settings = vec![2];
        assert_eq!(app.combo_term, Some(40));
        app.debounce_key_behavior(&ctx, 2, 40, 90);
        assert!(app.set_combo_interval(73));
        assert!(!app.qmk_settings_write_pending());
        assert!(app.combo_undo_stack.is_empty());
        assert_eq!(app.combo_term, Some(40));
        finish(&mut app);
        if fault == "set" {
            assert!(app.combo_undo_stack.is_empty());
            assert!(app.ak820_persistent_edits_blocked());
            continue;
        }
        assert_eq!(app.combo_term, Some(73));
        assert_eq!(app.combo_undo_stack.len(), 1);
        fail.store(fault == "undo", Ordering::Release);
        app.undo_combo_edit();
        assert_eq!(app.combo_undo_stack.len(), 1);
        if fault == "changed-owner" {
            let mut other = app.device_manager.devices()[0].clone();
            other.instance_token.push('x');
            app.device_manager.replace_devices(vec![other]);
        }
        finish(&mut app);
        assert_eq!(app.combo_undo_stack.len(), usize::from(fault != "none"));
        assert_eq!(app.ak820_persistent_edits_blocked(), fault != "none");
        let setters = || {
            recorder
                .requests()
                .iter()
                .filter(|p| p[..3] == [0xfe, 11, 2])
                .count()
        };
        assert_eq!(setters(), 2);
        if fault == "none" {
            assert_eq!(app.combo_term, Some(40));
            app.push_combo_undo();
            app.combo_entries[0].keys[0] = 4.into();
            app.mark_combo_dirty();
            drain_table_writes(&mut app, &ctx);
            app.queue_ak820_setting_write(2, 40, 65);
            finish(&mut app);
            assert_eq!(app.combo_term, Some(65));
            app.undo_combo_edit();
            drain_table_writes(&mut app, &ctx);
            assert_eq!(app.combo_entries[0].keys[0].vial_keycode(), 0);
            assert_eq!(app.combo_term, Some(65));
            assert_eq!(setters(), 3);
            assert!(app.combo_undo_stack.is_empty());

            // Key behavior owns a newer interval. Its pending value must survive
            // an Undo click, and its acknowledgment retires only interval steps.
            app.push_combo_undo();
            assert!(app.set_combo_interval(73));
            finish(&mut app);
            assert_eq!(app.combo_undo_stack.len(), 2);
            app.debounce_key_behavior(&ctx, 2, 73, 90);
            app.undo_combo_edit();
            assert_eq!(app.combo_undo_stack.len(), 2);
            assert!(app.qmk_settings_write_pending());
            app.flush_pending_qmk_setting_writes();
            finish(&mut app);
            assert_eq!(app.combo_term, Some(90));
            assert_eq!(app.combo_undo_stack.len(), 1);
            app.undo_combo_edit();
            drain_table_writes(&mut app, &ctx);
            assert!(app.combo_undo_stack.is_empty());
            assert_eq!(setters(), 5);
            assert_eq!(app.combo_term, Some(90));
        }
    }
}

#[test]
fn beta7_invalid_late_row_or_unbound_keyboard_cannot_start_a_table_write() {
    let _scope = ScopedTempConfig::new();
    let ctx = egui::Context::default();
    for unbound in [true, false] {
        let (mut app, recorder) = table_model(&ctx, |_, _| Ok(()));
        let before = app.alt_repeat_entries.clone();
        app.alt_repeat_entries[0].keycode = 5;
        app.write_alt_repeat_entry(0);
        if unbound {
            let mut other = app.device_manager.devices()[0].clone();
            other.instance_token.push('x');
            app.device_manager.replace_devices(vec![other]);
        } else {
            app.keycode_picker.tap_dance_entries[7].on_tap = 0x10df.into();
            app.keycode_picker.tap_dance_dirty = true;
        }
        app.start_ak820_table_write(&ctx);
        assert!(recorder.requests().is_empty());
        assert_eq!(app.alt_repeat_entries, before);
        assert!(!app.ak820_tables_pending() && !app.vial_hid_task_active());
    }
}
