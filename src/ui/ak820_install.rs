// SPDX-License-Identifier: GPL-3.0-or-later
//! The About keyboard page lends its existing HID owner to one update worker.
use super::*;
use crate::ak820_update::{self, Failure, Offer};
#[path = "ak820_install/discovery.rs"]
mod discovery;
#[path = "ak820_install/copy.rs"]
mod copy;
#[path = "ak820_install/factory.rs"]
mod factory;
pub(super) use discovery::{HelperNotice, HelperUpdates};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};

struct Worker {
    result: mpsc::Receiver<Result<(), Failure>>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    hold: Arc<ak820_update::HoldProgress>,
}

/// Pause a continuous scene and give the current frame or indicator exchange
/// time to finish. A borrowed handle never admits the update itself.
struct Waiting {
    offer: Arc<Offer>,
    path: Option<std::path::PathBuf>,
    since: std::time::Instant,
}

#[derive(Default)]
pub(crate) struct Runtime {
    pub(super) factory: factory::State,
    worker: Option<Worker>,
    discovery: Option<discovery::Discovery>,
    active: Option<Arc<Offer>>,
    #[cfg(test)]
    target: Option<&'static str>,
    waiting: Option<Waiting>,
    pending_offer: Option<Arc<Offer>>,
    copy: copy::Flow,
    result: Option<Result<(), Failure>>,
    #[cfg(test)]
    simulated_offer: bool,
    #[cfg(test)]
    simulated_sender: Option<mpsc::Sender<Result<(), Failure>>>,
}

impl Runtime {
    pub(super) fn show_overview(&mut self) {
        if !self.owns_hid() {
            self.waiting = None;
            self.pending_offer = None;
            self.copy = copy::Flow::default();
            self.result = None;
            self.active = None;
            #[cfg(test)]
            {
                self.target = None;
            }
        }
    }
    pub(super) fn waiting_for_owner(&self) -> bool {
        self.waiting.is_some() || self.pending_offer.is_some()
    }
    pub(super) fn owns_hid(&self) -> bool {
        self.worker.is_some()
    }
    pub(super) fn has_result(&self) -> bool {
        self.result.is_some()
    }
    pub(super) fn blocks_exit(&self) -> bool {
        self.owns_hid() || self.factory.busy()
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
        self.waiting = None;
        self.pending_offer = None;
        self.copy = copy::Flow::default();
    }
}

fn report_failure(failure: Failure) -> crate::ak820_report::Operation {
    use crate::ak820_report::Operation;
    let reason = match failure {
        Failure::Release(issue) => issue.code(),
        Failure::Unavailable => "update_unavailable",
        Failure::Connection => "connection_failed",
        Failure::Capture => "snapshot_unverified",
        Failure::Preparation => "preparation_failed",
        Failure::Safety => "backup_unverified",
        Failure::Hold => "physical_hold_missing",
        Failure::Stopped => "stopped_before_write",
        Failure::Handoff => "loader_unavailable",
        Failure::Unverified => "readback_unconfirmed",
        Failure::Timeout => "hold_timeout",
        Failure::Cancelled => {
            return Operation {
                stage: "updating",
                state: "cancelled",
                reason: None,
            }
        }
    };
    Operation::failed("updating", reason)
}

impl EntropyApp {
    pub(super) fn update_report_status(
        &self,
    ) -> (Option<&'static str>, Option<crate::ak820_report::Operation>) {
        use crate::ak820_report::Operation;
        let check = self
            .keyboard_update_check()
            .map(|d| match d.result.as_ref() {
                None => "checking",
                Some(Ok(offer)) if offer.offline => "bundled_offline",
                Some(Ok(_)) => "update_available",
                Some(Err(issue)) => issue.code(),
            });
        let runtime = &self.ak820_install_runtime;
        let operation = if runtime.waiting_for_owner() || runtime.owns_hid() {
            Some(Operation::running("updating"))
        } else {
            runtime.result.map(|result| match result {
                Ok(()) => Operation {
                    stage: "updating",
                    state: "completed",
                    reason: None,
                },
                Err(error) => report_failure(error),
            })
        };
        (check, operation)
    }
}

fn tr<'a>(ru: bool, en: &'a str, russian: &'a str) -> &'a str {
    if ru {
        russian
    } else {
        en
    }
}

fn launch(app: &mut EntropyApp, offer: Arc<Offer>, path: Option<std::path::PathBuf>) -> Result<(), Failure> {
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
    let copy = app.ak820_install_runtime.copy.start(path);
    app.ak820_install_runtime.worker = Some(worker);
    app.ak820_install_runtime.active = Some(Arc::clone(&offer));
    app.ak820_install_runtime.discovery = None;
    // If worker creation fails the channel closes and polling retires the
    // invalidated session, exactly as for any other unexpected disconnection.
    let _ = std::thread::Builder::new()
        .name("ak820-update".into())
        .spawn(move || {
            let result = ak820_update::run(
                &hid,
                &offer,
                &copy,
                &observation,
                &cancel,
                &progress,
                &hold,
            );
            drop(hid);
            let _ = tx.send(result);
        });
    Ok(())
}

impl EntropyApp {
    pub(super) fn poll_ak820_install(&mut self, ctx: &egui::Context) {
        self.poll_keyboard_updates(ctx);
        let runtime = &mut self.ak820_install_runtime;
        if self.main_menu_tab != MainMenuTab::Settings
            || self.settings_tab != SettingsTab::AboutDevice
        {
            runtime.waiting = None;
            if !runtime.owns_hid() {
                runtime.pending_offer = None;
                runtime.copy = copy::Flow::default();
            }
        }
        let Some(worker) = &runtime.worker else {
            return;
        };
        runtime.copy.poll(copy::Kind::Settings);
        let result = match worker.result.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(Failure::Unverified),
        };
        runtime.worker = None;
        runtime.copy = copy::Flow::default();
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
#[cfg(feature = "mcp")]
pub(super) use page::can_share_with_mcp;
pub(crate) use page::{show_page, update_available};
