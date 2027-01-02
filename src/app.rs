use crate::device::{Device, DeviceIdentity, DeviceManager};
use crate::firmware::FirmwareProtocol;
#[path = "ui/ak820_backup_inspection.rs"]
mod ak820_backup_inspection;
#[path = "ui/ak820_breadcrumbs.rs"]
mod ak820_breadcrumbs;
#[path = "ak820_profile.rs"]
pub(crate) mod ak820_profile;
#[path = "ui/ak820_help.rs"]
mod ak820_help_ui;
#[path = "ui/ak820_key_tester.rs"]
mod ak820_key_tester;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use ak820_key_tester::run_key_tester;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_report.rs"]
mod ak820_report_ui;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_install.rs"]
mod ak820_install;
#[cfg(all(feature = "mcp", not(target_arch = "wasm32")))]
#[path = "ui/ak820_shared.rs"]
pub(crate) mod ak820_shared;
#[path = "ui/ak820_offline_extensions.rs"]
pub(crate) mod ak820_offline_extensions;
#[path = "ui/ak820_offline_files.rs"]
mod ak820_offline_files;
#[cfg(test)]
#[path = "ui/ak820_offline_project_tests.rs"]
mod ak820_offline_project_tests;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_os_indicator.rs"]
mod ak820_os_indicator;
#[path = "ui/ak820_restore_request.rs"]
pub(crate) mod ak820_restore_request;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_rgb_inputs.rs"]
mod ak820_rgb_inputs;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_rgb_palette.rs"]
mod ak820_rgb_palette;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_rgb_runtime.rs"]
mod ak820_rgb_runtime;

use crate::keyboard::{KeyboardLayout, LayoutOption, PhysicalEncoder, PhysicalKey};
use crate::keycode::{
    KeyLegendLayout, KeyOutputLayout, key_label_font_sizes, keycode_label_with_names_and_layout,
    keycode_tooltip,
};
use crate::keycode_picker::{DeferredPickerDataState, KeycodePicker, KeycodeTab};
use egui::{Color32, FontId, RichText, Sense, Stroke, Vec2};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;

#[path = "app_theme.rs"]
mod app_theme;
use app_theme::*;

#[path = "typing_trainer_words.rs"]
mod typing_trainer_words;

#[path = "typing_trainer_symbols.rs"]
mod typing_trainer_symbols;

#[cfg(not(target_arch = "wasm32"))]
#[path = "pictograms.rs"]
mod pictograms;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use pictograms::*;

#[path = "app_state.rs"]
mod app_state;
#[cfg(not(target_arch = "wasm32"))]
#[path = "pictogram_origin.rs"]
mod pictogram_origin;
pub use app_state::*;
#[cfg(test)]
use pictogram_origin::LEGACY_NAME_LOOKUPS;
#[cfg(not(target_arch = "wasm32"))]
use pictogram_origin::is_known_migrated_stock_pictogram;

#[path = "action_admission.rs"]
pub(crate) mod action_admission;
#[path = "app_init.rs"]
mod app_init;
#[cfg(feature = "mcp")]
#[path = "ui/ak820_annotations_api.rs"]
pub(crate) mod ak820_annotations_api;
#[cfg(feature = "mcp")]
#[path = "ui/ak820_preferences_api.rs"]
pub(crate) mod ak820_preferences_api;
#[cfg(feature = "mcp")]
pub(crate) fn with_mcp_settings_guard<T>(operation: impl FnOnce() -> Result<T,String>) -> Result<T,String> {
    let _guard = crate::desktop_lock().map_err(|_| "Cannot access desktop settings lock")?
        .ok_or("Close the configurator before changing its preferences")?;
    operation()
}
#[cfg(any(test, feature = "mcp"))]
pub(crate) use app_init::ak820_local_project_template;
pub(crate) use app_init::StartupSettings;
#[path = "startup_device.rs"]
mod startup_device;
use startup_device::*;

#[cfg(not(target_arch = "wasm32"))]
#[path = "runtime_smoke_app.rs"]
mod runtime_smoke_app;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use runtime_smoke_app::{smoke_result, RuntimeSmokeApp};

#[path = "app_storage.rs"]
mod app_storage;
#[cfg(feature = "mcp")]
pub(crate) use app_storage::ak820_configured_backup_folder;
use app_storage::*;
pub(crate) use app_storage::{
    ak820_default_backup_folder, ensure_ak820_backup_folder, read_release_observation,
};

#[cfg(test)]
pub(crate) fn test_config_base_dir() -> std::path::PathBuf {
    storage_config_dir().expect("isolated test config root")
}
#[cfg(test)]
pub(crate) use app_storage::test_config_root;
#[path = "app_update.rs"]
pub(crate) mod app_update;
use app_update::*;
pub(crate) use app_update::format_firmware_version;
#[path = "app_repaint.rs"]
mod app_repaint;
#[cfg(not(target_arch = "wasm32"))]
#[path = "update_notifications.rs"]
mod update_notifications;
#[cfg(not(target_arch = "wasm32"))]
use app_repaint::*;
#[cfg(target_os = "macos")]
pub(crate) use update_notifications::prepare_macos_update_notifications;
#[cfg(not(target_arch = "wasm32"))]
#[path = "application_layout_portable.rs"]
mod application_layout_portable;
#[path = "entlayout.rs"]
mod entlayout;
// Retain the upstream regression suite without shipping its .entlayout
// command, Unix listener or out-of-band HID export jobs on AK820.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "headless_export.rs"]
mod headless_export;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use ak820_os_indicator::{background_helper_enabled, run_background_helper, HelperExit};
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_portable_preferences.rs"]
mod ak820_portable_preferences;
#[path = "entsettings.rs"]
mod entsettings;

#[path = "ui/settings_units.rs"]
mod settings_units;
use settings_units::*;
#[path = "ui/settings_viewport.rs"]
mod settings_viewport;
pub(crate) use settings_viewport::*;
#[path = "ui/onboarding_tour_state.rs"]
mod onboarding_tour_state;
use onboarding_tour_state::*;
#[path = "ui/about_device.rs"]
mod about_device_ui;
#[path = "ui/alt_repeat_settings.rs"]
mod alt_repeat_settings_ui;
#[path = "ui/app_lifecycle.rs"]
mod app_lifecycle;
#[path = "ui/app_settings.rs"]
mod app_settings_ui;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/app_updates.rs"]
pub(crate) mod app_updates;
#[path = "ui/application_layout_runtime.rs"]
mod application_layout_runtime;
#[path = "ui/application_layouts_settings.rs"]
mod application_layouts_settings_ui;
#[path = "ui/auto_shift_settings.rs"]
mod auto_shift_settings_ui;
#[cfg(any(target_os = "windows", test))]
#[path = "ui/background_startup.rs"]
mod background_startup;
#[path = "ui/bluetooth_settings.rs"]
mod bluetooth_settings_ui;
#[path = "ui/combo_write.rs"]
mod combo_write;
#[cfg(not(target_arch = "wasm32"))]
use combo_write::ComboWriteTask;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_connection.rs"]
mod ak820_connection;
#[cfg(feature = "mcp")]
pub(crate) use ak820_connection::snapshot as ak820_snapshot;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_status.rs"]
mod ak820_status;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_dynamic_write.rs"]
mod ak820_dynamic_write;
#[path = "ui/combo_settings.rs"]
mod combo_settings_ui;
#[path = "ui/device_connect_apply.rs"]
mod device_connect_apply;
#[path = "ui/device_connect_task.rs"]
mod device_connect_task;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use device_connect_task::current_qmk_settings;
#[path = "ui/device_connection.rs"]
mod device_connection;
#[path = "ui/device_deferred_load.rs"]
mod device_deferred_load;
#[path = "ui/device_scan.rs"]
mod device_scan;
#[path = "ui/device_settings_helpers.rs"]
mod device_settings_helpers;
#[path = "ui/display_preview.rs"]
mod display_preview;
#[path = "ui/display_settings.rs"]
mod display_settings_ui;
#[path = "ui/encoder_visibility_settings.rs"]
mod encoder_visibility_settings_ui;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/file_browser.rs"]
mod file_browser;
#[path = "ui/file_dialog.rs"]
mod file_dialog;
#[cfg(test)]
#[path = "ui/grave_escape_settings.rs"]
mod grave_escape_settings_ui;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/ak820_assignment_history.rs"]
mod ak820_assignment_history;
#[cfg(not(target_arch = "wasm32"))]
use ak820_assignment_history::{AssignmentChange, AssignmentStep};
#[path = "ui/key_assignment.rs"]
mod key_assignment;
#[path = "ui/layer_operations.rs"]
mod layer_operations;
#[path = "ui/rynk_connect.rs"]
mod rynk_connect;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use rynk_connect::read_rynk_host_mode;
#[cfg(not(target_arch = "wasm32"))]
#[path = "standby_background.rs"]
mod standby_background;
use layer_operations::{LayerClipboard, LayerSnapshot};
#[cfg(not(target_arch = "wasm32"))]
use layer_operations::{LayerWriteTask, PendingLayerWrite};
#[path = "ui/key_override_settings.rs"]
mod key_override_settings_ui;
#[path = "ui/layer_led_settings.rs"]
mod layer_led_settings_ui;
#[path = "ui/layout_indicator.rs"]
mod layout_indicator;
#[path = "ui/layout_indicator_preview.rs"]
mod layout_indicator_preview;
#[path = "ui/layout_indicator_window.rs"]
mod layout_indicator_window;
use layout_indicator_window::StickyLayoutViewportEventQueue;
#[path = "ui/layout_options_settings.rs"]
mod layout_options_settings_ui;
#[path = "ui/layout_shared.rs"]
pub(crate) mod layout_shared;
use layout_shared::*;
#[path = "ui/top_menu_icon_catalog.rs"]
mod top_menu_icon_catalog;
use top_menu_icon_catalog::*;
#[path = "ui/top_dropdown.rs"]
mod top_dropdown;
use top_dropdown::*;
#[path = "ui/layout_advanced_dropdown.rs"]
mod layout_advanced_dropdown;
#[path = "ui/layout_chrome.rs"]
mod layout_chrome;
#[path = "ui/layout_device_dropdown.rs"]
mod layout_device_dropdown;
#[path = "ui/layout_dropdowns.rs"]
mod layout_dropdowns;
#[path = "ui/layout_element_visibility.rs"]
mod layout_element_visibility;
#[path = "ui/layout_hints.rs"]
mod layout_hints;
#[path = "ui/layout_image_export.rs"]
mod layout_image_export;
#[path = "ui/layout_keyboard.rs"]
mod layout_keyboard;
#[path = "ui/layout_layer_switcher.rs"]
mod layout_layer_switcher;
#[path = "ui/layout_settings_dropdown.rs"]
mod layout_settings_dropdown;
#[path = "ui/layout_top_tabs.rs"]
mod layout_top_tabs;
#[path = "ui/layout_view.rs"]
mod layout_view;
#[path = "ui/live_features_settings.rs"]
mod live_features_settings_ui;
#[path = "ui/macro_tap_dance_settings.rs"]
mod macro_tap_dance_settings_ui;
#[path = "ui/magic_settings.rs"]
mod magic_settings_ui;
#[path = "ui/matrix_tester.rs"]
mod matrix_tester;
#[path = "ui/module_settings.rs"]
mod module_settings_ui;
#[path = "ui/qube_display_contract.rs"]
mod qube_display_contract;
#[path = "ui/mouse_keys_settings.rs"]
mod mouse_keys_settings_ui;
#[path = "ui/onboarding_tour.rs"]
mod onboarding_tour;
#[cfg(feature = "mcp")]
pub(crate) use onboarding_tour::ak820_tour_steps;

impl EntropyApp {
    fn uses_ak820_interface(&self) -> bool {
        cfg!(not(target_arch = "wasm32"))
            && (self.ak820_demo
                || self.keycode_picker.ak820_profile
                || self.selected_device
                    .and_then(|i| self.device_manager.devices().get(i))
                    .is_none_or(|dev| dev.is_ak820()))
    }
}
#[path = "ui/feature_editor_guide.rs"]
mod feature_editor_guide;
use feature_editor_guide::FeatureEditorGuideStep;
#[path = "ui/feature_tutorial.rs"]
mod feature_tutorial;
#[path = "ui/qmk_settings_write_queue.rs"]
mod qmk_settings_write_queue;
use qmk_settings_write_queue::QmkSettingsWriteQueue;
#[path = "ui/portable_settings.rs"]
mod portable_settings;
#[path = "ui/rgb_settings.rs"]
mod rgb_settings_ui;
#[path = "ui/settings_shell.rs"]
mod settings_shell;
#[path = "ui/settings_write_queue.rs"]
mod settings_write_queue;
use settings_write_queue::SettingsWriteQueueState;
#[cfg(not(target_arch = "wasm32"))]
use settings_write_queue::SettingsWriteTask;
#[path = "ui/tap_hold_settings.rs"]
mod tap_hold_settings_ui;
#[path = "ui/text_expander_editor.rs"]
mod text_expander_editor;
#[path = "ui/text_expander_emoji.rs"]
pub(crate) mod text_expander_emoji;
#[path = "ui/text_expander_runtime.rs"]
mod text_expander_runtime;
#[path = "ui/text_expander_settings.rs"]
mod text_expander_settings_ui;
#[path = "ui/universal_symbols_setup.rs"]
mod text_expander_setup;
#[cfg(target_os = "linux")]
use text_expander_setup::LinuxSetupTask;
#[path = "ui/touchpad_settings.rs"]
mod touchpad_settings_ui;
#[path = "ui/typing_trainer.rs"]
mod typing_trainer_ui;
#[path = "ui/ui_scale.rs"]
mod ui_scale;
#[cfg(not(target_arch = "wasm32"))]
#[path = "ui/sm62_fps.rs"]
mod sm62_fps;
#[path = "ui/vial_hid_task.rs"]
mod vial_hid_task;
#[cfg(not(target_arch = "wasm32"))]
use vial_hid_task::VialHidTask;
#[path = "vial/unlock.rs"]
mod vial_unlock;
#[path = "ui/window_lifecycle.rs"]
mod window_lifecycle;

/// egui checks in debug builds that the texture changes of every pass reach a
/// painter. Tests that run passes on a bare `egui::Context` have no painter.
#[cfg(test)]
pub(crate) fn discard_texture_deltas(mut output: egui::FullOutput) -> egui::FullOutput {
    output.textures_delta.clear();
    output
}
