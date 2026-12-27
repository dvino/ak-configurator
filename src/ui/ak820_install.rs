// SPDX-License-Identifier: GPL-3.0-or-later
//! The About keyboard page lends its existing HID owner to one update worker.
use super::*;
use crate::ak820_update::{self, Failure};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};

struct Worker {
    result: mpsc::Receiver<Result<(), Failure>>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    hold: Arc<ak820_update::HoldProgress>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    worker: Option<Worker>,
    target: Option<&'static str>,
    waiting_for_indicator: Option<super::ak820_os_indicator::WaitingForIndicator>,
    result: Option<Result<(), Failure>>,
    #[cfg(test)]
    simulated_offer: bool,
    #[cfg(test)]
    simulated_sender: Option<mpsc::Sender<Result<(), Failure>>>,
}

impl Runtime {
    pub(super) fn show_overview(&mut self) {
        if !self.owns_hid() {
            self.waiting_for_indicator = None;
            self.result = None;
            self.target = None;
        }
    }
    pub(super) fn owns_hid(&self) -> bool {
        self.worker.is_some()
    }
    pub(super) fn has_result(&self) -> bool {
        self.result.is_some()
    }
    pub(super) fn blocks_exit(&self) -> bool {
        self.owns_hid()
    }
    fn progress(&self) -> Option<u32> {
        self.worker
            .as_ref()
            .map(|w| w.progress.load(Ordering::Acquire))
    }
    fn cancel(&mut self) {
        if let Some(worker) = &self.worker {
            crate::ak820_install_executor::request_cancel(&worker.progress, &worker.cancel);
        }
        self.waiting_for_indicator = None;
    }
}

fn tr<'a>(ru: bool, en: &'a str, russian: &'a str) -> &'a str {
    if ru {
        russian
    } else {
        en
    }
}

fn launch(app: &mut EntropyApp, target: &'static str) -> Result<(), Failure> {
    let folder = app
        .app_settings
        .ak820_backup_folder
        .clone()
        .or_else(super::ak820_default_backup_folder)
        .ok_or(Failure::Folder)?;
    let owner = app.hid_device.take().ok_or(Failure::Connection)?;
    let hid = match owner.into_vial() {
        Ok(hid) => hid,
        Err(other) => {
            app.hid_device = Some(*other);
            return Err(Failure::Connection);
        }
    };
    let observation = app.app_settings.ak820_release_observation.clone();
    let (tx, result) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU32::new(0));
    let hold = Arc::new(ak820_update::HoldProgress::default());
    let worker = Worker {
        result,
        cancel: Arc::clone(&cancel),
        progress: Arc::clone(&progress),
        hold: Arc::clone(&hold),
    };
    app.shared_hid_output = None;
    app.ak820_install_runtime.worker = Some(worker);
    app.ak820_install_runtime.target = Some(target);
    // If worker creation fails the channel closes and polling retires the
    // invalidated session, exactly as for any other unexpected disconnection.
    let _ = std::thread::Builder::new()
        .name("ak820-update".into())
        .spawn(move || {
            let result = ak820_update::run(&hid, &folder, &observation, &cancel, &progress, &hold);
            drop(hid);
            let _ = tx.send(result);
        });
    Ok(())
}

impl EntropyApp {
    pub(super) fn poll_ak820_install(&mut self, ctx: &egui::Context) {
        let runtime = &mut self.ak820_install_runtime;
        if self.main_menu_tab != MainMenuTab::Settings
            || self.settings_tab != SettingsTab::AboutDevice
        {
            runtime.waiting_for_indicator = None;
        }
        let Some(worker) = &runtime.worker else {
            return;
        };
        let result = match worker.result.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(Failure::Unverified),
        };
        runtime.worker = None;
        runtime.result = Some(result);
        self.clear_connected_keyboard_state("");
        self.ak820_connected_image = None;
        self.selected_device = None;
        self.keycode_picker.ak820_profile = false;
        self.connection_failure = Some((self.connection_generation, ConnectionFailure::Failed));
        self.main_menu_tab = MainMenuTab::Settings;
        self.settings_tab = SettingsTab::AboutDevice;
    }
}

#[path = "ak820_install/page.rs"]
mod page;
pub(crate) use page::{show_page, update_available};
