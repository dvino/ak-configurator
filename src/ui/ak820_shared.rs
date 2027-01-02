//! The desktop keeps its USB lease. Only a verified, idle session can move
//! to the MCP worker, and only for the lifetime of one operation.
use super::{ConnectResult, EntropyApp};
use crate::{device::Device, hid::HidDevice};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

// The GUI never waits on the worker. A dropped or expired request cannot
// cause a later device operation when the window resumes.
enum Request {
    Selected(SyncSender<Option<Device>>),
    Acquire {
        target: Device,
        generation: Option<u64>,
        reply: SyncSender<Option<Loan>>,
    },
}

#[derive(Clone)]
pub(crate) struct Owner {
    ctx: egui::Context,
    tx: SyncSender<Request>,
}

impl Owner {
    pub(crate) fn selected(&self) -> Result<Option<Device>, ()> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx.try_send(Request::Selected(reply)).map_err(|_| ())?;
        self.ctx.request_repaint();
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .map_err(|_| ())
    }

    pub(crate) fn acquire(&self, target: &Device, generation: Option<u64>) -> Option<Loan> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx
            .try_send(Request::Acquire {
                target: target.clone(),
                generation,
                reply,
            })
            .ok()?;
        self.ctx.request_repaint();
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .ok()
            .flatten()
    }
}

pub(super) struct Inbox(Receiver<Request>);

#[derive(Default)]
pub(crate) struct Updates {
    pub(crate) settings: Option<Box<ConnectResult>>,
    pub(crate) lock: Option<(bool, Vec<(u8, u8)>)>,
    pub(crate) preview: Option<crate::ak820_edit::Edit>,
}

struct Returned {
    hid: HidDevice,
    updates: Updates,
}

pub(super) struct Pending {
    generation: u64,
    returned: Receiver<Returned>,
}

pub(crate) struct Loan {
    pub(crate) continuous: bool,
    pub(crate) generation: u64,
    pub(crate) hid: HidDevice,
    pub(crate) completion: Completion,
}

pub(crate) struct Completion {
    tx: SyncSender<Returned>,
    ctx: egui::Context,
}

impl Completion {
    pub(crate) fn finish(self, hid: HidDevice) {
        self.publish(hid, Updates::default());
    }

    pub(crate) fn publish(self, hid: HidDevice, updates: Updates) {
        let _ = self.tx.send(Returned { hid, updates });
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        self.ctx.request_repaint();
    }
}

impl EntropyApp {
    pub(super) fn mcp_owner(&mut self, ctx: &egui::Context) -> Owner {
        let (tx, rx) = mpsc::sync_channel(4);
        self.mcp_inbox = Some(Inbox(rx));
        Owner {
            tx,
            ctx: ctx.clone(),
        }
    }

    pub(super) fn poll_mcp_requests(&mut self, ctx: &egui::Context) {
        self.poll_mcp_loan(ctx);
        let Some(inbox) = &self.mcp_inbox else { return };
        // Wait for a complete frame or indicator exchange. Their completion
        // wakes the UI before it can dispatch the next frame.
        if self.mcp_pending.is_some()
            || self.ak820_rgb_scene_owns_hid()
            || self.ak820_os_indicator_owns_hid()
        {
            return;
        }
        let request = match inbox.0.try_recv() {
            Ok(request) => request,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                // Do not respawn a failed listener every frame.
                return;
            }
        };
        let (target, generation, reply) = match request {
            Request::Selected(reply) => {
                let selected = self
                    .selected_device
                    .and_then(|i| self.device_manager.devices().get(i))
                    .filter(|device| {
                        !self.ak820_demo
                            && device.is_ak820()
                            && self.hid_device.as_ref().is_some_and(|hid| {
                                hid.is_bound_to(device) && hid.ak820_editing_ready()
                            })
                    })
                    .cloned();
                let _ = reply.send(selected);
                ctx.request_repaint();
                return;
            }
            Request::Acquire {
                target,
                generation,
                reply,
            } => (target, generation, reply),
        };
        let loan = self.lend_to_mcp(ctx, &target, generation);
        if let Err(mpsc::SendError(Some(loan))) = reply.send(loan) {
            loan.completion.finish(loan.hid);
            self.poll_mcp_loan(ctx);
        }
        ctx.request_repaint();
    }

    pub(super) fn lend_to_mcp(
        &mut self,
        ctx: &egui::Context,
        target: &Device,
        expected: Option<u64>,
    ) -> Option<Loan> {
        let generation = self.connection_generation;
        if expected.is_some_and(|id| id != generation)
            || self.mcp_pending.is_some()
            || !super::ak820_install::can_share_with_mcp(self, ctx)
        {
            return None;
        }
        let hid = self.hid_device.as_ref()?.as_vial()?;
        if !hid.is_bound_to(target) || !hid.ak820_editing_ready() {
            return None;
        }
        let hid = self.hid_device.take()?.into_vial().ok()?;
        let (tx, returned) = mpsc::sync_channel(1);
        self.mcp_pending = Some(Pending {
            generation,
            returned,
        });
        ctx.request_repaint();
        Some(Loan {
            continuous: self.ak820_rgb_continuous(),
            generation,
            hid,
            completion: Completion {
                tx,
                ctx: ctx.clone(),
            },
        })
    }

    // Change only device-backed fields. Preserve the active layer, local
    // names, annotations, geometry and the editor's existing connection.
    fn apply_shared_settings(&mut self, r: ConnectResult) {
        if let Some(layout) = self.layout.as_mut() {
            if layout.layers != r.layout.layers || layout.encoder_layers != r.layout.encoder_layers
            {
                layout.layers = r.layout.layers;
                layout.encoder_layers = r.layout.encoder_layers;
                self.undo_stack.clear();
                self.assignment_redo.clear();
                self.refresh_layer_picker_content_flags();
            }
        }
        if let Some(image) = &mut self.ak820_connected_image {
            image.key_behavior = r.ak820_key_behavior;
        }
        if let Some((unlocked, keys)) = r.vial_unlock_status {
            self.vial_unlocked = Some(unlocked);
            self.vial_unlock_keys = keys;
        }
        // Device pages also keep individual controls outside key_behavior.
        // Leave an unchanged text buffer alone while the editor has focus.
        self.combo_term = r.combo_term.or(Some(50));
        self.auto_shift_options = r.auto_shift_options;
        if self.auto_shift_timeout != r.auto_shift_timeout {
            self.auto_shift_timeout = r.auto_shift_timeout;
            self.auto_shift_timeout_text = r
                .auto_shift_timeout
                .map(|v| v.to_string())
                .unwrap_or_default();
        }
        self.mouse_keys_settings = r.mouse_keys_settings;
        self.tap_hold_settings = r.tap_hold_settings;
        self.magic_settings = r.magic_settings;
        self.one_shot_settings = r.one_shot_settings;
        self.grave_escape_settings = r.grave_escape_settings;
        if let Some(info) = self.device_about_info.as_mut() {
            info.caps_word_ruleset = r.about_info.caps_word_ruleset;
        }
        self.rgb_settings = r.rgb_settings;
        if self.keycode_picker.macro_texts != r.macro_texts {
            self.keycode_picker.reset_macro_editor();
            self.keycode_picker.macro_actions = r
                .macro_texts
                .iter()
                .map(|bytes| crate::keycode_picker::decode_macro_actions(bytes))
                .collect();
            self.keycode_picker.macro_texts = r.macro_texts;
        }
        if self.combo_entries != r.combo_entries {
            self.combo_synced_entries = r.combo_entries.clone();
            self.combo_entries = r.combo_entries;
            self.combo_edit_revision = self.combo_edit_revision.wrapping_add(1);
            self.combo_undo_stack.clear();
            self.combo_undo_recovery = None;
        }
        if self.keycode_picker.tap_dance_entries != r.tap_dance_entries {
            self.keycode_picker.tap_dance_synced_entries = r.tap_dance_entries.clone();
            self.keycode_picker.tap_dance_entries = r.tap_dance_entries;
        }
        if self.key_override_entries != r.key_override_entries
            || self.alt_repeat_entries != r.alt_repeat_entries
        {
            if self.key_override_entries != r.key_override_entries {
                self.key_override_entries = r.key_override_entries;
                self.key_override_undo_stack.clear();
            }
            if self.alt_repeat_entries != r.alt_repeat_entries {
                self.alt_repeat_entries = r.alt_repeat_entries;
                self.alt_repeat_undo_stack.clear();
            }
            self.remember_ak820_tables();
        }
    }

    pub(super) fn poll_mcp_loan(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.mcp_pending else {
            return;
        };
        let returned = pending.returned.try_recv();
        if matches!(returned, Err(TryRecvError::Empty)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
            return;
        }
        let generation = pending.generation;
        self.mcp_pending = None;
        if generation == self.connection_generation && self.hid_device.is_none() {
            let selected = self
                .selected_device
                .and_then(|i| self.device_manager.devices().get(i));
            match returned {
                Ok(Returned { hid, updates })
                    if hid.is_transport_available()
                        && hid.ak820_editing_ready()
                        && selected.is_some_and(|d| hid.is_bound_to(d)) =>
                {
                    self.hid_device = Some(hid.into());
                    if let Some(result) = updates.settings {
                        self.apply_shared_settings(*result);
                    }
                    if let Some((unlocked, keys)) = updates.lock {
                        self.vial_unlocked = Some(unlocked);
                        self.vial_unlock_keys = keys;
                    }
                    if let Some(crate::ak820_edit::Edit::Rgb {
                        effect,
                        speed,
                        hue,
                        saturation,
                        brightness,
                        save: false,
                    }) = updates.preview
                    {
                        let rgb = &mut self.rgb_settings;
                        rgb.effect = effect;
                        if effect != 0 {
                            rgb.last_enabled_effect = effect;
                        }
                        rgb.speed = speed;
                        rgb.hue = hue;
                        rgb.saturation = saturation;
                        rgb.brightness = brightness;
                    }
                }
                _ => {
                    let ru = self.app_settings.language == crate::i18n::Language::Russian;
                    self.clear_connected_keyboard_state(if ru {
                        "Связь с клавиатурой прервана во время операции MCP"
                    } else {
                        "Keyboard disconnected during MCP operation"
                    });
                    self.ak820_connected_image = None;
                }
            }
        }
        self.resume_pending_device_connect();
    }
}
