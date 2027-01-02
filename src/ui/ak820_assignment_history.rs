//! History for individual AK820 assignments. A live transition retains its
//! source entry until the same session has verified the replacement.
use super::vial_hid_task::{VialHidOperation, VialHidTaskStart};
use super::*;
use crate::{ak820::AssignmentSlot, keyboard::KeyBinding};

const LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AssignmentStep {
    Initial,
    Undo,
    Redo,
}
impl AssignmentStep {
    pub(super) fn forward(self) -> bool {
        self != Self::Undo
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AssignmentChange {
    generation: u64,
    demo: bool,
    layer: usize,
    index: usize,
    slot: AssignmentSlot,
    // AK820 uses Vial u16 codes. The generic multi-protocol binding also
    // stores composite actions for other keyboards and is much larger.
    before: u16,
    after: u16,
}

impl AssignmentChange {
    pub(super) fn targets(self, layer: usize, index: usize, encoder: bool) -> bool {
        self.layer == layer
            && self.index == index
            && matches!(
                (encoder, self.slot),
                (false, AssignmentSlot::Key { .. }) | (true, AssignmentSlot::Encoder { .. })
            )
    }

    fn values(self, redo: bool) -> (KeyBinding, KeyBinding) {
        let (before, after) = self.codes(redo);
        (KeyBinding::Vial(before), KeyBinding::Vial(after))
    }

    fn codes(self, redo: bool) -> (u16, u16) {
        if redo {
            (self.before, self.after)
        } else {
            (self.after, self.before)
        }
    }

    /// Keep a visual index for the editor and an immutable hardware address
    /// for the transport. Never retarget history after a layout change.
    fn current(self, layout: &KeyboardLayout) -> Option<KeyBinding> {
        match self.slot {
            AssignmentSlot::Key { row, col } => {
                let key = layout.keys.get(self.index)?;
                if (key.row, key.col) != (row, col) {
                    return None;
                }
                layout.layers.get(self.layer)?.get(self.index).copied()
            }
            AssignmentSlot::Encoder { index, direction } => {
                let encoder = layout.encoders.get(self.index)?;
                if (encoder.encoder_idx, encoder.direction) != (index, direction) {
                    return None;
                }
                layout
                    .encoder_layers
                    .get(self.layer)?
                    .get(self.index)
                    .copied()
                    .map(KeyBinding::Vial)
            }
        }
    }

    pub(super) fn send(
        self,
        device: &crate::device_session::DeviceSession,
        redo: bool,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(!self.demo && self.layer < 6, "Invalid assignment source");
        let (expected, next) = self.codes(redo);
        device.require_vial()?.ak820_replace_assignment(
            self.layer as u8,
            self.slot,
            expected,
            next,
            cancel,
        )
    }

    fn caption(self, app: &EntropyApp, redo: bool) -> String {
        let ru = app.app_settings.language == crate::i18n::Language::Russian;
        let (before, after) = self.values(redo);
        let label = |binding| match binding {
            KeyBinding::Vial(code) => {
                let text = if let Some(label) = app.keycode_picker.ak820_label(code) {
                    label
                } else if let Some(layout) = app.layout.as_ref() {
                    crate::keycode::keycode_label_with_names(
                        code,
                        &layout.custom_keycodes,
                        &layout.layer_names,
                    )
                } else {
                    String::new()
                };
                if text.trim().is_empty() {
                    format!("0x{code:04X}")
                } else {
                    text.replace('\n', " ").chars().take(40).collect()
                }
            }
            _ => if ru { "Действие" } else { "Action" }.to_owned(),
        };
        let target = match (self.slot, ru) {
            (AssignmentSlot::Key { .. }, true) => format!("Клавиша {}", self.index + 1),
            (AssignmentSlot::Key { .. }, false) => format!("Key {}", self.index + 1),
            (AssignmentSlot::Encoder { direction, .. }, true) => {
                format!("Энкодер {}", if direction == 0 { "↺" } else { "↻" })
            }
            (AssignmentSlot::Encoder { direction, .. }, false) => {
                format!("Encoder {}", if direction == 0 { "↺" } else { "↻" })
            }
        };
        format!(
            "{} {} · {target} · {} → {}",
            if ru { "Слой" } else { "Layer" },
            self.layer,
            label(before),
            label(after)
        )
    }
}

impl EntropyApp {
    // Baselines are independent of the bounded undo stack. The physical
    // address and owner are checked on every lookup, including after relayout.
    fn assignment_baseline_index(layer: usize, index: usize, encoder: bool) -> Option<usize> {
        if layer >= 6 || index >= if encoder { 2 } else { 83 } {
            return None;
        }
        Some(layer * 85 + if encoder { 83 + index } else { index })
    }

    pub(super) fn assignment_changed_in_history(
        &self,
        layer: usize,
        index: usize,
        encoder: bool,
    ) -> bool {
        let Some(i) = Self::assignment_baseline_index(layer, index, encoder) else {
            return false;
        };
        let Some(change) = self.assignment_baselines.get(i).and_then(|entry| *entry) else {
            return false;
        };
        change.generation == self.connection_generation
            && change.demo == self.ak820_demo
            && self
                .layout
                .as_ref()
                .and_then(|layout| change.current(layout))
                .is_some_and(|current| current != KeyBinding::Vial(change.before))
    }

    pub(super) fn assignment_change_count(&self, layer: usize) -> usize {
        (0..83)
            .filter(|&i| self.assignment_changed_in_history(layer, i, false))
            .count()
            + (0..2)
                .filter(|&i| self.assignment_changed_in_history(layer, i, true))
                .count()
    }

    pub(super) fn changed_assignments(&self) -> Vec<(usize, usize, bool, KeyBinding, KeyBinding)> {
        let Some(layout) = self.layout.as_ref() else { return Vec::new() };
        self.assignment_baselines.iter().flatten().filter_map(|change| {
            let encoder = matches!(change.slot, AssignmentSlot::Encoder { .. });
            if !self.assignment_changed_in_history(change.layer, change.index, encoder) { return None; }
            Some((change.layer, change.index, encoder, KeyBinding::Vial(change.before), change.current(layout)?))
        }).collect()
    }

    pub(super) fn selected_assignment_baseline(&self) -> Option<(usize, usize, bool, KeyBinding)> {
        if self.application_layout_editor_active {
            return None;
        }
        let (layer, index, encoder) = if let Some((layer, index)) = self.selected_encoder {
            (layer, index, true)
        } else {
            let (layer, index) = self.selected_key?;
            (layer, index, false)
        };
        if layer != self.selected_layer
            || !self.assignment_changed_in_history(layer, index, encoder)
        {
            return None;
        }
        let i = Self::assignment_baseline_index(layer, index, encoder)?;
        Some((
            layer,
            index,
            encoder,
            KeyBinding::Vial(self.assignment_baselines.get(i)?.as_ref()?.before),
        ))
    }

    pub(super) fn restore_selected_assignment(&mut self, ctx: &egui::Context) {
        let Some((layer, index, encoder, baseline)) = self.selected_assignment_baseline() else {
            return;
        };
        if encoder {
            if let KeyBinding::Vial(code) = baseline {
                self.assign_encoder_keycode(ctx, layer, index, code);
            }
        } else {
            self.assign_key_binding(ctx, layer, index, baseline);
        }
    }

    pub(super) fn clear_assignment_history(&mut self) {
        self.assignment_baselines.clear();
        self.assignment_redo.clear();
        self.undo_stack
            .retain(|a| !matches!(a, UndoAction::Assignment(_)));
    }

    pub(super) fn ak820_assignment_target(&self) -> bool {
        !self.ak820_demo
            && (self.keycode_picker.ak820_profile
                || self
                    .hid_device
                    .as_ref()
                    .is_some_and(|hid| hid.is_ak820_session())
                || self
                    .selected_device
                    .and_then(|i| self.device_manager.devices().get(i))
                    .is_some_and(|d| d.is_ak820()))
    }

    pub(super) fn record_assignment(
        &mut self,
        layer: usize,
        index: usize,
        slot: AssignmentSlot,
        before: KeyBinding,
        after: KeyBinding,
    ) {
        if before == after {
            return;
        }
        let (KeyBinding::Vial(before), KeyBinding::Vial(after)) = (before, after) else {
            self.clear_assignment_history();
            return;
        };
        let change = AssignmentChange {
            generation: self.connection_generation,
            demo: self.ak820_demo,
            layer,
            index,
            slot,
            before,
            after,
        };
        if let Some(i) = Self::assignment_baseline_index(
            layer,
            index,
            matches!(slot, AssignmentSlot::Encoder { .. }),
        ) {
            if self.assignment_baselines.len() != 510 {
                self.assignment_baselines = vec![None; 510];
            }
            let baseline = &mut self.assignment_baselines[i];
            if baseline.is_none_or(|old| {
                old.generation != change.generation
                    || old.demo != change.demo
                    || old.slot != change.slot
            }) {
                *baseline = Some(change);
            }
        }
        self.assignment_redo.clear();
        // Keep recovery for whole-layer/application operations intact.
        if self
            .undo_stack
            .iter()
            .filter(|a| matches!(a, UndoAction::Assignment(_)))
            .count()
            >= LIMIT
        {
            if let Some(first) = self
                .undo_stack
                .iter()
                .position(|a| matches!(a, UndoAction::Assignment(_)))
            {
                self.undo_stack.remove(first);
            }
        }
        self.undo_stack.push(UndoAction::Assignment(change));
        self.assignment_feedback(change, true, false);
    }

    pub(super) fn assignment_feedback(
        &mut self,
        change: AssignmentChange,
        redo: bool,
        pending: bool,
    ) {
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let state = match (pending, change.demo, ru) {
            (true, _, true) => "Сохранение…",
            (true, _, false) => "Saving…",
            (false, true, true) => "В демо",
            (false, true, false) => "Demo",
            (false, false, true) => "Прочитано и проверено",
            (false, false, false) => "Readback verified",
        };
        self.status_msg = format!("{state} · {}", change.caption(self, redo));
    }

    pub(super) fn assignment_preview(&self, redo: bool) -> Option<String> {
        Some(self.history_change(redo)?.caption(self, redo))
    }

    fn history_change(&self, redo: bool) -> Option<AssignmentChange> {
        if redo {
            if self.assignment_redo_depth != self.undo_stack.len() {
                return None;
            }
            self.assignment_redo.last().copied()
        } else {
            match self.undo_stack.last()? {
                UndoAction::Assignment(change) => Some(*change),
                _ => None,
            }
        }
    }

    pub(super) fn assignment_redo_available(&self) -> bool {
        self.history_change(true).is_some_and(|change| {
            change.generation == self.connection_generation && change.demo == self.ak820_demo
        }) && !self.pending_layout_undo
            && self.pending_middle_click_assignments.is_empty()
            && !self.hid_user_action_busy()
            && !self.vial_hid_background_layer_active()
            && !self.ak820_persistent_edits_blocked()
    }

    pub(super) fn invalidate_assignments(&mut self) {
        self.clear_assignment_history();
        self.status_msg = match self.app_settings.language {
            crate::i18n::Language::Russian if self.ak820_demo => {
                "Раскладка изменилась. История назначений очищена."
            }
            crate::i18n::Language::Russian => {
                "Изменение не подтверждено. Прочитайте раскладку заново."
            }
            _ if self.ak820_demo => "Layout changed. Assignment history cleared.",
            _ => "Assignment unconfirmed. Read the keymap again.",
        }
        .into();
    }

    pub(super) fn assignment_error(&mut self, error: &str) {
        self.invalidate_assignments();
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let reason = if error.contains("assignment changed since") {
            if ru {
                "Назначение уже изменено на клавиатуре."
            } else {
                "The assignment changed on the keyboard."
            }
        } else if error.contains("readback") {
            if ru {
                "Прочитано другое назначение."
            } else {
                "The assignment readback did not match."
            }
        } else if error.contains("storage") {
            if ru {
                "Память клавиатуры недоступна."
            } else {
                "Keyboard storage is unavailable."
            }
        } else if error.contains("timeout") || error.contains("timed out") {
            if ru {
                "Истекло время ожидания ответа."
            } else {
                "The keyboard timed out."
            }
        } else {
            if ru {
                "Не удалось проверить ответ клавиатуры."
            } else {
                "Could not verify the keyboard response."
            }
        };
        self.status_msg = format!(
            "{reason} {}",
            if ru {
                "Прочитайте раскладку заново."
            } else {
                "Read the keymap again."
            }
        );
    }

    /// Convert initial writes to the same checked operation as undo and redo.
    /// A legacy generic undo has no immutable session record and is ineligible.
    pub(super) fn initial_assignment(&self, op: &VialHidOperation) -> Option<AssignmentChange> {
        let (layer, index, slot, before, after) = match *op {
            VialHidOperation::KeyWrite {
                layer,
                key_index,
                row,
                col,
                old_binding,
                binding,
                is_undo: false,
            } => (
                layer,
                key_index,
                AssignmentSlot::Key { row, col },
                old_binding,
                binding,
            ),
            VialHidOperation::EncoderWrite {
                layer,
                encoder_visual_index,
                encoder_index,
                direction,
                old_keycode,
                keycode,
                is_undo: false,
            } => (
                layer,
                encoder_visual_index,
                AssignmentSlot::Encoder {
                    index: encoder_index,
                    direction,
                },
                old_keycode.into(),
                keycode.into(),
            ),
            _ => return None,
        };
        let (KeyBinding::Vial(before), KeyBinding::Vial(after)) = (before, after) else {
            return None;
        };
        Some(AssignmentChange {
            layer,
            index,
            slot,
            before,
            after,
            generation: self.connection_generation,
            demo: false,
        })
    }

    pub(super) fn assignment_matches(
        &self,
        change: AssignmentChange,
        step: AssignmentStep,
    ) -> bool {
        let redo = step.forward();
        (step == AssignmentStep::Initial || self.history_change(redo) == Some(change))
            && change.before != change.after
            && change.layer < 6
            && change.generation == self.connection_generation
            && change.demo == self.ak820_demo
            && self
                .layout
                .as_ref()
                .and_then(|layout| change.current(layout))
                == Some(change.values(redo).0)
            && (self.ak820_demo
                || (self.deferred_device_load.layer_status(change.layer).ready()
                    && !self
                        .deferred_device_load
                        .import_layer_unconfirmed(change.layer)
                    && self.hid_device.as_ref().is_some_and(|hid| {
                        hid.ak820_saved_writes_allowed()
                            && self
                                .selected_device
                                .and_then(|i| self.device_manager.devices().get(i))
                                .is_some_and(|d| d.is_ak820() && hid.is_bound_to(d))
                    })))
    }

    pub(super) fn replay_assignment(&mut self, ctx: &egui::Context, redo: bool) {
        if self.hid_user_action_busy()
            || self.pending_layout_undo
            || !self.pending_middle_click_assignments.is_empty()
            || self.vial_hid_background_layer_active()
            || self.ak820_persistent_edits_blocked()
        {
            return;
        }
        let Some(change) = self.history_change(redo) else {
            return;
        };
        let step = if redo {
            AssignmentStep::Redo
        } else {
            AssignmentStep::Undo
        };
        if !self.assignment_matches(change, step) {
            self.invalidate_assignments();
            return;
        }
        if self.ak820_demo {
            self.complete_assignment(change, step);
        } else {
            let op = VialHidOperation::Ak820Assignment { change, step };
            match self.start_vial_hid_operation(ctx, op) {
                VialHidTaskStart::Started => (),
                VialHidTaskStart::NoDevice => self.invalidate_assignments(),
                VialHidTaskStart::Busy => (),
            }
        }
    }

    pub(super) fn complete_assignment(&mut self, change: AssignmentChange, step: AssignmentStep) {
        let redo = step.forward();
        if !self.assignment_matches(change, step) {
            self.invalidate_assignments();
            return;
        }
        let layout = self.layout.as_mut().expect("checked assignment layout");
        let value = change.values(redo).1;
        match (change.slot, value) {
            (AssignmentSlot::Key { .. }, _) => {
                layout.set_key_binding(change.layer, change.index, value)
            }
            (AssignmentSlot::Encoder { .. }, KeyBinding::Vial(keycode)) => {
                layout.set_encoder_keycode(change.layer, change.index, keycode)
            }
            _ => {
                self.invalidate_assignments();
                return;
            }
        }
        if step == AssignmentStep::Initial {
            self.record_assignment(
                change.layer,
                change.index,
                change.slot,
                KeyBinding::Vial(change.before),
                KeyBinding::Vial(change.after),
            );
            self.refresh_layer_picker_content_flags();
            return;
        }
        if redo {
            self.assignment_redo.pop();
            self.undo_stack.push(UndoAction::Assignment(change));
        } else {
            self.undo_stack.pop();
            if !self.assignment_redo.is_empty()
                && self.assignment_redo_depth != self.undo_stack.len() + 1
            {
                self.assignment_redo.clear();
            }
            self.assignment_redo.push(change);
        }
        self.assignment_redo_depth = self.undo_stack.len();
        self.refresh_layer_picker_content_flags();
        self.assignment_feedback(change, redo, false);
    }
}

#[cfg(test)]
mod tests {
    use super::super::vial_hid_task::poll_until_vial_hid_idle;
    use super::*;
    use crate::hid::{HidDevice, TestHidRecorder};
    use std::sync::{
        atomic::{AtomicU16, Ordering},
        Arc,
    };

    fn session(
        ctx: &egui::Context,
        encoder: bool,
    ) -> (EntropyApp, TestHidRecorder, Arc<AtomicU16>) {
        let mut app = EntropyApp::new_ak820_demo_for_context(ctx);
        let mut device = app.device_manager.devices()[0].clone();
        device.path = "offline-history".into();
        device.instance_token = "offline-history-1".into();
        let (hid, log) =
            HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        log.bind_device(device.clone());
        app.device_manager.replace_devices(vec![device]);
        app.selected_device = Some(0);
        app.hid_device = Some(hid.into());
        app.ak820_demo = false;
        app.ak820_demo_profile = None;
        app.deferred_device_load = DeferredDeviceLoadState::complete(6);
        app.vial_unlocked = Some(true);
        let layout = app.layout.as_mut().unwrap();
        layout.set_keycode(0, 0, 4);
        layout.set_encoder_keycode(0, 0, 4);
        let direction = layout.encoders[0].direction;
        let device_value = Arc::new(AtomicU16::new(4));
        let current = device_value.clone();
        log.respond_by(move |p| {
            let mut r = *p;
            match (p[0], p[1]) {
                (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
                (5, 0) if !encoder => {
                    current.store(u16::from_be_bytes([p[4], p[5]]), Ordering::SeqCst)
                }
                (4, 0) if !encoder => {
                    r[4..6].copy_from_slice(&current.load(Ordering::SeqCst).to_be_bytes())
                }
                (0xfe, 4) if encoder => {
                    assert_eq!(p[4], direction);
                    current.store(u16::from_be_bytes([p[5], p[6]]), Ordering::SeqCst);
                }
                (0xfe, 3) if encoder => {
                    r[..4].fill(0);
                    let at = usize::from(direction) * 2;
                    r[at..at + 2].copy_from_slice(&current.load(Ordering::SeqCst).to_be_bytes());
                }
                _ => panic!("unexpected assignment command"),
            }
            Some(Ok(r))
        });
        (app, log, device_value)
    }

    fn assign(app: &mut EntropyApp, ctx: &egui::Context, encoder: bool, code: u16) {
        if encoder {
            assert!(app.assign_encoder_keycode(ctx, 0, 0, code));
        } else {
            assert!(app.assign_key_binding(ctx, 0, 0, code.into()));
        }
    }

    #[test]
    fn assignment_target_distinguishes_layer_slot_and_kind() {
        let change = AssignmentChange {
            generation: 1,
            demo: false,
            layer: 2,
            index: 3,
            slot: AssignmentSlot::Encoder {
                index: 0,
                direction: 1,
            },
            before: 4,
            after: 5,
        };
        assert!(change.targets(2, 3, true));
        assert!(!change.targets(1, 3, true));
        assert!(!change.targets(2, 4, true));
        assert!(!change.targets(2, 3, false));
        assert!(std::mem::size_of::<Option<AssignmentChange>>() <= 32);
    }

    #[test]
    fn changed_list_tracks_current_values_for_key_and_knob() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
        for encoder in [false, true] {
            let before = if encoder { app.layout.as_ref().unwrap().get_encoder_keycode(0, 0) } else { app.layout.as_ref().unwrap().get_keycode(0, 0) };
            let after = if before == 4 { 5 } else { 4 };
            assign(&mut app, &ctx, encoder, after);
            assert!(app.changed_assignments().contains(&(0, 0, encoder, before.into(), after.into())));
            assign(&mut app, &ctx, encoder, before);
            assert!(!app.changed_assignments().iter().any(|entry| entry.2 == encoder));
        }
        app.connection_generation += 1;
        assert!(app.changed_assignments().is_empty());
    }

    #[test]
    fn history_marker_tracks_revert_and_session_generation() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
        let key = &app.layout.as_ref().unwrap().keys[0];
        let slot = AssignmentSlot::Key {
            row: key.row,
            col: key.col,
        };
        let before = app.layout.as_ref().unwrap().get_key_binding(0, 0);
        let after = KeyBinding::Vial(if before == KeyBinding::Vial(4) { 5 } else { 4 });
        app.layout.as_mut().unwrap().set_key_binding(0, 0, after);
        app.record_assignment(0, 0, slot, before, after);
        assert!(app.assignment_changed_in_history(0, 0, false));
        app.layout.as_mut().unwrap().set_key_binding(0, 0, before);
        assert!(!app.assignment_changed_in_history(0, 0, false));
        app.layout.as_mut().unwrap().set_key_binding(0, 0, after);
        app.connection_generation += 1;
        assert!(!app.assignment_changed_in_history(0, 0, false));
    }

    #[test]
    fn baseline_survives_eviction_undo_redo_and_revert_for_keys_and_knob() {
        let ctx = egui::Context::default();
        for encoder in [false, true] {
            let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
            let original = if encoder {
                app.layout.as_ref().unwrap().get_encoder_keycode(0, 0)
            } else {
                app.layout.as_ref().unwrap().get_keycode(0, 0)
            };
            let a = if original == 4 { 5 } else { 4 };
            let b = if original == 6 { 7 } else { 6 };
            for n in 0..130 {
                assign(&mut app, &ctx, encoder, if n % 2 == 0 { a } else { b });
            }
            assert_eq!(app.undo_stack.len(), LIMIT);
            assert!(app.assignment_changed_in_history(0, 0, encoder));
            assert_eq!(app.assignment_change_count(0), 1);
            app.undo(&ctx);
            assert!(app.assignment_changed_in_history(0, 0, encoder));
            app.replay_assignment(&ctx, true);
            assert!(app.assignment_changed_in_history(0, 0, encoder));
            assign(&mut app, &ctx, encoder, original);
            assert!(!app.assignment_changed_in_history(0, 0, encoder));
            assert_eq!(app.assignment_change_count(0), 0);
            app.undo(&ctx);
            assert!(app.assignment_changed_in_history(0, 0, encoder));
            app.invalidate_assignments();
            assert_eq!(app.assignment_change_count(0), 0);
        }
    }

    #[test]
    fn restore_selected_assignment_is_undoable_for_key_and_encoder() {
        let ctx = egui::Context::default();
        for encoder in [false, true] {
            let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
            let original = if encoder {
                app.layout.as_ref().unwrap().get_encoder_keycode(0, 0)
            } else {
                app.layout.as_ref().unwrap().get_keycode(0, 0)
            };
            let changed = if original == 4 { 5 } else { 4 };
            assign(&mut app, &ctx, encoder, changed);
            if encoder {
                app.selected_encoder = Some((0, 0));
            } else {
                app.selected_key = Some((0, 0));
            }
            assert!(app.selected_assignment_baseline().is_some());
            app.restore_selected_assignment(&ctx);
            assert!(!app.assignment_changed_in_history(0, 0, encoder));
            app.undo(&ctx);
            assert!(app.assignment_changed_in_history(0, 0, encoder));
            let actual = if encoder {
                app.layout.as_ref().unwrap().get_encoder_keycode(0, 0)
            } else {
                app.layout.as_ref().unwrap().get_keycode(0, 0)
            };
            assert_eq!(actual, changed);
        }
    }

    #[test]
    fn baseline_rejects_stale_owner_and_shifted_address() {
        let ctx = egui::Context::default();
        let mut app = EntropyApp::new_ak820_demo_for_context(&ctx);
        let original = app.layout.as_ref().unwrap().get_keycode(0, 0);
        assign(&mut app, &ctx, false, if original == 4 { 5 } else { 4 });
        assert_eq!(app.assignment_change_count(0), 1);
        app.layout.as_mut().unwrap().keys[0].row ^= 1;
        assert_eq!(app.assignment_change_count(0), 0);
        app.layout.as_mut().unwrap().keys[0].row ^= 1;
        app.ak820_demo = false;
        assert_eq!(app.assignment_change_count(0), 0);
        app.ak820_demo = true;
        app.connection_generation += 1;
        assert_eq!(app.assignment_change_count(0), 0);
    }

    #[test]
    fn changed_instance_cannot_receive_an_initial_assignment_or_mutate_the_old_layout() {
        for encoder in [false, true] {
            let ctx = egui::Context::default();
            let (mut app, log, value) = session(&ctx, encoder);
            let mut other = app.device_manager.devices()[0].clone();
            other.instance_token.push_str("-replugged");
            app.device_manager.replace_devices(vec![other]);
            assign(&mut app, &ctx, encoder, 5);
            assert!(!app.vial_hid_task_active());
            assert!(log.requests().is_empty());
            assert_eq!(value.load(Ordering::SeqCst), 4);
            let layout = app.layout.as_ref().unwrap();
            assert_eq!(layout.get_encoder_keycode(0, 0), 4);
            assert_eq!(layout.get_keycode(0, 0), 4);
            assert!(app.hid_device.is_none());
            assert!(app.undo_stack.is_empty() && app.assignment_redo.is_empty());
        }
    }

    #[test]
    fn stale_initial_binding_stops_before_set_and_reports_recovery_in_both_languages() {
        use crate::i18n::Language;
        for encoder in [false, true] {
            for (lang, reason, recovery) in [
                (
                    Language::Russian,
                    "изменено на клавиатуре",
                    "Прочитайте раскладку заново",
                ),
                (
                    Language::English,
                    "changed on the keyboard",
                    "Read the keymap again",
                ),
            ] {
                let ctx = egui::Context::default();
                let (mut app, log, value) = session(&ctx, encoder);
                app.app_settings.language = lang;
                value.store(6, Ordering::SeqCst);
                assign(&mut app, &ctx, encoder, 5);
                poll_until_vial_hid_idle(&mut app, &ctx);
                assert_eq!(log.requests().len(), 2);
                assert_eq!(value.load(Ordering::SeqCst), 6);
                assert!(
                    app.status_msg.contains(reason) && app.status_msg.contains(recovery),
                    "{}",
                    app.status_msg
                );
                let layout = app.layout.as_ref().unwrap();
                assert_eq!(layout.get_keycode(0, 0), 4);
                assert_eq!(layout.get_encoder_keycode(0, 0), 4);
                assert!(app.undo_stack.is_empty() && app.assignment_redo.is_empty());
                assert!(app.ak820_persistent_edits_blocked());
            }
        }
    }

    #[test]
    fn in_flight_initial_edit_never_publishes_to_a_replacement_device() {
        for encoder in [false, true] {
            for new_generation in [false, true] {
                let ctx = egui::Context::default();
                let (mut app, _, _) = session(&ctx, encoder);
                app.app_settings.language = crate::i18n::Language::English;
                assign(&mut app, &ctx, encoder, 5);
                assert!(app.status_msg.contains("Saving") && app.status_msg.contains("→"));
                assert!(app.vial_hid_task_active());
                for completed in [false, true] {
                    if completed {
                        let mut replacement = app.device_manager.devices()[0].clone();
                        replacement.instance_token.push_str("-other");
                        app.device_manager.replace_devices(vec![replacement]);
                        if new_generation {
                            app.connection_generation += 1;
                            app.status_msg = "New session".into();
                        }
                        poll_until_vial_hid_idle(&mut app, &ctx);
                    }
                    let layout = app.layout.as_ref().unwrap();
                    assert_eq!(layout.get_encoder_keycode(0, 0), 4);
                    assert_eq!(layout.get_keycode(0, 0), 4);
                    assert!(app.undo_stack.is_empty() && app.assignment_redo.is_empty());
                }
                assert!(app.hid_device.is_none());
                if new_generation {
                    assert_eq!(app.status_msg, "New session");
                } else {
                    assert!(app.status_msg.contains("unconfirmed"), "{}", app.status_msg);
                    assert_eq!(app.vial_unlocked, None);
                }
            }
        }
    }

    #[test]
    fn history_moves_only_after_the_serialized_readback() {
        for encoder in [false, true] {
            let ctx = egui::Context::default();
            let (mut app, log, value) = session(&ctx, encoder);
            assign(&mut app, &ctx, encoder, 5);
            assert!(app.undo_stack.is_empty());
            poll_until_vial_hid_idle(&mut app, &ctx);
            assert_eq!(value.load(Ordering::SeqCst), 5, "{}", app.status_msg);
            assert_eq!(app.undo_stack.len(), 1);
            app.selected_layer = 1;
            for redo in [false, true, false] {
                let previous = log.requests().len();
                if redo {
                    app.replay_assignment(&ctx, true);
                } else {
                    app.undo(&ctx);
                }
                assert!(app.vial_hid_task_active(), "{}", app.status_msg);
                assert_eq!(app.undo_stack.len(), usize::from(!redo));
                assert_eq!(app.assignment_redo.len(), usize::from(redo));
                poll_until_vial_hid_idle(&mut app, &ctx);
                assert_eq!(app.undo_stack.len(), usize::from(redo));
                assert_eq!(app.assignment_redo_available(), !redo);
                let commands: Vec<_> = log.requests()[previous..]
                    .iter()
                    .map(|p| [p[0], p[1]])
                    .collect();
                let (check, write) = if encoder {
                    ([0xfe, 3], [0xfe, 4])
                } else {
                    ([4, 0], [5, 0])
                };
                assert_eq!(commands, [[0xfd, 1], check, write, check, [0xfd, 1]]);
                assert_eq!(value.load(Ordering::SeqCst), if redo { 5 } else { 4 });
            }
            let previous = log.requests().len();
            assign(&mut app, &ctx, encoder, 4);
            assert_eq!(previous, log.requests().len());
            assert!(app.assignment_redo_available());
            assign(&mut app, &ctx, encoder, 6);
            poll_until_vial_hid_idle(&mut app, &ctx);
            assert!(!app.assignment_redo_available());
        }
    }

    #[test]
    fn history_stops_on_external_edit_without_trying_a_setter() {
        for encoder in [false, true] {
            let ctx = egui::Context::default();
            let (mut app, log, value) = session(&ctx, encoder);
            assign(&mut app, &ctx, encoder, 5);
            poll_until_vial_hid_idle(&mut app, &ctx);
            app.undo(&ctx);
            poll_until_vial_hid_idle(&mut app, &ctx);
            assert!(app.assignment_redo_available());
            app.app_settings.language = crate::i18n::Language::English;
            value.store(6, Ordering::SeqCst);
            let previous = log.requests().len();
            app.replay_assignment(&ctx, true);
            poll_until_vial_hid_idle(&mut app, &ctx);
            assert_eq!(log.requests().len(), previous + 2);
            assert!(
                app.status_msg.contains("changed on the keyboard"),
                "{}",
                app.status_msg
            );
            assert_eq!(value.load(Ordering::SeqCst), 6);
            assert!(app.undo_stack.is_empty() && app.assignment_redo.is_empty());
            assert!(app.ak820_persistent_edits_blocked());
            app.replay_assignment(&ctx, true);
            assert_eq!(log.requests().len(), previous + 2);
        }
    }

    #[test]
    fn echoed_clockwise_zero_readback_does_not_confirm_a_replay() {
        let ctx = egui::Context::default();
        let (mut app, log, _) = session(&ctx, true);
        app.app_settings.language = crate::i18n::Language::English;
        let layout = app.layout.as_mut().unwrap();
        let index = layout
            .encoders
            .iter()
            .position(|e| e.direction == 1)
            .unwrap();
        layout.set_encoder_keycode(0, index, 4);
        app.record_assignment(
            0,
            index,
            AssignmentSlot::Encoder {
                index: 0,
                direction: 1,
            },
            0u16.into(),
            4u16.into(),
        );
        let mut wrote = false;
        log.respond_by(move |p| {
            let mut r = *p;
            match (p[0], p[1]) {
                (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
                (0xfe, 3) if !wrote => r[..4].copy_from_slice(&[0, 6, 0, 4]),
                (0xfe, 4) => {
                    assert_eq!(p[4..7], [1, 0, 0]);
                    assert!(!wrote);
                    wrote = true;
                }
                (0xfe, 3) => assert_eq!(r[..4], [0xfe, 3, 0, 0]),
                _ => panic!("unexpected command"),
            }
            Some(Ok(r))
        });
        app.undo(&ctx);
        poll_until_vial_hid_idle(&mut app, &ctx);
        assert!(
            app.status_msg.contains("readback did not match"),
            "{}",
            app.status_msg
        );
        assert!(app.assignment_redo.is_empty() && app.undo_stack.is_empty());
        assert_eq!(
            app.layout.as_ref().unwrap().get_encoder_keycode(0, index),
            4
        );
        assert!(app.ak820_persistent_edits_blocked());
        assert_eq!(log.requests().len(), 4);
    }

    #[test]
    fn history_cannot_follow_a_stale_connection_or_shifted_address() {
        for disconnect in [true, false] {
            let ctx = egui::Context::default();
            let (mut app, log, _) = session(&ctx, false);
            assign(&mut app, &ctx, false, 5);
            poll_until_vial_hid_idle(&mut app, &ctx);
            let count = log.requests().len();
            if disconnect {
                app.connection_generation += 1;
            } else {
                app.layout.as_mut().unwrap().keys[0].row ^= 1;
            }
            app.undo(&ctx);
            assert_eq!(log.requests().len(), count);
            assert!(app.undo_stack.is_empty() && app.assignment_redo.is_empty());
        }
    }
}
