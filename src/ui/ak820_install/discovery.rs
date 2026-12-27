// SPDX-License-Identifier: GPL-3.0-or-later
//! One background lookup per connection. It owns no HID object. Results from
//! a previous device or a reconnect cannot authorize the next click.
use super::*;
use ak820_update::{Issue, Offer, Source};
use std::time::{Duration, Instant};

type ResultOfCheck = Result<Arc<Offer>, Issue>;

pub(super) struct Discovery {
    generation: u64,
    device: crate::device::Device,
    pub(super) source: Source,
    started: Instant,
    cancel: Arc<AtomicBool>,
    receiver: Option<mpsc::Receiver<ResultOfCheck>>,
    pub(super) result: Option<ResultOfCheck>,
}
impl Drop for Discovery {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Discovery {
    fn new(generation: u64, device: crate::device::Device, source: Source) -> Self {
        Self {
            generation,
            device,
            source,
            started: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            receiver: None,
            result: None,
        }
    }
    fn start(&mut self, ctx: &egui::Context) {
        let cancel = Arc::clone(&self.cancel);
        let source = self.source.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        let _ = std::thread::Builder::new()
            .name("ak820-releases".into())
            .spawn(move || {
                let result = ak820_update::check(&source, &cancel);
                if !cancel.load(Ordering::Acquire) && tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            });
    }
    fn matches(&self, app: &EntropyApp) -> bool {
        let Some(device) = app
            .selected_device
            .and_then(|i| app.device_manager.devices().get(i))
        else {
            return false;
        };
        !app.ak820_demo
            && !app.headless
            && self.generation == app.connection_generation
            && matches!(app.connect_state, ConnectState::Idle)
            && device.is_ak820()
            && device.path == self.device.path
            && device.instance_token == self.device.instance_token
            && !device.path.is_empty()
            && !device.instance_token.is_empty()
            && match app
                .hid_device
                .as_ref()
                .and_then(|session| session.as_vial())
            {
                Some(hid) => {
                    hid.is_bound_to(device)
                        && hid.ak820_update_source().as_ref() == Some(&self.source)
                }
                None => app.hid_write_task_owner_active() || app.ak820_os_indicator_owns_hid(),
            }
    }
    fn refresh_after(&self) -> Duration {
        match &self.result {
            Some(Ok(offer)) if offer.offline => Duration::from_secs(900),
            Some(Err(Issue::Offline | Issue::Incomplete)) => Duration::from_secs(900),
            _ => Duration::from_secs(24 * 3600),
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.receiver {
            self.result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(Issue::Offline)),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_secs(1));
                    return;
                }
            };
            self.receiver = None;
        }
        ctx.request_repaint_after(self.refresh_after().saturating_sub(self.started.elapsed()));
    }
}

impl EntropyApp {
    pub(super) fn keyboard_update_check(&self) -> Option<&Discovery> {
        self.ak820_install_runtime
            .discovery
            .as_ref()
            .filter(|d| d.matches(self))
    }

    pub(in crate::app) fn ak820_update_only(&self) -> bool {
        self.layout.is_none()
            && (self.ak820_install_runtime.owns_hid()
                || self
                    .hid_device
                    .as_ref()
                    .and_then(|session| session.as_vial())
                    .and_then(|hid| hid.ak820_update_source())
                    .is_some_and(|s| !s.editor_compatible))
    }

    pub(super) fn poll_keyboard_updates(&mut self, ctx: &egui::Context) {
        let runtime = &self.ak820_install_runtime;
        if runtime.owns_hid() || runtime.has_result() || runtime.waiting_for_owner() {
            return;
        }
        if crate::isolated_runtime() || self.ak820_demo || self.headless {
            return;
        }
        if self
            .keyboard_update_check()
            .is_some_and(|d| d.started.elapsed() < d.refresh_after())
        {
            if let Some(check) = self.ak820_install_runtime.discovery.as_mut() {
                check.poll(ctx);
            }
            return;
        }
        self.ak820_install_runtime.discovery = None;
        let Some((device, source)) = page::selected_verified(self) else {
            return;
        };
        let mut check = Discovery::new(self.connection_generation, device, source);
        check.start(ctx);
        check.poll(ctx);
        self.ak820_install_runtime.discovery = Some(check);
    }
}

#[cfg(test)]
pub(super) fn simulate(app: &mut EntropyApp, result: ResultOfCheck) {
    let (device, source) = page::selected_verified(app).unwrap();
    let mut discovery = Discovery::new(app.connection_generation, device, source);
    discovery.result = Some(result);
    app.ak820_install_runtime.discovery = Some(discovery);
}
