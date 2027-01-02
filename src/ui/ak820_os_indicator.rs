//! Opt-in OS indication borrows the selected verified HID owner. It never
//! opens a second handle, guesses a layout or retries a failed exchange.
use super::ak820_install::{HelperNotice, HelperUpdates};
use super::*;
use crate::ak820_os_indicator::{Lease, Mode, Scheduler, REFRESH_MS, SAMPLE_INTERVAL_MS};
use std::time::{Duration, Instant};

enum Job {
    Sample {
        generation: u64,
        queued: Instant,
    },
    Write {
        hid: Box<crate::device_session::DeviceSession>,
        generation: u64,
        mode: Lease,
        layout: Option<&'static str>,
        sampled: Instant,
    },
}

struct Sample {
    generation: u64,
    layout: Option<&'static str>,
    sampled: Instant,
}

enum WorkerResult {
    Sample(Sample),
    Write(Box<Finished>),
}
#[derive(Clone, Copy, Default)]
enum IndicatorStatus {
    #[default]
    Ready,
    WorkerStopped,
    DeviceError,
    ScanError,
    ConnectError,
    Unsupported,
    Disabled,
    Paused,
    LayoutDetected(bool),
    LayoutUnavailable,
}

struct Finished {
    hid: crate::device_session::DeviceSession,
    generation: u64,
    mode: Lease,
    layout: Option<&'static str>,
    result: Result<(), String>,
    sent: bool,
}

pub(super) struct Runtime {
    clock: Instant,
    checked_at: Option<Instant>,
    scheduler: Scheduler,
    background_faults: FaultedEndpoints,
    // Identity of the explicit read request, never just a reused device index.
    reread: Option<std::sync::Weak<std::sync::atomic::AtomicBool>>,
    worker: Option<mpsc::Sender<Job>>,
    receiver: Option<mpsc::Receiver<WorkerResult>>,
    sampling: bool,
    sample: Option<Sample>,
    observed_layout: Option<&'static str>,
    in_flight: bool,
    loan_verified: bool,
    loan_saved_writes: bool,
    waiting_picker: Option<WaitingForIndicator>,
    loan_rgb_direct: bool,
    loan_image: Option<crate::ak820::ImageContract>,
    loan_selected: Option<usize>,
    generation: u64,
    previous: Option<Lease>,
    status: IndicatorStatus,
    error_detail: Option<String>,
}
impl Default for Runtime {
    fn default() -> Self {
        let background_faults = HELPER_HANDOFF
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_default();
        let status = background_faults.reason.unwrap_or(IndicatorStatus::Ready);
        Self {
            clock: Instant::now(),
            checked_at: None,
            scheduler: Scheduler::default(),
            reread: None,
            background_faults,
            worker: None,
            receiver: None,
            sampling: false,
            sample: None,
            observed_layout: None,
            in_flight: false,
            loan_verified: false,
            loan_saved_writes: false,
            waiting_picker: None,
            loan_rgb_direct: false,
            loan_image: None,
            loan_selected: None,
            generation: 0,
            previous: None,
            status,
            error_detail: None,
        }
    }
}

impl Runtime {
    fn start_worker(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let (sender, jobs) = mpsc::channel::<Job>();
        let (finished, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            // Native detector connections stay on their owning thread.
            let mut detector = crate::qmk_hid_host::Ak820LayoutDetector::new();
            while let Ok(job) = jobs.recv() {
                let result = match job {
                    Job::Sample { generation, queued } => {
                        // Sampling desktop state never borrows the HID owner.
                        let layout = detector.current();
                        WorkerResult::Sample(Sample {
                            generation,
                            layout,
                            sampled: queued,
                        })
                    }
                    Job::Write {
                        hid,
                        generation,
                        mode,
                        layout,
                        sampled,
                    } => {
                        let sent = sampled.elapsed() <= Duration::from_secs(2);
                        let result = if sent {
                            hid.require_vial()
                                .and_then(|vial| vial.ak820_os_indicator_set(mode))
                                .map_err(|e| e.to_string())
                        } else {
                            Ok(())
                        };
                        WorkerResult::Write(Box::new(Finished {
                            hid: *hid,
                            generation,
                            mode,
                            layout,
                            result,
                            sent,
                        }))
                    }
                };
                if finished.send(result).is_err() {
                    break;
                }
            }
        });
        self.worker = Some(sender);
        self.receiver = Some(receiver);
    }
}

fn repaint_interval(enabled: bool, verified: bool, in_flight: bool) -> Option<Duration> {
    if in_flight {
        Some(Duration::from_millis(20))
    } else if enabled && verified {
        Some(Duration::from_millis(SAMPLE_INTERVAL_MS))
    } else {
        None
    }
}

/// Only a description of the user's click while the indicator is returning
/// the handle. Neither the cached identity nor this token authorizes I/O.
#[derive(Clone)]
pub(super) struct WaitingForIndicator {
    generation: u64,
    selected: usize,
    device: crate::device::Device,
    image: crate::ak820::ImageContract,
    since: Instant,
}

impl WaitingForIndicator {
    pub(super) fn same_selection(&self, app: &EntropyApp) -> bool {
        self.since.elapsed() < Duration::from_secs(2)
            && self.generation == app.connection_generation
            && app.selected_device == Some(self.selected)
            && app
                .device_manager
                .devices()
                .get(self.selected)
                .is_some_and(|device| {
                    device.is_ak820()
                        && device.path == self.device.path
                        && device.instance_token == self.device.instance_token
                })
    }

    pub(super) fn returned(&self, app: &EntropyApp) -> bool {
        self.same_selection(app)
            && !app.ak820_os_indicator_owns_hid()
            && app.hid_device.as_ref().is_some_and(|session| {
                session.is_bound_to(&self.device)
                    && session.ak820_editing_ready()
                    && session.ak820_image() == Some(self.image)
            })
    }
}

impl EntropyApp {
    pub(super) fn wait_for_indicator(&self) -> Option<WaitingForIndicator> {
        let image = self.ak820_os_indicator_display_image()?;
        image.profile()?;
        let selected = self.selected_device?;
        let device = self.device_manager.devices().get(selected)?;
        if self.ak820_demo
            || self.headless
            || self.hid_device.is_some()
            || !device.is_ak820()
            || device.path.is_empty()
            || device.instance_token.is_empty()
            || !matches!(self.connect_state, ConnectState::Idle)
            || self
                .connection_failure
                .is_some_and(|(generation, _)| generation == self.connection_generation)
            || self.hid_user_action_busy()
            || self.ak820_rgb_scene_running()
            || !self.pending_layer_name_writes.is_empty()
            || self.pending_universal_geometry.is_some()
            || self.pending_layer_write.is_some()
            || self.pending_layout_undo
            || self.combo_dirty
            || self.ak820_tables_pending()
            || self.keycode_picker.macros_dirty
            || self.import_pending()
            || self.pending_file_dialog.is_some()
            || self.pending_device_connect.is_some()
            || self.unlock_open
            || self.vial_unlock_polling
            || self.exit_after_hid_write
        {
            return None;
        }
        Some(WaitingForIndicator {
            generation: self.connection_generation,
            selected,
            device: device.clone(),
            image,
            since: Instant::now(),
        })
    }

    /// Keep the native event loop responsive enough to service the borrowed HID
    /// owner while the main window is hidden. The hidden-window idle cadence is
    /// deliberately coarse, so the indicator supplies its own bounded cadence.
    pub(super) fn ak820_os_indicator_repaint_interval(&self) -> Option<std::time::Duration> {
        let runtime = &self.ak820_os_indicator_runtime;
        let verified = self.hid_device.as_ref().is_some_and(|h| {
            h.as_vial()
                .is_some_and(|vial| vial.ak820_os_indicator_available())
        });
        repaint_interval(
            self.app_settings.ak820_os_indicator.active(),
            verified,
            runtime.in_flight || runtime.sampling,
        )
    }

    fn indicator_blocked_after_handoff(&self) -> bool {
        let faults = &self.ak820_os_indicator_runtime.background_faults;
        !faults.keys.is_empty()
            && self
                .selected_device
                .and_then(|i| self.device_manager.devices().get(i))
                .is_some_and(|d| faults.blocked(&endpoint_key(d)))
    }

    pub(super) fn indicator_issue_code(&self) -> Option<&'static str> {
        let runtime = &self.ak820_os_indicator_runtime;
        match runtime.background_faults.reason.unwrap_or(runtime.status) {
            IndicatorStatus::WorkerStopped => Some("worker_stopped"),
            IndicatorStatus::DeviceError => Some("device_error"),
            IndicatorStatus::ScanError => Some("scan_failed"),
            IndicatorStatus::ConnectError => Some("connection_failed"),
            IndicatorStatus::Unsupported => Some("indicator_unavailable"),
            IndicatorStatus::LayoutUnavailable => Some("language_unavailable"),
            _ => None,
        }
    }

    pub(super) fn helper_notice_open(&self) -> bool {
        let changes = &self.ak820_os_indicator_runtime.background_faults;
        !self.ak820_demo
            && !changes.dismissed
            && (changes.reason.is_some() || changes.update.is_some())
    }

    pub(super) fn show_helper_notice(&mut self, ctx: &egui::Context) {
        if !self.helper_notice_open() {
            return;
        }
        let ru = self.app_settings.language == crate::i18n::Language::Russian;
        let tr = |ru_text, en_text| if ru { ru_text } else { en_text };
        let changes = &mut self.ak820_os_indicator_runtime.background_faults;
        let modal = egui::Modal::new(egui::Id::unique("ak820_helper_return")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.0).clamp(240.0, 420.0));
            ui.heading(tr("Помощник AK820", "AK820 helper"));
            if let Some(reason) = changes.reason {
                ui.label(status_label(reason, ru));
            }
            if let Some(update) = &changes.update {
                ui.add_space(6.0);
                ui.label(tr("Последняя проверка прошивки", "Last firmware check"));
                match update {
                    HelperNotice::Failed(issue) => {
                        ui.label(issue.message(ru));
                    }
                    HelperNotice::Available { target, offline } => {
                        let found = if *offline {
                            tr("Доступна встроенная версия", "Bundled version available")
                        } else {
                            tr("Найдена версия", "Version found")
                        };
                        ui.label(format!("{found} {target}"));
                    }
                }
                ui.weak(tr(
                    "При подключении приложение проверит обновления ещё раз.",
                    "The app will check again when it connects.",
                ));
            }
            ui.add_space(10.0);
            ui.button(tr("Закрыть", "Close")).clicked()
        });
        if modal.inner || modal.should_close() {
            changes.dismissed = true;
        }
    }

    pub(super) fn indicator_needs_attention(&self) -> bool {
        !self.ak820_demo
            && self.app_settings.ak820_os_indicator.active()
            && (self.indicator_blocked_after_handoff()
                || matches!(
                    self.ak820_os_indicator_runtime.status,
                    IndicatorStatus::DeviceError
                        | IndicatorStatus::WorkerStopped
                        | IndicatorStatus::ScanError
                        | IndicatorStatus::ConnectError
                ))
    }

    /// The user requested a full new read through the Layout menu. Only the
    /// next verified connection may resume a stopped indicator.
    pub(super) fn reread_for_indicator(&mut self, index: usize) {
        if self.ak820_demo || !matches!(self.connect_state, ConnectState::Idle) {
            return;
        }
        self.start_connect(index);
        if let ConnectState::Loading { cancel, device, .. } = &self.connect_state {
            if self.selected_device == Some(index) && device.is_ak820() {
                self.ak820_os_indicator_runtime.reread = Some(std::sync::Arc::downgrade(cancel));
            }
        }
    }

    pub(super) fn complete_indicator_reread(
        &mut self,
        request: &std::sync::Arc<std::sync::atomic::AtomicBool>,
        session: Option<&crate::device_session::DeviceSession>,
    ) {
        let runtime = &mut self.ak820_os_indicator_runtime;
        let Some(expected) = runtime.reread.take().and_then(|token| token.upgrade()) else {
            return;
        };
        if !std::sync::Arc::ptr_eq(&expected, request)
            || request.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        let Some(device) = self
            .selected_device
            .and_then(|i| self.device_manager.devices().get(i))
        else {
            return;
        };
        if device.is_ak820()
            && session.is_some_and(|hid| {
                hid.is_bound_to(device)
                    && hid.ak820_editing_ready()
                    && hid
                        .as_vial()
                        .is_some_and(|vial| vial.ak820_os_indicator_available())
            })
        {
            runtime.background_faults.keys.remove(&endpoint_key(device));
            if runtime.background_faults.keys.is_empty() {
                runtime.background_faults.reason = None;
                runtime.status = IndicatorStatus::Ready;
            }
        }
    }

    pub(super) fn ak820_os_indicator_handoff_allowed(&self) -> bool {
        !self.indicator_blocked_after_handoff()
            && !self.ak820_os_indicator_runtime.scheduler.failed()
            && self.hid_device.as_ref().is_none_or(|hid| {
                hid.as_vial()
                    .is_none_or(|vial| vial.ak820_failure().is_none())
            })
    }

    pub(super) fn ak820_os_indicator_owns_hid(&self) -> bool {
        self.ak820_os_indicator_runtime.in_flight
    }

    /// Captured facts keep cached controls visible during an actual verified
    /// loan. This grants no write permission and expires with the connection.
    pub(super) fn ak820_os_indicator_display_connected(&self) -> bool {
        let runtime = &self.ak820_os_indicator_runtime;
        runtime.in_flight
            && runtime.loan_verified
            && runtime.generation == self.connection_generation
            && runtime.loan_selected == self.selected_device
    }

    pub(super) fn ak820_os_indicator_display_image(&self) -> Option<crate::ak820::ImageContract> {
        self.ak820_os_indicator_display_connected()
            .then_some(self.ak820_os_indicator_runtime.loan_image)
            .flatten()
    }

    /// Text and visibility only. Device writes must always check the returned owner.
    pub(super) fn ak820_read_only_for_display(&self) -> bool {
        if self.ak820_os_indicator_display_connected() {
            return !self.ak820_os_indicator_runtime.loan_saved_writes;
        }
        if self.hid_device.is_none() && self.hid_write_task_owner_active() {
            if let Some(view) = self.current_connection_view() {
                return !view.saved_writes;
            }
        }
        self.ak820_persistent_edits_blocked()
    }

    /// Keep a completed choice while a verified handle is away. An old choice
    /// cannot carry across a new connection, failed write or device change.
    pub(super) fn defer_picker_during_indicator(&mut self) -> bool {
        if self.keycode_picker.result.is_none() {
            self.ak820_os_indicator_runtime.waiting_picker = None;
            return false;
        }
        if let Some(waiting) = self.ak820_os_indicator_runtime.waiting_picker.take() {
            if self.ak820_os_indicator_owns_hid() && waiting.same_selection(self) {
                self.ak820_os_indicator_runtime.waiting_picker = Some(waiting);
                return true;
            }
            if !waiting.returned(self) {
                self.keycode_picker.result = None;
                return true;
            }
        } else if let Some(token) = self.wait_for_indicator() {
            self.ak820_os_indicator_runtime.waiting_picker = Some(token);
            return true;
        }
        false
    }

    pub(super) fn ak820_os_indicator_display_rgb_direct(&self) -> bool {
        self.ak820_os_indicator_display_connected()
            && self.ak820_os_indicator_runtime.loan_rgb_direct
    }

    #[cfg(test)]
    pub(super) fn begin_test_indicator_hid_loan(&mut self) -> crate::device_session::DeviceSession {
        let hid = self.hid_device.take().expect("test HID owner");
        let runtime = &mut self.ak820_os_indicator_runtime;
        runtime.loan_verified = hid
            .as_vial()
            .is_some_and(|vial| vial.ak820_os_indicator_available());
        assert!(
            runtime.loan_verified,
            "test loan requires a verified indicator image"
        );
        runtime.loan_rgb_direct = hid
            .ak820_image()
            .is_some_and(|image| image.profile().is_some() && image.rgb_modes().contains(&1));
        runtime.loan_saved_writes = hid.ak820_saved_writes_allowed();
        runtime.loan_image = hid.ak820_image();
        runtime.loan_selected = self.selected_device;
        runtime.generation = self.connection_generation;
        runtime.in_flight = true;
        hid
    }

    pub(super) fn poll_ak820_os_indicator_task(&mut self) {
        if !self.ak820_os_indicator_runtime.in_flight && !self.ak820_os_indicator_runtime.sampling {
            return;
        }
        let received = self
            .ak820_os_indicator_runtime
            .receiver
            .as_ref()
            .unwrap()
            .try_recv();
        let result = match received {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                let runtime = &mut self.ak820_os_indicator_runtime;
                runtime.in_flight = false;
                runtime.sampling = false;
                runtime.scheduler.completed(
                    runtime.clock.elapsed().as_millis() as u64,
                    Lease::CLEAR,
                    false,
                );
                runtime.status = IndicatorStatus::WorkerStopped;
                self.resume_pending_device_connect();
                return;
            }
        };
        let runtime = &mut self.ak820_os_indicator_runtime;
        let result = match result {
            WorkerResult::Sample(sample) => {
                log::debug!(
                    "indicator sample completion generation={} current={}",
                    sample.generation,
                    self.connection_generation
                );
                runtime.sampling = false;
                if sample.generation == self.connection_generation
                    && runtime.checked_at == Some(sample.sampled)
                {
                    runtime.observed_layout = sample.layout;
                    runtime.sample = Some(sample);
                }
                return;
            }
            WorkerResult::Write(result) => *result,
        };
        runtime.in_flight = false;
        log::debug!(
            "indicator loan end generation={} current={}",
            result.generation,
            self.connection_generation
        );
        if result.generation != self.connection_generation {
            runtime.previous = None;
            self.resume_pending_device_connect();
            return;
        }
        if result.sent {
            runtime.previous = Some(result.mode);
        } else {
            runtime.scheduler.pause();
            runtime.previous = None;
        }
        if result.sent || result.result.is_err() {
            runtime.scheduler.completed(
                runtime.clock.elapsed().as_millis() as u64,
                result.mode,
                result.result.is_ok(),
            );
        }
        runtime.error_detail = result.result.as_ref().err().cloned();
        runtime.status = if result.result.is_err() {
            IndicatorStatus::DeviceError
        } else if !self.app_settings.ak820_os_indicator.active() {
            IndicatorStatus::Disabled
        } else {
            layout_status(result.layout)
        };
        self.hid_device = Some(result.hid);
        self.resume_pending_device_connect();
    }

    pub(super) fn tick_ak820_os_indicator(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.ak820_demo {
            return;
        }
        if self.ak820_os_indicator_owns_hid() {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        let background_fault = self.indicator_blocked_after_handoff();
        let continuous = self.ak820_rgb_continuous();
        let frame_in_progress = continuous && self.ak820_rgb_scene_owns_hid();
        let busy = background_fault
            || self.ak820_install_runtime.waiting_for_owner()
            || (self.hid_write_task_owner_active() && !frame_in_progress)
            || self
                .connection_failure
                .is_some_and(|(generation, failure)| {
                    generation == self.connection_generation
                        && matches!(failure, ConnectionFailure::LeaseBusy)
                })
            || (self.ak820_rgb_scene_running() && !continuous)
            || !matches!(self.connect_state, ConnectState::Idle)
            || !self.settings_write_queue.is_empty()
            || self.qmk_settings_write_pending()
            || self.pending_device_connect.is_some()
            || self.pending_file_dialog.is_some()
            || self.unlock_open
            || self.exit_after_hid_write
            || crate::background_helper_requested()
            || self.import_pending()
            || self.combo_dirty
            || self.ak820_tables_pending()
            || self.pending_layer_write.is_some()
            || self.pending_layout_undo
            || self.keycode_picker.result.is_some()
            || self.key_override_dirty;
        // Preserve the last confirmed mode and any fresh observation while
        // Direct owns the handle. A completed frame leaves a quiet gap for
        // FD02. Revalidate the actual returned handle below before sending.
        if frame_in_progress && !busy {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        log::debug!(
            "indicator tick generation={} page={} availability={}",
            self.connection_generation,
            if ctx.data(|d| d
                .get_temp::<bool>(egui::Id::unique(super::ak820_backup_inspection::OPEN_ID))
                .unwrap_or(false))
            {
                "backups"
            } else {
                "main-or-other"
            },
            if busy {
                "busy"
            } else if self.hid_device.is_some() {
                "owner"
            } else {
                "unavailable"
            }
        );
        let verified = self.ak820_display_image().is_some()
            && self.hid_device.as_ref().is_some_and(|h| {
                h.as_vial()
                    .is_some_and(|vial| vial.ak820_os_indicator_available())
            });
        let runtime = &mut self.ak820_os_indicator_runtime;
        if busy
            || !verified
            || self.headless
            || (!self.app_settings.ak820_os_indicator.active()
                && runtime.previous.is_none_or(Lease::is_clear))
        {
            // A sample begun before competing work cannot authorize a later write.
            if busy && runtime.sampling {
                runtime.checked_at = None;
            }
            // Sample while the settings page is open, or while the enabled helper
            // needs to recover from a temporary pause. Never sample in demo mode.
            let needs_detection = self.app_settings.ak820_os_indicator.active()
                || (self.main_menu_tab == MainMenuTab::Settings
                    && self.settings_tab == SettingsTab::OsIndicator);
            if !self.headless
                && needs_detection
                && !runtime.sampling
                && runtime.checked_at.is_none_or(|at| {
                    now.saturating_duration_since(at).as_millis() >= u128::from(SAMPLE_INTERVAL_MS)
                })
            {
                runtime.start_worker();
                runtime.checked_at = Some(now);
                runtime.sampling = true;
                if runtime
                    .worker
                    .as_ref()
                    .unwrap()
                    .send(Job::Sample {
                        generation: self.connection_generation,
                        queued: now,
                    })
                    .is_err()
                {
                    runtime.sampling = false;
                    runtime.status = IndicatorStatus::WorkerStopped;
                }
            }
            if !self.headless && needs_detection {
                ctx.request_repaint_after(Duration::from_millis(SAMPLE_INTERVAL_MS));
            }
            runtime.scheduler.pause();
            runtime.previous = None;
            runtime.sample = None;
            if background_fault {
                runtime.status = runtime
                    .background_faults
                    .reason
                    .unwrap_or(IndicatorStatus::DeviceError);
            } else if !matches!(
                runtime.status,
                IndicatorStatus::DeviceError
                    | IndicatorStatus::WorkerStopped
                    | IndicatorStatus::ScanError
                    | IndicatorStatus::ConnectError
            ) {
                runtime.status = if self.app_settings.ak820_os_indicator.active() {
                    IndicatorStatus::Paused
                } else {
                    IndicatorStatus::Disabled
                };
            }
            return;
        }
        if runtime.generation != self.connection_generation {
            runtime.generation = self.connection_generation;
            runtime.previous = None;
            runtime.checked_at = None;
            runtime.sample = None;
            runtime.status = IndicatorStatus::Ready;
            runtime.error_detail = None;
        }
        runtime.scheduler.bind(self.connection_generation);
        if !self.app_settings.ak820_os_indicator.active()
            && runtime.previous.is_none_or(Lease::is_clear)
        {
            if !matches!(
                runtime.status,
                IndicatorStatus::DeviceError
                    | IndicatorStatus::WorkerStopped
                    | IndicatorStatus::ScanError
                    | IndicatorStatus::ConnectError
            ) {
                runtime.status = IndicatorStatus::Disabled;
            }
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(SAMPLE_INTERVAL_MS));
        if runtime.scheduler.failed() {
            runtime.sample = None;
            return;
        }
        // A completed sample is consumed only after the current connection and
        // all competing write owners have been checked on the UI thread.
        if let Some(sample) = runtime.sample.take() {
            if sample.generation != self.connection_generation {
                return;
            }
            runtime.observed_layout = sample.layout;
            if sample.sampled.elapsed() > Duration::from_secs(2) {
                runtime.scheduler.pause();
                runtime.previous = None;
                runtime.status = IndicatorStatus::Paused;
                runtime.checked_at = None;
                ctx.request_repaint();
                return;
            }
            let Some(mode) = self.app_settings.ak820_os_indicator.lease(sample.layout) else {
                runtime.scheduler.pause();
                runtime.status = layout_status(sample.layout);
                return;
            };
            let refresh_due = runtime
                .scheduler
                .due(runtime.clock.elapsed().as_millis() as u64, mode);
            if crate::ak820_os_indicator::should_send(mode, runtime.previous, refresh_due) {
                let Some(hid) = self.hid_device.take() else {
                    return;
                };
                runtime.loan_verified = verified;
                runtime.loan_rgb_direct = hid.ak820_image().is_some_and(|image| {
                    image.profile().is_some() && image.rgb_modes().contains(&1)
                });
                runtime.loan_saved_writes = hid.ak820_saved_writes_allowed();
                runtime.loan_image = hid.ak820_image();
                runtime.loan_selected = self.selected_device;
                runtime.in_flight = true;
                log::debug!("indicator loan begin generation={}", sample.generation);
                let job = Job::Write {
                    hid: Box::new(hid),
                    generation: sample.generation,
                    mode,
                    layout: sample.layout,
                    sampled: sample.sampled,
                };
                if let Err(error) = runtime.worker.as_ref().unwrap().send(job) {
                    if let Job::Write { hid, .. } = error.0 {
                        self.hid_device = Some(*hid);
                    }
                    runtime.in_flight = false;
                    runtime.scheduler.completed(
                        runtime.clock.elapsed().as_millis() as u64,
                        mode,
                        false,
                    );
                    runtime.status = IndicatorStatus::WorkerStopped;
                }
                ctx.request_repaint_after(Duration::from_millis(20));
                return;
            }
            runtime.previous = Some(mode);
            runtime.status = if !self.app_settings.ak820_os_indicator.active() {
                IndicatorStatus::Disabled
            } else {
                layout_status(sample.layout)
            };
        }
        if runtime.sampling
            || runtime.checked_at.is_some_and(|at| {
                now.saturating_duration_since(at).as_millis() < u128::from(SAMPLE_INTERVAL_MS)
            })
        {
            return;
        }
        runtime.start_worker();
        runtime.checked_at = Some(now);
        runtime.sampling = true;
        log::debug!(
            "indicator sample begin generation={}",
            self.connection_generation
        );
        if runtime
            .worker
            .as_ref()
            .unwrap()
            .send(Job::Sample {
                generation: self.connection_generation,
                queued: now,
            })
            .is_err()
        {
            runtime.sampling = false;
            runtime.scheduler.completed(
                runtime.clock.elapsed().as_millis() as u64,
                Lease::CLEAR,
                false,
            );
            runtime.status = IndicatorStatus::WorkerStopped;
        }
        ctx.request_repaint_after(Duration::from_millis(20));
    }

    fn draw_indicator_row_with_save(
        &mut self,
        ui: &mut egui::Ui,
        row: usize,
        content_width: f32,
        row_height: f32,
        metrics: crate::ui_style::ResponsiveMetrics,
        save: impl Fn(&AppSettings),
    ) {
        let lang = self.app_settings.language;
        let ru = lang == crate::i18n::Language::Russian;
        let tr = |r: &'static str, e: &'static str| if ru { r } else { e };
        let switch_size = metrics.size(46.0, 24.0);
        let control_width = metrics.settings_control_width();
        match row {
            13 => {
                let mut enabled = self.app_settings.ak820_os_indicator.enabled;
                let rt = &self.ak820_os_indicator_runtime;
                let caption = tr("Индикатор OS на клавиатуре", "OS indicator on the keyboard");
                let no_mapping = !["en", "ru"].iter().any(|key| {
                    self.app_settings
                        .ak820_os_indicator
                        .layouts
                        .contains_key(*key)
                });
                let hint = if !enabled || self.ak820_demo {
                    None
                } else {
                    match rt.status {
                        IndicatorStatus::DeviceError => Some(tr(
                            "Ошибка, перечитайте настройки",
                            "Error, read settings again",
                        )),
                        IndicatorStatus::WorkerStopped => {
                            Some(tr("Помощник остановлен", "Helper stopped"))
                        }
                        IndicatorStatus::ScanError | IndicatorStatus::ConnectError => {
                            Some(tr("Ошибка помощника", "Helper error"))
                        }
                        _ if no_mapping => {
                            Some(tr("Выберите действия ниже", "Choose actions below"))
                        }
                        IndicatorStatus::Paused if self.selected_device.is_none() => {
                            Some(tr("Подключите AK820", "Connect AK820"))
                        }
                        IndicatorStatus::Paused => Some(tr("На паузе", "Paused")),
                        _ => None,
                    }
                };
                let label =
                    hint.map_or_else(|| caption.to_string(), |s| format!("{caption} · {s}"));
                super::ak820_help_ui::setting_row(
                    ui,
                    content_width,
                    row_height,
                    &label,
                    true,
                    rt.error_detail
                        .as_deref()
                        .unwrap_or(status_label(rt.status, ru)),
                    self.app_settings.language,
                    "os-layout-helper",
                    switch_size.x,
                    |ui| {
                        let response = crate::ui_style::settings_switch_sized_stable(
                            ui,
                            "ak820_os_indicator_enabled",
                            &mut enabled,
                            switch_size,
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::CheckBox, true, enabled, caption)
                        });
                    },
                );
                if enabled != self.app_settings.ak820_os_indicator.enabled {
                    let settings = &mut self.app_settings.ak820_os_indicator;
                    // Older builds stored an empty map for a helper that had
                    // never been configured. Only an explicit enable action
                    // may supply a default. Never rewrite a partial mapping.
                    if enabled && settings.layouts.is_empty() {
                        settings.layouts = crate::ak820_os_indicator::Settings::default().layouts;
                    }
                    settings.enabled = enabled;
                    save(&self.app_settings);
                }
            }
            17 => {
                let setting = &mut self.app_settings.ak820_os_indicator.sync_caps_word;
                let mut sync = *setting;
                let caption = tr("Язык Caps Word по раскладке", "Match Caps Word to input language");
                let description = tr(
                    "Для английской и русской раскладок. Не включает Caps Word. Если язык неизвестен или помощник остановлен, действует выбор на клавиатуре.",
                    "For English and Russian. Does not turn on Caps Word. With an unknown input language or no helper, the keyboard uses its own setting.",
                );
                super::ak820_help_ui::setting_row(
                    ui,
                    content_width,
                    row_height,
                    caption,
                    true,
                    description,
                    lang,
                    "os-layout-helper",
                    switch_size.x,
                    |ui| {
                        let response = crate::ui_style::settings_switch_sized_stable(
                            ui,
                            "ak820_sync_caps_word",
                            &mut sync,
                            switch_size,
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::CheckBox, true, sync, caption)
                        });
                    },
                );
                if sync != *setting {
                    *setting = sync;
                    save(&self.app_settings);
                }
            }
            14 | 15 => {
                let (key, label) = if row == 14 {
                    (
                        "en",
                        tr("При английской раскладке", "When English is detected"),
                    )
                } else {
                    (
                        "ru",
                        tr("При русской раскладке", "When Russian is detected"),
                    )
                };
                let mode = self
                    .app_settings
                    .ak820_os_indicator
                    .layouts
                    .get(key)
                    .copied();
                let values = [Mode::Normal, Mode::Off, Mode::On, Mode::Breathing];
                let mut labels = vec![tr("Не задано", "Not set").to_owned()];
                labels.extend(values.iter().map(|value| mode_label(*value, ru).to_owned()));
                let selected = mode
                    .and_then(|mode| values.iter().position(|value| *value == mode))
                    .map_or(0, |index| index + 1);
                let enabled = self.app_settings.ak820_os_indicator.enabled;
                let dropdown_id = mapping_widget_id(ui, key);
                let mut changed = false;
                super::ak820_help_ui::setting_row(
                    ui,
                    content_width,
                    row_height,
                    label,
                    enabled,
                    mode_tooltip(ru),
                    self.app_settings.language,
                    "os-layout-helper",
                    control_width,
                    |ui| {
                        let (response, picked) = crate::ui_style::modern_dropdown_select_sized(
                            ui,
                            dropdown_id,
                            &labels,
                            selected,
                            control_width,
                            metrics.settings_control_height().min(row_height),
                            metrics.value(12.5),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, label)
                        });
                        response.on_hover_text(mode_tooltip(ru));
                        if let Some(index) = picked {
                            changed = select_mapping(
                                &mut self.app_settings.ak820_os_indicator,
                                key,
                                index,
                            );
                        }
                    },
                );
                if changed {
                    save(&self.app_settings);
                }
            }
            16 => {
                let runtime = &self.ak820_os_indicator_runtime;
                let detected = match (runtime.observed_layout, ru) {
                    (Some("en"), false) => "English",
                    (Some("en"), true) => "Английский",
                    (Some("ru"), false) => "Russian",
                    (Some("ru"), true) => "Русский",
                    (_, false) => "Unavailable",
                    (_, true) => "Недоступен",
                };
                let value = if self.ak820_demo {
                    tr("Демо", "Demo")
                } else {
                    detected
                };
                let label = if cfg!(target_os = "windows") {
                    tr("Сейчас в Windows", "Current Windows layout")
                } else if cfg!(target_os = "macos") {
                    tr("Сейчас в macOS", "Current macOS layout")
                } else {
                    tr("Сейчас в ОС", "Current OS layout")
                };
                crate::ui_style::settings_list_row(
                    ui,
                    content_width,
                    row_height,
                    label,
                    true,
                    control_width,
                    |ui| {
                        crate::ui_style::settings_value_label(
                            ui,
                            egui::RichText::new(value).size(metrics.settings_control_font_size()),
                        );
                    },
                );
            }
            _ => {}
        }
    }

    pub(super) fn draw_ak820_os_indicator_page(
        &mut self,
        ui: &mut egui::Ui,
        content_rect: egui::Rect,
    ) {
        let lang = self.app_settings.language;
        let ru = lang == crate::i18n::Language::Russian;
        let tr = |r: &'static str, e: &'static str| if ru { r } else { e };
        let metrics = crate::ui_style::ResponsiveMetrics::from_ctx(ui.ctx());
        let title = crate::i18n::tr_catalog(lang, "app_sections.input_language");
        let subtitle = if self.ak820_demo {
            tr(
                "Демо не меняет язык или индикатор на клавиатуре",
                "The demo does not change the keyboard language or light",
            )
        } else if self.indicator_needs_attention() && self.selected_device.is_some() {
            tr(
                "Выберите «Раскладка → Прочитать заново», чтобы возобновить работу",
                "Choose Layout → Read again to resume the indicator",
            )
        } else if self.app_settings.ak820_os_indicator.active()
            && self.device_manager.devices().len() > 1
        {
            tr(
                "Для работы в фоне оставьте подключённой одну AK820",
                "Keep only one AK820 connected for background indication",
            )
        } else if self.ak820_os_indicator_runtime.checked_at.is_some()
            && self.ak820_os_indicator_runtime.observed_layout.is_none()
        {
            tr(
                "Не удалось определить язык. Поддерживаются русский и английский.",
                "Language unavailable. English and Russian are supported.",
            )
        } else if crate::ak820_current::CAPS_WORD_SYNC {
            tr(
                "Язык ввода в активном окне. Обе настройки хранятся на компьютере",
                "Input language in the active window. Both preferences are saved on this computer",
            )
        } else {
            tr(
                "Индикатор показывает язык ввода в активном окне",
                "The keyboard light follows the input language in the active window",
            )
        };
        settings_page(ui, content_rect, title, subtitle, |ui| {
            let rows: &[usize] = if crate::ak820_current::CAPS_WORD_SYNC {
                &[16, 17, 13, 14, 15]
            } else {
                &[16, 13, 14, 15]
            };
            let list = allocate_adaptive_settings_list_viewport(
                ui,
                "ak820_input_language",
                metrics,
                rows.len(),
                0.0,
            );
            crate::ui_style::allocate_ui_at_rect(ui, list.content_rect, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(list.viewport));
                ui.spacing_mut().item_spacing.y = 0.0;
                for &row in &rows[list.first_visible_row..list.last_visible_row] {
                    self.draw_indicator_row_with_save(
                        ui,
                        row,
                        list.row_content_width,
                        list.row_height,
                        metrics,
                        save_app_settings,
                    );
                }
            });
            if list.has_scrollbar {
                crate::ui_style::paint_floating_scrollbar_handle(
                    ui,
                    list.track_rect,
                    list.handle_height,
                    list.scroll_ratio,
                    list.track_hovered,
                );
            }
        });
    }
}

fn layout_status(layout: Option<&str>) -> IndicatorStatus {
    match layout {
        Some("en") => IndicatorStatus::LayoutDetected(false),
        Some("ru") => IndicatorStatus::LayoutDetected(true),
        _ => IndicatorStatus::LayoutUnavailable,
    }
}

fn mapping_widget_id(ui: &egui::Ui, key: &str) -> egui::Id {
    ui.make_persistent_id(("ak820_os_layout", key))
}

fn select_mapping(
    settings: &mut crate::ak820_os_indicator::Settings,
    key: &str,
    index: usize,
) -> bool {
    let values = [Mode::Normal, Mode::Off, Mode::On, Mode::Breathing];
    if let Some(mode) = index.checked_sub(1).and_then(|index| values.get(index)) {
        settings.layouts.insert(key.into(), *mode);
        true
    } else if index == 0 {
        settings.layouts.remove(key).is_some()
    } else {
        false
    }
}

fn mode_tooltip(ru: bool) -> &'static str {
    if ru {
        "Индикатор OS может гореть, не гореть или плавно пульсировать. В штатном режиме им управляет клавиатура."
    } else {
        "The OS light can stay on, stay off or pulse slowly. In normal mode the keyboard controls it."
    }
}

fn status_label(status: IndicatorStatus, ru: bool) -> &'static str {
    match (status, ru) {
        (IndicatorStatus::Ready, false) => "Waiting for a supported keyboard.",
        (IndicatorStatus::Ready, true) => "Ожидание поддерживаемой клавиатуры.",
        (IndicatorStatus::WorkerStopped, false) => "The helper stopped unexpectedly.",
        (IndicatorStatus::WorkerStopped, true) => "Помощник неожиданно остановился.",
        (IndicatorStatus::DeviceError, false) => {
            "Stopped after a device error. Read settings again to resume."
        }
        (IndicatorStatus::DeviceError, true) => {
            "Остановлено из-за ошибки устройства. Прочитайте настройки снова."
        }
        (IndicatorStatus::ScanError, false) => "Device scan failed. Reopen the device list and try again.",
        (IndicatorStatus::ScanError, true) => "Не удалось найти устройства. Откройте список устройств и повторите попытку.",
        (IndicatorStatus::ConnectError, false) => "Connection failed. Close other keyboard apps and read settings again.",
        (IndicatorStatus::ConnectError, true) => "Не удалось подключиться. Закройте другие программы для клавиатуры и прочитайте настройки снова.",
        (IndicatorStatus::Unsupported, false) => "This firmware does not support the OS light. Check for an update.",
        (IndicatorStatus::Unsupported, true) => "Индикатор OS в этой прошивке недоступен. Проверьте обновления.",
        (IndicatorStatus::Disabled, false) => "Helper is off.",
        (IndicatorStatus::Disabled, true) => "Помощник выключен.",
        (IndicatorStatus::Paused, false) => "Indicator paused: device busy or unverified.",
        (IndicatorStatus::Paused, true) => {
            "Индикатор на паузе: устройство занято или не проверено."
        }
        (IndicatorStatus::LayoutDetected(false), false) => "Last observed: English.",
        (IndicatorStatus::LayoutDetected(true), false) => "Last observed: Russian.",
        (IndicatorStatus::LayoutDetected(false), true) => "Последнее наблюдение: английская.",
        (IndicatorStatus::LayoutDetected(true), true) => "Последнее наблюдение: русская.",
        (IndicatorStatus::LayoutUnavailable, false) => "OS layout unavailable.",
        (IndicatorStatus::LayoutUnavailable, true) => "Раскладка ОС недоступна.",
    }
}

fn mode_label(mode: Mode, ru: bool) -> &'static str {
    match (mode, ru) {
        (Mode::Normal, false) => "Normal",
        (Mode::Normal, true) => "Штатный режим",
        (Mode::Off, false) => "LED off",
        (Mode::Off, true) => "Не горит",
        (Mode::On, false) => "LED on",
        (Mode::On, true) => "Горит",
        (Mode::Breathing, false) => "Slow pulse",
        (Mode::Breathing, true) => "Пульсирует",
    }
}

/// The caller retains the application's ordinary single-instance lock across
/// this loop and the handoff to the GUI. No eframe app or window is allocated.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HelperExit {
    OpenInterface,
    Disabled,
}

// Do not run editor migrations, open unrelated user libraries or save settings
// in the 100 ms background loop. A missing or malformed opt-in means disabled.
fn parse_helper_settings(bytes: &[u8]) -> crate::ak820_os_indicator::Settings {
    #[derive(serde::Deserialize)]
    struct Preferences {
        ak820_os_indicator: crate::ak820_os_indicator::Settings,
    }
    serde_json::from_slice::<Preferences>(bytes)
        .map(|p| p.ak820_os_indicator)
        .unwrap_or_default()
}

fn helper_settings() -> crate::ak820_os_indicator::Settings {
    std::fs::read(app_settings_path())
        .map(|bytes| parse_helper_settings(&bytes))
        .unwrap_or_default()
}

pub(crate) fn background_helper_enabled() -> bool {
    helper_settings().active()
}

// Do not renew a lease if the user opted out during a desktop query or a
// device scan. A change to either option is handled by the next fresh sample.
fn helper_sample_current(
    before: &crate::ak820_os_indicator::Settings,
    read_settings: impl FnOnce() -> crate::ak820_os_indicator::Settings,
    still_owned: impl FnOnce() -> bool,
) -> bool {
    before.active() && *before == read_settings() && still_owned()
}

fn endpoint_key(device: &crate::device::Device) -> String {
    // A path alone may be reused after unplug/replug. Include the concrete
    // enumeration token and immutable identity metadata without logging it.
    format!(
        "{:04x}:{:04x}\0{}\0{}\0{}",
        device.vendor_id,
        device.product_id,
        device.path,
        device.instance_token,
        device.serial_number
    )
}

// In-memory only. A window reopening in this process must not retry a failed
// device command. Endpoint identifiers are not written to disk or logs.
static HELPER_HANDOFF: std::sync::Mutex<Option<FaultedEndpoints>> = std::sync::Mutex::new(None);

/// Faulted endpoints remain blocked until an actual successful enumeration
/// observes their absence or a different concrete enumeration token.
#[derive(Default)]
struct FaultedEndpoints {
    keys: std::collections::BTreeSet<String>,
    reason: Option<IndicatorStatus>,
    update: Option<HelperNotice>,
    dismissed: bool,
}
impl FaultedEndpoints {
    fn observed(&mut self, keys: &[String]) {
        self.keys.retain(|key| keys.contains(key));
        if self.keys.is_empty() {
            self.reason = None;
        } else if matches!(self.reason, Some(IndicatorStatus::ScanError)) {
            // Enumeration recovered but the failed owner still needs a fresh read.
            self.reason = Some(IndicatorStatus::DeviceError);
        }
    }
    fn fault(&mut self, key: String) {
        self.keys.insert(key);
    }
    fn blocked(&self, key: &str) -> bool {
        self.keys.contains(key)
    }
}

/// Keep the release check and the verified owner together. Update-only
/// sessions have no indicator lease and never receive indicator reports.
struct HelperSession {
    key: String,
    hid: crate::device_session::DeviceSession,
    indicator: bool,
    previous: Lease,
    last_set_at: Option<Instant>,
    updates: Option<HelperUpdates>,
}

impl HelperSession {
    fn open(
        device: &crate::device::Device,
        hid: crate::device_session::DeviceSession,
    ) -> Option<Self> {
        let vial = hid.as_vial()?;
        if !device.is_ak820()
            || device.path.is_empty()
            || device.instance_token.is_empty()
            || !vial.is_bound_to(device)
            || !vial.is_transport_available()
            || !vial.ak820_update_control()
        {
            return None;
        }
        let indicator = vial.ak820_os_indicator_available();
        Some(Self {
            key: endpoint_key(device),
            indicator,
            previous: Lease::CLEAR,
            last_set_at: None,
            updates: HelperUpdates::connect(device, &hid),
            hid,
        })
    }
    fn tick(&mut self) {
        if let Some(check) = self.updates.as_mut() {
            check.tick();
        }
    }
    fn release(self, status: &mut FaultedEndpoints) {
        if self.indicator
            && !self.previous.is_clear()
            && self
                .hid
                .require_vial()
                .and_then(|vial| vial.ak820_os_indicator_set(self.previous.release()))
                .is_err()
        {
            // The one orderly release failed. Lease expiry is the only fallback.
            status.reason = Some(IndicatorStatus::DeviceError);
            status.fault(self.key);
            return;
        }
        if !self.indicator {
            status.reason = Some(IndicatorStatus::Unsupported);
        }
        status.update = self.updates.and_then(HelperUpdates::finish);
    }
}

pub(crate) fn run_background_helper() -> HelperExit {
    #[cfg(target_os = "macos")]
    crate::hid::initialize_macos_hid_on_main_thread();
    let initial_signal = read_single_instance_signal();
    let mut detector = crate::qmk_hid_host::Ak820LayoutDetector::new();
    let mut faulted = FaultedEndpoints::default();
    let mut active: Option<HelperSession> = None;
    let mut last_scan_at: Option<Instant> = None;
    loop {
        let cycle_started = Instant::now();
        let settings = helper_settings();
        let open_interface = read_single_instance_signal() != initial_signal;
        if open_interface || !settings.active() {
            if let Some(owner) = active.take() {
                owner.release(&mut faulted);
            }
            return if open_interface {
                *HELPER_HANDOFF.lock().unwrap_or_else(|e| e.into_inner()) = Some(faulted);
                HelperExit::OpenInterface
            } else {
                HelperExit::Disabled
            };
        }
        let scan_due = last_scan_at.is_none_or(|at| {
            cycle_started.saturating_duration_since(at).as_millis() >= u128::from(REFRESH_MS)
        });
        if scan_due {
            last_scan_at = Some(cycle_started);
            let devices = match DeviceManager::scan_usb_devices() {
                Ok(devices) => devices,
                Err(_) => {
                    faulted.reason = Some(IndicatorStatus::ScanError);
                    if let Some(owner) = active.take() {
                        faulted.fault(owner.key);
                    }
                    // A scan error is not evidence of a physical disconnect.
                    std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_MS));
                    continue;
                }
            };
            let keys: Vec<String> = devices.iter().map(endpoint_key).collect();
            faulted.observed(&keys);
            let candidate = if devices.len() == 1 {
                devices.first()
            } else {
                None
            };
            if active
                .as_ref()
                .is_some_and(|owner| candidate.is_none_or(|d| endpoint_key(d) != owner.key))
            {
                // Ambiguity or a replaced enumeration revokes the old handle.
                // No report is sent to an identity that enumeration no longer proves.
                active = None;
            }
            if active.is_none() {
                if let Some(device) = candidate {
                    let key = endpoint_key(device);
                    if !faulted.blocked(&key) {
                        let loaded = crate::hid::HidDevice::open_fresh_for(device)
                            .map_err(|e| e.to_string())
                            .and_then(|hid| {
                                super::ak820_connection::load_ak820(device, hid, |_| {
                                    if read_single_instance_signal() != initial_signal {
                                        Err("OS helper connection cancelled for interface handoff"
                                            .into())
                                    } else {
                                        Ok(())
                                    }
                                })
                            });
                        match loaded {
                            Ok(mut result) => {
                                // All layout/editor state is dropped here. The
                                // only retained device object is its checked owner.
                                active = result
                                    .hid_device
                                    .take()
                                    .and_then(|hid| HelperSession::open(device, hid));
                                if active.is_some() {
                                    faulted.reason = None;
                                } else {
                                    faulted.reason = Some(IndicatorStatus::ConnectError);
                                    faulted.fault(key);
                                }
                            }
                            Err(_) if read_single_instance_signal() == initial_signal => {
                                faulted.reason = Some(IndicatorStatus::ConnectError);
                                faulted.fault(key)
                            }
                            // Cancelled for interface handoff, before any indicator exchange.
                            Err(_) => {}
                        }
                    }
                }
            }
        }
        if let Some(owner) = active.as_mut() {
            owner.tick();
        }
        if let Some(HelperSession {
            key,
            hid,
            previous,
            last_set_at,
            indicator: true,
            ..
        }) = active.as_mut()
        {
            let sampled = Instant::now();
            if let Some(mode) = settings.lease(detector.current()) {
                // Slow desktop APIs must not publish a stale active-window state.
                // Do not make a stale queued report after a system suspension.
                let refresh_due = last_set_at.is_some_and(|at| {
                    sampled.saturating_duration_since(at).as_millis() >= u128::from(REFRESH_MS)
                });
                let should_send =
                    crate::ak820_os_indicator::should_send(mode, Some(*previous), refresh_due);
                // An expired OS sample is not a failed USB exchange. Discard it,
                // leave the lease to expire, and wait for a fresh observation.
                if should_send && helper_sample_current(&settings, helper_settings, || {
                    read_single_instance_signal() == initial_signal
                        && sampled.elapsed() <= Duration::from_secs(2)
                }) {
                    match hid
                        .require_vial()
                        .and_then(|vial| vial.ak820_os_indicator_set(mode))
                    {
                        Ok(()) => {
                            *previous = mode;
                            *last_set_at = Some(Instant::now());
                        }
                        Err(_) => {
                            faulted.reason = Some(IndicatorStatus::DeviceError);
                            faulted.fault(key.clone());
                            active = None;
                        }
                    }
                }
            }
        }
        std::thread::sleep(
            Duration::from_millis(SAMPLE_INTERVAL_MS).saturating_sub(cycle_started.elapsed()),
        );
    }
}

#[cfg(test)]
mod background_tests {
    use super::*;

    #[test]
    fn helper_errors_survive_a_generation_change_and_dismissal_preserves_the_stop() {
        use egui_kittest::{kittest::Queryable, Harness};
        for (language, close) in [
            (crate::i18n::Language::English, "Close"),
            (crate::i18n::Language::Russian, "Закрыть"),
        ] {
            let (mut app, _jobs, _finished, requests) = sampled_app();
            app.app_settings.language = language;
            let key = endpoint_key(&app.device_manager.devices()[0]);
            let handoff = &mut app.ak820_os_indicator_runtime.background_faults;
            handoff.fault(key);
            handoff.reason = Some(IndicatorStatus::ConnectError);
            handoff.update = Some(HelperNotice::Failed(crate::ak820_update::Issue::Offline));
            app.connection_generation += 1;
            app.tick_ak820_os_indicator(&egui::Context::default());
            assert!(app.helper_notice_open());
            let mut gui = Harness::builder()
                .with_context_setup(crate::install_editor_fonts)
                .with_size(egui::vec2(800.0, 500.0))
                .build_ui_state(
                    |ui, app: &mut EntropyApp| app.show_helper_notice(ui.ctx()),
                    app,
                );
            gui.run();
            let ru = language == crate::i18n::Language::Russian;
            gui.get_by_label(status_label(IndicatorStatus::ConnectError, ru));
            gui.get_by_label(crate::ak820_update::Issue::Offline.message(ru));
            gui.get_by_label(close).click();
            gui.run_steps(3);
            assert!(!gui.state().helper_notice_open());
            assert!(gui.state().indicator_blocked_after_handoff());
            assert!(requests.requests().is_empty());
        }
    }

    #[test]
    fn helper_fault_messages_are_localized_and_actionable() {
        for status in [
            IndicatorStatus::ScanError,
            IndicatorStatus::ConnectError,
            IndicatorStatus::DeviceError,
        ] {
            assert_ne!(status_label(status, false), status_label(status, true));
            assert!(!status_label(status, false).is_empty());
            assert!(!status_label(status, true).is_empty());
        }
    }

    #[test]
    fn repaint_cadence_keeps_indicator_jobs_live_when_hidden() {
        assert_eq!(
            repaint_interval(true, true, false),
            Some(Duration::from_millis(SAMPLE_INTERVAL_MS))
        );
        assert_eq!(
            repaint_interval(true, true, true),
            Some(Duration::from_millis(20))
        );
        assert_eq!(repaint_interval(true, false, false), None);
        assert_eq!(repaint_interval(false, true, false), None);
    }

    fn sampled_app() -> (
        EntropyApp,
        mpsc::Receiver<Job>,
        mpsc::Sender<WorkerResult>,
        crate::hid::TestHidRecorder,
    ) {
        let mut app = EntropyApp::new_inert_for_test();
        app.device_manager.replace_devices(vec![Device {
            name: "Synthetic AK820".into(),
            vendor_id: 0x320f,
            product_id: 0x505b,
            manufacturer: "Synthetic".into(),
            serial_number: "fixture".into(),
            bus_type: "USB".into(),
            path: "synthetic-indicator-owner".into(),
            instance_token: "synthetic-indicator-owner".into(),
            firmware: FirmwareProtocol::Vial,
        }]);
        app.selected_device = Some(0);
        let (hid, requests) =
            crate::hid::HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        requests.bind_device(app.device_manager.devices()[0].clone());
        app.hid_device = Some(hid.into());
        app.ak820_os_indicator_runtime.generation = app.connection_generation;
        app.app_settings.ak820_os_indicator.enabled = true;
        app.app_settings
            .ak820_os_indicator
            .layouts
            .insert("en".into(), Mode::Off);
        let (jobs, received) = mpsc::channel();
        let (finished, results) = mpsc::channel();
        app.ak820_os_indicator_runtime.worker = Some(jobs);
        app.ak820_os_indicator_runtime.receiver = Some(results);
        (app, received, finished, requests)
    }

    #[test]
    fn helper_rechecks_input_consent_and_handoff_after_sampling() {
        let start = crate::ak820_os_indicator::Settings {
            enabled: true, sync_caps_word: true, ..Default::default()
        };
        let latest = std::cell::RefCell::new(start.clone());
        let read = || latest.borrow().clone();
        assert!(helper_sample_current(&start, read, || true));
        assert!(!helper_sample_current(&start, read, || false));
        // Simulate the app revoking only Caps Word while detection was stalled.
        latest.borrow_mut().sync_caps_word = false;
        assert!(!helper_sample_current(&start, read, || true));
        latest.borrow_mut().enabled = false;
        assert!(!helper_sample_current(&start, read, || true));
    }

    #[test]
    fn input_language_loan_updates_without_the_led_and_releases_unknown_layouts() {
        let (mut app, jobs, finished, requests) = sampled_app();
        app.app_settings.ak820_os_indicator.enabled = false;
        app.app_settings.ak820_os_indicator.sync_caps_word = true;
        let ctx = egui::Context::default();
        for (layout, value) in [
            (Some("en"), Some(4)), (Some("ru"), Some(8)), (Some("ru"), None),
            (None, Some(0)), (Some("fr"), None), (Some("ru"), Some(8)), (None, Some(0)),
        ] {
            let generation = app.connection_generation;
            let runtime = &mut app.ak820_os_indicator_runtime;
            let sampled = Instant::now();
            runtime.checked_at = Some(sampled);
            runtime.sample = Some(Sample { generation, layout, sampled });
            app.tick_ak820_os_indicator(&ctx);
            let Some(value) = value.filter(|_| crate::ak820_current::CAPS_WORD_SYNC) else {
                assert!(jobs.try_recv().is_err());
                continue;
            };
            let Job::Write { hid, mode, .. } = jobs.try_recv().unwrap() else {
                panic!("expected exactly one transient lease exchange");
            };
            assert_eq!(&crate::ak820_os_indicator::request(mode)[..6], &[0xfd, 2, 2, 1, value, 0xa8]);
            assert!(app.ak820_os_indicator_owns_hid());
            finished.send(WorkerResult::Write(Box::new(Finished {
                hid: *hid, generation, mode, layout, result: Ok(()), sent: true,
            }))).unwrap();
            app.poll_ak820_os_indicator_task();
            assert!(app.hid_device.is_some());
            assert!(!app.ak820_os_indicator_owns_hid());
        }
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn deferred_click_requires_live_unfailed_return_and_expires_on_lease_or_selection_change() {
        let (mut app, _jobs, _finished, _requests) = sampled_app();
        assert!(app.wait_for_indicator().is_none());
        let hid = app.begin_test_indicator_hid_loan();
        let token = app.wait_for_indicator().expect("verified indicator loan");
        assert!(!token.returned(&app));
        app.connection_failure = Some((app.connection_generation, ConnectionFailure::LeaseBusy));
        assert!(app.wait_for_indicator().is_none());
        app.connection_failure = None;
        app.ak820_os_indicator_runtime.in_flight = false;
        app.hid_device = Some(hid);
        assert!(token.returned(&app));
        let mut expired = token.clone();
        expired.since -= Duration::from_secs(3);
        assert!(!expired.returned(&app));
        app.connection_generation += 1;
        assert!(!token.returned(&app));
        app.connection_generation -= 1;
        let mut replacement = app.device_manager.devices()[0].clone();
        replacement.instance_token.push_str("-replugged");
        app.device_manager.replace_devices(vec![replacement]);
        assert!(!token.returned(&app));
    }

    #[test]
    fn picker_survives_indicator_loan_only_for_the_original_live_session() {
        for stale in [false, true] {
            let (mut app, _jobs, _finished, _requests) = sampled_app();
            app.keycode_picker.ak820_profile = true;
            let hid = app.begin_test_indicator_hid_loan();
            assert!(!app.ak820_read_only_for_display());
            assert!(app.ak820_persistent_edits_blocked());
            app.keycode_picker.result = Some(6u16.into());
            assert!(app.defer_picker_during_indicator());
            assert!(app.keycode_picker.result.is_some());
            if stale {
                app.connection_generation += 1;
            }
            app.hid_device = Some(hid);
            app.ak820_os_indicator_runtime.in_flight = false;
            assert_eq!(app.defer_picker_during_indicator(), stale);
            assert_eq!(app.keycode_picker.result.is_none(), stale);
            assert!(app.ak820_os_indicator_runtime.waiting_picker.is_none());
        }
    }

    #[test]
    fn demo_and_disabled_closed_settings_do_not_sample_or_send() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        app.ak820_demo = true;
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(jobs.try_recv().is_err());
        assert!(requests.requests().is_empty());
        app.ak820_demo = false;
        app.app_settings.ak820_os_indicator.enabled = false;
        app.main_menu_tab = MainMenuTab::Keyboard;
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(jobs.try_recv().is_err());
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn layout_sampling_continues_when_busy_disabled_or_disconnected() {
        for state in 0..3 {
            let (mut app, jobs, finished, requests) = sampled_app();
            match state {
                0 => app.unlock_open = true,
                1 => {
                    app.app_settings.ak820_os_indicator.enabled = false;
                    app.main_menu_tab = MainMenuTab::Settings;
                    app.settings_tab = SettingsTab::OsIndicator;
                }
                _ => app.hid_device = None,
            }
            app.tick_ak820_os_indicator(&egui::Context::default());
            let Job::Sample {
                generation, queued, ..
            } = jobs.try_recv().unwrap()
            else {
                panic!("layout detection must not borrow the device");
            };
            finished
                .send(WorkerResult::Sample(Sample {
                    generation,
                    layout: Some("ru"),
                    sampled: queued,
                }))
                .unwrap();
            app.poll_ak820_os_indicator_task();
            app.tick_ak820_os_indicator(&egui::Context::default());
            assert_eq!(app.ak820_os_indicator_runtime.observed_layout, Some("ru"));
            assert!(requests.requests().is_empty());
            assert!(!app.ak820_os_indicator_owns_hid());
        }
    }

    #[test]
    fn multi_frame_main_and_indicator_settings_preserve_indicator_loan_state() {
        use super::super::vial_hid_task::{CaptureAvailability, CaptureFailure};
        for settings in [false, true] {
            for scenario in 0..3 {
                let (mut app, jobs, finished, requests) = sampled_app();
                app.app_settings.language = crate::i18n::Language::English;
                let ctx = egui::Context::default();
                let generation = app.connection_generation;
                let selected = app.selected_device;
                assert_eq!(selected, Some(0));
                // Render a real AK820 keymap in the synthetic session. The
                // scheduler fixture itself has no keyboard layout.
                crate::install_editor_fonts(&ctx);
                let demo = EntropyApp::new_ak820_demo_for_context(&ctx);
                app.layout = demo.layout;
                app.layer_names = demo.layer_names;
                app.keycode_picker.ak820_profile = true;
                app.app_settings.ak820_os_indicator.layouts.clear();
                app.ak820_os_indicator_runtime.scheduler.bind(generation);
                app.ak820_os_indicator_runtime
                    .scheduler
                    .completed(0, Mode::Normal.into(), true);
                app.ak820_os_indicator_runtime.previous = Some(Mode::Normal.into());
                if settings {
                    app.main_menu_tab = MainMenuTab::Settings;
                    app.settings_tab = SettingsTab::OsIndicator;
                }
                super::super::ak820_help_ui::open_section(&ctx, "feature-os-indicators");
                // egui places and reveals a newly opened window over initial
                // frames. The observation starts only after that setup.
                let mut warmup_visible = false;
                for warmup in 0..8 {
                    let output = crate::app::discard_texture_deltas(ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1200.0, 900.0),
                            )),
                            time: Some(warmup as f64 / 10.0),
                            ..Default::default()
                        },
                        |ui| eframe::App::ui(&mut app, ui, &mut eframe::Frame::_new_kittest()),
                    ));
                    warmup_visible = output.shapes.iter().any(|shape| {
                        matches!(
                            &shape.shape, egui::Shape::Text(text)
                            if text.galley.text() == "AK Configurator Help"
                                && shape.clip_rect.intersects(text.visual_bounding_rect())
                        )
                    });
                }
                assert!(super::super::ak820_help_ui::is_open(&ctx));
                assert!(
                    warmup_visible,
                    "help dialog did not become visible during warmup"
                );
                let dialog_id = egui::Id::unique("ak820_help_window");
                let mut dialog_rect = None;
                for frame in 0..200 {
                    let layout = if frame < 100 || frame % 2 == 0 {
                        "en"
                    } else {
                        "ru"
                    };
                    app.unlock_open = scenario == 1;
                    app.connection_failure =
                        (scenario == 2).then_some((generation, ConnectionFailure::LeaseBusy));
                    if scenario != 0 {
                        app.tick_ak820_os_indicator(&ctx);
                        assert!(matches!(
                            app.ak820_os_indicator_runtime.status,
                            IndicatorStatus::Paused
                        ));
                        if let Ok(Job::Sample {
                            generation, queued, ..
                        }) = jobs.try_recv()
                        {
                            finished
                                .send(WorkerResult::Sample(Sample {
                                    generation,
                                    layout: Some(layout),
                                    sampled: queued,
                                }))
                                .unwrap();
                            app.poll_ak820_os_indicator_task();
                        }
                        let expected = if scenario == 1 {
                            CaptureFailure::OperationBusy
                        } else {
                            CaptureFailure::LeaseBusy
                        };
                        assert_eq!(
                            app.capture_availability(),
                            CaptureAvailability::Unavailable(expected)
                        );
                    } else {
                        app.ak820_os_indicator_runtime.checked_at = None;
                        app.tick_ak820_os_indicator(&ctx);
                        let Job::Sample {
                            generation: sampled_generation,
                            queued,
                            ..
                        } = jobs.try_recv().unwrap()
                        else {
                            panic!("sampling must not borrow the owner");
                        };
                        finished
                            .send(WorkerResult::Sample(Sample {
                                generation: sampled_generation,
                                layout: Some(layout),
                                sampled: queued,
                            }))
                            .unwrap();
                        app.poll_ak820_os_indicator_task();
                        app.tick_ak820_os_indicator(&ctx);
                        assert!(
                            jobs.try_recv().is_err(),
                            "observation must not schedule a write"
                        );
                    }
                    let loan = app.begin_test_indicator_hid_loan();
                    let expected = if scenario == 2 {
                        CaptureFailure::LeaseBusy
                    } else {
                        CaptureFailure::OperationBusy
                    };
                    assert_eq!(
                        app.capture_availability(),
                        CaptureAvailability::Unavailable(expected)
                    );
                    let output = crate::app::discard_texture_deltas(ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1200.0, 900.0),
                            )),
                            time: Some(1.0 + frame as f64 / 60.0),
                            ..Default::default()
                        },
                        |ui| eframe::App::ui(&mut app, ui, &mut eframe::Frame::_new_kittest()),
                    ));
                    assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == concat!("AK Configurator ", env!("CARGO_PKG_VERSION")))),
                    "the redundant service toolbar must not return during HID activity");
                    let rendered = |expected: &str| {
                        output.shapes.iter().any(|shape| {
                            matches!(
                                &shape.shape, egui::Shape::Text(text)
                                if text.galley.text() == expected
                                    && shape.clip_rect.intersects(text.visual_bounding_rect())
                            )
                        })
                    };
                    if settings {
                        assert!(
                            rendered(crate::i18n::tr_catalog(
                                crate::i18n::Language::English,
                                "app_sections.input_language"
                            )),
                            "indicator settings must render on frame {frame}"
                        );
                    } else {
                        assert!(
                            rendered("Q") && rendered("Esc"),
                            "main keyboard canvas must render on frame {frame} in scenario {scenario}"
                        );
                    }
                    assert!(super::super::ak820_help_ui::is_open(&ctx));
                    assert!(
                        rendered("AK Configurator Help"),
                        "help dialog must render on frame {frame}"
                    );
                    let current_rect = ctx
                        .memory(|memory| memory.area_rect(dialog_id))
                        .expect("the same help dialog ID must remain present");
                    if let Some(initial_rect) = dialog_rect {
                        assert_eq!(
                            current_rect, initial_rect,
                            "help dialog was repositioned or recreated"
                        );
                    } else {
                        dialog_rect = Some(current_rect);
                    }
                    assert_eq!(app.connection_generation, generation);
                    assert_eq!(app.selected_device, selected);
                    assert!(app.hid_connected_for_display());
                    assert!(app.ak820_os_indicator_display_image().is_some());
                    assert!(!app.hid_available_for_ui_interaction());
                    assert_eq!(app.app_settings.ak820_os_indicator.mode(Some("en")), None);
                    assert_eq!(app.app_settings.ak820_os_indicator.mode(Some("ru")), None);
                    finished
                        .send(WorkerResult::Write(Box::new(Finished {
                            hid: loan,
                            generation,
                            mode: Lease::CLEAR,
                            layout: Some(layout),
                            result: Ok(()),
                            sent: false,
                        })))
                        .unwrap();
                    app.poll_ak820_os_indicator_task();
                    assert!(app.hid_device.is_some());
                    assert!(requests.requests().is_empty());
                }
                app.unlock_open = false;
                app.connection_failure = None;
                let loan = app.begin_test_indicator_hid_loan();
                let image = app.ak820_os_indicator_runtime.loan_image;
                app.ak820_os_indicator_runtime.loan_image = None;
                assert!(app.ak820_os_indicator_display_image().is_none());
                app.ak820_os_indicator_runtime.loan_image = image;
                app.selected_device = None;
                assert!(!app.hid_connected_for_display());
                assert!(app.ak820_os_indicator_display_image().is_none());
                app.selected_device = selected;
                app.connection_generation = generation.wrapping_add(1);
                assert!(!app.hid_connected_for_display());
                assert!(app.ak820_os_indicator_display_image().is_none());
                assert_eq!(
                    app.capture_availability(),
                    CaptureAvailability::Unavailable(CaptureFailure::Disconnected)
                );
                finished
                    .send(WorkerResult::Write(Box::new(Finished {
                        hid: loan,
                        generation,
                        mode: Lease::CLEAR,
                        layout: None,
                        result: Ok(()),
                        sent: false,
                    })))
                    .unwrap();
                app.poll_ak820_os_indicator_task();
                assert!(app.hid_device.is_none());
                assert!(requests.requests().is_empty());
            }
        }
    }

    #[test]
    fn competing_and_stale_samples_pause_without_packets() {
        use super::super::vial_hid_task::{CaptureAvailability, CaptureFailure};
        let (mut app, jobs, finished, requests) = sampled_app();
        let ctx = egui::Context::default();
        let generation = app.connection_generation;
        app.tick_ak820_os_indicator(&ctx);
        let Job::Sample { queued, .. } = jobs.try_recv().unwrap() else {
            panic!("sample")
        };
        finished
            .send(WorkerResult::Sample(Sample {
                generation: generation.wrapping_add(1),
                layout: Some("ru"),
                sampled: queued,
            }))
            .unwrap();
        app.poll_ak820_os_indicator_task();
        assert!(app.ak820_os_indicator_runtime.sample.is_none());
        app.unlock_open = true;
        app.tick_ak820_os_indicator(&ctx);
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::Paused
        ));
        assert_eq!(
            app.capture_availability(),
            CaptureAvailability::Unavailable(CaptureFailure::OperationBusy)
        );
        app.unlock_open = false;
        app.connection_failure = Some((generation, ConnectionFailure::LeaseBusy));
        assert_eq!(
            app.capture_availability(),
            CaptureAvailability::Unavailable(CaptureFailure::LeaseBusy)
        );
        assert!(app.hid_connected_for_display());
        assert_eq!(app.connection_generation, generation);
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn busy_state_does_not_claim_a_new_layout_or_change_mappings() {
        let (mut app, _jobs, _finished, requests) = sampled_app();
        app.app_settings
            .ak820_os_indicator
            .layouts
            .insert("ru".into(), Mode::On);
        app.ak820_os_indicator_runtime.status = IndicatorStatus::LayoutDetected(false);
        app.unlock_open = true;
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::Paused
        ));
        assert_eq!(
            app.app_settings.ak820_os_indicator.mode(Some("en")),
            Some(Mode::Off)
        );
        assert_eq!(
            app.app_settings.ak820_os_indicator.mode(Some("ru")),
            Some(Mode::On)
        );
        assert!(requests.requests().is_empty());
        app.app_settings.ak820_os_indicator.enabled = false;
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::Disabled
        ));
    }

    #[test]
    fn disabling_with_verified_idle_device_clears_old_layout_status() {
        let (mut app, _jobs, _finished, requests) = sampled_app();
        app.ak820_os_indicator_runtime.status = IndicatorStatus::LayoutDetected(false);
        app.ak820_os_indicator_runtime.previous = Some(Mode::Normal.into());
        app.app_settings.ak820_os_indicator.enabled = false;
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::Disabled
        ));
        assert!(requests.requests().is_empty());
    }

    fn render_indicator_rows(app: &mut EntropyApp, size: egui::Vec2) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut bounds = Vec::new();
        let output = crate::app::discard_texture_deltas(ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| {
                    let metrics = crate::ui_style::ResponsiveMetrics::from_ctx(ui.ctx());
                    let width = metrics.settings_row_content_width();
                    let height = metrics.settings_row_height();
                    for row in 13..=17 {
                        bounds.push(egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(width, height),
                        ));
                        app.draw_indicator_row_with_save(ui, row, width, height, metrics, |_| {
                            panic!("render must not save")
                        });
                    }
                });
            },
        ));
        let mut texts = Vec::new();
        for clipped in output.shapes {
            if let egui::Shape::Text(text) = clipped.shape {
                let rect = text.visual_bounding_rect();
                assert!(
                    clipped.clip_rect.expand(1.0).contains_rect(rect),
                    "clipped text: {}",
                    text.galley.text()
                );
                assert!(
                    bounds.iter().any(|row| row.expand(1.0).contains_rect(rect)),
                    "text outside row: {}",
                    text.galley.text()
                );
                if [
                    "When English is detected",
                    "When Russian is detected",
                    "При английской раскладке",
                    "При русской раскладке",
                ]
                .contains(&text.galley.text())
                {
                    let row = bounds
                        .iter()
                        .find(|row| row.expand(1.0).contains_rect(rect))
                        .unwrap();
                    assert!(
                        rect.right() <= row.right() - 168.0,
                        "label overlaps dropdown: {}",
                        text.galley.text()
                    );
                }
                texts.push(text.galley.text().to_owned());
            }
        }
        texts
    }

    #[test]
    fn indicator_rows_render_without_saving_or_inventing_mappings() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        app.app_settings.language = crate::i18n::Language::English;
        app.app_settings.ak820_os_indicator.layouts.clear();
        for language in [
            crate::i18n::Language::English,
            crate::i18n::Language::Russian,
        ] {
            app.app_settings.language = language;
            for size in [egui::vec2(800.0, 500.0), egui::vec2(1280.0, 800.0)] {
                let texts = render_indicator_rows(&mut app, size);
                let unset = if language == crate::i18n::Language::Russian {
                    "Не задано"
                } else {
                    "Not set"
                };
                assert_eq!(
                    texts.iter().filter(|text| text.as_str() == unset).count(),
                    2
                );
            }
            assert!(app.app_settings.ak820_os_indicator.layouts.is_empty());
            assert!(jobs.try_recv().is_err());
            assert!(requests.requests().is_empty());
        }
    }

    #[test]
    fn unknown_and_unmapped_never_queue_a_transition_from_active_modes() {
        for previous in [Mode::Off, Mode::On] {
            for layout in [None, Some("fr"), Some("ru")] {
                let (mut app, jobs, _finished, requests) = sampled_app();
                app.app_settings.ak820_os_indicator.layouts.clear();
                app.app_settings
                    .ak820_os_indicator
                    .layouts
                    .insert("fr".into(), Mode::Normal);
                let generation = app.connection_generation;
                let runtime = &mut app.ak820_os_indicator_runtime;
                runtime.scheduler.bind(generation);
                runtime.scheduler.completed(0, previous.into(), true);
                runtime.previous = Some(previous.into());
                runtime.sample = Some(Sample {
                    generation,
                    layout,
                    sampled: Instant::now(),
                });
                runtime.checked_at = Some(Instant::now());
                app.tick_ak820_os_indicator(&egui::Context::default());
                assert_eq!(app.ak820_os_indicator_runtime.previous, Some(previous.into()));
                assert!(jobs.try_recv().is_err());
                assert!(requests.requests().is_empty());
                assert_eq!(
                    app.app_settings.ak820_os_indicator.layouts.get("fr"),
                    Some(&Mode::Normal)
                );
                app.app_settings
                    .ak820_os_indicator
                    .layouts
                    .insert("ru".into(), Mode::Normal);
                let runtime = &mut app.ak820_os_indicator_runtime;
                runtime.sample = Some(Sample {
                    generation,
                    layout: Some("ru"),
                    sampled: Instant::now(),
                });
                runtime.checked_at = Some(Instant::now());
                app.tick_ak820_os_indicator(&egui::Context::default());
                assert!(matches!(
                    jobs.try_recv(),
                    Ok(Job::Write {
                        mode: Lease::CLEAR,
                        ..
                    })
                ));
                assert!(requests.requests().is_empty());
            }
        }
    }

    #[test]
    fn explicit_mapping_selection_and_tooltips_preserve_intent() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        app.app_settings.ak820_os_indicator.layouts.remove("ru");
        assert!(!select_mapping(
            &mut app.app_settings.ak820_os_indicator,
            "ru",
            0
        ));
        assert!(!app
            .app_settings
            .ak820_os_indicator
            .layouts
            .contains_key("ru"));
        assert!(select_mapping(
            &mut app.app_settings.ak820_os_indicator,
            "ru",
            3
        ));
        assert_eq!(
            app.app_settings.ak820_os_indicator.layouts.get("ru"),
            Some(&Mode::On)
        );
        assert!(jobs.try_recv().is_err());
        assert!(requests.requests().is_empty());
        for fragment in [
            "OS light",
            "stay on",
            "stay off",
            "pulse slowly",
            "normal mode",
        ] {
            assert!(mode_tooltip(false).contains(fragment));
        }
        for fragment in [
            "Индикатор OS",
            "гореть",
            "не гореть",
            "пульсировать",
            "штатном режиме",
        ] {
            assert!(mode_tooltip(true).contains(fragment));
        }
    }

    #[test]
    fn mapping_widget_ids_stay_stable_and_distinct() {
        let ctx = egui::Context::default();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let _ = crate::app::discard_texture_deltas(ctx.run_ui(
                egui::RawInput::default(),
                |root_ui| {
                    egui::CentralPanel::default().show(root_ui, |ui| {
                        ids.push((mapping_widget_id(ui, "en"), mapping_widget_id(ui, "ru")));
                    });
                },
            ));
        }
        assert_eq!(ids[0], ids[1]);
        assert_ne!(ids[0].0, ids[0].1);
    }

    #[test]
    fn detection_and_saved_mappings_are_independent_across_pause_and_target_change() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        app.app_settings.language = crate::i18n::Language::English;
        app.app_settings
            .ak820_os_indicator
            .layouts
            .insert("ru".into(), Mode::On);
        let ctx = egui::Context::default();
        let generation = app.connection_generation;
        for (layout, mode, text) in [
            ("en", Mode::Off, "Last observed: English."),
            ("ru", Mode::On, "Last observed: Russian."),
        ] {
            let runtime = &mut app.ak820_os_indicator_runtime;
            runtime.scheduler.bind(generation);
            runtime.scheduler.completed(runtime.clock.elapsed().as_millis() as u64, mode.into(), true);
            runtime.previous = Some(mode.into());
            runtime.sample = Some(Sample {
                generation,
                layout: Some(layout),
                sampled: Instant::now(),
            });
            runtime.checked_at = Some(Instant::now());
            app.tick_ak820_os_indicator(&ctx);
            assert_eq!(
                status_label(app.ak820_os_indicator_runtime.status, false),
                text
            );
            let texts = render_indicator_rows(&mut app, egui::vec2(800.0, 500.0));
            assert!(texts
                .iter()
                .any(|value| value == if layout == "en" { "English" } else { "Russian" }));
            assert!(texts.iter().any(|value| value == "LED off"));
            assert!(texts.iter().any(|value| value == "LED on"));
            app.app_settings.language = crate::i18n::Language::Russian;
            let russian = render_indicator_rows(&mut app, egui::vec2(800.0, 500.0));
            let detected = if layout == "en" {
                "Английский"
            } else {
                "Русский"
            };
            assert!(russian.iter().any(|value| value == detected));
            assert!(russian.iter().any(|value| value == "Не горит"));
            assert!(russian.iter().any(|value| value == "Горит"));
            app.app_settings.language = crate::i18n::Language::English;
            assert_eq!(
                app.app_settings.ak820_os_indicator.layouts.get("en"),
                Some(&Mode::Off)
            );
            assert_eq!(
                app.app_settings.ak820_os_indicator.layouts.get("ru"),
                Some(&Mode::On)
            );
            assert!(jobs.try_recv().is_err());
        }
        {
            let runtime = &mut app.ak820_os_indicator_runtime;
            runtime.scheduler.completed(runtime.clock.elapsed().as_millis() as u64, Mode::Normal.into(), true);
            runtime.previous = Some(Mode::Normal.into());
            runtime.sample = Some(Sample {
                generation,
                layout: None,
                sampled: Instant::now(),
            });
            runtime.checked_at = Some(Instant::now());
        }
        app.tick_ak820_os_indicator(&ctx);
        assert!(render_indicator_rows(&mut app, egui::vec2(800.0, 500.0))
            .iter()
            .any(|value| value == "Unavailable"));
        assert!(jobs.try_recv().is_err());
        // Layout rendering can outlast the 100 ms sampler interval on a busy CI runner.
        // Model the immediately following frame to test the pause, not the next sample.
        app.ak820_os_indicator_runtime.checked_at = Some(Instant::now());
        app.unlock_open = true;
        app.tick_ak820_os_indicator(&ctx);
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::Paused
        ));
        assert!(status_label(app.ak820_os_indicator_runtime.status, false).contains("device busy"));
        assert_eq!(
            app.app_settings.ak820_os_indicator.layouts.get("en"),
            Some(&Mode::Off)
        );
        assert_eq!(
            app.app_settings.ak820_os_indicator.layouts.get("ru"),
            Some(&Mode::On)
        );
        assert!(jobs.try_recv().is_err());
        assert!(requests.requests().is_empty());
        assert_eq!(app.connection_generation, generation);
        assert_eq!(app.selected_device, Some(0));
        assert_eq!(
            app.app_settings.ak820_os_indicator.layouts.get("en"),
            Some(&Mode::Off)
        );
        assert_eq!(
            app.app_settings.ak820_os_indicator.layouts.get("ru"),
            Some(&Mode::On)
        );
        app.unlock_open = false;
        {
            let runtime = &mut app.ak820_os_indicator_runtime;
            runtime.scheduler.bind(generation);
            runtime.scheduler.completed(runtime.clock.elapsed().as_millis() as u64, Mode::Off.into(), true);
            runtime.previous = Some(Mode::Off.into());
            runtime.sample = Some(Sample {
                generation,
                layout: Some("en"),
                sampled: Instant::now(),
            });
            runtime.checked_at = Some(Instant::now());
        }
        app.tick_ak820_os_indicator(&ctx);
        assert!(render_indicator_rows(&mut app, egui::vec2(800.0, 500.0))
            .iter()
            .any(|value| value == "English"));
        // Layout rendering can outlast the 100 ms sampler interval on a busy CI runner.
        // Model the immediately following frame to test the pause, not the next sample.
        app.ak820_os_indicator_runtime.checked_at = Some(Instant::now());
        app.unlock_open = true;
        app.connection_generation = generation.wrapping_add(1);
        app.tick_ak820_os_indicator(&ctx);
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::Paused
        ));
        assert!(jobs.try_recv().is_err());
        assert!(requests.requests().is_empty());
        app.app_settings.ak820_os_indicator.enabled = false;
        app.tick_ak820_os_indicator(&ctx);
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::Disabled
        ));
        app.app_settings.ak820_os_indicator.enabled = true;
        app.unlock_open = false;
        app.hid_device = None;
        app.tick_ak820_os_indicator(&ctx);
        for layout in [None, Some("unknown")] {
            assert!(matches!(
                layout_status(layout),
                IndicatorStatus::LayoutUnavailable
            ));
        }
        for ru in [false, true] {
            for mode in [Mode::Normal, Mode::Off, Mode::On, Mode::Breathing] {
                assert!(!mode_label(mode, ru).is_empty());
            }
        }
    }

    #[test]
    fn status_row_fits_scrolled_virtual_settings_viewport() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        for language in [
            crate::i18n::Language::English,
            crate::i18n::Language::Russian,
        ] {
            app.app_settings.language = language;
            for size in [egui::vec2(800.0, 500.0), egui::vec2(1280.0, 800.0)] {
                for status in [
                    IndicatorStatus::Ready,
                    IndicatorStatus::WorkerStopped,
                    IndicatorStatus::DeviceError,
                    IndicatorStatus::Disabled,
                    IndicatorStatus::Paused,
                    IndicatorStatus::LayoutDetected(false),
                    IndicatorStatus::LayoutDetected(true),
                    IndicatorStatus::LayoutUnavailable,
                ] {
                    app.ak820_os_indicator_runtime.status = status;
                    let ctx = egui::Context::default();
                    let mut status_rect = egui::Rect::NOTHING;
                    let mut viewport = egui::Rect::NOTHING;
                    let output = crate::app::discard_texture_deltas(ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                            ..Default::default()
                        },
                        |root_ui| {
                            egui::CentralPanel::default().show(root_ui, |ui| {
                                let metrics =
                                    crate::ui_style::ResponsiveMetrics::from_ctx(ui.ctx());
                                let offset = metrics.settings_row_height() * 16.0;
                                ui.ctx().data_mut(|d| {
                                    d.insert_persisted(
                                        ui.scope_id().with(("app_settings", "smooth_offset")),
                                        offset,
                                    );
                                    d.insert_persisted(
                                        ui.scope_id().with(("app_settings", "smooth_target")),
                                        offset,
                                    );
                                });
                                let list = allocate_adaptive_settings_list_viewport(
                                    ui,
                                    "app_settings",
                                    metrics,
                                    17,
                                    metrics.value(44.0),
                                );
                                assert!(list.first_visible_row <= 16 && list.last_visible_row > 16);
                                viewport = list.viewport;
                                status_rect = egui::Rect::from_min_size(
                                    list.content_rect.min
                                        + egui::vec2(
                                            0.0,
                                            (16 - list.first_visible_row) as f32 * list.row_height,
                                        ),
                                    egui::vec2(list.row_content_width, list.row_height),
                                );
                                crate::ui_style::allocate_ui_at_rect(ui, status_rect, |ui| {
                                    ui.set_clip_rect(list.viewport);
                                    app.draw_indicator_row_with_save(
                                        ui,
                                        16,
                                        list.row_content_width,
                                        list.row_height,
                                        metrics,
                                        |_| panic!("render must not save"),
                                    );
                                });
                            });
                        },
                    ));
                    let mut found = false;
                    for clipped in output.shapes {
                        if let egui::Shape::Text(text) = clipped.shape {
                            let rect = text.visual_bounding_rect();
                            assert!(status_rect.expand(1.0).contains_rect(rect));
                            assert!(viewport.expand(1.0).contains_rect(rect));
                            assert!(clipped.clip_rect.expand(1.0).contains_rect(rect));
                            found = true;
                        }
                    }
                    assert!(found);
                }
            }
        }
        assert!(jobs.try_recv().is_err());
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn unchanged_layout_samples_keep_hid_and_ui_availability() {
        let (mut app, jobs, finished, requests) = sampled_app();
        let runtime = &mut app.ak820_os_indicator_runtime;
        runtime.scheduler.bind(app.connection_generation);
        runtime.scheduler.completed(0, Mode::Off.into(), true);
        runtime.previous = Some(Mode::Off.into());
        let ctx = egui::Context::default();
        app.tick_ak820_os_indicator(&ctx);
        let Job::Sample {
            generation, queued, ..
        } = jobs.try_recv().unwrap()
        else {
            panic!("layout sampling must not borrow HID");
        };
        assert!(app.hid_device.as_ref().unwrap().ak820_editing_ready());
        assert!(!app.ak820_os_indicator_owns_hid());
        finished
            .send(WorkerResult::Sample(Sample {
                generation,
                layout: Some("en"),
                sampled: queued,
            }))
            .unwrap();
        app.poll_ak820_os_indicator_task();
        app.tick_ak820_os_indicator(&ctx);
        assert!(app.hid_device.as_ref().unwrap().ak820_editing_ready());
        assert!(!app.ak820_os_indicator_owns_hid());
        if let Ok(job) = jobs.try_recv() {
            assert!(matches!(job, Job::Sample { .. }));
        }
        assert!(requests.requests().is_empty());
    }

    // A real worker handles the FD02 command on the same simulated device
    // as Direct. Only the OS language observation is supplied by the test.
    fn lighting_and_indicator(fail_indicator: bool) -> (EntropyApp, crate::hid::TestHidRecorder) {
        let (mut app, _, _, log) = sampled_app();
        app.ak820_os_indicator_runtime.worker = None;
        app.ak820_os_indicator_runtime.start_worker();
        super::super::ak820_rgb_runtime::script_lighting(&log, false, fail_indicator);
        (app, log)
    }

    fn inject_english(app: &mut EntropyApp) {
        let now = Instant::now();
        let runtime = &mut app.ak820_os_indicator_runtime;
        runtime.checked_at = Some(now);
        runtime.sample = Some(Sample {
            generation: app.connection_generation,
            layout: Some("en"),
            sampled: now,
        });
    }

    fn finish_lighting_jobs(app: &mut EntropyApp) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.ak820_rgb_scene_owns_hid() || app.ak820_os_indicator_owns_hid() {
            assert!(Instant::now() < deadline, "keyboard owner was not returned");
            app.poll_ak820_rgb_task();
            app.poll_ak820_os_indicator_task();
            std::thread::yield_now();
        }
    }

    #[test]
    fn layout_changes_between_direct_frames_preserve_one_owner_and_stop_on_fault() {
        for failure in [false, true] {
            let (mut app, log) = lighting_and_indicator(failure);
            let ctx = egui::Context::default();
            app.ak820_rgb_scene_start(crate::ak820_rgb_compositor::Scene::default());
            inject_english(&mut app);
            app.tick_ak820_rgb_scene(&ctx);
            app.tick_ak820_os_indicator(&ctx);
            assert!(app.ak820_rgb_scene_owns_hid());
            assert!(!app.ak820_os_indicator_owns_hid());
            finish_lighting_jobs(&mut app);

            // The first complete frame is followed by the waiting language change.
            app.tick_ak820_rgb_scene(&ctx);
            app.tick_ak820_os_indicator(&ctx);
            assert!(
                app.ak820_os_indicator_owns_hid(),
                "indicator starved during lighting"
            );
            assert!(app.hid_device.is_none());
            app.tick_ak820_rgb_scene(&ctx);
            assert!(
                app.ak820_rgb_scene_running(),
                "the FD02 loan interrupted the source"
            );
            assert!(!app.ak820_rgb_scene_owns_hid());
            finish_lighting_jobs(&mut app);
            let after_language = log.requests().len();
            std::thread::sleep(Duration::from_millis(115));
            app.tick_ak820_rgb_scene(&ctx);
            finish_lighting_jobs(&mut app);
            // An unchanged frame still verifies the owner. FD02 must not
            // force another upload or allow any RGB query after a fault.
            let checks: Vec<_> = log.requests()[after_language..]
                .iter()
                .map(|p| [p[0], p[1]])
                .collect();
            if failure {
                assert!(checks.is_empty());
            } else {
                assert_eq!(
                    checks,
                    [[0xfd, 1], [8, 0x41], [8, 0x47], [8, 0x41], [0xfd, 1]]
                );
                let mut changed = crate::ak820_rgb_compositor::Scene::default();
                changed.base.colors[0] = crate::ak820_rgb::Rgb([255, 0, 0]);
                app.ak820_rgb_scene_update(changed);
                std::thread::sleep(Duration::from_millis(115));
                app.tick_ak820_rgb_scene(&ctx);
                finish_lighting_jobs(&mut app);
            }
            let operations: Vec<_> = log
                .requests()
                .iter()
                .filter_map(|p| match &p[..2] {
                    [7, 0x45] => Some("frame"),
                    [0xfd, 2] => Some("language"),
                    _ => None,
                })
                .collect();
            if failure {
                assert_eq!(operations, ["frame", "language"]);
                assert!(!app.ak820_rgb_scene_running());
                assert!(app.ak820_os_indicator_runtime.scheduler.failed());
            } else {
                assert_eq!(operations, ["frame", "language", "frame"]);
                assert!(app.ak820_rgb_scene_running());
                assert_eq!(app.ak820_os_indicator_runtime.previous, Some(Mode::Off.into()));
                inject_english(&mut app);
                app.tick_ak820_os_indicator(&ctx);
                assert!(
                    !app.ak820_os_indicator_owns_hid(),
                    "unchanged language forced another write"
                );
            }
            assert!(log.requests().iter().all(|p| p[0] != 9));
        }
    }

    #[test]
    fn lighting_click_during_layout_refresh_requires_healthy_same_session() {
        for case in [
            "start",
            "indicator fault",
            "new selection",
            "generation",
            "stop",
            "busy",
            "base",
            "off",
            "palette",
            "music",
        ] {
            let (mut app, log) = lighting_and_indicator(case == "indicator fault");
            let ctx = egui::Context::default();
            inject_english(&mut app);
            app.tick_ak820_os_indicator(&ctx);
            assert!(app.ak820_os_indicator_owns_hid());
            assert!(app.ak820_rgb_controls_ready(), "{case}");
            assert!(!app.ak820_rgb_scene_can_start());
            let scene = crate::ak820_rgb_compositor::Scene::default();
            match case {
                "base" => app.ak820_rgb_apply_base([[0, 40, 120]; 82]),
                "off" => app.ak820_rgb_scene_off(),
                "palette" => app.ak820_rgb_palette_request(&ctx, None),
                "music" => app.ak820_rgb_music_start(scene, Default::default(), true),
                _ => app.ak820_rgb_scene_start(scene),
            }
            assert!(!app.ak820_rgb_scene_running());
            assert!(!app.ak820_rgb_scene_owns_hid());
            match case {
                "new selection" => app.selected_device = None,
                "generation" => app.connection_generation += 1,
                "stop" => app.ak820_rgb_scene_stop(),
                "busy" => app.unlock_open = true,
                _ => (),
            }
            finish_lighting_jobs(&mut app);
            app.tick_ak820_rgb_scene(&ctx);
            finish_lighting_jobs(&mut app);
            let operations = log.requests();
            assert_eq!(operations.iter().filter(|p| p[..2] == [0xfd, 2]).count(), 1);
            let played = matches!(case, "start" | "base" | "off" | "music");
            assert_eq!(
                operations.iter().filter(|p| p[..2] == [7, 0x45]).count(),
                usize::from(played),
                "{case}"
            );
            assert_eq!(
                app.ak820_rgb_scene_running(),
                matches!(case, "start" | "music"),
                "{case}"
            );
            assert_eq!(
                app.ak820_rgb_direct_capture().is_some(),
                case == "palette",
                "{case}"
            );
            if !played && case != "palette" {
                assert_eq!(operations.len(), 1, "{case}");
                app.unlock_open = false;
                app.tick_ak820_rgb_scene(&ctx);
                assert!(
                    !app.ak820_rgb_scene_owns_hid(),
                    "intent survived a failed check"
                );
            }
        }
    }

    #[test]
    fn builtin_controls_keep_latest_value_until_layout_refresh_returns() {
        let (mut app, log) = lighting_and_indicator(false);
        let ctx = egui::Context::default();
        app.main_menu_tab = MainMenuTab::Settings;
        app.settings_tab = SettingsTab::Rgb;
        app.rgb_settings = RgbSettingsState {
            supported: true,
            loaded: true,
            kind: RgbSupportKind::VialRgb,
            effect: 2,
            speed: 50,
            hue: 90,
            saturation: 255,
            brightness: 160,
            max_brightness: 160,
            supported_effects: vec![0, 1, 2],
            last_enabled_effect: 2,
        };
        inject_english(&mut app);
        app.tick_ak820_os_indicator(&ctx);
        for b in [100, 75, 35] {
            assert!(app.queue_ak820_rgb(&ctx, |v| v.brightness = b));
            assert_eq!(app.deferred_builtin().unwrap().brightness, b);
        }
        assert!(!app.vial_hid_task_active());
        finish_lighting_jobs(&mut app);
        app.tick_ak820_rgb_scene(&ctx);
        assert!(app.vial_hid_task_active());
        super::super::vial_hid_task::poll_until_vial_hid_idle(&mut app, &ctx);
        assert_eq!(app.rgb_settings.brightness, 35);
        let writes: Vec<_> = log
            .requests()
            .into_iter()
            .filter(|p| p[0] == 7 || p[0] == 9)
            .collect();
        assert_eq!(writes.len(), 1);
        assert_eq!(&writes[0][..8], &[7, 0x41, 2, 0, 50, 90, 255, 35]);
    }

    #[test]
    fn lighting_menu_pauses_admission_without_discarding_an_inflight_source() {
        let (mut app, log) = lighting_and_indicator(false);
        let ctx = egui::Context::default();
        app.ak820_rgb_music_start(Default::default(), Default::default(), true);
        app.tick_ak820_rgb_scene(&ctx);
        assert!(app.ak820_rgb_scene_owns_hid());
        app.keycode_picker
            .open_full_key_picker(crate::keycode_picker::KeycodeTab::Basic);
        app.tick_ak820_rgb_scene(&ctx);
        finish_lighting_jobs(&mut app);
        assert!(app.ak820_rgb_music_running());
        assert_eq!(
            log.requests()
                .iter()
                .filter(|p| p[..2] == [7, 0x45])
                .count(),
            1
        );
    }

    #[test]
    fn changed_sample_borrows_only_after_current_write_gates() {
        let (mut app, jobs, finished, requests) = sampled_app();
        let ctx = egui::Context::default();
        app.tick_ak820_os_indicator(&ctx);
        let Job::Sample {
            generation, queued, ..
        } = jobs.try_recv().unwrap()
        else {
            panic!("expected sample");
        };
        finished
            .send(WorkerResult::Sample(Sample {
                generation,
                layout: Some("en"),
                sampled: queued,
            }))
            .unwrap();
        app.poll_ak820_os_indicator_task();
        app.tick_ak820_os_indicator(&ctx);
        let Job::Write { mode, hid, .. } = jobs.try_recv().unwrap() else {
            panic!("changed mode requires exclusive write owner");
        };
        assert_eq!(mode, Mode::Off.into());
        assert!(app.hid_device.is_none());
        assert!(app.ak820_os_indicator_owns_hid());
        assert!(requests.requests().is_empty());
        drop(hid);
    }

    #[test]
    fn stopped_worker_returns_the_borrowed_hid_without_writing() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        drop(jobs);
        app.ak820_os_indicator_runtime.sample = Some(Sample {
            generation: app.connection_generation,
            layout: Some("en"),
            sampled: Instant::now(),
        });
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(app.hid_device.as_ref().unwrap().ak820_editing_ready());
        assert!(!app.ak820_os_indicator_owns_hid());
        assert!(app.ak820_os_indicator_runtime.scheduler.failed());
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::WorkerStopped
        ));
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn completed_loan_restores_only_the_matching_connection() {
        for stale in [false, true] {
            let (mut app, jobs, finished, requests) = sampled_app();
            app.ak820_os_indicator_runtime.sample = Some(Sample {
                generation: app.connection_generation,
                layout: Some("en"),
                sampled: Instant::now(),
            });
            app.tick_ak820_os_indicator(&egui::Context::default());
            let Job::Write {
                hid,
                generation,
                mode,
                layout,
                ..
            } = jobs.try_recv().unwrap()
            else {
                panic!("expected write loan");
            };
            if stale {
                app.connection_generation += 1;
            }
            finished
                .send(WorkerResult::Write(Box::new(Finished {
                    hid: *hid,
                    generation,
                    mode,
                    layout,
                    result: Ok(()),
                    sent: true,
                })))
                .unwrap();
            app.poll_ak820_os_indicator_task();
            assert!(!app.ak820_os_indicator_owns_hid());
            assert_eq!(app.hid_device.is_some(), !stale);
            assert!(requests.requests().is_empty());
        }
    }

    #[test]
    fn stale_sample_is_discarded_without_a_hid_loan() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        let runtime = &mut app.ak820_os_indicator_runtime;
        runtime.sample = Some(Sample {
            generation: app.connection_generation,
            layout: Some("en"),
            sampled: Instant::now() - Duration::from_secs(3),
        });
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(!app.ak820_os_indicator_runtime.scheduler.failed());
        assert!(app.hid_device.is_some());
        assert!(!app.ak820_os_indicator_owns_hid());
        assert!(matches!(jobs.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn competing_work_discards_sample_before_borrowing_hid() {
        let (mut app, jobs, finished, requests) = sampled_app();
        let ctx = egui::Context::default();
        app.tick_ak820_os_indicator(&ctx);
        let Job::Sample {
            generation, queued, ..
        } = jobs.try_recv().unwrap()
        else {
            panic!("expected sample");
        };
        app.unlock_open = true;
        app.tick_ak820_os_indicator(&ctx);
        finished
            .send(WorkerResult::Sample(Sample {
                generation,
                layout: Some("en"),
                sampled: queued,
            }))
            .unwrap();
        app.poll_ak820_os_indicator_task();
        app.unlock_open = false;
        app.tick_ak820_os_indicator(&ctx);
        assert!(matches!(jobs.try_recv().unwrap(), Job::Sample { .. }));
        assert!(app.hid_device.is_some());
        assert!(!app.ak820_os_indicator_owns_hid());
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn rgb_scene_tab_survives_temporary_os_indicator_hid_borrow() {
        let mut app = EntropyApp::new_inert_for_test();
        let (hid, _requests) =
            crate::hid::HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        app.hid_device = Some(hid.into());
        let selected = 2;
        assert_eq!(
            super::super::rgb_settings_ui::rgb_section_for_availability(selected, true),
            selected
        );

        let borrowed = app.begin_test_indicator_hid_loan();
        let during_borrow = app.ak820_os_indicator_display_connected();
        assert!(during_borrow);
        assert_eq!(
            super::super::rgb_settings_ui::rgb_section_for_availability(selected, during_borrow),
            selected
        );

        app.ak820_os_indicator_runtime.in_flight = false;
        app.hid_device = Some(borrowed);
        assert!(!app.ak820_os_indicator_owns_hid());
        assert_eq!(
            super::super::rgb_settings_ui::rgb_section_for_availability(selected, true),
            selected
        );
    }

    #[test]
    fn indicator_loan_preserves_actual_direct_capability() {
        let mut app = EntropyApp::new_inert_for_test();
        let (hid, requests) =
            crate::hid::HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        let direct = hid.ak820_image().unwrap().rgb_modes().contains(&1);
        let normal_section = super::super::rgb_settings_ui::rgb_section_for_availability(2, direct);
        app.hid_device = Some(hid.into());
        let borrowed = app.begin_test_indicator_hid_loan();
        assert!(app.ak820_os_indicator_display_connected());
        assert_eq!(app.ak820_os_indicator_display_rgb_direct(), direct);
        assert_eq!(
            super::super::rgb_settings_ui::rgb_section_for_availability(
                2,
                app.ak820_os_indicator_display_rgb_direct()
            ),
            normal_section
        );
        app.connection_generation = app.connection_generation.wrapping_add(1);
        assert!(!app.ak820_os_indicator_display_rgb_direct());
        assert!(requests.requests().is_empty());
        drop(borrowed);
    }

    #[test]
    fn failed_session_cannot_handoff_or_hide_its_error() {
        let mut app = EntropyApp::new_inert_for_test();
        let (hid, requests) = crate::hid::HidDevice::test_ak820_device(true);
        hid.ak820_fail(&anyhow::anyhow!("synthetic timeout"));
        app.hid_device = Some(hid.into());
        app.app_settings.ak820_os_indicator.enabled = true;
        app.ak820_os_indicator_runtime.status = IndicatorStatus::DeviceError;
        assert!(!app.ak820_os_indicator_handoff_allowed());
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(matches!(
            app.ak820_os_indicator_runtime.status,
            IndicatorStatus::DeviceError
        ));
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn failed_indicator_scheduler_blocks_handoff_without_a_device() {
        let mut app = EntropyApp::new_inert_for_test();
        assert!(app.ak820_os_indicator_handoff_allowed());
        app.ak820_os_indicator_runtime
            .scheduler
            .completed(0, Mode::Off.into(), false);
        assert!(!app.ak820_os_indicator_handoff_allowed());
    }

    #[test]
    fn helper_reads_only_explicit_indicator_preferences_and_fails_closed() {
        for data in [
            b"{}".as_slice(),
            b"{",
            br#"{"ak820_os_indicator":{"enabled":1}}"#,
            br#"{"ak820_os_indicator":{"enabled":true,"layouts":{"en":"unknown"}}}"#,
        ] {
            assert!(!parse_helper_settings(data).enabled);
        }
        let settings = parse_helper_settings(
            br#"{
            "ak820_os_indicator":{"enabled":true,"layouts":{"en":"breathing"}},
            "unrelated_editor_data":[1,2,3]}"#,
        );
        assert!(settings.enabled);
        assert_eq!(settings.mode(Some("en")), Some(Mode::Breathing));
        assert_eq!(settings.mode(Some("ru")), None);
    }

    #[test]
    fn returning_to_the_editor_preserves_a_failed_indicator_session() {
        let (mut app, jobs, _finished, requests) = sampled_app();
        let key = endpoint_key(&app.device_manager.devices()[0]);
        app.ak820_os_indicator_runtime.background_faults.fault(key);
        app.ak820_os_indicator_runtime.sample = Some(Sample {
            generation: app.connection_generation,
            layout: Some("en"),
            sampled: Instant::now(),
        });
        app.tick_ak820_os_indicator(&egui::Context::default());
        assert!(app.indicator_needs_attention());
        assert!(!app.ak820_os_indicator_handoff_allowed());
        assert!(!app.ak820_os_indicator_owns_hid());
        assert!(!matches!(jobs.try_recv(), Ok(Job::Write { .. })));
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn only_a_completed_explicit_read_of_the_same_endpoint_resumes_the_indicator() {
        use std::sync::{atomic::AtomicBool, Arc};
        let (mut app, _jobs, _finished, requests) = sampled_app();
        let key = endpoint_key(&app.device_manager.devices()[0]);
        app.ak820_os_indicator_runtime.background_faults.fault(key);
        let hid = app.hid_device.take();
        let request = Arc::new(AtomicBool::new(false));
        // No accepted request, a different connection attempt, cancellation,
        // a missing session and a stale USB instance all keep the stop.
        app.complete_indicator_reread(&request, hid.as_ref());
        assert!(app.indicator_blocked_after_handoff());
        app.ak820_os_indicator_runtime.reread = Some(Arc::downgrade(&request));
        app.complete_indicator_reread(&Arc::new(AtomicBool::new(false)), hid.as_ref());
        assert!(app.indicator_blocked_after_handoff());
        let cancelled = Arc::new(AtomicBool::new(true));
        app.ak820_os_indicator_runtime.reread = Some(Arc::downgrade(&cancelled));
        app.complete_indicator_reread(&cancelled, hid.as_ref());
        assert!(app.indicator_blocked_after_handoff());
        app.ak820_os_indicator_runtime.reread = Some(Arc::downgrade(&request));
        app.complete_indicator_reread(&request, None);
        assert!(app.indicator_blocked_after_handoff());
        let device = app.device_manager.devices()[0].clone();
        let mut stale = device.clone();
        stale.instance_token.push_str("-old");
        requests.bind_device(stale);
        app.ak820_os_indicator_runtime.reread = Some(Arc::downgrade(&request));
        app.complete_indicator_reread(&request, hid.as_ref());
        assert!(app.indicator_blocked_after_handoff());
        requests.bind_device(device);
        app.ak820_os_indicator_runtime.reread = Some(Arc::downgrade(&request));
        app.complete_indicator_reread(&request, hid.as_ref());
        assert!(!app.indicator_blocked_after_handoff());
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn successful_empty_scan_clears_previous_scan_failure() {
        let mut status = FaultedEndpoints {
            reason: Some(IndicatorStatus::ScanError),
            ..Default::default()
        };
        status.observed(&[]);
        assert!(status.reason.is_none());
        status.fault("usb".into());
        status.reason = Some(IndicatorStatus::ScanError);
        status.observed(&["usb".into()]);
        assert!(matches!(status.reason, Some(IndicatorStatus::DeviceError)));
        assert!(status.blocked("usb"));
        status.observed(&[]);
        assert!(status.reason.is_none());
    }

    #[test]
    fn update_only_owner_never_gets_indicator_commands_or_an_unowned_lookup() {
        let (mut app, _, _, requests) = sampled_app();
        let device = &app.device_manager.devices()[0];
        let hid = app.hid_device.take().unwrap();
        let image = crate::ak820_update::Source::pinned(
            "cd11665942abb5dc01b3bdce0c73b1520c6e106a9cb8d754b891b12171e4f784",
        )
        .unwrap();
        hid.as_vial().unwrap().test_set_update_source(image);
        let mut owner = HelperSession::open(device, hid).unwrap();
        assert!(!owner.indicator);
        owner.tick();
        let mut status = FaultedEndpoints::default();
        owner.release(&mut status);
        assert!(matches!(status.reason, Some(IndicatorStatus::Unsupported)));
        assert!(status.update.is_none());
        assert!(status.keys.is_empty());
        assert!(requests.requests().is_empty());
    }

    #[test]
    fn fault_cannot_be_regranted_by_time_or_repeated_same_endpoint() {
        let mut gate = FaultedEndpoints::default();
        gate.fault("same-path:instance-1".into());
        for _ in 0..10 {
            gate.observed(&["same-path:instance-1".into()]);
            assert!(gate.blocked("same-path:instance-1"));
        }
        gate.observed(&["same-path:instance-2".into()]);
        assert!(!gate.blocked("same-path:instance-2"));
        gate.fault("same-path:instance-2".into());
        gate.observed(&[]);
        assert!(!gate.blocked("same-path:instance-2"));
    }
}
