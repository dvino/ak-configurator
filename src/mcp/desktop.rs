//! An editor-backed session pins the desktop connection generation but holds
//! its HID handle only during a device operation.
use super::*;
use crate::app::ak820_shared::Owner;

pub(super) struct Desktop {
    pub owner: Owner,
    pub continuous: bool,
    completion: Option<crate::app::ak820_shared::Completion>,
    pub generation: Option<u64>,
    pub updates: crate::app::ak820_shared::Updates,
}

impl Desktop {
    pub fn new(owner: Owner) -> Self {
        Self {
            owner,
            continuous: false,
            completion: None,
            generation: None,
            updates: Default::default(),
        }
    }
}

impl Engine {
    pub(super) fn with_device(
        &mut self,
        s: &Shared,
        operation: impl FnOnce(&mut Self, &Shared) -> Value,
    ) -> Value {
        if self.desktop.is_none() || self.session.is_none() || self.stopped {
            return operation(self, s);
        }
        let Some(device) = self.keyboard.device.clone() else {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some(("SESSION_STALE", "No selected keyboard")),
            );
        };
        self.with_loan(s, &device, operation)
    }

    pub(super) fn with_loan(
        &mut self,
        s: &Shared,
        target: &Device,
        operation: impl FnOnce(&mut Self, &Shared) -> Value,
    ) -> Value {
        let desktop = self.desktop.as_mut().expect("desktop session");
        let Some(mut loan) = desktop.owner.acquire(target, desktop.generation) else {
            return envelope(s, "failed", Value::Null, Some(("DEVICE_BUSY",
                "The editor is busy or the keyboard connection changed. Check the selected keyboard.")));
        };
        if s.cancel.load(Ordering::Acquire) || crate::mcp::boundary::check().is_err() {
            loan.completion.finish(loan.hid);
            return envelope(
                s,
                "cancelled",
                Value::Null,
                Some(("CANCELLED", "Cancelled before device access")),
            );
        }
        if !s.control {
            loan.hid.set_loan_guard(&s.trace, true);
        }
        desktop.continuous = loan.continuous;
        loan.hid.ak820_shared_frame_gap(loan.continuous);
        desktop.completion = Some(loan.completion);
        self.hid = Some(loan.hid);
        let result = operation(self, s);
        let desktop = self.desktop.as_mut().unwrap();
        desktop.continuous = false;
        desktop.generation = self.session.as_ref().map(|_| loan.generation);
        // Playback may have returned the last frame before its timer expired.
        let Some(completion) = desktop.completion.take() else {
            debug_assert!(self.hid.is_none());
            return result;
        };
        let mut updates = std::mem::take(&mut desktop.updates);
        if self.stopped || result["error"].is_object() {
            // A cancelled hold may have a verified final lock status.
            updates.settings = None;
            updates.preview = None;
        }
        if let Some(mut hid) = self.hid.take() {
            hid.ak820_shared_frame_gap(false);
            if !s.control {
                hid.set_loan_guard(&s.trace, false);
            }
            completion.publish(hid, updates);
        } else if self.session.is_some() {
            self.stop_session(s);
        }
        result
    }

    // Continuous MCP playback is control-only. Give the editor back the
    // complete handle before sleeping, including the final frame interval.
    pub(super) fn finish_frame(&mut self) {
        let Some(desktop) = self.desktop.as_mut() else {
            return;
        };
        let hid = self.hid.take().expect("verified playback owner");
        hid.ak820_shared_frame_gap(false);
        desktop
            .completion
            .take()
            .expect("playback loan")
            .publish(hid, std::mem::take(&mut desktop.updates));
    }

    pub(super) fn acquire_frame(&mut self) -> bool {
        let Some(desktop) = self.desktop.as_mut() else {
            return true;
        };
        if desktop.completion.is_some() {
            return self.hid.is_some();
        }
        let (Some(target), Some(generation)) = (&self.keyboard.device, desktop.generation) else {
            return false;
        };
        let Some(loan) = desktop.owner.acquire(target, Some(generation)) else {
            return false;
        };
        if loan.hid.ak820_image() != Some(crate::ak820::ImageContract::CurrentMain)
            || !loan.hid.ak820_editing_ready()
        {
            loan.completion.finish(loan.hid);
            return false;
        }
        desktop.continuous = loan.continuous;
        loan.hid.ak820_shared_frame_gap(loan.continuous);
        desktop.completion = Some(loan.completion);
        self.hid = Some(loan.hid);
        true
    }

    pub(super) fn open_desktop(&mut self, s: &Shared, device: Device, full: bool) -> Value {
        self.with_loan(s, &device, |e, s| {
            let hid = e.hid.as_ref().unwrap();
            let Some(source) = hid.ak820_update_source().filter(|v| v.supports_editor()) else {
                return envelope(
                    s,
                    "failed",
                    Value::Null,
                    Some(("POLICY_BLOCKED", "Unsupported keyboard image")),
                );
            };
            let Ok(status) = hid.ak820_diagnostic_status() else {
                return envelope(
                    s,
                    "failed",
                    Value::Null,
                    Some(("READBACK_MISMATCH", "Keyboard status unavailable")),
                );
            };
            if status.ensure_ready().is_err() {
                return envelope(
                    s,
                    "failed",
                    Value::Null,
                    Some(("STORAGE_FAULT", "Storage is not ready")),
                );
            }
            e.keyboard.device = Some(device.clone());
            if full && e.refresh_settings(s).is_err() {
                return envelope(
                    s,
                    "failed",
                    Value::Null,
                    Some(("READBACK_MISMATCH", "Shared read failed")),
                );
            }
            e.image = image_json(&source);
            e.generation += 1;
            let session = format!(
                "session-{}-{}",
                s.nonce,
                s.sequence.fetch_add(1, Ordering::Relaxed)
            );
            e.session = Some(session.clone());
            let data = json!({"device_session_id":session,"session_generation":e.generation,
                "state":if full {"ready"}else{"diagnostic"},"image":e.image,"storage":status,
                "settings_ready":full,"allowed_operations":e.read_sections(),"shared":true});
            s.cached.lock().unwrap().session = Some(data.clone());
            envelope(s, "ok", data, None)
        })
    }
}
