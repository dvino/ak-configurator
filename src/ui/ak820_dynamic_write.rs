// SPDX-License-Identifier: GPL-3.0-or-later
//! The four tables use the same verified HID owner. A row is confirmed only
//! after the typed transaction has checked both its getter and the entire NVM.
use super::combo_write::{next_ak820_combo_write, validate_ak820_combo_revision, ComboWritePlan};
use super::vial_hid_task::{VialHidOperation, VialHidTaskStart};
use super::{AltRepeatKeyEntry, ComboEntry, EntropyApp, KeyOverrideEntry, RuleMetadataFeature};
use crate::ak820::ImageContract;
use crate::keyboard::KeyBinding;
use crate::keycode_picker::TapDanceEntry;

type RuleCommit = Box<dyn FnOnce(&mut EntropyApp) + Send + Sync>;

#[derive(Default)]
pub(super) struct Runtime {
    generation: Option<u64>,
    overrides: Vec<KeyOverrideEntry>,
    repeats: Vec<AltRepeatKeyEntry>,
    pub(super) repeat_dirty: bool,
    pub(super) pending_rules: Vec<(RuleMetadataFeature, RuleCommit)>,
}

#[derive(Clone)]
pub(super) enum Write {
    Combo(usize, ComboEntry),
    Dance(usize, TapDanceEntry),
    Override(usize, KeyOverrideEntry),
    Repeat(usize, AltRepeatKeyEntry),
}

impl Write {
    pub(super) fn run(
        &self,
        hid: &crate::device_session::DeviceSession,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            hid.ak820_image() == Some(ImageContract::CurrentMain)
                && hid.ak820_saved_writes_allowed()
                && !cancel.load(std::sync::atomic::Ordering::Acquire),
            "AK820 edit stopped before writing"
        );
        // Finish the readback once SET has started. Cancellation cannot leave
        // a write unverified or allow the next row to be issued.
        match self {
            Self::Combo(i, entry) => hid.set_combo_entry((*i).try_into()?, entry, true, false),
            Self::Dance(i, entry) => hid.set_tap_dance_bindings(
                (*i).try_into()?,
                [
                    entry.on_tap,
                    entry.on_hold,
                    entry.on_double_tap,
                    entry.on_tap_hold,
                ],
                entry.tapping_term,
            ),
            Self::Override(i, entry) => hid.set_key_override((*i).try_into()?, entry),
            Self::Repeat(i, entry) => hid.set_alt_repeat_key(
                (*i).try_into()?,
                entry.keycode,
                entry.alt_keycode,
                entry.allowed_mods,
                entry.options.bits(),
            ),
        }
    }
}

impl EntropyApp {
    pub(super) fn remember_ak820_tables(&mut self) {
        self.ak820_dynamic = if self
            .current_connection_view()
            .is_some_and(|view| view.image == ImageContract::CurrentMain)
        {
            Runtime {
                generation: Some(self.connection_generation),
                overrides: self.key_override_entries.clone(),
                repeats: self.alt_repeat_entries.clone(),
                ..Runtime::default()
            }
        } else {
            Runtime::default()
        };
        self.keycode_picker
            .set_ak820_tap_dance_owner(!self.ak820_demo && self.ak820_dynamic.generation.is_some());
    }

    pub(super) fn ak820_tables_pending(&self) -> bool {
        !self.ak820_demo
            && self.keycode_picker.ak820_profile
            && (self.ak820_dynamic.repeat_dirty
                || self.key_override_dirty
                || self.combo_dirty
                || self.keycode_picker.tap_dance_dirty)
    }

    pub(super) fn ak820_rule_needs_write(&self, feature: RuleMetadataFeature) -> bool {
        !self.ak820_demo
            && self.keycode_picker.ak820_profile
            && match feature {
                RuleMetadataFeature::AltRepeat => self.ak820_dynamic.repeat_dirty,
                RuleMetadataFeature::KeyOverride => self.key_override_dirty,
                RuleMetadataFeature::Combo => self.combo_dirty,
            }
    }

    // Finish each table separately. A failure in a later table must not undo
    // the local part of an already verified clear or undo.
    fn finish_confirmed_rules(&mut self) {
        for (feature, commit) in std::mem::take(&mut self.ak820_dynamic.pending_rules) {
            if self.ak820_rule_needs_write(feature) {
                self.ak820_dynamic.pending_rules.push((feature, commit));
            } else {
                commit(self);
            }
        }
    }

    fn next_ak820_edit(&mut self) -> anyhow::Result<Option<Write>> {
        let session = self
            .hid_device
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No keyboard"))?;
        let mut next = None;
        // Preflight every pending slot before the first transaction, including
        // an undo spanning several rows. No device I/O is needed here.
        if self.ak820_dynamic.repeat_dirty {
            let entries = &self.alt_repeat_entries;
            anyhow::ensure!(entries.len() == 8 && self.ak820_dynamic.repeats.len() == 8);
            for (i, entry) in entries.iter().enumerate() {
                if *entry == self.ak820_dynamic.repeats[i] {
                    continue;
                }
                anyhow::ensure!(
                    crate::ak820_storage::alt_code(entry.keycode)
                        && crate::ak820_storage::alt_code(entry.alt_keycode)
                        && entry.options.bits() & 0xf0 == 0,
                    "Invalid Alternate Repeat entry"
                );
                next.get_or_insert_with(|| Write::Repeat(i, entry.clone()));
            }
            self.ak820_dynamic.repeat_dirty = entries != &self.ak820_dynamic.repeats;
        }
        if self.key_override_dirty {
            let entries = &self.key_override_entries;
            anyhow::ensure!(entries.len() == 8 && self.ak820_dynamic.overrides.len() == 8);
            for &i in self.key_override_pending_slots.keys() {
                let entry = entries
                    .get(i)
                    .ok_or_else(|| anyhow::anyhow!("Invalid Key Override slot"))?;
                anyhow::ensure!(
                    Self::ak820_key_override_entry_valid(entry) && entry.native.is_none()
                );
                session.preflight_key_override(i.try_into()?, entry)?;
                if entry != &self.ak820_dynamic.overrides[i] {
                    next.get_or_insert_with(|| Write::Override(i, entry.clone()));
                }
            }
            self.key_override_pending_slots
                .retain(|&i, _| entries[i] != self.ak820_dynamic.overrides[i]);
            self.key_override_dirty = !self.key_override_pending_slots.is_empty();
        }
        if self.keycode_picker.tap_dance_dirty {
            let picker = &self.keycode_picker;
            anyhow::ensure!(
                picker.tap_dance_entries.len() == 8 && picker.tap_dance_synced_entries.len() == 8
            );
            self.check_tap_dance_action_assignments()
                .map_err(anyhow::Error::msg)?;
            for (i, entry) in picker.tap_dance_entries.iter().enumerate() {
                if *entry == picker.tap_dance_synced_entries[i] {
                    continue;
                }
                anyhow::ensure!(entry.tapping_term <= 32767);
                for key in [
                    entry.on_tap,
                    entry.on_hold,
                    entry.on_double_tap,
                    entry.on_tap_hold,
                ] {
                    anyhow::ensure!(
                        matches!(key, KeyBinding::Vial(code) if crate::ak820_storage::generated_output(code))
                    );
                }
                next.get_or_insert_with(|| Write::Dance(i, entry.clone()));
            }
            self.keycode_picker.tap_dance_dirty =
                picker.tap_dance_entries != picker.tap_dance_synced_entries;
        }
        if self.combo_dirty {
            anyhow::ensure!(self.combo_entries.len() == 8 && self.combo_synced_entries.len() == 8);
            self.check_combo_action_assignments()
                .map_err(anyhow::Error::msg)?;
            validate_ak820_combo_revision(
                ImageContract::CurrentMain,
                &self.combo_entries,
                &self.combo_synced_entries,
            )?;
            for (i, entry) in self.combo_entries.iter().enumerate() {
                if entry != &self.combo_synced_entries[i] {
                    session.preflight_combo_entry(i.try_into()?, entry, true, false)?;
                }
            }
            if let ComboWritePlan::Write { index, entry } =
                next_ak820_combo_write(&self.combo_entries, &self.combo_synced_entries)
            {
                next.get_or_insert(Write::Combo(index, entry));
            } else {
                self.combo_dirty = false;
                self.combo_undo_recovery = None;
            }
        }
        self.finish_confirmed_rules();
        Ok(next)
    }

    pub(super) fn start_ak820_table_write(&mut self, ctx: &egui::Context) {
        if !self.ak820_tables_pending()
            || self.hid_write_task_active()
            || self.qmk_settings_write_pending()
            || self.keycode_picker.is_open()
            || self.vial_unlock_polling
            || self.is_vial_locked()
            || self.exit_after_hid_write
            || self.rgb_exit_pending
        {
            return;
        }
        if !self.ak820_table_owner_current()
            || self.ak820_persistent_edits_blocked()
            || !self.validate_selected_hid_owner()
        {
            self.discard_unconfirmed_tables();
            return;
        }
        let edit = match self.next_ak820_edit() {
            Ok(Some(edit)) => edit,
            Ok(None) => return,
            Err(error) => {
                log::warn!("AK820 table preflight failed: {error}");
                self.discard_unconfirmed_tables();
                return;
            }
        };
        match self.start_vial_hid_operation(ctx, VialHidOperation::Ak820Table(edit)) {
            VialHidTaskStart::Started => {
                self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
                    "Сохранение изменений…"
                } else {
                    "Saving changes…"
                }
                .into();
            }
            VialHidTaskStart::Busy => {}
            VialHidTaskStart::NoDevice => self.discard_unconfirmed_tables(),
        }
    }

    pub(super) fn ak820_table_owner_current(&self) -> bool {
        self.ak820_dynamic.generation == Some(self.connection_generation)
            && self
                .current_connection_view()
                .is_some_and(|v| v.image == ImageContract::CurrentMain && v.saved_writes)
    }

    pub(super) fn confirm_ak820_table(&mut self, edit: Write) {
        match edit {
            Write::Repeat(i, entry) => {
                self.ak820_dynamic.repeats[i] = entry;
                self.ak820_dynamic.repeat_dirty =
                    self.alt_repeat_entries != self.ak820_dynamic.repeats;
            }
            Write::Override(i, entry) => {
                self.ak820_dynamic.overrides[i] = entry;
                if self.key_override_entries.get(i) == self.ak820_dynamic.overrides.get(i) {
                    self.key_override_pending_slots.remove(&i);
                }
                self.key_override_dirty = !self.key_override_pending_slots.is_empty();
            }
            Write::Dance(i, entry) => {
                let picker = &mut self.keycode_picker;
                picker.tap_dance_synced_entries[i] = entry;
                picker.confirm_tap_dance_edit(i);
                picker.tap_dance_dirty =
                    picker.tap_dance_entries != picker.tap_dance_synced_entries;
            }
            Write::Combo(i, entry) => {
                self.combo_synced_entries[i] = entry;
                self.combo_dirty = self.combo_entries != self.combo_synced_entries;
                self.combo_attempted_revision = None;
                if !self.combo_dirty {
                    self.combo_undo_recovery = None;
                }
            }
        }
        self.finish_confirmed_rules();
        if !self.ak820_tables_pending() {
            self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
                "Изменения сохранены в клавиатуре"
            } else {
                "Changes saved to the keyboard"
            }
            .into();
        }
    }

    pub(super) fn discard_unconfirmed_tables(&mut self) {
        // This is a local rollback only. Never send a compensating SET.
        self.ak820_dynamic.pending_rules.clear();
        self.keycode_picker.discard_tap_dance_edit();
        if self.ak820_dynamic.generation == Some(self.connection_generation) {
            self.alt_repeat_entries
                .clone_from(&self.ak820_dynamic.repeats);
            self.key_override_entries
                .clone_from(&self.ak820_dynamic.overrides);
            self.keycode_picker
                .tap_dance_entries
                .clone_from(&self.keycode_picker.tap_dance_synced_entries);
            self.combo_entries.clone_from(&self.combo_synced_entries);
        }
        self.ak820_dynamic.repeat_dirty = false;
        self.key_override_pending_slots.clear();
        self.key_override_dirty = false;
        self.keycode_picker.tap_dance_dirty = false;
        self.combo_dirty = false;
        self.combo_undo_recovery = None;
        self.combo_attempted_revision = None;
        self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
            "Запись остановлена. Показаны последние подтверждённые значения. Прочитайте настройки заново."
        } else {
            "Saving stopped. The last confirmed values are shown. Read the settings again."
        }.into();
    }
}
