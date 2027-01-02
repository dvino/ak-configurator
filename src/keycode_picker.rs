/// Keycode picker modal for Vial/QMK keycodes.
use crate::app::MacroExtKeycodesDisabledReason;
use crate::keycode::{
    gui_label, gui_mod_name, is_extended_function_key, key_label_font_sizes,
    keycode_label_with_names_and_layout, keycode_tooltip,
    KeyLegendLayout, KeycodeCategory, KEYCODES,
};
use crate::popup_state::{PopupKey, PopupState};
use egui::{Color32, Key, RichText, Vec2};
#[cfg(test)]
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use crate::app::ak820_profile::KeycodeSource as Ak820KeycodeSource;

#[path = "keycode_picker_keyboard.rs"]
mod keycode_picker_keyboard;
pub use keycode_picker_keyboard::egui_key_to_qmk;
#[path = "keycode_picker_model.rs"]
mod keycode_picker_model;
pub use keycode_picker_model::{BasicPickerLayout, KeycodeTab};
#[path = "keycode_picker_catalog.rs"]
mod keycode_picker_catalog;
use keycode_picker_catalog::*;
#[path = "keycode_picker_support.rs"]
mod keycode_picker_support;
pub(crate) use keycode_picker_support::BindingTarget;
#[path = "keycode_picker_context.rs"]
mod keycode_picker_context;
#[path = "keycode_picker_search.rs"]
mod keycode_picker_search;
use keycode_picker_search::*;
#[path = "keycode_picker_rows.rs"]
mod keycode_picker_rows;
use keycode_picker_rows::*;
#[path = "keycode_picker_backdrop.rs"]
mod keycode_picker_backdrop;
#[path = "keycode_picker_ui.rs"]
mod keycode_picker_ui;
pub(crate) use keycode_picker_ui::PickerKeyboard;
use keycode_picker_ui::*;
#[path = "keycode_picker_popups.rs"]
mod keycode_picker_popups;
use keycode_picker_popups::*;
#[path = "keycode_picker_advanced.rs"]
mod keycode_picker_advanced;
#[path = "keycode_picker_basic.rs"]
mod keycode_picker_basic;
use keycode_picker_basic::*;
#[path = "keycode_picker_lighting_quantum.rs"]
mod keycode_picker_lighting_quantum;
#[path = "keycode_picker_macro.rs"]
mod keycode_picker_macro;
pub(crate) use keycode_picker_macro::{
    decode_macro_actions, decode_macro_actions_for_image, macro_storage_used,
};
use keycode_picker_macro::{MacroClipboard, MacroUndoEntry};
#[path = "keycode_picker_special.rs"]
mod keycode_picker_special;
#[path = "keycode_picker_tabs.rs"]
mod keycode_picker_tabs;
use keycode_picker_tabs::*;
#[path = "keycode_picker_tap_dance.rs"]
mod keycode_picker_tap_dance;
#[path = "keycode_picker_tap_dance_picker.rs"]
mod keycode_picker_tap_dance_picker;

fn plain_modifier_tooltip(mod_name: &str) -> String {
    format!(
        "Use {mod_name} by itself as a held modifier\nLeft click assigns Left {mod_name}\nRight click assigns Right {mod_name}"
    )
}

fn mod_combo_tooltip(mod_name: &str, has_right_side: bool) -> String {
    if has_right_side {
        format!(
            "Hold {mod_name} together with another key\nLeft click starts a Left {mod_name}+key binding\nRight click starts a Right {mod_name}+key binding\nThen choose the key part"
        )
    } else {
        format!("Hold {mod_name} together with another key\nClick to choose the key part")
    }
}

fn mod_tap_tooltip(mod_name: &str, has_right_side: bool) -> String {
    if has_right_side {
        format!(
            "Dual-role key: hold for {mod_name}, tap for another key\nLeft click uses Left {mod_name}\nRight click uses Right {mod_name}\nThen choose the tap key"
        )
    } else {
        format!(
            "Dual-role key: hold for {mod_name}, tap for another key\nClick to choose the tap key"
        )
    }
}

fn one_shot_modifier_tooltip(mod_name: &str, has_right_side: bool) -> String {
    if has_right_side {
        format!(
            "Applies {mod_name} to the next keypress only\nHold to use {mod_name} as a normal modifier\nLeft click assigns One-Shot Left {mod_name}\nRight click assigns One-Shot Right {mod_name}"
        )
    } else {
        format!(
            "Applies {mod_name} to the next keypress only\nHold to use {mod_name} as a normal modifier"
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TapDanceEntry {
    pub on_tap: crate::keyboard::KeyBinding,
    pub on_hold: crate::keyboard::KeyBinding,
    pub on_double_tap: crate::keyboard::KeyBinding,
    pub on_tap_hold: crate::keyboard::KeyBinding,
    pub tapping_term: u16,
}

struct TapDanceCommit {
    slot: usize,
    previous: TapDanceEntry,
    name: String,
    undo_position: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferredPickerDataState {
    Ready,
    Loading,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MacroAction {
    Text(String),
    Tap(u16),   // QMK/Vial keycode
    Down(u16),  // key press
    Up(u16),    // key release
    Delay(u16), // milliseconds
    Raw(Vec<u8>),
}

/// A Vial delay uses two base-255 digits. Each digit is offset by one on the wire.
pub(crate) const VIAL_MACRO_DELAY_MAX: u16 = 255 * 255 - 1;
pub(crate) const MACRO_NAME_CHAR_LIMIT: usize = 7;
pub(crate) const MACRO_DESCRIPTION_CHAR_LIMIT: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MacroKeyPickKind {
    Tap,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdvancedSlotKind {
    Macro,
    TapDance,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum PickerValuePolicy {
    #[default]
    Any,
    KeyOverrideTrigger,
    Ak820KeyOverrideReplacement,
    Ak820ComboTrigger,
    Ak820ComboOutput,
}
#[path = "keycode_picker_session.rs"]
mod keycode_picker_session;
pub(crate) use keycode_picker_session::{PickerDestination, PickerGrammar, PickerPhase, PickerSession, TapDanceField};
#[cfg(test)]
#[path = "keycode_picker_session_tests.rs"]
mod keycode_picker_session_tests;
#[cfg(test)]
#[path = "keycode_picker_catalog_tests.rs"]
mod keycode_picker_catalog_tests;
#[path = "keycode_picker_constructors.rs"]
mod keycode_picker_constructors;

pub struct KeycodePicker {
    pub(crate) session: Option<PickerSession>,
    /// Firmware identity established by the current connection's protocol reply,
    /// not by the Vial transport or the keyboard's display name.
    pub(crate) action_firmware: crate::action_support::FirmwareFamily,
    pub(crate) action_evidence: crate::firmware_action_evidence::FirmwareActionEvidence,
    pub(crate) lighting_backend: crate::action_support::LightingBackend,
    pub selected_tab: KeycodeTab,
    pub basic_layout: BasicPickerLayout,
    /// Search field state and cached results (keycode_picker_search.rs).
    search: PickerSearch,
    /// Rows of every tab, rebuilt when the picker state changes
    /// (keycode_picker_rows.rs).
    row_cache: RowCache,
    pub result: Option<crate::keyboard::KeyBinding>,
    pub custom_keycodes: Vec<(String, String, String, u16)>,
    pub supports_rgb: bool,
    /// AK820 action policy, independent of the shared Vial protocol version.
    value_policy: PickerValuePolicy,
    advanced_macro_layer: Option<u8>,
    pub(crate) ak820_profile: bool,
    pub(crate) ak820_combo_caps_word: bool,
    pub(crate) ak820_key_overrides_supported: bool,
    /// A copy of the exact verified image handle. Look up only the candidate keycode.
    pub(crate) ak820_image: Option<crate::ak820::ImageContract>,
    #[cfg(test)]
    pub(crate) ak820_keycodes: Option<BTreeMap<Ak820KeycodeSource, BTreeSet<u16>>>,
    pub(crate) ak820_source: Ak820KeycodeSource,
    pub(crate) ak820_contract_revision: u64,
    /// Optional features; only an exact image contract may enable them.
    pub supports_compact_leader: bool,
    pub supports_compact_dynamic_macros: bool,
    pub supports_macro: bool,
    pub supports_tap_dance: bool,
    pub supports_mouse_keys: bool,
    pub supports_combo: bool,
    pub supports_auto_shift: bool,
    pub supports_caps_word: bool,
    pub supports_repeat_key: bool,
    pub supports_alt_repeat_key: bool,
    pub supports_layer_lock: bool,
    pub supports_persistent_default_layer: bool,
    pub supports_macro_ext_keycodes: bool,
    pub supports_universal_macros: bool,
    pub supports_rmk_native_key_actions: bool,
    pub supports_universal_numero: bool,
    pub supports_universal_symbols: bool,
    pub supports_universal_russian_letters: bool,
    pub(crate) supports_extended_russian_letters: bool,
    pub supports_rmk_native_combo_output: bool,
    pub supports_rmk_native_tap_dance_actions: bool,
    /// QMK Magic actions the connected target accepts. The bit index is the
    /// keycode minus 0x7000; QMK targets use all 35 bits.
    pub magic_keycodes: u64,
    /// The connected board speaks Rynk: tap dance fields take the native v1
    /// actions the picker builds as their Rynk upgrade.
    pub rynk_board: bool,
    pub macro_ext_keycodes_disabled_reason: Option<MacroExtKeycodesDisabledReason>,
    pub layer_names: Vec<String>,
    pub layer_count: usize,
    pub layer_has_content: Vec<bool>,
    /// Open macro editor for this macro number (0..15), None = closed
    pub macro_count: usize,
    pub tap_dance_entries: Vec<TapDanceEntry>,
    pub tap_dance_names: Vec<String>,
    pub(crate) tap_dance_descriptions: Vec<String>,
    pub(crate) tap_dance_metadata_dirty: bool,
    pub tap_dance_undo_stack: Vec<(usize, TapDanceEntry, String)>,
    defer_tap_dance: bool,
    pending_tap_dance: Option<TapDanceCommit>,
    pub tap_dance_editor_open: Option<u8>,
    pub tap_dance_dirty: bool,
    pub tap_dance_synced_entries: Vec<TapDanceEntry>,
    pub macro_inline_selected: Option<u8>,
    /// Macro editor bytecode buffers (one per macro)
    pub macro_texts: Vec<Vec<u8>>,
    /// User-visible names for macros (optional)
    pub macro_names: Vec<String>,
    /// User-visible descriptions for macros (optional, local metadata)
    pub macro_descriptions: Vec<String>,
    /// Local macro names or descriptions changed and need persistence
    pub macro_metadata_dirty: bool,
    /// Macro actions for editor UI
    pub macro_actions: Vec<Vec<MacroAction>>,
    // One-shot presentation intent handed back to the editor after a pick.
    macro_append_reveal: Option<(usize, usize)>,
    /// Flag: macro texts changed, need to write to device
    pub macros_dirty: bool,
    /// Revision of the macro snapshot currently represented by `macro_texts`.
    pub macro_edit_revision: u64,
    /// Last revision attempted by the HID worker. A failed revision is not
    /// retried until another edit creates a new snapshot.
    pub macro_attempted_revision: Option<u64>,
    /// Action edits preserve metadata; Paste and Clear restore the whole slot.
    macro_undo_stack: Vec<MacroUndoEntry>,
    /// In-app clipboard survives keyboard changes, unlike slot-local Undo.
    macro_clipboard: Option<MacroClipboard>,
    /// Typographic characters replaced with ASCII while editing Text steps of
    /// this macro: (macro_idx, count). Shown so the rewrite is never silent.
    macro_text_ascii_replaced: Option<(usize, usize)>,
    /// Transient Text-step editor; content remains in the normal macro snapshot.
    macro_text_editor: Option<keycode_picker_macro::MacroTextEditor>,
    popup_state: PopupState,
    pub language: crate::i18n::Language,
    pub key_legend_layout: KeyLegendLayout,
    pub show_shifted_number_symbols: bool,
    pub deferred_retry_tab: Option<KeycodeTab>,
}

fn tr_picker(language: crate::i18n::Language, key: &'static str) -> &'static str {
    crate::i18n::tr_catalog(language, key)
}

#[cfg(test)]
pub(crate) fn activate_physical_capture(picker: &mut KeycodePicker) -> egui::Context {
    use egui_kittest::{kittest::Queryable, Harness};
    let label = tr_picker(picker.language, "key_picker.physical_pick");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400., 1000.))
        .with_context_setup(setup_picker_test_fonts)
        .build_ui_state(
            |ui, picker: &mut KeycodePicker| {
                picker.show(ui.ctx(), DeferredPickerDataState::Ready, DeferredPickerDataState::Ready);
            },
            std::mem::take(picker),
        );
    h.run_steps(3);
    h.get_by_role_and_label(egui::accesskit::Role::Button, label).click();
    h.run_steps(3);
    let ctx = h.ctx.clone();
    *picker = h.into_state();
    assert!(picker.search.physical_capture);
    ctx
}

// Native startup installs these UI fonts in main.rs; isolated kittest
// contexts do not pass through that startup closure. Keep glyph validation
// strict and provide the same embedded UI font chain instead of allowing tofu.
#[cfg(test)]
pub(crate) fn setup_picker_test_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("roboto", include_bytes!("../assets/Roboto-Regular.ttf").as_slice()),
        ("dejavu", include_bytes!("../assets/DejaVuSans.ttf").as_slice()),
        ("noto_symbols", include_bytes!("../assets/NotoSansSymbols2-Regular.ttf").as_slice()),
        ("noto_emoji", include_bytes!("../assets/NotoEmoji-Regular.ttf").as_slice()),
    ] {
        fonts.font_data.insert(name.to_owned(), egui::FontData::from_static(bytes).into());
    }
    let prop = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    prop.insert(0, "roboto".to_owned());
    prop.extend(["dejavu", "noto_symbols", "noto_emoji"].map(str::to_owned));
    fonts.families.entry(egui::FontFamily::Monospace).or_default()
        .extend(["dejavu", "noto_symbols", "noto_emoji"].map(str::to_owned));
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_title_does_not_mislabel_a_layer_tap_as_a_modifier() {
        use egui_kittest::kittest::Queryable;

        let picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: false }, phase: PickerPhase::TapKey { base: 0x4400, original: None }, suspended: None }),
            language: crate::i18n::Language::English,
            layer_count: 5,
            ..Default::default()
        };
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1_400.0, 1_000.0))
            .with_context_setup(setup_picker_test_fonts)
            .build_ui_state(
                |ui, picker: &mut KeycodePicker| {
                    picker.show(
                        ui.ctx(),
                        DeferredPickerDataState::Ready,
                        DeferredPickerDataState::Ready,
                    );
                },
                picker,
            );
        harness.run();
        let language = crate::i18n::Language::English;
        harness.get_by_label(tr_picker(language, "key_picker.title"));
        assert!(harness
            .query_by_label(tr_picker(language, "key_picker.pick_tap_key_title"))
            .is_none());
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Use a physical key")
            .click();
        harness.run();
        harness.key_press(egui::Key::B);
        harness.run();
        assert_eq!(harness.state().result, Some(0x4405.into()));
    }

    #[test]
    fn escape_mid_search_closes_the_picker_and_keeps_it_closed() {
        let mut picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: false }, phase: PickerPhase::Action, suspended: None }),
            ..Default::default()
        };
        picker.search.query = "tap dan".into();
        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, picker: &mut KeycodePicker| {
                    picker.show(
                        ui.ctx(),
                        DeferredPickerDataState::Ready,
                        DeferredPickerDataState::Ready,
                    );
                },
                picker,
            );
        harness.run();
        assert!(harness.state().is_open(), "picker should be showing before Esc");

        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(
            !harness.state().is_open(),
            "Esc during search must close the picker"
        );

        // A ghost reopen on the next frames is exactly the reported bug.
        harness.run_steps(3);
        assert!(!harness.state().is_open(), "picker must stay closed");
    }

    #[test]
    fn escape_in_pending_modifier_pick_backs_out_before_closing_the_picker() {
        let picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: false }, phase: PickerPhase::ModifierKey { base: 0x0100 }, suspended: None }),
            ..Default::default()
        };
        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, picker: &mut KeycodePicker| {
                    picker.show(
                        ui.ctx(),
                        DeferredPickerDataState::Ready,
                        DeferredPickerDataState::Ready,
                    );
                },
                picker,
            );
        harness.run();
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(harness.state().modifier_key_base().is_none());
        assert!(
            harness.state().is_open(),
            "Esc first removes the composition without cancelling its destination"
        );
        assert_eq!(harness.state().picker_phase(), Some(PickerPhase::Action));
        harness.key_press(egui::Key::Escape);
        harness.run();
        harness.run_steps(3);
        assert!(!harness.state().is_open(), "the next Esc closes the request");
    }

    fn english_picker() -> KeycodePicker {
        KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: false }, phase: PickerPhase::Action, suspended: None }),
            language: crate::i18n::Language::English,
            ..Default::default()
        }
    }

    fn open_picker_harness(picker: KeycodePicker) -> egui_kittest::Harness<'static, KeycodePicker> {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1_400.0, 1_000.0))
            .allow_missing_glyphs()
            .build_ui_state(
                |ui, picker: &mut KeycodePicker| {
                    picker.show(
                        ui.ctx(),
                        DeferredPickerDataState::Ready,
                        DeferredPickerDataState::Ready,
                    );
                },
                picker,
            );
        harness.run();
        harness
    }

    fn compact_picker_harness(
        picker: KeycodePicker,
    ) -> egui_kittest::Harness<'static, KeycodePicker> {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 500.0))
            .with_context_setup(crate::install_editor_fonts)
            .build_ui_state(
                |ui, picker: &mut KeycodePicker| {
                    picker.show(
                        ui.ctx(),
                        DeferredPickerDataState::Ready,
                        DeferredPickerDataState::Ready,
                    );
                },
                picker,
            );
        harness.run();
        harness
    }

    #[test]
    fn short_picker_keeps_search_capture_tabs_and_first_key_visible() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        for language in [crate::i18n::Language::English, crate::i18n::Language::Russian] {
            for size in [egui::vec2(400.0, 250.0), egui::vec2(533.0, 333.0)] {
                let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
                picker.language = language;
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(size)
                    .with_context_setup(crate::install_editor_fonts)
                    .build_ui_state(|ui, picker: &mut KeycodePicker| {
                        picker.show(ui.ctx(), DeferredPickerDataState::Ready, DeferredPickerDataState::Ready);
                    }, picker);
                harness.run();
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
                let search = harness.get_by_role(Role::TextInput).rect();
                let capture = harness.get_by_role_and_label(Role::Button, tr_picker(language, "key_picker.physical_pick")).rect();
                let tab = harness.get_by_role_and_label(Role::Tab, picker_tab_label(language, KeycodeTab::Basic)).rect();
                let key = harness.get_by_role_and_label(Role::Button, "Esc").rect();
                let layout = harness.get_by_role_and_label(Role::ComboBox, "QWERTY").rect();
                for rect in [search, capture, tab, key, layout] {
                    assert!(screen.contains_rect(rect), "control outside {size:?}: {rect:?}");
                }
                assert!(!search.intersects(capture));
                assert!(!layout.intersects(search));
                assert!(!layout.intersects(capture));
                assert!(layout.right() <= search.left());
                assert!(key.top() >= tab.bottom());
                assert!(key.width() >= 25.0, "first key is too small: {key:?}");
            }
        }
    }

    #[test]
    fn compact_picker_keeps_search_tabs_and_basic_keys_on_screen_in_both_languages() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        for language in [
            crate::i18n::Language::English,
            crate::i18n::Language::Russian,
        ] {
            let picker = KeycodePicker {
                session: Some(PickerSession::external(BindingTarget::Key, PickerGrammar::Full, false)),
                language,
                ..Default::default()
            };
            let mut harness = compact_picker_harness(picker);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0));
            let basic = picker_tab_label(language, KeycodeTab::Basic);
            let tab = harness.get_by_role_and_label(Role::Tab, basic);
            // TabPanel is a semantic accessibility group without its own rectangle.
            harness.get_by_role(Role::TabPanel);
            let key_rect = harness.get_by_role_and_label(Role::Button, "Q").rect();

            for (name, rect) in [("basic tab", tab.rect()), ("basic key", key_rect)] {
                assert!(
                    screen.contains_rect(rect),
                    "{name} is outside compact viewport: {rect:?}"
                );
            }

            let search = harness.get_by_role(Role::TextInput);
            assert!(
                screen.contains_rect(search.rect()),
                "search input is outside compact viewport"
            );
            for label in ["Esc", "Pause"] {
                let key = harness.get_by_role_and_label(Role::Button, label);
                assert!(
                    screen.contains_rect(key.rect()),
                    "top edge key {label} outside viewport: {:?}",
                    key.rect()
                );
            }
            // The compact picker deliberately scrolls. Verify the last row is
            // reachable within its viewport, rather than requiring every row
            // to be simultaneously visible above the fold.
            for label in ["➡", "⬇", "Page Down"] {
                harness
                    .get_by_role_and_label(Role::Button, label)
                    .scroll_to_me();
                harness.run();
                let rect = harness.get_by_role_and_label(Role::Button, label).rect();
                assert!(
                    screen.contains_rect(rect),
                    "scrolled edge key {label} outside viewport: {rect:?}"
                );
            }
            let close = harness.get_by_role_and_label(Role::Button, "Close window");
            assert!(
                screen.contains_rect(close.rect()),
                "close control is outside compact viewport"
            );
            close.click();
            harness.run();
            assert!(
                !harness.state().is_open(),
                "compact picker close control must remain usable"
            );

            if language == crate::i18n::Language::English {
                assert!(harness.state().search.query.is_empty());
                assert!(key_rect.width() > 0.0 && key_rect.height() > 0.0);
            }
        }
    }

    fn exact_ak820_picker(image: crate::ak820::ImageContract) -> KeycodePicker {
        KeycodePicker {
            session: Some(PickerSession::external(BindingTarget::Key, PickerGrammar::Full, false)),
            language: crate::i18n::Language::English,
            ak820_profile: true,
            ak820_combo_caps_word: image.valid_combo([4, 5, 0, 0], 0x7c73),
            ak820_image: Some(image),
            supports_compact_leader:image.has_feature("leader"),
            supports_compact_dynamic_macros:image.has_feature("dynamic-macros"),
            layer_count: 6,
            macro_count: 16,
            supports_macro: true,
            supports_combo: true,
            ak820_key_overrides_supported: true,
            ..Default::default()
        }
    }
    #[test]
    fn search_index_tracks_the_visible_actions_in_each_context() {
        let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
        picker.supports_tap_dance = true;
        picker.tap_dance_entries = vec![TapDanceEntry::default(); 8];
        picker.supports_mouse_keys = true;
        picker.supports_persistent_default_layer = true;
        picker.supports_auto_shift = true;
        picker.supports_rgb = true;
        picker.macro_names = vec!["Daily\u{0}notes".into()];
        picker.layer_names = vec!["Base".into(), "Nav".into()];
        for language in [crate::i18n::Language::English, crate::i18n::Language::Russian] {
            picker.language = language;
            for target in [
                BindingTarget::Key, BindingTarget::Encoder, BindingTarget::ComboTrigger,
                BindingTarget::ComboOutput, BindingTarget::TapDance,
                BindingTarget::OverrideTrigger, BindingTarget::OverrideReplacement,
            ] {
                picker.session = Some(PickerSession::external(target, PickerGrammar::Full, false));
                picker.ak820_source = if target == BindingTarget::Encoder {
                    Ak820KeycodeSource::Encoder
                } else {
                    Ak820KeycodeSource::Matrix
                };
                assert_eq!(picker.cached_visible_vial_tabs(), picker.visible_vial_tabs());
                let reference = picker.search_rows();
                let index = picker.cached_search_index();
                assert!(index.iter().flat_map(|group| group.rows.iter()).eq(&reference),
                    "stale rows for {language:?} {target:?}");
                for query in [
                    "kc_", "MEH", "Play", "Ctrl", "F1", "Alt+Shift", "KC_MCTL", "Три слоя",
                    "переключить", "Launchpad", "управления", "RGB", "DaiLy\0notes", "notes",
                    "ЗВУК", "Hyper", " Caps \nlock ", "One-Shot", "no-matches-expected",
                ] {
                    let needle = query.trim().replace('\n', " ").to_lowercase();
                    let mut expected = Vec::<PickerRow>::new();
                    for row in &reference {
                        if row.matches(&needle, picker.tab_heading(row.tab))
                            && !expected.iter().any(|hit| hit.action == row.action)
                        {
                            expected.push(row.clone());
                        }
                    }
                    picker.search.query = query.to_string();
                    picker.refresh_vial_search_results();
                    assert_eq!(picker.search.results(), &expected, "{target:?} {query:?}");
                }
            }
        }
        picker.session = Some(PickerSession::external(BindingTarget::Key, PickerGrammar::Full, false));
        picker.search.query = "TL_LOWR".into();
        picker.refresh_vial_search_results();
        assert_eq!(picker.search.results().len(), 1);
        picker.ak820_image = None;
        picker.refresh_vial_search_results();
        assert!(picker.search.results().is_empty());
    }

    #[test]
    fn open_picker_rebuilds_index_when_device_data_changes() {
        let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
        let check = |picker: &mut KeycodePicker, change: &str| {
            let index = picker.cached_search_index();
            assert!(index.iter().flat_map(|group| group.rows.iter()).eq(&picker.search_rows()),
                "stale rows after {change}");
            assert_eq!(picker.cached_visible_vial_tabs(), picker.visible_vial_tabs(), "{change}");
        };
        check(&mut picker, "initial population");
        picker.language = crate::i18n::Language::Russian;
        check(&mut picker, "language");
        picker.supports_rgb = true;
        check(&mut picker, "lighting capability");
        picker.supports_tap_dance = true;
        picker.tap_dance_entries = vec![TapDanceEntry::default(); 2];
        check(&mut picker, "tap dance slots");
        picker.tap_dance_names = vec!["Switch".into()];
        check(&mut picker, "tap dance rename");
        picker.macro_names = vec!["Daily".into()];
        check(&mut picker, "macro rename");
        picker.layer_names = vec!["Base".into(), "Nav".into()];
        check(&mut picker, "layer rename");
        picker.ak820_source = Ak820KeycodeSource::Encoder;
        check(&mut picker, "encoder source");
        picker.ak820_image = None;
        check(&mut picker, "loss of image identity");
    }

    #[test]
    fn current_picker_matches_consumer_usages_and_compact_labels() {
        for language in [crate::i18n::Language::English, crate::i18n::Language::Russian] {
            let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
            picker.language = language;
            picker.supports_rgb = true;
            picker.supports_mouse_keys = true;
            picker.supports_persistent_default_layer = true;
            picker.supports_tap_dance = true;
            picker.tap_dance_entries = vec![TapDanceEntry::default(); 8];
            picker.session = Some(PickerSession::external(BindingTarget::Key, PickerGrammar::Full, false));
            let rows = picker.search_rows();
            for (value, queries) in [
                (0xbfu16, ["kc_cpnl", "kc_control_panel", "панель управления"]),
                (0xc0, ["kc_asst", "kc_assistant", "ассистента"]),
                (0xc1, ["kc_mctl", "kc_mission_control", "mission control"]),
                (0xc2, ["kc_lpad", "kc_launchpad", "launchpad"]),
                (0x7c77, ["tl_lowr", "qk_tri_layer_lower", "fn_mo13"]),
                (0x7c78, ["tl_uppr", "qk_tri_layer_upper", "fn_mo23"]),
                (0x7c58, ["qk_lead", "qk_leader", "300"]),
                (0x7c16, ["kc_gesc", "qk_gesc", "qk_grave_escape"]),
                (0x7011, ["nk_on", "qk_magic_nkro_on", "nkro"]),
                (0x782d, ["rgb_m_r", "rgb_matrix_cycle_left_right", "слева направо"]),
            ] {
                let mut hits = rows.iter().filter(|row| row.action == PickerAction::Assign(value.into()));
                let row = hits.next().unwrap_or_else(|| panic!("missing {value:04x}"));
                assert!(hits.next().is_none(), "duplicate {value:04x}");
                assert_eq!(row.label, picker.ak820_label(value).unwrap());
                for query in queries {
                    assert!(row.matches(query, None), "missing {query} for {value:04x}");
                }
                if value == 0xbf || value == 0xc0 {
                    assert!(!row.matches("mission", None));
                    assert!(!row.matches("launchpad", None));
                }
            }
            for code in (4u16..=0x00c2).chain(0x00cd..=0x00df) {
                assert!(rows.iter().any(|row| row.action == PickerAction::Assign(code.into())), "media/mouse {code:#06x}");
            }
            for (query, expected) in [
                ("0xbf", Some(0xbfu16)), ("0x00C2", Some(0xc2)), ("0x7C77", Some(0x7c77)),
                ("0x1F00", Some(0x1f00)), ("0x7c00", None), ("0x7C03", None), ("0xc3", None),
            ] {
                picker.search.query = query.to_string();
                picker.refresh_vial_search_results();
                let expected: Vec<_> = expected.into_iter().map(|value| PickerAction::Assign(value.into())).collect();
                let actual: Vec<_> = picker.search.results().iter().map(|row| row.action).collect();
                assert_eq!(actual, expected, "{query}");
            }
            for target in [BindingTarget::ComboOutput, BindingTarget::TapDance, BindingTarget::OverrideReplacement] {
                picker.session = Some(PickerSession::external(target, PickerGrammar::Full, false));
                let rows = picker.search_rows();
                for code in [0x0700u16, 0x0f00, 0x1700, 0x1f00] {
                    let action = PickerAction::Assign(code.into());
                    assert!(rows.iter().any(|row| row.action == action || row.secondary == Some(action)),
                            "bare chord {code:#06x}, {target:?}");
                }
            }
        }
        let other = exact_ak820_picker(crate::ak820::ImageContract::Beta3(
            crate::app::ak820_profile::ProfileId::Main,
        ));
        assert!(other.ak820_label(0xbf).is_none());
        assert!(KeycodePicker::default().ak820_description(0x7c77).is_none());
        assert_eq!(crate::keycode::find_keycode(0xbf).unwrap().name, "KC_MCTL");
    }

    #[test]
    fn beta7_compact_control_aliases_and_tooltips_do_not_leak_generic_meanings() {
        let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
        picker.supports_auto_shift = true;
        for language in [crate::i18n::Language::English, crate::i18n::Language::Russian] {
            picker.language = language;
            let rows = picker.special_rows();
            for action in crate::ak820_actions::controls() {
                let mut matching = rows.iter().filter(|row| row.action == PickerAction::Assign(action.code.into()));
                let row = matching.next().expect("compact control");
                assert!(matching.next().is_none());
                assert!(row.matches(&action.name.to_lowercase(), None));
                assert!(!row.matches("qk_make", None));
                assert_eq!(picker.picker_keycode_tooltip(action.code, &[]), action.words(language).1);
            }
        }
        let other = KeycodePicker::default();
        assert!(other.ak820_control(0x7c14).is_none());
        assert_eq!(crate::keycode::find_keycode(0x7c14).unwrap().name, "QK_MAKE");
    }

    #[test]
    fn combo_inputs_are_physical_and_do_not_extend_override_triggers() {
        let image = crate::ak820::ImageContract::CurrentMain;
        let picker = exact_ak820_picker(image);
        let matrix = Ak820KeycodeSource::Matrix;
        for code in [4u16, 0xa4, 0xa5, 0xc2, 0xc3, 0xcc, 0xcd, 0xdf, 0xe0, 0x1a5, 0x1cd] {
            let ordinary = (4..=0xa4).contains(&code);
            let accepted = ordinary || (crate::ak820_current::EXPANDED_ACTIONS
                && matches!(code, 0xa5..=0xc2 | 0xcd..=0xdf));
            let supports = |target, source| {
                picker.ak820_binding_support(code.into(), target, source).is_supported()
            };
            assert_eq!(supports(BindingTarget::ComboTrigger, matrix), accepted, "{code:04x}");
            assert_eq!(supports(BindingTarget::OverrideTrigger, matrix), ordinary, "{code:04x}");
            assert!(!supports(BindingTarget::ComboTrigger, Ak820KeycodeSource::Encoder));
            for slot in 0..4 {
                let mut keys = [0; 4];
                keys[slot] = code;
                assert_eq!(image.valid_combo(keys, 0), accepted);
                keys[(slot + 1) % 4] = code;
                assert!(!image.valid_combo(keys, 0));
            }
        }
    }

    #[test]
    fn beta7_picker_projects_exact_source_and_destination_contracts() {
        let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
        picker.supports_tap_dance = true;
        picker.supports_macro_ext_keycodes = true;
        picker.tap_dance_entries = vec![TapDanceEntry::default(); 8];
        let matrix = Ak820KeycodeSource::Matrix;
        let encoder = Ak820KeycodeSource::Encoder;
        for code in [
            0x7c50u16, 0x7c51, 0x7c52, 0x7e00, 0x7e01, 0x7e02, 0x40f0, 0x45ff,
        ] {
            assert!(
                picker
                    .ak820_binding_support(code.into(), BindingTarget::Key, matrix)
                    .is_supported(),
                "matrix {code:04x}"
            );
            assert!(
                !picker
                    .ak820_binding_support(code.into(), BindingTarget::Encoder, encoder)
                    .is_supported(),
                "encoder {code:04x}"
            );
        }
        for code in 0x5700u16..=0x5707 {
            assert!(picker
                .ak820_binding_support(code.into(), BindingTarget::Key, matrix)
                .is_supported());
            assert!(picker
                .ak820_binding_support(code.into(), BindingTarget::Encoder, encoder)
                .is_supported());
            for source in [
                Ak820KeycodeSource::MacroTap,
                Ak820KeycodeSource::MacroDown,
                Ak820KeycodeSource::MacroUp,
            ] {
                assert!(!crate::ak820_current::supports_keycode(code, source));
            }
        }
        for code in [0xa8u16, 0xc2, 0x7c73] {
            assert!(picker.ak820_binding_support(code.into(), BindingTarget::ComboOutput, matrix).is_supported(), "combo {code:04x}");
        }
        let expanded = crate::ak820_current::EXPANDED_ACTIONS;
        for code in [0xa5u16, 0x01a8, 0x7c13, 0x7c14, 0x7c15, 0x7c5a, 0x7c5b, 0x7c5c, 0x7c7b] {
            for target in [BindingTarget::ComboOutput, BindingTarget::TapDance] {
                assert_eq!(
                    picker.ak820_binding_support(code.into(), target, matrix).is_supported(),
                    expanded, "generated {code:04x}"
                );
            }
        }
        for code in [0xc3u16, 0x10cd, 0x7c58] {
            assert!(!picker.ak820_binding_support(code.into(), BindingTarget::ComboOutput, matrix).is_supported(), "combo {code:04x}");
        }
        for code in 0x7c13u16..=0x7c15 {
            assert_eq!(
                picker.ak820_binding_support(code.into(), BindingTarget::Encoder, encoder).is_supported(),
                expanded
            );
        }
        for code in 0x7c5du16..=0x7c5f {
            assert!(picker.ak820_binding_support(code.into(), BindingTarget::Key, matrix).is_supported());
            assert!(picker.ak820_binding_support(code.into(), BindingTarget::Macro, Ak820KeycodeSource::MacroTap).is_supported());
            assert!(!picker.ak820_binding_support(code.into(), BindingTarget::MacroHold, Ak820KeycodeSource::MacroDown).is_supported());
        }
        for code in [0x7c50u16, 0x7c51, 0x7c52, 0x7e00, 0x7e01, 0x7e02, 0x7c5d, 0x7c5e, 0x7c5f] {
            assert!(picker.special_rows().iter().any(|row| row.action == PickerAction::Assign(code.into())), "visible {code:04x}");
        }
    }

    fn click_macro_chooser(harness: &mut egui_kittest::Harness<'static, KeycodePicker>) {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;
        let tab = picker_tab_label(harness.state().language, KeycodeTab::Special);
        harness.get_by_role_and_label(Role::Tab, tab).click();
        harness.run();
        let label = harness
            .state()
            .special_rows()
            .into_iter()
            .find(|r| r.action == PickerAction::ChooseSlot(AdvancedSlotKind::Macro))
            .unwrap()
            .accessible_name();
        harness.get_by_role_and_label(Role::Button, &label).click();
        harness.run();
        assert_eq!(
            harness.state().advanced_slot_kind(),
            Some(AdvancedSlotKind::Macro)
        );
    }
    #[test]
    fn real_special_macro_popup_assigns_all_current_layer_macro_pairs() {
        use egui_kittest::kittest::Queryable;
        let template = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
        for layer in 0..6u16 {
            for slot in 0..16u16 {
                let picker = KeycodePicker {
                    session: Some(PickerSession::external(BindingTarget::Key, PickerGrammar::Full, false)),
                    language: template.language,
                    ak820_profile: true,
                    ak820_combo_caps_word: true,
                    ak820_image: template.ak820_image,
                    layer_count: 6,
                    macro_count: 16,
                    supports_macro: true,
                    ..Default::default()
                };
                let mut harness = compact_picker_harness(picker);
                click_macro_chooser(&mut harness);
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0));
                assert!(screen.contains_rect(harness.get_by_label("Hold layer / tap macro").rect()));
                harness.get_by_label("Hold layer / tap macro").click();
                harness.run();
                assert!(screen.contains_rect(harness.get_by_label(&format!("L{layer}")).rect()));
                harness.get_by_label(&format!("L{layer}")).click();
                harness.run();
                assert!(screen.contains_rect(harness.get_by_label(&format!("M{slot}")).rect()));
                harness.get_by_label(&format!("M{slot}")).click();
                harness.run();
                assert_eq!(
                    harness.state().result,
                    Some(crate::keyboard::KeyBinding::Vial(
                        0x4000 | layer << 8 | 0xf0 | slot
                    ))
                );
                assert!(!harness.state().is_open());
            }
        }
    }
    #[test]
    fn macro_popup_does_not_offer_layer_macro_for_previous_image_or_other_sources() {
        let current = crate::ak820::ImageContract::Beta3(crate::app::ak820_profile::ProfileId::Main);
        let old = crate::ak820::ImageContract::Beta2(crate::app::ak820_profile::ProfileId::Main);
        for (image, source) in [
            (old, Ak820KeycodeSource::Matrix),
            (current, Ak820KeycodeSource::Encoder),
            (current, Ak820KeycodeSource::MacroTap),
            (current, Ak820KeycodeSource::MacroDown),
            (current, Ak820KeycodeSource::MacroUp),
        ] {
            let mut picker = exact_ak820_picker(image);
            picker.ak820_source = source;
            assert!(!picker.layer_macro_assignment_available());
        }
    }

    #[test]
    fn restrictive_matrix_policies_do_not_offer_layer_macro_assignment() {
        let image = crate::ak820::ImageContract::Beta3(crate::app::ak820_profile::ProfileId::Main);
        for policy in [PickerValuePolicy::Ak820ComboTrigger, PickerValuePolicy::Ak820ComboOutput, PickerValuePolicy::KeyOverrideTrigger, PickerValuePolicy::Ak820KeyOverrideReplacement] {
            let mut picker = exact_ak820_picker(image);
            picker.value_policy = policy;
            assert!(!picker.layer_macro_assignment_available(), "policy {policy:?}");
        }
    }
    #[test]
    fn russian_layer_macro_last_layer_and_slot_are_visible_and_clickable() {
        use egui_kittest::kittest::Queryable;
        let mut picker = exact_ak820_picker(crate::ak820::ImageContract::Beta3(
            crate::app::ak820_profile::ProfileId::Main,
        ));
        picker.language = crate::i18n::Language::Russian;
        let mut harness = compact_picker_harness(picker);
        click_macro_chooser(&mut harness);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0));
        let mode = "Удержание слоя / макрос по нажатию";
        assert!(screen.contains_rect(harness.get_by_label(mode).rect()));
        harness.get_by_label(mode).click();
        harness.run();
        assert!(screen.contains_rect(harness.get_by_label("L5").rect()));
        harness.get_by_label("L5").click();
        harness.run();
        assert!(screen.contains_rect(harness.get_by_label("M15").rect()));
        harness.get_by_label("M15").click();
        harness.run();
        assert_eq!(
            harness.state().result,
            Some(crate::keyboard::KeyBinding::Vial(0x45ff))
        );
        assert!(!harness.state().is_open());
    }
    #[test]
    fn real_combo_output_picker_assigns_caps_word_but_old_and_trigger_pickers_do_not_offer_it() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        let current =
            crate::ak820::ImageContract::Beta3(crate::app::ak820_profile::ProfileId::Main);
        let mut picker = exact_ak820_picker(current);
        picker.open_full_key_picker(KeycodeTab::Basic);
        picker.constrain_ak820_combo_picker(true);
        let mut harness = compact_picker_harness(picker);
        harness.get_by_role_and_label(Role::Tab, "Special").click();
        harness.run();
        harness
            .get_by_role_and_label(Role::Button, "Caps Word")
            .click();
        harness.run();
        assert_eq!(
            harness.state().result,
            Some(crate::keyboard::KeyBinding::Vial(0x7c73))
        );
        assert!(!harness.state().is_open());
        for (image, output) in [
            (
                crate::ak820::ImageContract::Beta2(
                    crate::app::ak820_profile::ProfileId::Main,
                ),
                true,
            ),
            (current, false),
        ] {
            let mut picker = exact_ak820_picker(image);
            picker.open_full_key_picker(KeycodeTab::Basic);
            picker.constrain_ak820_combo_picker(output);
            let mut harness = compact_picker_harness(picker);
            harness.get_by_role_and_label(Role::Tab, "Special").click();
            harness.run();
            assert!(!harness.get_all_by_role(Role::Button).any(|n| n
                .accesskit_node()
                .label()
                .as_deref()
                == Some("Caps Word")));
        }
    }
    #[test]
    fn compact_basic_far_right_key_is_clickable() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;
        for (label, value) in [("Pause", 0x48), ("➡", 0x4F)] {
            let mut harness = compact_picker_harness(english_picker());
            harness
                .get_by_role_and_label(Role::Button, label)
                .scroll_to_me();
            harness.run();
            let key = harness.get_by_role_and_label(Role::Button, label);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0));
            assert!(screen.contains_rect(key.rect()));
            key.click();
            harness.run();
            assert_eq!(
                harness.state().result,
                Some(crate::keyboard::KeyBinding::Vial(value))
            );
            assert!(!harness.state().is_open());
        }
    }
    #[test]
    fn compact_picker_search_keeps_clear_control_inside_viewport() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        let mut picker = english_picker();
        picker.search.query = "kc_volu".into();
        let harness = compact_picker_harness(picker);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0));
        let clear = harness.get_by_role_and_label(Role::Button, "Clear search");
        assert!(screen.contains_rect(clear.rect()));
        assert!(harness.state().search.is_active());
        assert!(!harness.state().search.results().is_empty());
    }

    #[test]
    fn open_picker_recenters_after_resizing_without_another_key_press() {
        for language in crate::i18n::Language::ALL {
            let ctx = egui::Context::default();
            setup_picker_test_fonts(&ctx);
            let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
            picker.language = language;
            picker.search.query = "0x00C2".into();
            picker.search.focus_pending = false;
            for (width, height) in [(1200., 700.), (800., 500.), (1200., 700.)] {
                let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
                for pass in 0..4 {
                    let output = crate::app::discard_texture_deltas(ctx.run_ui(
                        egui::RawInput { screen_rect: Some(viewport), ..Default::default() },
                        |ui| picker.show(ui.ctx(), DeferredPickerDataState::Ready, DeferredPickerDataState::Ready),
                    ));
                    let id = picker.popup_state.id(PopupKey::PickerWindow);
                    let window = ctx.memory(|memory| memory.area_rect(id)).unwrap();
                    if pass > 0 && viewport.contains_rect(window)
                        && window.width() >= key_picker_main_size(&ctx).x
                        && (window.center() - viewport.center()).length() < 1.5
                    {
                        break;
                    }
                    assert!(pass < 3, "off-center {window:?} in {viewport:?}");
                    assert!(output.viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero(),
                        "another frame must be requested while the picker is out of place");
                }
                assert_eq!(picker.search.query, "0x00C2");
                assert_eq!(picker.search.results().len(), 1);
            }
        }
    }

    #[test]
    fn search_hint_is_fully_visible_in_each_language() {
        fn hint_shape<'a>(
            shape: &'a egui::Shape,
            hint: &str,
        ) -> Option<&'a egui::epaint::TextShape> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == hint => Some(text),
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| hint_shape(shape, hint)),
                _ => None,
            }
        }

        for language in crate::i18n::Language::ALL {
            for width in [900.0, 1_400.0] {
                for pixels_per_point in [1.0, 2.0] {
                    let ctx = egui::Context::default();
                    setup_picker_test_fonts(&ctx);
                    ctx.set_pixels_per_point(pixels_per_point);
                    let mut picker = KeycodePicker {
                        language,
                        ..english_picker()
                    };
                    let mut output = egui::FullOutput::default();
                    for _ in 0..3 {
                        output = crate::app::discard_texture_deltas(ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(width, 900.0),
                                )),
                                ..Default::default()
                            },
                            |ui| {
                                picker.show(
                                    ui.ctx(),
                                    DeferredPickerDataState::Ready,
                                    DeferredPickerDataState::Ready,
                                );
                            },
                        ));
                    }
                    let hint = tr_picker(language, "key_picker.search_hint");
                    let text = output
                        .shapes
                        .iter()
                        .find_map(|shape| hint_shape(&shape.shape, hint))
                        .expect("the empty picker search must paint its hint");
                    assert!(
                        !text.galley.elided,
                        "{language:?} search hint must fit without an ellipsis at width {width}, scale {pixels_per_point}: {hint}"
                    );
                    assert_eq!(
                        text.galley.rows.len(),
                        1,
                        "search hint must stay single-line"
                    );
                }
            }
        }
    }

    #[test]
    fn tabs_expose_names_and_selected_state_to_assistive_tech() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};

        let mut harness = open_picker_harness(english_picker());
        let basic = harness.get_by_role_and_label(Role::Tab, "Basic");
        assert_eq!(basic.accesskit_node().is_selected(), Some(true));
        let special = harness.get_by_role_and_label(Role::Tab, "Special");
        assert_eq!(special.accesskit_node().is_selected(), Some(false));

        special.click();
        harness.run();
        assert_eq!(harness.state().selected_tab, KeycodeTab::Special);
        let special = harness.get_by_role_and_label(Role::Tab, "Special");
        assert_eq!(special.accesskit_node().is_selected(), Some(true));
    }

    #[test]
    fn tabs_are_grouped_and_control_the_labelled_panel() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};

        let mut harness = open_picker_harness(english_picker());
        let list = harness.get_by_role(Role::TabList);
        assert!(list
            .children()
            .any(|node| node.accesskit_node().role() == Role::Tab));
        let panel = harness.get_by_role(Role::TabPanel);
        let basic = harness.get_by_role_and_label(Role::Tab, "Basic");
        assert_eq!(
            basic.accesskit_node().controls().next().unwrap().id(),
            panel.accesskit_node().id()
        );
        assert_eq!(
            panel.accesskit_node().labelled_by().next().unwrap().id(),
            basic.accesskit_node().id()
        );

        harness.get_by_role_and_label(Role::Tab, "Special").click();
        harness.run();
        let panel = harness.get_by_role(Role::TabPanel);
        let special = harness.get_by_role_and_label(Role::Tab, "Special");
        assert_eq!(
            special.accesskit_node().controls().next().unwrap().id(),
            panel.accesskit_node().id()
        );
        assert_eq!(
            panel.accesskit_node().labelled_by().next().unwrap().id(),
            special.accesskit_node().id()
        );
    }

    #[test]
    fn single_section_search_results_show_their_heading() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        let mut picker = english_picker();
        picker.search.query = "standard keyboard layout".into();
        let harness = open_picker_harness(picker);
        assert!(!harness.state().search.results().is_empty());
        harness.get_by_role_and_label(Role::Label, "Basic · Basic keys — standard keyboard layout");
    }

    #[test]
    fn search_results_and_clear_control_are_accessible() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};

        let mut picker = english_picker();
        picker.search.query = "kc_volu".into();
        let mut harness = open_picker_harness(picker);
        let hit = harness.state().search.results()[0].clone();
        let name = hit.accessible_name();
        let node = harness.get_by_role_and_label(Role::Button, &name);
        assert_eq!(
            node.accesskit_node().description(),
            Some(hit.tooltip.clone())
        );

        harness
            .get_by_role_and_label(Role::Button, "Clear search")
            .click();
        harness.run();
        assert!(harness.state().search.query.is_empty());
        assert!(!harness.state().search.is_active());
    }

    #[test]
    fn focused_tab_is_selected_with_enter_and_arrows_move_between_tabs() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        let mut harness = open_picker_harness(english_picker());
        harness.get_by_role_and_label(Role::Tab, "Basic").focus();
        harness.run();
        harness.key_press(egui::Key::ArrowRight);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(Role::Tab, "Symbols")
                .is_focused(),
            "Right arrow should move focus to the next tab"
        );
        assert_eq!(harness.state().selected_tab, KeycodeTab::Basic);

        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().selected_tab, KeycodeTab::Symbols);
        assert!(harness.state().is_open());
    }

    #[test]
    fn focused_search_result_is_assigned_with_enter() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        let mut picker = english_picker();
        picker.search.query = "kc_volu".into();
        let mut harness = open_picker_harness(picker);
        let hit = harness.state().search.results()[0].clone();
        let name = hit.accessible_name();
        harness.get_by_role_and_label(Role::Button, &name).focus();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(
            harness.state().result,
            Some(crate::keyboard::KeyBinding::Vial(0x00A9))
        );
        assert!(!harness.state().is_open());
    }

    #[test]
    fn physical_key_capture_requires_explicit_activation() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        let mut harness = open_picker_harness(english_picker());
        harness.get_by_role_and_label(Role::Tab, "Special").click();
        harness.run();
        assert_eq!(harness.state().selected_tab, KeycodeTab::Special);
        harness.get_by_role_and_label(Role::Button, "Use a physical key").click();
        harness.run();
        harness.key_press(egui::Key::A);
        harness.run();
        assert_eq!(
            harness.state().result,
            Some(crate::keyboard::KeyBinding::Vial(0x0004)),
            "the chosen physical key must be assigned"
        );
    }

    #[test]
    fn search_is_focused_on_open_and_typing_does_not_assign() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut harness = open_picker_harness(english_picker());
        let search = harness.get_by_role(Role::TextInput);
        assert!(search.is_focused());
        harness.key_press(egui::Key::E);
        harness.run();
        assert!(harness.state().result.is_none());
        harness.get_by_role(Role::TextInput).type_text("esc");
        harness.run();
        assert_eq!(harness.state().search.query, "esc");
        assert!(!harness.state().search.results().is_empty());
        assert!(harness.state().result.is_none());
        assert!(harness.state().is_open());
    }

    #[test]
    fn capture_escape_returns_to_search_and_reopening_resets_mode() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut harness = open_picker_harness(english_picker());
        harness.get_by_role_and_label(Role::Button, "Use a physical key").focus();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().search.physical_capture);
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        assert!(harness.state().is_open());
        assert!(!harness.state().search.physical_capture);
        assert!(harness.get_by_role(Role::TextInput).is_focused());
        harness.state_mut().close_from_backdrop();
        harness.state_mut().open_full_key_picker(KeycodeTab::Basic);
        harness.run_steps(2);
        assert!(!harness.state().search.physical_capture);
        assert!(harness.get_by_role(Role::TextInput).is_focused());
    }

    #[test]
    fn focused_keycap_is_activated_with_enter() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        let mut harness = open_picker_harness(english_picker());
        harness.get_by_role_and_label(Role::Button, "Q").focus();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(
            harness.state().result,
            Some(crate::keyboard::KeyBinding::Vial(0x0014))
        );
    }

    fn macro_picker(selected: u8) -> KeycodePicker {
        KeycodePicker {
            selected_tab: KeycodeTab::Macro,
            macro_count: 32,
            macro_inline_selected: Some(selected),
            macro_texts: vec![Vec::new(); 32],
            macro_actions: vec![Vec::new(); 32],
            ..Default::default()
        }
    }

    #[test]
    fn closing_macro_picker_does_not_assign_or_rewrite_macro_buffer() {
        let mut picker = macro_picker(4);
        picker.macro_texts[4] = vec![0xAA, 0xBB];
        picker.macro_actions[4] = vec![MacroAction::Text("different".to_owned())];

        picker.close_from_backdrop();

        assert!(picker.result.is_none());
        assert_eq!(picker.macro_texts[4], [0xAA, 0xBB]);
        assert!(!picker.macros_dirty);
    }


    #[test]
    fn universal_symbols_are_hidden_without_firmware_capability() {
        let picker = KeycodePicker::default();
        assert!(!picker.universal_symbols_available());

        let supported = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            supports_universal_numero: false,
            supports_universal_symbols: true,
            supports_universal_russian_letters: true,
            supports_extended_russian_letters: false,
            ..Default::default()
        };
        assert!(supported.universal_symbols_available());

        for unsupported in [
            KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
                supports_rmk_native_key_actions: false,
                supports_universal_numero: false,
                supports_universal_symbols: true,
                supports_universal_russian_letters: true,
                supports_extended_russian_letters: false,
                ..Default::default()
            },
            KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
                supports_rmk_native_key_actions: true,
                supports_universal_numero: false,
                supports_universal_symbols: false,
                supports_universal_russian_letters: true,
                supports_extended_russian_letters: false,
                ..Default::default()
            },
            KeycodePicker {
            session: None,
                supports_rmk_native_key_actions: true,
                supports_universal_numero: false,
                supports_universal_symbols: true,
                supports_universal_russian_letters: true,
                supports_extended_russian_letters: false,
                ..Default::default()
            },
        ] {
            assert!(!unsupported.universal_symbols_available());
        }

        assert!(supported.universal_russian_letters_available());
        assert!(!KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            supports_universal_numero: false,
            supports_universal_symbols: true,
            supports_universal_russian_letters: false,
            supports_extended_russian_letters: false,
            ..Default::default()
        }
        .universal_russian_letters_available());
    }

    #[test]
    fn russian_universal_letter_reopens_on_special_tab() {
        let mut picker = KeycodePicker::default();
        picker.select_tab_for_binding(crate::universal_symbols::binding(
            crate::universal_symbols::USER_RUSSIAN_LETTER_START,
        ));
        assert_eq!(picker.selected_tab, KeycodeTab::Special);
    }

    #[test]
    fn universal_numero_is_searchable_assignable_and_reopens_on_universal_tab() {
        let binding = crate::universal_symbols::binding(0xB4);
        for language in [
            crate::i18n::Language::English,
            crate::i18n::Language::Russian,
        ] {
            let rows = universal_symbol_rows(language, true);
            let matches = rows
                .iter()
                .filter(|row| row.matches("№", None))
                .collect::<Vec<_>>();
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0].label, "Universal\n№");
            assert_eq!(matches[0].action, PickerAction::Assign(binding));
            assert_eq!(matches[0].tab, KeycodeTab::UniversalSymbols);
        }
        let mut picker = KeycodePicker::default();
        picker.select_tab_for_binding(binding);
        assert_eq!(picker.selected_tab, KeycodeTab::UniversalSymbols);
    }

    #[test]
    fn universal_symbol_reopens_on_its_own_tab() {
        let mut picker = KeycodePicker::default();
        picker.select_tab_for_binding(crate::universal_symbols::binding(
            crate::universal_symbols::USER_SYMBOL_START,
        ));
        assert_eq!(picker.selected_tab, KeycodeTab::UniversalSymbols);
    }

    #[test]
    fn universal_symbols_tab_is_gated_and_follows_symbols() {
        let unsupported = KeycodePicker::default();
        assert!(!unsupported
            .visible_vial_tabs()
            .contains(&KeycodeTab::UniversalSymbols));

        let supported = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            supports_universal_numero: false,
            supports_universal_symbols: true,
            ..Default::default()
        };
        let tabs = supported.visible_vial_tabs();
        let symbols_index = tabs
            .iter()
            .position(|tab| *tab == KeycodeTab::Symbols)
            .expect("Symbols tab should be visible");
        assert_eq!(
            tabs.get(symbols_index + 1),
            Some(&KeycodeTab::UniversalSymbols)
        );
    }

    #[test]
    fn repeat_and_alt_repeat_have_independent_capability_gates() {
        let repeat = crate::keycode::KEYCODES
            .iter()
            .find(|keycode| keycode.name == "QK_REPEAT_KEY")
            .unwrap();
        let alt_repeat = crate::keycode::KEYCODES
            .iter()
            .find(|keycode| keycode.name == "QK_ALT_REPEAT_KEY")
            .unwrap();
        let mut picker = KeycodePicker {
            supports_repeat_key: true,
            supports_alt_repeat_key: false,
            ..Default::default()
        };
        picker.open_full_key_picker(KeycodeTab::Special);
        assert!(picker.vial_keycode_supported(repeat));
        assert!(!picker.vial_keycode_supported(alt_repeat));
        picker.supports_repeat_key = false;
        picker.supports_alt_repeat_key = true;
        assert!(!picker.vial_keycode_supported(repeat));
        assert!(picker.vial_keycode_supported(alt_repeat));
    }

    #[test]
    fn bluetooth_classifier_matches_firmware_controls_without_catching_custom_actions() {
        for (name, label, title) in [
            ("BT0", "BT0", "Bluetooth Profile 0"),
            ("BT_NEXT", "BT Next", "Next BT Profile"),
            ("USB_OUT", "USB Out", "Use USB output"),
            ("SWITCH", "Switch Output", "Switch USB/BLE output"),
        ] {
            assert!(
                is_bluetooth_custom_keycode(name, label, title),
                "{name} should be a Bluetooth control"
            );
        }
        assert!(!is_bluetooth_custom_keycode(
            "EH_SCR",
            "Scroll mode",
            "Set pointing devices to scroll mode"
        ));
    }

    #[test]
    fn bluetooth_tab_is_capability_gated_by_device_definition() {
        let mut picker = KeycodePicker {
            custom_keycodes: vec![
                (
                    "BT0".into(),
                    "BT0".into(),
                    "Bluetooth Profile 0".into(),
                    0x7E00,
                ),
                (
                    "EH_SCR".into(),
                    "Scroll".into(),
                    "Scroll mode".into(),
                    0x7E01,
                ),
            ],
            ..Default::default()
        };

        picker.open_full_key_picker(KeycodeTab::Basic);
        let tabs = picker.visible_vial_tabs();
        assert!(tabs.contains(&KeycodeTab::Bluetooth));
        assert!(tabs.contains(&KeycodeTab::Custom));

        picker.select_tab_for_keycode(0x7E00);
        assert_eq!(picker.selected_tab, KeycodeTab::Bluetooth);
        picker.select_tab_for_keycode(0x7E01);
        assert_eq!(picker.selected_tab, KeycodeTab::Custom);

        picker.custom_keycodes.clear();
        assert!(!picker.visible_vial_tabs().contains(&KeycodeTab::Bluetooth));
    }

    #[test]
    fn rmk_macro_ext_guard_hides_layer_macro_choices_and_explains_why() {
        let picker = KeycodePicker {
            supports_macro_ext_keycodes: false,
            macro_ext_keycodes_disabled_reason: Some(
                MacroExtKeycodesDisabledReason::RmkVialMacroExtUnsupported,
            ),
            ..Default::default()
        };

        assert!(!picker.binding_support(0x5240.into(), BindingTarget::Macro).is_supported());
        assert!(picker
            .macro_ext_keycodes_notice(crate::i18n::Language::English)
            .expect("RMK notice should be present")
            .contains("RMK"));
    }

    #[test]
    fn pending_modifier_picker_uses_shared_basic_and_symbols_tabs() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::Queryable;

        let mut picker = english_picker();
        assert!(picker.begin_picker_phase(PickerPhase::ModifierKey { base: 0x0100 }));
        let mut harness = open_picker_harness(picker);
        harness.get_by_role_and_label(Role::Tab, "Basic");
        harness.get_by_role_and_label(Role::Tab, "Symbols").click();
        harness.run();
        assert_eq!(harness.state().selected_tab, KeycodeTab::Symbols);
        assert_eq!(harness.state().modifier_key_base(), Some(0x0100));
        assert!(harness.state().result.is_none());
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Use a physical key")
            .click();
        harness.run();
        harness.key_press(egui::Key::A);
        harness.run();
        assert_eq!(harness.state().result, Some(0x0104.into()));
    }

    #[test]
    fn mod_key_choices_include_paired_ctrl_gui_from_shared_inventory() {
        let expected_label = format!("C+{}/key", crate::keycode::gui_sym());
        let choice = mod_key_choices().into_iter()
            .find(|choice| choice.left_value == 0x0900)
            .expect("Ctrl+GUI Mod+Key choice should be available");
        assert_eq!(choice.right_value, Some(0x1900));
        assert_eq!(choice.label, expected_label);
    }

    #[test]
    fn shifted_symbols_are_available_to_mod_key_pickers() {
        let picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Regular { modifiers: true }, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            ..Default::default()
        };

        for value in [0x0222, 0x022E] {
            let keycode = KEYCODES
                .iter()
                .find(|keycode| keycode.value == value)
                .expect("shifted symbol should exist in the shared keycode catalog");
            assert!(is_mod_key_tap_key_choice(keycode));
            assert!(picker.pending_quantum_key_supported(keycode, false));
            assert!(picker.pending_quantum_key_supported(keycode, true));
            assert!(picker.regular_key_choice_allowed(keycode));
        }
    }

    #[test]
    fn macros_can_be_tap_actions_without_truncating_the_slot() {
        use rmk_types::action::{Action, KeyAction};
        use rmk_types::modifier::ModifierCombination;
        for (base, hold) in [
            (0x3100, Action::Modifier(ModifierCombination::RCTRL)),
            (0x4300, Action::LayerOn(3)),
        ] {
            let mut picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
                supports_rmk_native_key_actions: true,
                supports_macro: true,
                macro_count: 6,
                layer_count: 4,
                ..Default::default()
            };
            picker.finish_quantum_pending_key(base, 0x7705, true);
            let action = KeyAction::TapHold(Action::TriggerMacro(5), hold, Default::default());
            assert_eq!(picker.result, Some(action.into()));
            assert_eq!(
                crate::rmk_native::rmk_macro_tap_hold_parts(action),
                Some((0x7705, base))
            );
            picker.select_tab_for_binding(action.into());
            assert_eq!(picker.selected_tab, KeycodeTab::Modifiers);
        }
    }

    #[test]
    fn macro_tap_hold_requires_native_support_for_the_target() {
        for (supported, allowed) in [(false, false), (true, false), (false, true)] {
            let mut picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: allowed }, phase: PickerPhase::TapKey { base: 0x2100, original: None }, suspended: None }),
                supports_rmk_native_key_actions: supported,
                ..Default::default()
            };
            picker.finish_quantum_pending_key(0x2100, 0x7705, true);
            assert!(picker.result.is_none());
            assert!(picker.is_open());
            assert_eq!(picker.tap_key_base(), Some(0x2100));
        }
    }

    #[test]
    fn retargeting_macro_layer_tap_to_a_shifted_key_keeps_the_layer() {
        use rmk_types::action::{Action, KeyAction};
        use rmk_types::keycode::HidKeyCode;
        use rmk_types::modifier::ModifierCombination;
        let original = KeyAction::TapHold(
            Action::TriggerMacro(5),
            Action::LayerOn(3),
            Default::default(),
        );
        let mut picker = KeycodePicker {
            supports_rmk_native_key_actions: true,
            supports_macro: true,
            macro_count: 6,
            layer_count: 4,
            ..Default::default()
        };
        picker.open_full_key_picker(KeycodeTab::Modifiers);
        picker.set_native_endpoint_permission(true);
        assert!(picker.begin_picker_phase(PickerPhase::TapKey {
            base: 0x4300,
            original: Some(original.into()),
        }));
        assert!(picker.assign_picker_binding(0x0222.into()));
        assert_eq!(
            picker.result,
            Some(
                KeyAction::TapHold(
                    Action::KeyWithModifier(HidKeyCode::from(0x22), ModifierCombination::LSHIFT),
                    Action::LayerOn(3),
                    Default::default(),
                )
                .into()
            )
        );
    }

    #[test]
    fn shifted_mod_tap_uses_lossless_rmk_action_when_supported() {
        use rmk_types::action::{Action, KeyAction};
        use rmk_types::keycode::HidKeyCode;
        use rmk_types::modifier::ModifierCombination;

        let mut picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            ..Default::default()
        };
        picker.finish_quantum_pending_key(0x2100, 0x0227, true);

        assert_eq!(
            picker.result,
            Some(
                KeyAction::TapHold(
                    Action::KeyWithModifier(HidKeyCode::Kc0, ModifierCombination::LSHIFT),
                    Action::Modifier(ModifierCombination::LCTRL),
                    Default::default(),
                )
                .into()
            )
        );

        assert!(!picker.is_open());
        picker.open_full_key_picker(KeycodeTab::Modifiers);
        picker.set_native_endpoint_permission(true);
        picker.finish_quantum_pending_key(0x3100, 0x022F, true);
        assert_eq!(
            picker.result,
            Some(
                KeyAction::TapHold(
                    Action::KeyWithModifier(HidKeyCode::LeftBracket, ModifierCombination::LSHIFT,),
                    Action::Modifier(ModifierCombination::RCTRL),
                    Default::default(),
                )
                .into()
            )
        );
    }

    #[test]
    fn native_mod_tap_reopens_on_the_modifiers_tab() {
        use rmk_types::action::{Action, KeyAction};
        use rmk_types::keycode::HidKeyCode;
        use rmk_types::modifier::ModifierCombination;

        let mut picker = KeycodePicker::default();
        picker.select_tab_for_binding(
            KeyAction::TapHold(
                Action::KeyWithModifier(HidKeyCode::LeftBracket, ModifierCombination::LSHIFT),
                Action::Modifier(ModifierCombination::RCTRL),
                Default::default(),
            )
            .into(),
        );

        assert_eq!(picker.selected_tab, KeycodeTab::Modifiers);
    }

    #[test]
    fn native_tap_hold_retarget_preserves_profile_for_macro_and_shifted_taps() {
        use crate::keyboard::{KeyBinding, VialMorseProfile};
        use rmk_types::action::Action;
        use rmk_types::keycode::HidKeyCode;
        use rmk_types::modifier::ModifierCombination;
        let hold = Action::LayerOn(3);
        let profile = VialMorseProfile {
            raw: (1u64 << 45) | 180,
            index: 7,
        };
        for (value, tap) in [
            (0x7706, Action::TriggerMacro(6)),
            (
                0x0222,
                Action::KeyWithModifier(HidKeyCode::from(0x22), ModifierCombination::LSHIFT),
            ),
        ] {
            let mut picker = KeycodePicker {
                supports_rmk_native_key_actions: true,
                supports_macro: true,
                macro_count: 7,
                layer_count: 4,
                ..Default::default()
            };
            picker.open_full_key_picker(KeycodeTab::Modifiers);
            picker.set_native_endpoint_permission(true);
            let original = KeyBinding::VialTapHold {
                tap: Action::TriggerMacro(5), hold, profile,
            };
            assert!(picker.begin_picker_phase(PickerPhase::TapKey { base: 0x4300, original: Some(original) }));
            assert!(picker.assign_picker_binding(KeyBinding::Vial(value)));
            assert_eq!(
                picker.result,
                Some(KeyBinding::VialTapHold { tap, hold, profile })
            );
            let Some(KeyBinding::VialTapHold { hold: actual_hold, profile: actual_profile, .. }) = picker.result else {
                panic!("retarget must retain the native wire payload");
            };
            assert_eq!(actual_hold, hold);
            assert_eq!(actual_profile, profile);
            assert!(picker.original_tap_hold().is_none());
            assert!(!picker.is_open());
        }
    }

    #[test]
    fn cancelled_native_tap_hold_retarget_does_not_leak_into_a_new_binding() {
        use crate::keyboard::{KeyBinding, VialMorseProfile};
        use rmk_types::action::{Action, KeyAction};
        for escape in [false, true] {
            let mut picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: false }, phase: PickerPhase::TapKey { base: 0x4300, original: Some(KeyBinding::VialTapHold {
                    tap: Action::TriggerMacro(5),
                    hold: Action::LayerOn(3),
                    profile: VialMorseProfile {
                        raw: (1u64 << 45) | 180,
                        index: 7,
                    },
                }) }, suspended: None }),
                ..Default::default()
            };
            if escape {
                let ctx = egui::Context::default();
                let _ = crate::app::discard_texture_deltas(ctx.run_ui(
                    egui::RawInput {
                        events: vec![egui::Event::Key {
                            key: Key::Escape,
                            physical_key: Some(Key::Escape),
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        ..Default::default()
                    },
                    |_ui| {
                        picker.show(
                            &ctx,
                            DeferredPickerDataState::Ready,
                            DeferredPickerDataState::Ready,
                        )
                    },
                ));
            } else {
                picker.close_from_backdrop();
            }
            assert!(picker.original_tap_hold().is_none());
            assert!(picker.result.is_none());
            picker.open_full_key_picker(KeycodeTab::Modifiers);
            picker.supports_rmk_native_key_actions = true;
            picker.supports_macro = true;
            picker.macro_count = 7;
            picker.layer_count = 4;
            picker.set_native_endpoint_permission(true);
            picker.begin_picker_phase(PickerPhase::TapKey { base: 0x4200, original: None });
            picker.finish_quantum_pending_key(0x4200, 0x7706, true);
            assert_eq!(
                picker.result,
                Some(
                    KeyAction::TapHold(
                        Action::TriggerMacro(6),
                        Action::LayerOn(2),
                        Default::default(),
                    )
                    .into()
                )
            );
        }
    }

    #[test]
    fn gui_chord_mod_tap_retarget_preserves_held_modifiers() {
        for (base, tap_key, expected) in [(0x2900, 0x0005, 0x2905), (0x2A00, 0x0006, 0x2A06)] {
            let mut picker = KeycodePicker::default();
            picker.open_full_key_picker(KeycodeTab::Modifiers);
            picker.finish_quantum_pending_key(base, tap_key, true);

            assert_eq!(picker.result, Some(expected.into()));
        }
    }

    #[test]
    fn beta7_generated_outputs_match_the_editor_for_every_keycode() {
        let mut picker = exact_ak820_picker(crate::ak820::ImageContract::CurrentMain);
        picker.supports_tap_dance = true;
        picker.tap_dance_entries.push(Default::default());
        let source = Ak820KeycodeSource::Matrix;
        for target in [BindingTarget::ComboOutput, BindingTarget::TapDance] {
            for code in 0..=u16::MAX {
                assert_eq!(
                    picker
                        .ak820_binding_support(code.into(), target, source)
                        .is_supported(),
                    crate::ak820_storage::generated_output(code),
                    "{target:?} {code:#06x}",
                );
            }
            for code in 0xcdu16..=0xdf {
                assert!(picker
                    .ak820_binding_support(code.into(), target, source)
                    .is_supported());
                let expanded = crate::ak820_current::EXPANDED_ACTIONS;
                assert_eq!(
                    picker.ak820_binding_support((code | 0x100).into(), target, source).is_supported(),
                    expanded
                );
                assert_eq!(
                    picker.ak820_binding_support(code.into(), BindingTarget::ComboTrigger, source).is_supported(),
                    expanded
                );
                assert!(!picker.ak820_binding_support(
                    (code | 0x100).into(), BindingTarget::ComboTrigger, source
                ).is_supported());
            }
        }
    }

    #[test]
    fn ak820_override_admission_requires_feature_and_destination_grammar() {
        let mut picker = exact_ak820_picker(crate::ak820::ImageContract::Beta3(
            crate::app::ak820_profile::ProfileId::Main,
        ));
        let source = Ak820KeycodeSource::Matrix;
        assert!(picker.ak820_binding_support(4.into(), BindingTarget::OverrideTrigger, source).is_supported());
        assert!(!picker.ak820_binding_support(0x0104.into(), BindingTarget::OverrideTrigger, source).is_supported());
        assert!(picker.ak820_binding_support(0x0104.into(), BindingTarget::OverrideReplacement, source).is_supported());
        assert!(!picker.ak820_binding_support(0x4104.into(), BindingTarget::OverrideReplacement, source).is_supported());
        picker.ak820_key_overrides_supported = false;
        assert!(!picker.ak820_binding_support(4.into(), BindingTarget::OverrideTrigger, source).is_supported());
    }

    #[test]
    fn ak820_macro_picker_uses_each_step_source_for_final_assignment() {
        let mut picker = KeycodePicker {
            ak820_profile: true,
            ak820_keycodes: Some(BTreeMap::from([
                (Ak820KeycodeSource::Matrix, BTreeSet::from([4, 5])),
                (Ak820KeycodeSource::MacroTap, BTreeSet::from([4])),
                (Ak820KeycodeSource::MacroDown, BTreeSet::from([5])),
                (Ak820KeycodeSource::MacroUp, BTreeSet::from([4])),
            ])),
            macro_count: 1,
            supports_macro: true,
            macro_actions: vec![vec![MacroAction::Tap(4), MacroAction::Down(5), MacroAction::Up(4)]],
            ..Default::default()
        };
        for (index, accepted, rejected) in [(0, 4, 5), (1, 5, 4), (2, 4, 5)] {
            picker.open_macro_step_picker(0, index);
            assert!(picker.picker_value_supported(accepted));
            assert!(!picker.picker_value_supported(rejected));
            assert!(!picker.assign_picker_binding(rejected.into()));
            picker.reset_picker_session();
        }
    }

    #[test]
    fn beta1_offline_picker_uses_profile_and_assignment_source_allowlists() {
        use std::collections::{BTreeMap, BTreeSet};

        let mut picker = KeycodePicker {
            ak820_profile: true,
            ak820_keycodes: Some(BTreeMap::from([
                (
                    Ak820KeycodeSource::Matrix,
                    BTreeSet::from([0x00CD, 0x0004]),
                ),
                (Ak820KeycodeSource::Encoder, BTreeSet::from([0x0004])),
            ])),
            ..Default::default()
        };

        picker.open_full_key_picker(KeycodeTab::Basic);
        assert!(picker.picker_value_supported(0x00CD));
        picker.set_ak820_source(Ak820KeycodeSource::Encoder);
        picker.set_assignment_target(BindingTarget::Encoder);
        assert!(!picker.picker_value_supported(0x00CD));
        assert!(picker.picker_value_supported(0x0004));
        assert!(!picker.picker_value_supported(0x7C58));
    }

    #[test]
    fn key_override_trigger_picker_accepts_qmk_and_rmk_fork_dual_role_values() {
        for supports_rmk_native_key_actions in [false, true] {
            let mut picker = KeycodePicker {
                action_firmware: crate::action_support::FirmwareFamily::Qmk,
                supports_rmk_native_key_actions,
                layer_count: 2,
                ..Default::default()
            };

            picker.open_key_override_trigger_picker(0x4104);

            assert!(picker.is_open());
            assert!(!picker.regular_grammar().is_some());
            assert_eq!(picker.selected_tab, KeycodeTab::Modifiers);
            assert!(!picker.native_endpoint_permission());
            for value in [0x2204, 0x4104] {
                assert!(picker.picker_value_supported(value));
            }
            for value in [0x0000, 0x0001, 0x00E0, 0x00E7] {
                assert!(!picker.picker_value_supported(value));
            }

            picker.assign_keycode_value(0x00E1);
            assert!(picker.result.is_none());
            assert!(picker.is_open());

            // RMK Fork's Vial adapter converts this shared wire value to
            // KeyAction::TapHold on-device; Entropy must not collapse it to zero.
            picker.finish_quantum_pending_key(0x2200, 0x0004, true);
            assert_eq!(picker.result, Some(0x2204.into()));
        }
    }

    #[test]
    fn ordinary_full_picker_resets_key_override_trigger_policy() {
        let mut picker = KeycodePicker::default();
        picker.open_key_override_trigger_picker(0);
        assert!(!picker.picker_value_supported(0x00E1));

        picker.open_full_key_picker(KeycodeTab::Basic);
        assert!(picker.picker_value_supported(0x00E1));
    }

    #[test]
    fn magic_picker_rows_and_assignment_follow_the_target_bitmap() {
        let mut picker = KeycodePicker::default();
        picker.magic_keycodes = 1;
        picker.open_full_key_picker(KeycodeTab::Special);

        assert!(picker.picker_value_supported(0x7000));
        assert!(!picker.picker_value_supported(0x7001));
        assert!(picker
            .cached_tab_rows(KeycodeTab::Special)
            .iter()
            .any(|row| row.action == PickerAction::Assign(0x7000.into())));
        assert!(!picker
            .cached_tab_rows(KeycodeTab::Special)
            .iter()
            .any(|row| row.action == PickerAction::Assign(0x7001.into())));

        picker.assign_keycode_value(0x7001);
        assert!(picker.result.is_none());
        assert!(picker.is_open());
        picker.assign_keycode_value(0x7000);
        assert_eq!(picker.result, Some(0x7000.into()));
    }
}

#[cfg(test)]
mod version_compat_numero_tests {
    use super::*;
    #[test]
    fn extended_russian_letter_authoring_and_cache_follow_device_capability() {
        let mut picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            supports_universal_symbols: true,
            supports_universal_russian_letters: true,
            ..Default::default()
        };
        let old = picker.row_fingerprint();
        for id in 0xB5..=0xB7 {
            let binding = crate::universal_symbols::binding(id);
            assert!(!picker.cached_tab_rows(KeycodeTab::Special).iter().any(|r| r.action == PickerAction::Assign(binding)));
            picker.perform_picker_action(PickerAction::Assign(binding));
            assert!(picker.result.is_none());
        }
        picker.supports_extended_russian_letters = true;
        assert_ne!(old, picker.row_fingerprint());
        for id in 0xB5..=0xB7 {
            assert!(picker.is_open());
            let binding = crate::universal_symbols::binding(id);
            assert!(picker.cached_tab_rows(KeycodeTab::Special).iter().any(|r| r.action == PickerAction::Assign(binding)));
            picker.perform_picker_action(PickerAction::Assign(binding));
            assert_eq!(picker.result.take(), Some(binding));
            assert!(!picker.is_open());
            picker.open_full_key_picker(KeycodeTab::Special);
            picker.set_native_endpoint_permission(true);
        }
        picker.supports_extended_russian_letters = false;
        assert!(!picker.cached_tab_rows(KeycodeTab::Special).iter().any(|r| r.action == PickerAction::Assign(crate::universal_symbols::binding(0xB5))));
    }

    #[test]
    fn version_compat_numero_authoring_and_cache_follow_device_changes() {
        let mut picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            supports_universal_symbols: true,
            ..Default::default()
        };
        let numero = crate::universal_symbols::binding(180);
        picker.perform_picker_action(PickerAction::Assign(numero));
        assert!(picker.result.is_none());
        let old = picker.row_fingerprint();
        picker.supports_universal_numero = true;
        assert_ne!(old, picker.row_fingerprint());
        assert!(picker
            .cached_tab_rows(KeycodeTab::UniversalSymbols)
            .iter()
            .any(|r| r.action == PickerAction::Assign(numero)));
        picker.perform_picker_action(PickerAction::Assign(numero));
        assert_eq!(picker.result, Some(numero));
        picker.supports_universal_numero = false;
        assert!(!picker
            .cached_tab_rows(KeycodeTab::UniversalSymbols)
            .iter()
            .any(|r| r.action == PickerAction::Assign(numero)));
    }
    #[test]
    fn version_compat_old_broad_bit_does_not_offer_numero() {
        let picker = KeycodePicker {
            session: Some(PickerSession { destination: PickerDestination::External { target: BindingTarget::Key, grammar: PickerGrammar::Full, native_endpoint: true }, phase: PickerPhase::Action, suspended: None }),
            supports_rmk_native_key_actions: true,
            supports_universal_numero: false,
            supports_universal_symbols: true,
            ..Default::default()
        };
        assert!(!picker
            .tab_rows(KeycodeTab::UniversalSymbols)
            .iter()
            .any(|r| r.action == PickerAction::Assign(crate::universal_symbols::binding(180))));
        assert!(picker
            .tab_rows(KeycodeTab::UniversalSymbols)
            .iter()
            .any(|r| r.action == PickerAction::Assign(crate::universal_symbols::binding(144))));
    }
}


fn picker_tab_label(language: crate::i18n::Language, tab: KeycodeTab) -> &'static str {
    tr_picker(language, tab.i18n_key())
}

fn picker_mod_key_label(base: u16) -> String {
    format!("{}/key", picker_modifier_label_from_bits(base >> 8))
}

#[derive(Clone, Debug, PartialEq)]
struct ModKeyChoice {
    label: String,
    left_value: u16,
    right_value: Option<u16>,
    mod_name: String,
}

// All picker surfaces share the same protocol-derived modifier inventory.
fn mod_key_choices() -> Vec<ModKeyChoice> {
    keycode_picker_constructors::modifier_mask_pairs()
        .map(|(left, right)| ModKeyChoice {
            label: picker_mod_key_label(left << 8),
            left_value: left << 8,
            right_value: Some(right << 8),
            mod_name: keycode_picker_constructors::modifier_name(left, gui_label(false)),
        })
        .collect()
}

fn picker_mod_tap_label(base: u16) -> String {
    format!(
        "Hold {}/key",
        picker_modifier_label_from_bits((base >> 8) & 0x1F)
    )
}

fn picker_modifier_label_from_bits(mods: u16) -> String {
    keycode_picker_constructors::modifier_caption(mods, crate::keycode::gui_sym())
}

fn is_bluetooth_custom_keycode(name: &str, label: &str, title: &str) -> bool {
    let name = name.trim().to_ascii_uppercase();
    let description = format!("{label} {title}").to_ascii_lowercase();
    let numbered_profile = name
        .strip_prefix("BT")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_digit()));

    numbered_profile
        || name.starts_with("BT_")
        || name.ends_with("_BT")
        || matches!(name.as_str(), "USB_OUT" | "AUTO_OUT")
        || (name == "SWITCH"
            && description.contains("usb")
            && (description.contains("bluetooth") || description.contains("ble")))
}

fn picker_action_label(label: &str) -> String {
    match label {
        "Brightness -" => "Bright\n-".to_string(),
        "Brightness +" => "Bright\n+".to_string(),
        "Saturation -" => "Sat\n-".to_string(),
        "Saturation +" => "Sat\n+".to_string(),
        "Hue -" => "Hue\n-".to_string(),
        "Hue +" => "Hue\n+".to_string(),
        "Speed -" => "Speed\n-".to_string(),
        "Speed +" => "Speed\n+".to_string(),
        "Effect -" => "Effect\n-".to_string(),
        "Effect +" => "Effect\n+".to_string(),
        "Prev Mode" => "Mode\nPrev".to_string(),
        "Next Mode" => "Mode\nNext".to_string(),
        other => other.to_string(),
    }
}

impl Default for KeycodePicker {
    fn default() -> Self {
        Self {
            session: None,
            action_firmware: crate::action_support::FirmwareFamily::Unknown,
            action_evidence: Default::default(),
            lighting_backend: crate::action_support::LightingBackend::Unknown,
            selected_tab: KeycodeTab::Basic,
            basic_layout: BasicPickerLayout::Qwerty,
            search: PickerSearch::default(),
            row_cache: RowCache::default(),
            result: None,
            custom_keycodes: vec![],
            value_policy: PickerValuePolicy::Any,
            advanced_macro_layer: None,
            ak820_profile: false,
            ak820_combo_caps_word: false,
            ak820_key_overrides_supported: false,
            ak820_image: None,
            #[cfg(test)]
            ak820_keycodes: None,
            ak820_source: Ak820KeycodeSource::Matrix,
            ak820_contract_revision: 0,
            supports_compact_leader: false,
            supports_compact_dynamic_macros: false,
            supports_rgb: false,
            supports_macro: false,
            supports_tap_dance: false,
            supports_mouse_keys: false,
            supports_combo: false,
            supports_auto_shift: false,
            supports_caps_word: false,
            supports_repeat_key: false,
            supports_alt_repeat_key: false,
            supports_layer_lock: false,
            supports_persistent_default_layer: false,
            supports_macro_ext_keycodes: false,
            supports_universal_macros: false,
            supports_rmk_native_key_actions: false,
            supports_universal_numero: false,
            supports_universal_symbols: false,
            supports_universal_russian_letters: false,
            supports_extended_russian_letters: false,
            supports_rmk_native_combo_output: false,
            supports_rmk_native_tap_dance_actions: false,
            magic_keycodes: 0,
            rynk_board: false,
            macro_ext_keycodes_disabled_reason: None,
            layer_names: (0..16).map(|i| i.to_string()).collect(),
            layer_count: 0,
            layer_has_content: vec![true; 16],
            macro_inline_selected: None,
            macro_count: 0,
            tap_dance_entries: vec![],
            tap_dance_names: vec![],
            tap_dance_descriptions: vec![],
            tap_dance_metadata_dirty: false,
            tap_dance_undo_stack: vec![],
            defer_tap_dance: false,
            pending_tap_dance: None,
            tap_dance_editor_open: None,
            tap_dance_dirty: false,
            tap_dance_synced_entries: vec![],
            macro_texts: vec![Vec::new(); 16],
            macro_names: vec![String::new(); 16],
            macro_descriptions: vec![String::new(); 16],
            macro_metadata_dirty: false,
            macro_actions: vec![vec![]; 16],
            macro_append_reveal: None,
            macro_undo_stack: Vec::new(),
            macro_clipboard: None,
            macro_text_ascii_replaced: None,
            macro_text_editor: None,
            macros_dirty: false,
            macro_edit_revision: 0,
            macro_attempted_revision: None,
            popup_state: PopupState::default(),
            language: crate::i18n::default_language(),
            key_legend_layout: KeyLegendLayout::default(),
            show_shifted_number_symbols: true,
            deferred_retry_tab: None,
        }
    }
}

impl KeycodePicker {
    pub(crate) fn has_open_modal(&self) -> bool {
        self.is_open() || self.macro_text_editor.is_some()
    }

    pub(crate) fn mark_macros_dirty(&mut self) {
        self.macros_dirty = true;
        self.macro_edit_revision = self.macro_edit_revision.wrapping_add(1);
        self.macro_attempted_revision = None;
    }

    pub(crate) fn mark_macros_clean(&mut self) {
        self.macros_dirty = false;
        self.macro_attempted_revision = None;
    }

    fn universal_symbols_available(&self) -> bool {
        self.native_universal_symbols_available()
            || self.custom_keycodes.iter().any(|(name, label, title, value)| {
                self.picker_value_supported(*value)
                    && self.custom_keycode_tab(name, label, title) == KeycodeTab::UniversalSymbols
            })
    }

    fn native_universal_symbols_available(&self) -> bool {
        self.context_universal_symbols_available()
    }

    fn universal_russian_letters_available(&self) -> bool {
        self.context_universal_letters_available()
    }

    fn picker_keycode_tooltip(
        &self,
        value: u16,
        custom_pairs: &[crate::keyboard::CustomKeycode],
    ) -> String {
        self.ak820_description(value)
            .unwrap_or_else(|| keycode_tooltip(value, custom_pairs, &self.layer_names))
    }

    pub(crate) fn ak820_label_language(&self) -> Option<crate::i18n::Language> {
        (self.ak820_profile && self.ak820_image == Some(crate::ak820::ImageContract::CurrentMain))
            .then_some(self.language)
    }

    pub(crate) fn ak820_control(&self, value: u16) -> Option<&'static crate::ak820_actions::Control> {
        self.ak820_label_language()?;
        crate::ak820_actions::control(value)
    }

    pub(crate) fn ak820_label(&self, value: u16) -> Option<String> {
        crate::ak820_actions::label(value, self.ak820_label_language()?)
    }

    pub(crate) fn ak820_description(&self, value: u16) -> Option<String> {
        crate::ak820_actions::description(value, self.ak820_label_language()?, &self.layer_names)
    }

    pub(crate) fn picker_value_supported(&self, value: u16) -> bool {
        self.picker_binding_in_context(crate::keyboard::KeyBinding::Vial(value))
            .is_some()
    }

    fn ak820_source_supports(&self, value: u16, source: Ak820KeycodeSource) -> bool {
        #[cfg(test)]
        if let Some(allowlists) = &self.ak820_keycodes {
            return allowlists.get(&source).is_some_and(|allowed| allowed.contains(&value));
        }
        self.ak820_image.is_some_and(|image| image.assignable(value, source))
    }

    fn assign_keycode_value(&mut self, value: u16) {
        self.assign_picker_binding(crate::keyboard::KeyBinding::Vial(value));
    }

    /// One commit route for rows, search, physical keys, and composed actions.
    pub(crate) fn assign_picker_binding(&mut self, binding: crate::keyboard::KeyBinding) -> bool {
        use crate::keyboard::KeyBinding;
        let Some(destination) = self.picker_destination() else { return false; };
        let Some(candidate) = self.picker_binding_in_context(binding) else { return false; };
        let final_binding = match self.picker_phase() {
            Some(PickerPhase::ModifierKey { base }) => {
                let KeyBinding::Vial(value) = candidate else { return false; };
                let Some(binding) = self.quantum_pending_binding(base, value, false) else { return false; };
                binding
            }
            Some(PickerPhase::TapKey { base, .. }) => {
                let KeyBinding::Vial(value) = candidate else { return false; };
                let Some(binding) = self.quantum_pending_binding(base, value, true) else { return false; };
                binding
            }
            Some(PickerPhase::Action | PickerPhase::Layer { .. } | PickerPhase::ResourceSlots(_)) => candidate,
            None => return false,
        };
        if !self.binding_support(final_binding, self.picker_assignment_target()).is_supported() { return false; }
        match destination {
            PickerDestination::MacroStep { slot, action } => {
                let KeyBinding::Vial(value) = final_binding else { return false; };
                if self.macro_key_pick_kind(slot, action).is_none() { return false; }
                self.set_macro_key_pick_value(slot, action, value);
            }
            PickerDestination::MacroAppend { slot, at, kind } => {
                let KeyBinding::Vial(value) = final_binding else { return false; };
                self.append_macro_key_step(slot, at, kind, value);
            }
            PickerDestination::TapDanceField { slot, field } => {
                if slot >= self.tap_dance_entries.len() { return false; }
                match final_binding {
                    KeyBinding::Vial(value) => self.set_tap_dance_field(slot, field.wire(), value),
                    binding => self.set_tap_dance_binding(slot, field.wire(), binding),
                }
            }
            PickerDestination::External { .. } => self.result = Some(final_binding),
        }
        self.finish_picker_session();
        true
    }

    fn macro_key_pick_kind(&self, macro_idx: usize, action_idx: usize) -> Option<MacroKeyPickKind> {
        self.macro_actions
            .get(macro_idx)
            .and_then(|actions| actions.get(action_idx))
            .and_then(|action| match action {
                MacroAction::Tap(_) => Some(MacroKeyPickKind::Tap),
                MacroAction::Down(_) => Some(MacroKeyPickKind::Down),
                MacroAction::Up(_) => Some(MacroKeyPickKind::Up),
                _ => None,
            })
    }

    fn set_macro_key_pick_value(&mut self, macro_idx: usize, action_idx: usize, value: u16) {
        let target = match self.macro_key_pick_kind(macro_idx, action_idx) {
            Some(MacroKeyPickKind::Tap) => BindingTarget::Macro,
            Some(MacroKeyPickKind::Down | MacroKeyPickKind::Up) => BindingTarget::MacroHold,
            None => return,
        };
        if !self.binding_support(value.into(), target).is_supported() { return; }
        let mut changed = false;
        if let Some(MacroAction::Tap(kc) | MacroAction::Down(kc) | MacroAction::Up(kc)) = self
            .macro_actions
            .get_mut(macro_idx)
            .and_then(|actions| actions.get_mut(action_idx))
        {
            changed = *kc != value;
            *kc = value;
        }
        if changed {
            self.encode_macro(macro_idx);
            self.mark_macros_dirty();
        }
    }


    fn macro_ext_keycodes_notice(&self, language: crate::i18n::Language) -> Option<&'static str> {
        match self.macro_ext_keycodes_disabled_reason? {
            MacroExtKeycodesDisabledReason::RmkVialMacroExtUnsupported => match language {
                crate::i18n::Language::Russian => Some(
                    "RMK сейчас не выполняет Vial extended macro keycodes. Действия слоев в macro отключены, чтобы не сохранять macro, которые не сработают на клавиатуре.",
                ),
                crate::i18n::Language::English => Some(
                    "RMK currently does not execute Vial extended macro keycodes. Layer actions in macros are disabled to avoid saving macros that will not work on the keyboard.",
                ),
            },
        }
    }

    fn layer_action_operations(&self, kind: MacroKeyPickKind) -> Vec<(u16, &'static str)> {
        crate::action_support::LAYER_OPERATIONS.iter()
            .filter(|op| match kind {
                MacroKeyPickKind::Tap => op.tap_macro,
                MacroKeyPickKind::Down | MacroKeyPickKind::Up => op.held_macro,
            })
            .filter(|op| op.base != 0x52E0 || self.supports_persistent_default_layer)
            .map(|op| (op.base, op.name))
            .collect()
    }

    fn quantum_pending_binding(
        &self,
        base: u16,
        key_value: u16,
        is_mt: bool,
    ) -> Option<crate::keyboard::KeyBinding> {
        let is_macro = (0x7700..=0x77FF).contains(&key_value);
        let native_tap_hold = is_mt
            && self.supports_rmk_native_key_actions
            && self.native_context_actions_available();
        if is_mt && (is_macro || self.original_tap_hold().is_some()) && !native_tap_hold {
            return None;
        }
        let binding = if native_tap_hold
            && (self.original_tap_hold().is_some()
                || is_macro
                || (0x0100..0x2000).contains(&key_value))
        {
            use crate::keyboard::KeyBinding;
            use rmk_types::action::{Action, KeyAction};
            use rmk_types::keycode::HidKeyCode;
            use rmk_types::modifier::ModifierCombination;
            let tap = if is_macro {
                Action::TriggerMacro((key_value - 0x7700) as u8)
            } else {
                Action::KeyWithModifier(
                    HidKeyCode::from((key_value & 0x00FF) as u8),
                    ModifierCombination::from_packed_bits((key_value >> 8) as u8),
                )
            };
            match self.original_tap_hold() {
                Some(KeyBinding::VialTapHold { hold, profile, .. }) => {
                    KeyBinding::VialTapHold { tap, hold, profile }
                }
                Some(KeyBinding::Rmk(KeyAction::TapHold(_, hold, profile))) => {
                    KeyAction::TapHold(tap, hold, profile).into()
                }
                Some(KeyBinding::Rynk(rmk_types_rynk::action::KeyAction::TapHold(_, hold, profile))) => {
                    let rmk_types_rynk::action::KeyAction::Single(tap) =
                        crate::rynk::keycode::binding_action(KeyBinding::Vial(key_value)).ok()?
                    else { return None; };
                    KeyBinding::Rynk(rmk_types_rynk::action::KeyAction::TapHold(tap, hold, profile))
                }
                _ => {
                    let hold = if base & 0xF000 == 0x4000 {
                        Action::LayerOn(((base >> 8) & 0x0F) as u8)
                    } else {
                        Action::Modifier(ModifierCombination::from_packed_bits(
                            ((base >> 8) & 0x1F) as u8,
                        ))
                    };
                    KeyAction::TapHold(tap, hold, Default::default()).into()
                }
            }
        } else {
            crate::keyboard::KeyBinding::Vial(base | key_value)
        };
        if !self
            .binding_support(binding, self.picker_assignment_target())
            .is_supported()
        {
            return None;
        }
        Some(binding)
    }

    #[cfg(test)]
    fn finish_quantum_pending_key(&mut self, base: u16, key_value: u16, is_mt: bool) {
        let phase = if is_mt {
            PickerPhase::TapKey { base, original: self.original_tap_hold() }
        } else { PickerPhase::ModifierKey { base } };
        if self.begin_picker_phase(phase) { self.assign_keycode_value(key_value); }
    }

    fn pending_quantum_key_supported(
        &self,
        keycode: &crate::keycode::Keycode,
        is_mt: bool,
    ) -> bool {
        (is_8bit_tap_key_choice(keycode) && !matches!(keycode.category, KeycodeCategory::Modifier))
            || (is_shifted_hid_key_choice(keycode)
                && (!is_mt
                    || (self.supports_rmk_native_key_actions
                        && self.native_endpoint_permission())))
    }

    pub(crate) fn set_ak820_source(&mut self, source: Ak820KeycodeSource) {
        self.ak820_source = source;
    }

    pub(crate) fn reset_offline_profile_context(&mut self) {
        self.close_from_backdrop();
        self.result = None;
        self.selected_tab = KeycodeTab::Basic;
        self.macro_inline_selected = None;
        self.macro_undo_stack.clear();
        self.advanced_macro_layer = None;
        self.tap_dance_editor_open = None;
        self.tap_dance_undo_stack.clear();
        self.set_ak820_tap_dance_owner(false);
        self.row_cache = RowCache::default();
        self.search.reset();
        self.popup_state = PopupState::default();
        self.ak820_source = Ak820KeycodeSource::Matrix;
        self.value_policy = PickerValuePolicy::Any;
    }

    pub(crate) fn constrain_ak820_combo_picker(&mut self, output: bool) {
        if self.ak820_profile {
            self.value_policy = if output {
                PickerValuePolicy::Ak820ComboOutput
            } else {
                PickerValuePolicy::Ak820ComboTrigger
            };
        }
    }

    pub(crate) fn constrain_ak820_override_replacement(&mut self) {
        if self.ak820_profile {
            self.value_policy = PickerValuePolicy::Ak820KeyOverrideReplacement;
        }
    }

    pub(crate) fn select_tab_for_keycode(&mut self, value: u16) {
        let custom_keycode = self
            .custom_keycodes
            .iter()
            .find(|(_, _, _, custom_value)| *custom_value == value);
        let preferred_tab = match custom_keycode {
            Some((name, label, title, _)) => self.custom_keycode_tab(name, label, title),
            _ => KeycodeTab::preferred_for_vial_keycode(value, custom_keycode.is_some()),
        };
        self.selected_tab = if self.cached_vial_tab_supported(preferred_tab) {
            preferred_tab
        } else {
            KeycodeTab::Basic
        };
    }

    pub(crate) fn select_tab_for_binding(&mut self, binding: crate::keyboard::KeyBinding) {
        match binding {
            crate::keyboard::KeyBinding::Vial(value) => self.select_tab_for_keycode(value),
            crate::keyboard::KeyBinding::Rmk(rmk_types::action::KeyAction::TapHold(_, _, _)) => {
                self.selected_tab = KeycodeTab::Modifiers
            }
            crate::keyboard::KeyBinding::Rmk(action)
                if crate::universal_symbols::russian_letter_user_id(action).is_some() =>
            {
                self.selected_tab = KeycodeTab::Special
            }
            crate::keyboard::KeyBinding::Rmk(action)
                if crate::universal_symbols::user_id(action).is_some() =>
            {
                self.selected_tab = KeycodeTab::UniversalSymbols
            }
            crate::keyboard::KeyBinding::Rmk(_)
            | crate::keyboard::KeyBinding::VialTapHold { .. } => {
                self.selected_tab = KeycodeTab::Basic
            }
            crate::keyboard::KeyBinding::Rynk(action) => {
                match crate::rynk::native_v1::v1_label_action(action) {
                    Some(action) => self.select_tab_for_binding(action.into()),
                    None => self.selected_tab = KeycodeTab::Basic,
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        macro_data_state: DeferredPickerDataState,
        tap_dance_data_state: DeferredPickerDataState,
    ) {
        self.show_with_keyboard(ctx, macro_data_state, tap_dance_data_state, None);
    }

    pub(crate) fn show_with_keyboard(
        &mut self,
        ctx: &egui::Context,
        macro_data_state: DeferredPickerDataState,
        tap_dance_data_state: DeferredPickerDataState,
        keyboard: Option<PickerKeyboard<'_>>,
    ) -> egui::Rect {
        let active = self.is_open();
        let prior_window = self.popup_state.id(PopupKey::PickerWindow);
        let key_selection = self.macro_step_destination().is_some()
            || self.tap_dance_destination().is_some();
        self.popup_state.begin_frame(PopupKey::PickerWindow, active);
        self.popup_state.begin_frame(PopupKey::PickLayerWindow, self.layer_picker_base().is_some());
        self.popup_state.begin_frame(PopupKey::AdvancedSlotWindow, self.advanced_slot_kind().is_some());
        if !active { return egui::Rect::NOTHING; }
        let invalid = match self.picker_destination() {
            Some(PickerDestination::MacroStep { .. } | PickerDestination::MacroAppend { .. }) => {
                self.macro_destination_kind().is_none()
            }
            Some(PickerDestination::TapDanceField { slot, .. }) => slot >= self.tap_dance_entries.len(),
            _ => false,
        };
        if invalid { self.cancel_picker_selection(false); return egui::Rect::NOTHING; }
        // Numeric layer choice is a builder phase, not another key picker.
        if self.layer_picker_base().is_some() { self.show_pending_picker(ctx); return egui::Rect::NOTHING; }
        let advanced_escape_consumed = self.close_advanced_slot_picker_on_escape(
            self.advanced_slot_kind().is_some() && ctx.input(|input| input.key_pressed(Key::Escape)),
        );
        let keyboard = keyboard
            .as_ref()
            .filter(|_| self.picker_phase() == Some(PickerPhase::Action));
        let just_opened = self.popup_state.id(PopupKey::PickerWindow) != prior_window;
        if keyboard.is_some() && just_opened {
            self.selected_tab = KeycodeTab::CurrentKeyboard;
        }
        // Enter/Space can activate the Add button itself. Don't also treat
        // that opening keystroke as the new step's key.
        let allow_physical_pick = !(just_opened
            && matches!(self.picker_destination(), Some(PickerDestination::MacroAppend { .. })));
        let cover = self.show_vial(
            ctx,
            macro_data_state,
            tap_dance_data_state,
            !advanced_escape_consumed,
            allow_physical_pick,
            keyboard,
        );
        if !key_selection {
            self.show_advanced_slot_picker(ctx);
        }
        cover
    }

    // ─────────────────────────── VIAL PICKER ────────────────────────────────

    fn show_vial(
        &mut self,
        ctx: &egui::Context,
        macro_data_state: DeferredPickerDataState,
        tap_dance_data_state: DeferredPickerDataState,
        allow_escape_close: bool,
        allow_physical_pick: bool,
        keyboard: Option<&PickerKeyboard<'_>>,
    ) -> egui::Rect {
        if self.selected_tab == KeycodeTab::Layers {
            self.selected_tab = KeycodeTab::Modifiers;
        }
        if self.selected_tab == KeycodeTab::Media {
            self.selected_tab = KeycodeTab::Special;
        }

        let selected_supported = if self.selected_tab == KeycodeTab::CurrentKeyboard {
            keyboard.is_some()
        } else {
            self.cached_vial_tab_supported(self.selected_tab)
        };
        if !selected_supported {
            self.selected_tab = self
                .cached_visible_vial_tabs()
                .first()
                .copied()
                .unwrap_or(KeycodeTab::Basic);
        }

        if allow_escape_close && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.search.physical_capture {
                self.search.start_search();
                return egui::Rect::NOTHING;
            }
            // Escape backs out of one composition phase; otherwise it closes
            // the active selection without closing its parent feature editor.
            self.cancel_picker_selection(true);
            return egui::Rect::NOTHING;
        }

        // The same admission/commit path serves physical keys and clicked rows.
        // Capture only after an explicit request and never behind a slot modal.
        let nested = self.macro_step_destination().is_some() || self.tap_dance_destination().is_some();
        if allow_physical_pick
            && self.search.physical_capture
            && !ctx.egui_wants_keyboard_input()
            && (!matches!(self.selected_tab, KeycodeTab::Macro | KeycodeTab::TapDance) || nested)
            && self.advanced_slot_kind().is_none()
        {
            let events = ctx.input(|input| input.events.clone());
            for event in events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                {
                    if key != Key::Escape {
                        if let Some(value) = egui_key_to_qmk(key, modifiers) {
                            if self.assign_picker_binding(crate::keyboard::KeyBinding::Vial(value))
                            {
                                return egui::Rect::NOTHING;
                            }
                        }
                    }
                }
            }
        }

        let mut opaque = egui::Rect::NOTHING;
        let mut still_open = true;
        let picker_size = key_picker_main_size(ctx);
        let slot_states = SlotDataStates {
            macro_state: macro_data_state,
            tap_dance_state: tap_dance_data_state,
        };
        let window_id = self.popup_state.id(PopupKey::PickerWindow);
        let previous_size = ctx.memory(|memory| memory.area_rect(window_id)).map(|r| r.size());
        let shown = crate::ui_style::centered_modal_window(
            ctx,
            tr_picker(self.language, "key_picker.title"),
            window_id,
            &mut still_open,
            picker_size,
        )
        .show(ctx, |ui| {
            // Auto sizing remembers the old content width when the viewport
            // grows. Restore the width computed for this viewport as well.
            ui.set_width(picker_size.x);
            apply_picker_button_visuals(ui);
            let compact_context = self.ak820_profile
                && matches!(self.picker_assignment_target(), BindingTarget::Key | BindingTarget::Encoder)
                && self.picker_phase() == Some(PickerPhase::Action)
                && crate::ui_style::ResponsiveViewport::from_ctx(ctx).compact();
            if compact_context {
                // The assignment tools occupy this dedicated row.
                ui.add_space(32.0);
            }
            let short_picker = ctx.content_rect().height() < 400.0;
            let search_row = |ui: &mut egui::Ui| {
                if short_picker && self.selected_tab == KeycodeTab::Basic {
                    self.show_basic_layout_selector(ui, 90.0, 1.0);
                }
                let search_width = 340.0_f32.min((ui.available_width() - if short_picker { 42.0 } else { 32.0 }).max(40.0));
                let search_resp = ui.add_sized(
                    Vec2::new(search_width, 26.0),
                    egui::TextEdit::singleline(&mut self.search.query)
                        .hint_text(tr_picker(self.language, "key_picker.search_hint"))
                        .font(egui::FontId::proportional(12.5))
                        .align(egui::Align2::LEFT_CENTER)
                        .margin(egui::Margin {
                            left: 26,
                            right: 26,
                            top: 2,
                            bottom: 2,
                        }),
                );
                crate::ui_icons::Icon::Search.paint(
                    ui,
                    egui::pos2(search_resp.rect.left() + 13.0, search_resp.rect.center().y),
                    14.0,
                    crate::ui_style::muted_text(ui.visuals().dark_mode),
                );
                if std::mem::take(&mut self.search.focus_pending) && !self.search.physical_capture {
                    search_resp.request_focus();
                }
                if (search_resp.clicked() || search_resp.gained_focus()) && self.search.physical_capture {
                    self.search.physical_capture = false;
                }
                // Inline clear control, shown only while a query is present.
                if !self.search.query.is_empty() {
                    let clear_rect = egui::Rect::from_center_size(
                        egui::pos2(search_resp.rect.right() - 14.0, search_resp.rect.center().y),
                        Vec2::splat(18.0),
                    );
                    let clear_label = tr_picker(self.language, "key_picker.search_clear");
                    let clear_resp = ui
                        .allocate_rect(clear_rect, egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(clear_label);
                    clear_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, clear_label)
                    });
                    paint_focus_ring(ui, &clear_resp, 4.0);
                    let color = if clear_resp.hovered() {
                        ui.visuals().text_color()
                    } else {
                        crate::ui_style::muted_text(ui.visuals().dark_mode)
                    };
                    crate::ui_icons::Icon::X.paint(ui, clear_rect.center(), 14.0, color);
                    if clear_resp.clicked() {
                        self.search.reset();
                    }
                }
                if (!matches!(self.selected_tab, KeycodeTab::Macro | KeycodeTab::TapDance) || nested)
                    && self.advanced_slot_kind().is_none() {
                    let label = if self.search.physical_capture {
                        tr_picker(self.language, "key_picker.physical_waiting")
                    } else {
                        tr_picker(self.language, "key_picker.physical_pick")
                    };
                    let icon = if self.search.physical_capture {
                        crate::ui_icons::Icon::X
                    } else {
                        crate::ui_icons::Icon::Keyboard
                    };
                    let capture = if short_picker {
                        crate::ui_style::icon_only_toggle(ui, icon, label, self.search.physical_capture, true)
                    } else {
                        crate::ui_style::icon_toggle_button(ui, icon, label, self.search.physical_capture, true)
                    };
                    if capture.clicked() {
                        if self.search.physical_capture {
                            self.search.start_search();
                        } else {
                            self.search.physical_capture = true;
                            ui.memory_mut(|memory| {
                                memory.surrender_focus(search_resp.id);
                                memory.surrender_focus(capture.id);
                            });
                        }
                    }
                }
            };
            if short_picker {
                ui.horizontal(search_row);
            } else {
                ui.vertical_centered(search_row);
            }
            ui.add_space(if compact_context || short_picker { 4.0 } else { 12.0 });

            // Tab bar
            let mut visible_tabs = self.cached_visible_vial_tabs();
            if keyboard.is_some() {
                visible_tabs.insert(0, KeycodeTab::CurrentKeyboard);
            }
            let panel_id = ui.scope_id().with("picker_tab_panel");
            let mut selected_tab_id = None;
            let tab_spacing = 6.0;
            let tab_bar_width: f32 = visible_tabs
                .iter()
                .map(|tab| picker_tab_width(picker_tab_label(self.language, *tab)))
                .sum::<f32>()
                + tab_spacing * visible_tabs.len().saturating_sub(1) as f32;
            let draw_tabs = |ui: &mut egui::Ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::TabList);
                });
                ui.spacing_mut().item_spacing = egui::vec2(tab_spacing, 6.0);
                let x_offset = ((ui.available_width() - tab_bar_width).max(0.0) * 0.5).floor();
                if x_offset > 0.0 {
                    ui.add_space(x_offset);
                }
                for tab in &visible_tabs {
                    let active = self.selected_tab == *tab;
                    let tab_label = picker_tab_label(self.language, *tab);
                    let tab_resp = picker_tab_button(ui, tab.style(), tab_label, active, panel_id);
                    if active {
                        selected_tab_id = Some(tab_resp.id);
                    }
                    if tab_resp.clicked() {
                        self.search.physical_capture = false;
                        selected_tab_id = Some(tab_resp.id);
                        if self.selected_tab != *tab {
                            if *tab == KeycodeTab::Macro {
                                self.macro_inline_selected = None;
                            }
                            if *tab == KeycodeTab::TapDance {
                                self.tap_dance_editor_open = None;
                            }
                        }
                        self.selected_tab = *tab;
                        self.search.reset();
                    }
                }
            };
            if tab_bar_width + tab_spacing > ui.available_width() {
                egui::ScrollArea::horizontal()
                    .id_salt("picker_tabs")
                    .show(ui, |ui| ui.horizontal(draw_tabs));
            } else {
                ui.horizontal(draw_tabs);
            }
            ui.add_space(if short_picker { 2.0 } else { crate::ui_style::modal_space_sm() });

            self.refresh_vial_search_results();
            let searching = self.search.is_active();

            let content_height = if short_picker {
                (picker_size.y - if compact_context { 105.0 } else { 73.0 }).max(40.0)
            } else {
                (key_picker_main_content_height(picker_size)
                    - 26.0 - if compact_context { 32.0 } else { 0.0 }).max(32.0)
            };
            ui.scope_builder(egui::UiBuilder::new().scope_id(panel_id), |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(egui::accesskit::Role::TabPanel);
                    if let Some(tab_id) = selected_tab_id {
                        node.set_labelled_by(vec![tab_id.accesskit_id()]);
                    }
                });
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), content_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_height(content_height);
                        egui::ScrollArea::both()
                            .max_height(content_height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.scope(|ui| {
                                    apply_picker_button_visuals(ui);

                                    if searching {
                                        let centered_width = self.tab_content_width(ui);
                                        let x_offset = ((ui.available_width() - centered_width)
                                            .max(0.0)
                                            * 0.5)
                                            .floor();
                                        ui.horizontal(|ui| {
                                            if x_offset > 0.0 {
                                                ui.add_space(x_offset);
                                            }
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(centered_width, 0.0),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| self.show_vial_search_results(ui, slot_states),
                                            );
                                        });
                                    } else if self.selected_tab == KeycodeTab::CurrentKeyboard {
                                        if let Some(keyboard) = keyboard {
                                            self.show_current_keyboard(
                                                ui,
                                                keyboard,
                                                content_height,
                                            );
                                        }
                                    } else if self.selected_tab == KeycodeTab::Basic {
                                        ui.add_space(if short_picker { 0.0 } else if compact_context { 4.0 } else { 28.0 });
                                        // Keep keycaps and the layout selector usable at high zoom;
                                        // the surrounding scroll area exposes the rest of the grid.
                                        if short_picker {
                                            ui.set_min_width(425.0);
                                        }
                                        self.show_vial_tab_content(
                                            ui,
                                            macro_data_state,
                                            tap_dance_data_state,
                                        );
                                    } else {
                                        let centered_width = self.tab_content_width(ui);
                                        let x_offset = ((ui.available_width() - centered_width)
                                            .max(0.0)
                                            * 0.5)
                                            .floor();
                                        ui.horizontal(|ui| {
                                            if x_offset > 0.0 {
                                                ui.add_space(x_offset);
                                            }
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(centered_width, 0.0),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    self.show_vial_tab_content(
                                                        ui,
                                                        macro_data_state,
                                                        tap_dance_data_state,
                                                    )
                                                },
                                            );
                                        });
                                    }
                                });
                            });
                    },
                );
            });
            opaque = keycode_picker_backdrop::opaque_content(ui);
        });

        // The centered area uses the previous pass's size for its origin.
        // Allow one more pass to recenter after a resize, even with no input.
        if let (Some(before), Some(window)) = (previous_size, shown) {
            if (before - window.response.rect.size()).length_sq() > 0.25 {
                ctx.request_repaint();
            }
        }
        if !still_open {
            self.cancel_picker_selection(false);
        }
        opaque
    }


    fn regular_key_choice_allowed(&self, kc: &crate::keycode::Keycode) -> bool {
        (is_8bit_tap_key_choice(kc)
            && !matches!(kc.category, KeycodeCategory::Modifier)
            && !kc.name.starts_with("RGB_"))
            || (self.regular_grammar() == Some(true) && is_shifted_hid_key_choice(kc))
    }


    fn is_regular_key_pick_value(&self, value: u16) -> bool {
        KEYCODES
            .iter()
            .any(|kc| kc.value == value && self.regular_key_choice_allowed(kc))
    }


    fn show_pending_picker(&mut self, ctx: &egui::Context) {
        // Layer picker
        if let Some(base) = self.layer_picker_base() {
            ctx.input(|i| {
                for event in &i.events {
                    if let egui::Event::Key {
                        key, pressed: true, ..
                    } = event
                    {
                        if *key == egui::Key::Escape {
                            self.cancel_picker_selection(true);
                            return;
                        }
                    }
                }
            });
            if self.layer_picker_base().is_none() {
                return;
            }
            let mut still_open = true;
            let _resp_win = crate::ui_style::centered_modal_window(
                ctx,
                tr_picker(self.language, "key_picker.pick_layer_title"),
                self.popup_state.id(PopupKey::PickLayerWindow),
                &mut still_open,
                Vec2::new(300.0, 120.0),
            )
            .show(ctx, |ui| {
                apply_picker_button_visuals(ui);
                crate::ui_style::modal_intro(
                    ui,
                    tr_picker(self.language, "key_picker.pick_layer_intro"),
                );
                ui.add_space(crate::ui_style::modal_space_sm());
                ui.horizontal_wrapped(|ui| {
                    for n in 0u16..self.layer_count.min(32) as u16 {
                        let Some(value) = crate::action_support::layer_builder_value(base, n as usize) else {
                            continue;
                        };
                        let needs_tap = base & 0xF000 == 0x4000 && value & 0xFF == 0;
                        let allowed = if needs_tap {
                            KEYCODES.iter().any(|key| {
                                self.pending_quantum_key_supported(key, true)
                                    && self
                                        .quantum_pending_binding(value, key.value, true)
                                        .is_some()
                            })
                        } else {
                            self.picker_value_supported(value)
                        };
                        if !allowed {
                            continue;
                        }
                        let raw = self
                            .layer_names
                            .get(n as usize)
                            .cloned()
                            .unwrap_or(n.to_string());
                        let label = if !raw.is_empty() && raw != n.to_string() {
                            format!("{}: {}", n, raw)
                        } else {
                            format!("Layer {}", n)
                        };
                        let tooltip = crate::i18n::tr_text(self.language, &label);
                        let resp = picker_choice_button(ui, &label, &tooltip, false);
                        if resp.clicked() {
                            if base & 0xF000 == 0x4000 {
                                // LT: layer in bits 8..11, tap kc in bits 0..7.
                                let value = (base & 0xF0FF) | ((n & 0xF) << 8);
                                self.begin_picker_phase(PickerPhase::Action);
                                if value & 0xFF == 0 {
                                    self.begin_picker_phase(PickerPhase::TapKey { base: value, original: None });
                                } else {
                                    self.assign_keycode_value(value);
                                }
                            } else {
                                self.begin_picker_phase(PickerPhase::Action);
                                self.assign_keycode_value(value);
                            }
                        }
                    }
                });
            });
            if !still_open {
                self.cancel_picker_selection(false);
            }
            return;
        }
    }

    fn cached_vial_tab_supported(&mut self, tab: KeycodeTab) -> bool {
        match tab {
            KeycodeTab::Macro => {
                !self.contextual_key_pick()
                    && self
                        .action_feature_support(crate::action_support::Requirement::Macro)
                        .is_supported()
            }
            KeycodeTab::TapDance => {
                !self.contextual_key_pick()
                    && self
                        .action_feature_support(crate::action_support::Requirement::TapDance)
                        .is_supported()
            }
            _ => !self.cached_tab_rows(tab).is_empty(),
        }
    }

    #[cfg(test)]
    fn visible_vial_tabs(&self) -> Vec<KeycodeTab> {
        KeycodeTab::VIAL_TABS
            .iter()
            .copied()
            .filter(|tab| !self.tab_rows(*tab).is_empty())
            .collect()
    }

    fn vial_keycode_supported(&self, kc: &crate::keycode::Keycode) -> bool {
        self.picker_value_supported(kc.value)
    }

    fn show_vial_tab_content(
        &mut self,
        ui: &mut egui::Ui,
        macro_data_state: DeferredPickerDataState,
        tap_dance_data_state: DeferredPickerDataState,
    ) {
        let deferred_data_state = match self.selected_tab {
            KeycodeTab::Macro => macro_data_state,
            KeycodeTab::TapDance => tap_dance_data_state,
            _ => DeferredPickerDataState::Ready,
        };
        if deferred_data_state != DeferredPickerDataState::Ready {
            ui.vertical_centered(|ui| {
                ui.add_space(52.0);
                match deferred_data_state {
                    DeferredPickerDataState::Loading => {
                        ui.add(egui::Spinner::new().size(18.0));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(tr_picker(
                                self.language,
                                "connection.loading_device_data",
                            ))
                            .size(13.0)
                            .color(ui.visuals().weak_text_color()),
                        );
                    }
                    DeferredPickerDataState::Failed => {
                        ui.label(
                            RichText::new(tr_picker(
                                self.language,
                                "connection.device_data_load_failed",
                            ))
                            .size(13.0)
                            .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(10.0);
                        if crate::ui_style::modern_button(
                            ui,
                            tr_picker(self.language, "connection.retry_device_data"),
                            egui::vec2(120.0, 32.0),
                            true,
                        )
                        .clicked()
                        {
                            self.deferred_retry_tab = Some(self.selected_tab);
                        }
                    }
                    DeferredPickerDataState::Ready => {}
                }
            });
            return;
        }
        match self.selected_tab {
            KeycodeTab::Basic => self.show_vial_basic(ui),
            KeycodeTab::Macro => self.show_vial_macros(ui),
            KeycodeTab::TapDance => self.show_vial_tap_dance(ui),
            KeycodeTab::Special => {
                self.show_vial_special(ui, macro_data_state, tap_dance_data_state)
            }
            tab => self.show_tab_rows(ui, tab),
        }
    }
}
