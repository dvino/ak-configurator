//! Offline application-state tests; no discovery or device access.
use super::*;
use crate::app::ak820_profile::ProfileId;

fn app() -> (EntropyApp, egui::Context) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    (EntropyApp::new_ak820_demo(&cc), ctx)
}

fn exported(app: &EntropyApp) -> Vec<u8> {
    crate::ak820_offline_project::export_project(&app.snapshot_current_ak820_project().unwrap())
        .unwrap()
}

#[test]
fn current_project_roundtrip_and_undo_preserve_edits_without_device() {
    let (mut source, ctx) = app();
    assert_eq!(source.ak820_demo_profile, Some(ProfileId::Main));
    assert!(source.assign_key_binding(&ctx, 0, 0, 4u16.into()));
    assert!(source.rename_ak820_offline_layer(0, "Edited"));
    source.layout.as_mut().unwrap().encoder_layers[0][0] = 5;
    source.rgb_settings.brightness = 42;
    assert!(source.keycode_picker.supports_tap_dance);
    assert!(source.keycode_picker.ak820_key_overrides_supported);
    source.keycode_picker.tap_dance_entries[6].on_tap = 16u16.into();
    source.keycode_picker.tap_dance_entries[6].tapping_term = 189;
    source.keycode_picker.tap_dance_names[6] = "Dance".into();
    source.key_override_entries[7] = KeyOverrideEntry {
        trigger: 4u16.into(),
        replacement: 5u16.into(),
        layers: 63,
        options: KeyOverrideOptionsState::from_bits(0x81),
        ..Default::default()
    };
    source.key_override_descriptions[7] = "Example".into();
    source.combo_descriptions[4] = "Two keys".into();
    source.combo_entries[4].keys = [4u16, 5, 0, 0].map(Into::into);
    source.combo_entries[4].output = 0xa8u16.into();
    let saved = exported(&source);
    let document: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(document["version"], 4);
    assert_eq!(document["targetRelease"], crate::ak820_current::RELEASE);

    let (mut target, _) = app();
    assert!(target.rename_ak820_offline_layer(0, "Before"));
    let before = exported(&target);
    target.import_ak820_project_bytes(&saved).unwrap();
    assert_eq!(exported(&target), saved);
    assert_eq!(target.keycode_picker.tap_dance_entries[6].tapping_term, 189);
    assert_eq!(target.key_override_entries[7].replacement.vial_keycode(), 5);
    assert_eq!(target.combo_entries[4].output.vial_keycode(), 0xa8);
    assert_eq!(target.key_override_descriptions[7], "Example");
    assert_eq!(target.combo_descriptions[4], "Two keys");
    assert!(target.undo_ak820_project_import());
    assert_eq!(exported(&target), before);
    assert!(!target.undo_ak820_project_import());
    assert!(target.hid_device.is_none());
    assert!(target.shared_hid_output.is_none());
}

#[test]
fn invalid_or_foreign_project_never_changes_state() {
    let (mut target, _) = app();
    let before = exported(&target);
    let mut document: serde_json::Value = serde_json::from_slice(&before).unwrap();
    document["profileId"] = "game".into();
    assert!(target
        .import_ak820_project_bytes(&serde_json::to_vec(&document).unwrap())
        .is_err());
    document["profileId"] = "main".into();
    document["version"] = 2.into();
    assert!(target
        .import_ak820_project_bytes(&serde_json::to_vec(&document).unwrap())
        .is_err());
    assert!(target.import_ak820_project_bytes(b"not json").is_err());
    assert_eq!(exported(&target), before);
    assert!(!target.undo_ak820_project_import());
    assert!(target.hid_device.is_none());
}

#[test]
fn export_cannot_silently_truncate_or_translate_non_ak820_triggers() {
    use crate::ak820_offline_project::export_project;
    let (source, _) = app();
    let mut project = source.snapshot_current_ak820_project().unwrap();
    let combo = ComboEntry::from_vial([4, 5, 0, 0], 6, None);
    project.combo_entries[0] = combo.clone();
    assert!(export_project(&project).is_ok());
    project.combo_entries[0].extra_keys.push(7u16.into());
    assert!(export_project(&project).is_err());
    project.combo_entries[0] = combo;
    project.combo_entries[0].keys[2] = 7u16.into();
    project.combo_entries[0].keys[3] = 8u16.into();
    assert!(export_project(&project).is_ok());
    project.combo_entries[0].keys[3] = 7u16.into();
    assert!(export_project(&project).is_err());
    project.combo_entries[0].keys[3] = 8u16.into();
    project.combo_entries[0].keys[2] =
        crate::universal_symbols::binding(crate::universal_symbols::USER_SYMBOL_START);
    assert!(export_project(&project).is_err());
}
