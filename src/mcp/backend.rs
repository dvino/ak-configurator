//! One bounded worker owns all real device handles. Cached status never sends HID.
use super::dto;
#[path = "application.rs"]
pub(super) mod application;
#[path = "desktop.rs"]
mod desktop;
#[path = "keyboard.rs"]
pub(super) mod keyboard;
#[path = "maintenance.rs"]
pub(super) mod maintenance;
#[path = "report.rs"]
mod report;
use crate::{
    device::{Device, DeviceManager},
    hid::HidDevice,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    mpsc, Arc, Mutex,
};

#[derive(Clone)]
pub struct Backend {
    desktop: bool,
    inner: Arc<Shared>,
}
struct Shared {
    control: bool,
    expose_bindings: bool,
    mock: bool,
    trace: crate::hid::ReadOnlyHidSession,
    nonce: String,
    sequence: AtomicU64,
    busy: AtomicBool,
    cancel: Arc<AtomicBool>,
    progress: AtomicU32,
    hold: crate::ak820_update::HoldProgress,
    cached: Mutex<Cache>,
    sender: Mutex<Option<mpsc::SyncSender<Job>>>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}
#[derive(Default)]
struct Cache {
    playback: Option<keyboard::Playback>,
    session: Option<Value>,
    lease_held: bool,
    operations: Vec<(String, Value)>,
    reports: Vec<(String, Value)>,
}
type Job = Box<dyn FnOnce(&mut Engine, &Shared) + Send>;
struct Engine {
    desktop: Option<desktop::Desktop>,
    application: application::State,
    keyboard: keyboard::State,
    preferences: crate::app::ak820_preferences_api::Editor,
    annotations: crate::app::ak820_annotations_api::Editor,
    keycodes: super::keycodes::Search,
    snapshot: Option<crate::app::ak820_snapshot::Snapshot>,
    update: Option<Arc<crate::ak820_update::Offer>>,
    lighting: super::lighting::Editor,
    project: crate::ak820_offline_project::mcp::Editor,
    devices: Vec<(String, Device)>,
    generation: u64,
    hid: Option<HidDevice>,
    session: Option<String>,
    image: Value,
    stopped: bool,
    #[cfg(test)]
    test_io: Option<TestIo>,
    #[cfg(test)]
    test_owner: Option<Box<dyn Send>>,
}
#[cfg(test)]
type TestOpen = Box<dyn FnMut(&Device) -> anyhow::Result<(HidDevice, Box<dyn Send>)> + Send>;
#[cfg(test)]
struct TestIo {
    candidates: Vec<Device>,
    open: TestOpen,
}
impl Shared {
    /// This lock also guards ak820_operation.cancel. Either cancellation wins
    /// before the first file change, or the operation finishes its commit.
    fn begin_preferences_commit(&self) -> Result<(), String> {
        let mut cache = self.cached.lock().unwrap();
        if self.cancel.load(Ordering::Acquire) {
            return Err("Operation cancelled".into());
        }
        if super::boundary::request_expired() {
            return Err("Preferences operation timed out".into());
        }
        let (_, op) = cache
            .operations
            .last_mut()
            .ok_or("Missing preferences operation")?;
        if op["state"] != "running"
            || !matches!(
                op["stage"].as_str(),
                Some("choosing_backup_folder" | "exporting_preferences" | "importing_preferences")
            )
        {
            return Err("Unexpected preferences operation".into());
        }
        op["cancellable_now"] = json!(false);
        Ok(())
    }
}

impl Backend {
    #[cfg(test)]
    pub fn new(mock: bool) -> Self {
        Self::with_access(mock, false, false)
    }
    pub fn with_access(mock: bool, control: bool, expose_bindings: bool) -> Self {
        Self::create(mock, control, expose_bindings, None)
    }
    pub(super) fn create(
        mock: bool,
        control: bool,
        expose_bindings: bool,
        owner: Option<crate::app::ak820_shared::Owner>,
    ) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<Job>(1);
        let inner = Arc::new(Shared {
            expose_bindings,
            mock,
            control,
            trace: if mock || control || owner.is_some() {
                crate::hid::ReadOnlyHidSession::default()
            } else {
                crate::hid::enforce_read_only_hid()
            },
            nonce: format!(
                "{:x}-{:x}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            sequence: AtomicU64::new(1),
            busy: AtomicBool::new(false),
            cancel: Arc::new(AtomicBool::new(false)),
            progress: AtomicU32::new(0),
            hold: Default::default(),
            cached: Mutex::new(Cache::default()),
            sender: Mutex::new(Some(sender)),
            worker: Mutex::new(None),
        });
        let desktop = owner.is_some();
        let shared = inner.clone();
        let handoff_runtime = (!desktop && !mock && !crate::isolated_runtime())
            .then(tokio::runtime::Handle::try_current)
            .and_then(Result::ok);
        let worker = std::thread::spawn(move || {
            let mut engine = Engine {
                desktop: owner.map(desktop::Desktop::new),
                application: Default::default(),
                keyboard: Default::default(),
                preferences: Default::default(),
                annotations: Default::default(),
                keycodes: Default::default(),
                snapshot: None,
                update: None,
                lighting: Default::default(),
                project: Default::default(),
                devices: vec![],
                generation: 0,
                hid: None,
                session: None,
                image: Value::Null,
                stopped: false,
                #[cfg(test)]
                test_io: None,
                #[cfg(test)]
                test_owner: None,
            };
            let mut handoff = None;
            while let Ok(job) = receiver.recv() {
                let _control = (!shared.mock)
                    .then(|| super::boundary::ControlTrace::new(shared.trace.clone()));
                job(&mut engine, &shared);
                if let Some(runtime) = &handoff_runtime {
                    let current = engine.session.as_deref();
                    if handoff.as_ref().map(|(id, _): &(String, _)| id.as_str()) != current {
                        handoff = None;
                        if let (Some(id), Some(device)) = (current, engine.keyboard.device.as_ref())
                        {
                            let (tx, rx) = tokio::sync::oneshot::channel();
                            let weak = Arc::downgrade(&shared);
                            let session = id.to_owned();
                            let target = device.clone();
                            runtime.spawn(super::ipc::handoff_server(
                                target.clone(),
                                rx,
                                move || {
                                    let weak = weak.clone();
                                    let target = target.clone();
                                    let session = session.clone();
                                    async move {
                                        let Some(inner) = weak.upgrade() else {
                                            return false;
                                        };
                                        Backend {
                                            inner,
                                            desktop: false,
                                        }
                                        .yield_idle(target, session)
                                        .await
                                    }
                                },
                            ));
                            handoff = Some((id.to_owned(), tx));
                        }
                    }
                }
            }
        });
        *inner.worker.lock().unwrap() = Some(worker);
        Self { inner, desktop }
    }
    pub fn shutdown(&self) {
        // Close admission before signalling a running task. A concurrent submit
        // must never clear the cancellation requested by EOF.
        self.inner.sender.lock().unwrap().take();
        {
            let cache = self.inner.cached.lock().unwrap();
            if cache
                .operations
                .last()
                .is_some_and(|(_, op)| op["state"] == "running" && op["stage"] == "updating")
            {
                crate::ak820_install_executor::request_cancel(
                    &self.inner.progress,
                    &self.inner.cancel,
                );
            } else {
                self.inner.cancel.store(true, Ordering::Release);
            }
        }
        if let Some(worker) = self.inner.worker.lock().unwrap().take() {
            let _ = worker.join();
        }
    }
    async fn yield_idle(&self, target: Device, session: String) -> bool {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let result = self
            .work(move |e, s| {
                let eligible = e.session.as_deref() == Some(&session)
                    && !e.stopped
                    && e.desktop.is_none()
                    && e.keyboard.stream.is_none()
                    && e.hid.as_ref().is_some_and(|h| {
                        h.is_bound_to(&target)
                            && h.ak820_update_source().is_some_and(|v| v.supports_editor())
                    });
                if !eligible || tx.is_closed() {
                    return Value::Null;
                }
                let retirement = e.hid.as_ref().and_then(|h| h.retirement_handle());
                let result = e.close(s, &session);
                let _ = tx.send(retirement);
                result
            })
            .await;
        if result["status"] != "ok" {
            return false;
        }
        match rx.await {
            Ok(Some(retirement)) => {
                retirement.wait_for_exit().await;
                true
            }
            Ok(None) => cfg!(test),
            Err(_) => false,
        }
    }

    fn result(&self, data: Value) -> Value {
        envelope(&self.inner, "ok", data, None)
    }
    fn error(&self, code: &str, message: &str) -> Value {
        envelope(&self.inner, "failed", Value::Null, Some((code, message)))
    }
    pub(super) fn can_attach(&self) -> bool {
        !self.inner.busy.load(Ordering::Acquire)
            && self.inner.cached.lock().unwrap().session.is_none()
    }

    pub(super) fn owns_operation(&self, id: Option<&str>) -> bool {
        id.is_some_and(|id| id.starts_with(&format!("op-{}-", self.inner.nonce)))
    }

    pub(super) fn disconnected(&self) -> Value {
        self.error("SESSION_STALE", "Desktop connection lost. Check the last operation before rediscovering devices. No request was replayed.")
    }

    // Cancellation detaches only this response. A submitted bounded worker
    // retains its owner; explicit operation.cancel and EOF control the worker.
    pub fn cancelled_request(&self) -> Value {
        envelope(&self.inner,"cancelled",json!({"response_detached":true,"worker_cancel_requested":false,"owner_released":false}),Some(("CANCELLED","Request response cancelled; worker retains ownership until completion. Use ak820_operation to cancel a tracked operation")))
    }
    pub(super) async fn prepare_shared(
        &self,
        args: &mut serde_json::Map<String, Value>,
    ) -> Result<(), Value> {
        if args.contains_key("_render") {
            return Err(self.error("INVALID_ARGUMENT", "Reserved parameter"));
        }
        if !self.inner.control
            || !matches!(
                args.get("command").and_then(|v| v["action"].as_str()),
                Some("play" | "show_frame")
            )
        {
            return Ok(());
        }
        let request: keyboard::Request = serde_json::from_value(Value::Object(args.clone()))
            .map_err(|_| self.error("INVALID_ARGUMENT", "Invalid keyboard command"))?;
        let mut reply = self
            .work(move |e, s| match request.export_input(&e.lighting) {
                Some(data) => envelope(s, "ok", data, None),
                None => envelope(
                    s,
                    "failed",
                    Value::Null,
                    Some((
                        "INVALID_LIGHTING",
                        "Check the scene, revision and selected source",
                    )),
                ),
            })
            .await;
        if reply["status"] != "ok" {
            return Err(reply);
        }
        args.insert("_render".into(), reply["data"].take());
        if serde_json::to_vec(args).map_or(true, |v| v.len() + 512 > super::strict_input::MAX_LINE)
        {
            return Err(self.error(
                "INVALID_LIGHTING",
                "Scene exceeds the desktop message limit",
            ));
        }
        Ok(())
    }

    pub async fn call(&self, name: &str, mut args: Value) -> Value {
        if self.desktop && !super::ipc::device_tool(name, args.get("device_session_id").is_some()) {
            return self.error(
                "authorization_denied",
                "Only keyboard tools are available on the desktop channel",
            );
        }
        macro_rules! parse {
            ($t:ty) => {
                match serde_json::from_value::<$t>(args) {
                    Ok(v) => v,
                    Err(_) => {
                        return self
                            .error("INVALID_ARGUMENT", "Arguments do not match the tool schema")
                    }
                }
            };
        }
        match name {
            "ak820_help" => self.help(parse!(maintenance::Help)),
            "ak820_keycodes" => {
                let request = parse!(super::keycodes::Request);
                self.work(move |engine, s| {
                    let mut reply = match engine.keycodes.search(request) {
                        Ok(data) => envelope(s, "ok", data, None),
                        Err(error) => {
                            envelope(s, "failed", Value::Null, Some(("INVALID_ARGUMENT", error)))
                        }
                    };
                    reply["evidence"] = json!("local_catalog");
                    reply
                })
                .await
            }
            "ak820_update" => {
                self.maintenance(parse!(maintenance::UpdateRequest).into())
                    .await
            }
            "ak820_backup" => self.backup(parse!(maintenance::BackupInput)).await,
            "ak820_restore" => self.maintenance(parse!(maintenance::Restore).into()).await,
            "ak820_reset" => {
                self.maintenance(parse!(maintenance::Request<maintenance::Reset>).into())
                    .await
            }
            "ak820_keyboard" => {
                let input = if self.desktop {
                    args.as_object_mut().and_then(|o| o.remove("_render"))
                } else {
                    None
                };
                let mut request = parse!(keyboard::Request);
                if !self.inner.control && !request.read_only() {
                    return self.error(
                        "authorization_denied",
                        "Device control requires --mcp-access=control",
                    );
                }
                if self.desktop && request.attach_input(input).is_none() {
                    return self.error("INVALID_LIGHTING", "Missing or invalid render input");
                }
                if let Some(reply) = request.playback_control(&self.inner) {
                    return reply;
                }
                self.start_operation(request.stage(), request.timeout(), move |e, s| {
                    e.with_device(s, |e, s| e.keyboard_request(s, request))
                })
            }
            "ak820_lighting" => {
                use super::lighting::Request as Lighting;
                let request = parse!(Lighting);
                if request.requires_control() && !self.inner.control {
                    return self.error(
                        "authorization_denied",
                        "Saving lighting or discovering applications requires control access",
                    );
                }
                let discovery = request.is_discovery();
                let desktop = matches!(
                    &request,
                    Lighting::SaveDesktop { .. }
                        | Lighting::LoadDesktop { .. }
                        | Lighting::SaveApp { .. }
                        | Lighting::LoadApp { .. }
                );
                self.work(move |e, s| {
                    let mut reply = match e.lighting.with_preferences(
                        request,
                        &mut e.preferences,
                        s.mock,
                        s.control,
                    ) {
                        Ok(data) => envelope(s, "ok", data, None),
                        Err(error) => {
                            envelope(s, "failed", Value::Null, Some(("INVALID_LIGHTING", &error)))
                        }
                    };
                    reply["evidence"] = json!(match (desktop, discovery, s.mock) {
                        (true, _, true) | (_, true, true) => "host_model",
                        (_, true, false) => "host_applications",
                        (true, _, false) => "local_preferences",
                        _ => "local_preview",
                    });
                    reply
                })
                .await
            }
            "ak820_application" => self.application(parse!(application::Request)),
            "ak820_startup" => {
                let request = parse!(crate::app::ak820_preferences_api::startup::Request);
                if request.changes_settings() && !self.inner.control {
                    return self.error(
                        "authorization_denied",
                        "Changing startup preferences requires control access",
                    );
                }
                self.work(move |e, s| {
                    let mut reply = match e
                        .preferences
                        .startup(request, s.mock, s.control, &e.devices)
                    {
                        Ok(data) => envelope(s, "ok", data, None),
                        Err(error) => envelope(
                            s,
                            "failed",
                            Value::Null,
                            Some(("PREFERENCES_UNAVAILABLE", &error)),
                        ),
                    };
                    reply["evidence"] = json!(if s.mock {
                        "host_model"
                    } else {
                        "local_preferences"
                    });
                    reply
                })
                .await
            }
            "ak820_preferences" => {
                use crate::app::ak820_preferences_api::Request as Preference;
                let request = parse!(Preference);
                if !self.inner.control && request.requires_control() {
                    return self.error(
                        "authorization_denied",
                        "Reopen with control access to change preferences",
                    );
                }
                let stage = request.interactive_stage();
                let run = move |e: &mut Engine, s: &Shared| {
                    let evidence = match &request {
                        _ if s.mock => "host_model",
                        Preference::InputLanguage {} => "host_input_language",
                        Preference::UsbRule {} | Preference::InstallUsbRule { .. } => {
                            "host_usb_rule"
                        }
                        Preference::GnomeFocus {} | Preference::InstallGnomeFocus { .. } => {
                            "host_gnome_focus"
                        }
                        _ => "local_preferences",
                    };
                    let outcome = if stage.is_some() {
                        e.preferences.call_interactive(
                            request,
                            s.mock,
                            s.control,
                            &s.cancel,
                            &|| s.begin_preferences_commit(),
                        )
                    } else {
                        e.preferences.call(request, s.mock, s.control)
                    };
                    let mut reply = match outcome {
                        Ok(data) => envelope(s, "ok", data, None),
                        Err(error) if error == "Operation cancelled" => {
                            envelope(s, "cancelled", Value::Null, Some(("CANCELLED", &error)))
                        }
                        Err(error) => envelope(
                            s,
                            "failed",
                            Value::Null,
                            Some(("PREFERENCES_UNAVAILABLE", &error)),
                        ),
                    };
                    reply["evidence"] = json!(evidence);
                    reply
                };
                if let Some(stage) = stage {
                    self.start_operation(stage, std::time::Duration::from_secs(1800), run)
                } else {
                    self.work(run).await
                }
            }
            "ak820_annotations" => {
                let request = parse!(crate::app::ak820_annotations_api::Request);
                if !self.inner.expose_bindings || request.requires_control() && !self.inner.control
                {
                    return self.error("authorization_denied",
                        "Desktop annotations require --mcp-expose-bindings and changes require control access");
                }
                self.work(move |e, s| {
                    let mut reply =
                        match e
                            .annotations
                            .call(request, s.mock, s.control, s.expose_bindings)
                        {
                            Ok(data) => envelope(s, "ok", data, None),
                            Err(error) => envelope(
                                s,
                                "failed",
                                Value::Null,
                                Some(("INVALID_ANNOTATION", &error)),
                            ),
                        };
                    reply["evidence"] = json!(if s.mock {
                        "host_model"
                    } else {
                        "local_annotations"
                    });
                    reply
                })
                .await
            }
            "ak820_project" => {
                let request = parse!(crate::ak820_offline_project::mcp::Request);
                self.work(move |e, s| {
                    let mut reply = match e.project.call(request) {
                        Ok(data) => envelope(s, "ok", data, None),
                        Err(error) => {
                            envelope(s, "failed", Value::Null, Some(("INVALID_PROJECT", &error)))
                        }
                    };
                    reply["evidence"] = json!("local_project");
                    reply
                })
                .await
            }
            "ak820_devices" => {
                let p = parse!(dto::Devices);
                self.work(move |e, s| e.devices(s, p.refresh)).await
            }
            "ak820_session" => match parse!(dto::Session) {
                dto::Session::Open { device_id, load } => {
                    self.start_open(device_id, matches!(load, dto::DiagnosticLoad::Full))
                }
                dto::Session::Status { device_session_id } => {
                    self.cached_session(&device_session_id)
                }
                dto::Session::Close { device_session_id } => {
                    self.work(move |e, s| e.close(s, &device_session_id)).await
                }
            },
            "ak820_read" => {
                let p = parse!(dto::Read);
                self.work(move |e, s| e.with_device(s, |e, s| e.read(s, &p)))
                    .await
            }
            "ak820_tests" => match parse!(dto::Tests) {
                dto::Tests::List {} => {
                    let mut suites = vec![
                        json!({"suite_id":"protocol.smoke","version":1,"write_budget":0,"physical_requirements":[],"evidence":if self.inner.mock {"host_model"} else {"device_protocol"}}),
                    ];
                    if self.inner.mock {
                        suites.push(json!({"suite_id":"protocol.errors","version":1,"write_budget":0,"evidence":"host_model","synthetic":true,"physical_requirements":[]}));
                    }
                    self.result(json!({"suites":suites}))
                }
                dto::Tests::Run {
                    device_session_id,
                    suite_id,
                    seed,
                } => {
                    if matches!(suite_id, dto::Suite::Errors) {
                        if !self.inner.mock {
                            return self.error(
                                "UNSUPPORTED_FEATURE",
                                "Synthetic fault suite requires the development mock backend",
                            );
                        }
                        let data = super::mock::error_checks();
                        let failed = data["checks"].as_array().is_none_or(|checks| {
                            checks.iter().any(|check| check["status"] == "FAIL")
                        });
                        return envelope(
                            &self.inner,
                            if failed { "failed" } else { "ok" },
                            data,
                            if failed {
                                Some(("READBACK_MISMATCH", "Synthetic protocol assertion failed"))
                            } else {
                                None
                            },
                        );
                    }
                    let Some(device_session_id) = device_session_id else {
                        return self.error("INVALID_ARGUMENT", "protocol.smoke requires a session");
                    };
                    self.work(move |e,s| {
                    let status=e.with_device(s, |e,s| e.read(s, &dto::Read {device_session_id, section:dto::Section::Storage,include_values:false,layer:None,slot:None,offset:None}));
                    if status["error"].is_object() { return status; }
                    let report_id=format!("report-{}-{}",s.nonce,s.sequence.fetch_add(1,Ordering::Relaxed));
                    let data=json!({"suite_id":"protocol.smoke","seed":seed,"checks":[{"id":"diagnostic_status","status":"PASS"},{"id":"physical_behavior","status":"SKIP","reason":"No physical fixture"}],"setters_sent":0,"full_acceptance":false,"report_id":report_id});
                    let report=envelope(s,"ok",data,None);
                    let mut cache=s.cached.lock().unwrap();
                    if cache.reports.len()==32 {cache.reports.remove(0);}
                    cache.reports.push((report_id,report.clone())); report
                }).await
                }
            },
            "ak820_trace" => {
                let p = parse!(dto::Trace);
                match p {
                    dto::Trace::Start {
                        device_session_id,
                        mode: dto::TraceMode::Metadata,
                        max_bytes,
                        max_seconds,
                    } => {
                        if max_bytes == 0
                            || max_bytes > 8 * 1024 * 1024
                            || max_seconds == 0
                            || max_seconds > 60
                        {
                            return self.error(
                                "LIMIT_EXCEEDED",
                                "Trace limits are 1–8388608 bytes and 1–60 seconds",
                            );
                        }
                        let session = self.cached_session(&device_session_id);
                        if session["error"].is_object() {
                            return session;
                        }
                        let id = format!(
                            "trace-{}-{}",
                            self.inner.nonce,
                            self.inner.sequence.fetch_add(1, Ordering::Relaxed)
                        );
                        if self
                            .inner
                            .trace
                            .trace_start(id.clone(), max_bytes as usize, max_seconds)
                            .is_err()
                        {
                            return self.error("OPERATION_BUSY", "A trace is already recording");
                        }
                        {
                            let mut status = self.inner.trace.trace_status(&id, false).unwrap();
                            status["resource_uri"] = json!(format!("ak820://trace/{id}/page/0"));
                            status["synthetic"] = json!(self.inner.mock);
                            self.result(status)
                        }
                    }
                    dto::Trace::Stop { trace_id } => {
                        match self.inner.trace.trace_status(&trace_id, true) {
                            Some(v) => self.result(v),
                            None => self.error("INVALID_ARGUMENT", "Unknown trace ID"),
                        }
                    }
                    dto::Trace::Status { trace_id } => {
                        match self.inner.trace.trace_status(&trace_id, false) {
                            Some(v) => self.result(v),
                            None => self.error("INVALID_ARGUMENT", "Unknown trace ID"),
                        }
                    }
                }
            }
            "ak820_operation" => {
                let p = parse!(dto::Operation);
                let (id, cancel) = match p {
                    dto::Operation::Status { operation_id } => (operation_id, false),
                    dto::Operation::Cancel { operation_id } => (operation_id, true),
                };
                let cache = self.inner.cached.lock().unwrap();
                if let Some((_, op)) = cache.operations.iter().find(|(key, _)| key == &id) {
                    let mut snapshot = op.clone();
                    maintenance::operation(&self.inner, &mut snapshot, cancel);
                    self.result(snapshot)
                } else {
                    self.error("INVALID_ARGUMENT", "Unknown operation ID")
                }
            }
            _ => self.error(
                "authorization_denied",
                "This tool is unavailable in this session",
            ),
        }
    }
    fn cached_session(&self, id: &str) -> Value {
        let cache = self.inner.cached.lock().unwrap();
        match &cache.session {
            Some(v) if v["device_session_id"] == id => self.result(v.clone()),
            _ => self.error("SESSION_STALE", "Unknown or closed session"),
        }
    }
    async fn work(&self, f: impl FnOnce(&mut Engine, &Shared) -> Value + Send + 'static) -> Value {
        if self.inner.busy.swap(true, Ordering::AcqRel) {
            return self.error("OPERATION_BUSY", "One device operation is already running");
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        let job: Job = Box::new(move |e, s| {
            let result = f(e, s);
            s.cached.lock().unwrap().lease_held = e.hid.is_some();
            s.busy.store(false, Ordering::Release);
            let _ = tx.send(result);
        });
        // A completed operation can leave its cancellation flag set. Only
        // clear it under the submission lock, before shutdown can signal EOF.
        let submitted = self
            .inner
            .sender
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|sender| {
                self.inner.cancel.store(false, Ordering::Release);
                sender.try_send(job).is_ok()
            });
        if !submitted {
            self.inner.busy.store(false, Ordering::Release);
            return self.error("SESSION_STOPPED", "Worker stopped");
        }
        rx.await
            .unwrap_or_else(|_| self.error("SESSION_STOPPED", "Worker stopped"))
    }
    fn start_open(&self, id: String, full: bool) -> Value {
        self.start_operation(
            "identifying",
            std::time::Duration::from_secs(120),
            move |e, s| e.open(s, &id, full),
        )
    }
    fn start_operation(
        &self,
        stage: &'static str,
        timeout: std::time::Duration,
        task: impl FnOnce(&mut Engine, &Shared) -> Value + Send + 'static,
    ) -> Value {
        let sender = self.inner.sender.lock().unwrap();
        let Some(sender) = sender.as_ref() else {
            return self.error("SESSION_STOPPED", "Worker stopped");
        };
        if self.inner.busy.swap(true, Ordering::AcqRel) {
            return self.error("OPERATION_BUSY", "One device operation is already running");
        }
        let op = format!(
            "op-{}-{}",
            self.inner.nonce,
            self.inner.sequence.fetch_add(1, Ordering::Relaxed)
        );
        let op_worker = op.clone();
        let job: Job = Box::new(move |e, s| {
            let _scope = super::boundary::ReadScope::new(Arc::clone(&s.cancel), timeout);
            let result = task(e, s);
            let mut cache = s.cached.lock().unwrap();
            cache.playback = None;
            cache.lease_held = e.hid.is_some();
            let cancel_requested = s.cancel.load(Ordering::Acquire);
            if let Some((_, v)) = cache.operations.iter_mut().find(|(id, _)| id == &op_worker) {
                let state = match result["error"]["code"].as_str() {
                    Some("CANCELLED") => "cancelled",
                    _ if result["error"].is_object() => "failed",
                    _ => "completed",
                };
                *v = json!({
                    "operation_id": op_worker, "state": state, "stage": "terminal", "operation":stage,
                    "cancellable_now": false, "cancel_requested": cancel_requested,
                    "lease_held": e.hid.is_some(), "result": result,
                });
            }
            s.busy.store(false, Ordering::Release);
        });

        // A fast worker may already be reporting progress on the other side of
        // this lock. Publish only accepted work and never evict history on failure.
        let mut cache = self.inner.cached.lock().unwrap();
        self.inner.cancel.store(false, Ordering::Release);
        self.inner.progress.store(0, Ordering::Release);
        self.inner.hold.reset();
        if sender.try_send(job).is_err() {
            self.inner.busy.store(false, Ordering::Release);
            return self.error("SESSION_STOPPED", "Worker stopped");
        }
        if cache.operations.len() == 32 {
            cache.operations.remove(0);
        }
        let held = cache.lease_held;
        cache.operations.push((
            op.clone(),
            json!({
                "operation_id": op, "state": "running", "stage": stage,
                // USB approval belongs to the OS prompt. After admission the
                // client cannot revoke the installer or undo its changes.
                "cancellable_now": stage != "awaiting_usb_permission", "lease_held": held,
            }),
        ));
        drop(cache);
        envelope(&self.inner, "accepted", json!({"operation_id":op}), None)
    }
    pub fn resources(&self) -> Vec<(String, String)> {
        let mut out = vec![
            ("ak820://server".into(), "Server policy".into()),
            ("ak820://catalog".into(), "Current firmware catalog".into()),
            ("ak820://inputs".into(), "Registered inputs".into()),
        ];
        out.extend(
            self.inner
                .cached
                .lock()
                .unwrap()
                .reports
                .iter()
                .map(|(id, _)| (format!("ak820://report/{id}"), "Diagnostic report".into())),
        );
        out
    }
    pub fn resource(&self, uri: &str) -> Option<Value> {
        match uri {
            "ak820://server" => Some(
                json!({"api":"ak820-mcp-result-1","sdk":"rmcp-3.8.0","application":env!("CARGO_PKG_VERSION"),"backend":if self.inner.mock {"mock"}else{"hid"},"access":if self.inner.control {"control"}else{"read-only"},"limits":{"page_bytes":65536,"sessions":1,"operations":1},"trace_available":true,"expose_bindings":self.inner.expose_bindings,"physical_behavior_validated":false}),
            ),
            "ak820://inputs" => Some(json!({"inputs":[]})),
            _ => {
                if uri == "ak820://catalog" {
                    return Some(crate::ak820_current::catalog_resource());
                }
                if let Some(rest) = uri.strip_prefix("ak820://trace/") {
                    let (id, page) = rest.split_once("/page/")?;
                    return self.inner.trace.trace_page(id, page.parse().ok()?);
                }
                let cache = self.inner.cached.lock().unwrap();
                cache
                    .reports
                    .iter()
                    .find(|(id, _)| uri == format!("ak820://report/{id}"))
                    .map(|(_, v)| v.clone())
            }
        }
    }
}
fn envelope(s: &Shared, status: &str, data: Value, error: Option<(&str, &str)>) -> Value {
    json!({"format":"ak820-mcp-result-1","request_id":format!("req-{}",s.sequence.fetch_add(1,Ordering::Relaxed)),"status":status,"backend":if s.mock {"mock"}else{"hid"},"evidence":if s.mock {"host_model"}else{"device_protocol"},"image":data.get("image").cloned().unwrap_or(Value::Null),"device_session_id":data.get("device_session_id").cloned().unwrap_or(Value::Null),"session_generation":data.get("session_generation").cloned().unwrap_or(Value::Null),"data":data,"verification":{"setters_sent":0,"nvm_readback":"not_requested","physical_behavior_validated":false,"exclusions":["physical switch, encoder, LED and retention behavior"]},"error":error.map(|(code,message)|json!({"code":code,"message":message,"stage":"diagnostics","retryable":false,"recovery_required":false,"details":{}}))})
}
impl Engine {
    fn devices(&mut self, s: &Shared, refresh: bool) -> Value {
        if self.session.is_some() && refresh {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some((
                    "OPERATION_BUSY",
                    "Close the session before refreshing candidates",
                )),
            );
        }
        if s.mock {
            self.generation = self.generation.max(1);
            self.devices = vec![(
                "mock-1".into(),
                Device {
                    vendor_id: crate::ak820::VID,
                    product_id: crate::ak820::PID,
                    name: "Synthetic AK820".into(),
                    manufacturer: "Synthetic".into(),
                    serial_number: String::new(),
                    bus_type: "Usb".into(),
                    path: "mock-1".into(),
                    instance_token: String::new(),
                    firmware: crate::firmware::FirmwareProtocol::Vial,
                },
            )];
            return envelope(
                s,
                "ok",
                json!({"devices":[{"device_id":"mock-1","label":"Synthetic AK820 diagnostic fixture","vid":crate::ak820::VID,"pid":crate::ak820::PID,"usage_page":crate::ak820::RAW_HID_USAGE_PAGE,"usage":crate::ak820::RAW_HID_USAGE,"identity_status":"synthetic_unverified","connection_state":"fixture"}],"enumeration_generation":self.generation,"overflow":false}),
                None,
            );
        }
        if self.generation == 0 || refresh {
            let scanned = if let Some(desktop) = &self.desktop {
                desktop
                    .owner
                    .selected()
                    .map(|device| device.into_iter().collect::<Vec<_>>())
            } else {
                #[cfg(test)]
                if let Some(io) = &self.test_io {
                    Ok(io.candidates.clone())
                } else {
                    DeviceManager::scan_usb_devices().map_err(|_| ())
                }
                #[cfg(not(test))]
                DeviceManager::scan_usb_devices().map_err(|_| ())
            };
            let devices = match scanned {
                Ok(v) => v,
                Err(_) => {
                    return envelope(
                        s,
                        "failed",
                        Value::Null,
                        Some((
                            "ACCESS_DENIED",
                            "USB discovery failed; inspect local HID permissions",
                        )),
                    )
                }
            };
            self.generation += 1;
            self.devices = devices
                .into_iter()
                .filter(|d| d.is_ak820())
                .take(33)
                .enumerate()
                .map(|(n, d)| (format!("dev-{}-{}-{}", s.nonce, self.generation, n + 1), d))
                .collect();
        }
        envelope(
            s,
            "ok",
            json!({"devices":self.devices.iter().take(32).map(|(id,_)|json!({"device_id":id,"label":"AK820 Raw HID candidate","vid":crate::ak820::VID,"pid":crate::ak820::PID,"usage_page":crate::ak820::RAW_HID_USAGE_PAGE,"usage":crate::ak820::RAW_HID_USAGE,"connection_state":"candidate","identity_status":"unverified"})).collect::<Vec<_>>(),"enumeration_generation":self.generation,"overflow":self.devices.len()>32}),
            None,
        )
    }
    fn open(&mut self, s: &Shared, id: &str, full: bool) -> Value {
        if self.session.is_some() {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some((
                    "DEVICE_BUSY",
                    "Close the existing session before opening another",
                )),
            );
        }
        if s.cancel.load(Ordering::Acquire) {
            return envelope(
                s,
                "cancelled",
                Value::Null,
                Some(("CANCELLED", "Open cancelled before device access")),
            );
        }
        if s.mock {
            if id != "mock-1" || self.generation == 0 {
                return envelope(
                    s,
                    "failed",
                    Value::Null,
                    Some((
                        "DEVICE_NOT_FOUND",
                        "Enumerate and select a current candidate",
                    )),
                );
            }
            if full {
                self.snapshot = match crate::app::ak820_snapshot::synthetic(s.expose_bindings) {
                    Ok(snapshot) => Some(snapshot),
                    Err(_) => {
                        return envelope(
                            s,
                            "failed",
                            Value::Null,
                            Some(("INVALID_FIXTURE", "Invalid synthetic project")),
                        )
                    }
                };
            }
            self.image = json!({"status":"synthetic","profile":"main","release":crate::ak820_current::RELEASE,"modules":crate::ak820_current::MODULES,"provenance":"simulated fixture; no packed image bytes verified"});
        } else {
            let Some((_, device)) = self.devices.iter().take(32).find(|(key, _)| key == id) else {
                return envelope(
                    s,
                    "failed",
                    Value::Null,
                    Some((
                        "DEVICE_NOT_FOUND",
                        "Enumerate and select a current candidate",
                    )),
                );
            };
            if self.desktop.is_some() {
                return self.open_desktop(s, device.clone(), full);
            }
            #[cfg(test)]
            let opened = if let Some(io) = &mut self.test_io {
                (io.open)(device).map(|(hid, owner)| (hid, Some(owner)))
            } else {
                HidDevice::open_fresh_for(device).map(|hid| (hid, None))
            };
            #[cfg(not(test))]
            let opened = HidDevice::open_fresh_for(device);
            #[cfg(test)]
            let (hid, owner) = match opened { Ok(v) => v, Err(_) => return envelope(s,"failed",Value::Null,Some(("DEVICE_BUSY","Cannot open the keyboard. Check USB permissions and refresh ak820_devices after the editor finishes connecting."))) };
            #[cfg(not(test))]
            let hid = match opened { Ok(v) => v, Err(_) => return envelope(s,"failed",Value::Null,Some(("DEVICE_BUSY","Cannot open the keyboard. Check USB permissions and refresh ak820_devices after the editor finishes connecting."))) };
            {
                let mut cache = s.cached.lock().unwrap();
                for (_, operation) in &mut cache.operations {
                    if operation["state"] == "running" {
                        operation["lease_held"] = json!(true);
                        operation["stage"] = json!("reading_code");
                    }
                }
            }
            let (image, status) = match hid.ak820_diagnostic_bootstrap(&s.cancel) {
                Ok(v) => v,
                Err(error) => {
                    return envelope(
                        s,
                        "failed",
                        Value::Null,
                        Some((
                            if s.cancel.load(Ordering::Acquire) {
                                "CANCELLED"
                            } else {
                                classify(&error)
                            },
                            "Safe diagnostic bootstrap stopped; no speculative follow-up was sent",
                        )),
                    );
                }
            };
            self.image = image_json(&image);
            self.stopped = status.ensure_ready().is_err();
            let full_read = full && !self.stopped && image.supports_editor();
            let interrupted = if full_read {
                match hid.ak820_probe_interrupted_macros() {
                    Ok(value) => value,
                    Err(_) => {
                        return envelope(
                            s,
                            "failed",
                            Value::Null,
                            Some((
                                "READBACK_MISMATCH",
                                "Macro status check failed before loading settings",
                            )),
                        )
                    }
                }
            } else {
                false
            };
            let hid = if full_read && !interrupted {
                if let Some((_, operation)) = s.cached.lock().unwrap().operations.last_mut() {
                    operation["stage"] = json!("reading_settings");
                }
                match crate::app::ak820_snapshot::load(device, hid, s.expose_bindings, || {
                    super::boundary::check().map_err(|_| "Read stopped".to_owned())
                }) {
                    Ok((owner, snapshot)) => {
                        self.snapshot = Some(snapshot);
                        owner
                    }
                    Err(_) => {
                        let cancel = s.cancel.load(Ordering::Acquire);
                        let code = if cancel {
                            "CANCELLED"
                        } else if super::boundary::check().is_err() {
                            "TIMED_OUT"
                        } else {
                            "READBACK_MISMATCH"
                        };
                        return envelope(
                            s,
                            if cancel { "cancelled" } else { "failed" },
                            Value::Null,
                            Some((
                                code,
                                "Full read stopped without publishing partial settings",
                            )),
                        );
                    }
                }
            } else {
                hid
            };
            self.keyboard.device = Some(device.clone());
            self.hid = Some(hid);
            #[cfg(test)]
            {
                self.test_owner = owner;
            }
            self.generation += 1;
            let session = format!(
                "session-{}-{}",
                s.nonce,
                s.sequence.fetch_add(1, Ordering::Relaxed)
            );
            self.session = Some(session.clone());
            let data = json!({"device_session_id":session,"session_generation":self.generation,"state":if self.stopped{"stopped"}else if !image.supports_editor() {"update_only"}else if interrupted {"interrupted_macros"}else if full {"ready"}else{"diagnostic"},"image":self.image,"storage":status,"settings_ready":self.snapshot.is_some(),"allowed_operations":self.read_sections()});
            s.cached.lock().unwrap().session = Some(data.clone());
            return envelope(
                s,
                if self.stopped { "failed" } else { "ok" },
                data,
                if self.stopped {
                    Some((
                        "STORAGE_FAULT",
                        "Storage is busy or faulted; session stopped",
                    ))
                } else {
                    None
                },
            );
        }
        self.generation += 1;
        let session = format!(
            "session-{}-{}",
            s.nonce,
            s.sequence.fetch_add(1, Ordering::Relaxed)
        );
        self.session = Some(session.clone());
        let data = json!({"device_session_id":session,"session_generation":self.generation,"state":if full {"ready"}else{"diagnostic"},"image":self.image,"synthetic":true,"settings_ready":self.snapshot.is_some(),"allowed_operations":self.read_sections()});
        s.cached.lock().unwrap().session = Some(data.clone());
        envelope(s, "ok", data, None)
    }
    fn close(&mut self, s: &Shared, id: &str) -> Value {
        if self.session.as_deref() != Some(id) {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some(("SESSION_STALE", "Unknown or closed session")),
            );
        }
        if let Some(desktop) = &mut self.desktop {
            desktop.generation = None;
        }
        self.keyboard = Default::default();
        self.hid.take();
        #[cfg(test)]
        self.test_owner.take();
        self.snapshot.take();
        self.update.take();
        self.session.take();
        self.stopped = false;
        self.image = Value::Null;
        let mut cache = s.cached.lock().unwrap();
        cache.session = None;
        for (_, op) in &mut cache.operations {
            op["lease_held"] = json!(false);
        }
        drop(cache);
        envelope(s, "ok", json!({"state":"closed"}), None)
    }
    fn read_sections(&self) -> Vec<&'static str> {
        if self.stopped {
            return vec![];
        }
        let mut sections = vec!["identity", "capabilities", "storage", "connection"];
        if self.snapshot.is_some() {
            sections.extend([
                "layout",
                "settings",
                "rgb",
                "combos",
                "tap_dance",
                "key_overrides",
                "alt_repeat",
                "macros",
            ]);
        }
        sections
    }
    fn read(&mut self, s: &Shared, request: &dto::Read) -> Value {
        let id = request.device_session_id.as_str();
        let section = request.section;
        if request.include_values && !s.expose_bindings {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some((
                    "authorization_denied",
                    "Reading private bindings requires --mcp-expose-bindings",
                )),
            );
        }
        let no_selector =
            request.slot.is_none() && request.offset.is_none() && request.layer.is_none();
        let valid = match (section, request.include_values) {
            (_, false) => no_selector,
            (dto::Section::Layout, true) => {
                request.layer.is_some_and(|i| i < 6)
                    && request.slot.is_none()
                    && request.offset.is_none()
            }
            (dto::Section::Macros, true) => {
                request.slot.is_some_and(|i| i < 16) && request.layer.is_none()
            }
            (
                dto::Section::AltRepeat
                | dto::Section::KeyOverrides
                | dto::Section::Combos
                | dto::Section::TapDance,
                true,
            ) => no_selector,
            _ => false,
        };
        if !valid {
            return envelope(s,"failed",Value::Null,Some(("INVALID_ARGUMENT",
                "Select one layer or macro slot for private reads. Only macros accept an offset.")));
        }
        if self.session.as_deref() != Some(id) {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some(("SESSION_STALE", "Unknown or closed session")),
            );
        }
        if self.stopped {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some((
                    "SESSION_STOPPED",
                    "Session is stopped; inspect cached status or explicitly close",
                )),
            );
        }
        let data = match section {
            dto::Section::Identity => self.image.clone(),
            dto::Section::Capabilities => self.capabilities(s),
            dto::Section::Layout
            | dto::Section::Settings
            | dto::Section::Rgb
            | dto::Section::Combos
            | dto::Section::TapDance
            | dto::Section::KeyOverrides
            | dto::Section::AltRepeat
            | dto::Section::Macros => {
                let name = match section {
                    dto::Section::Layout => "layout",
                    dto::Section::Settings => "settings",
                    dto::Section::Rgb => "rgb",
                    dto::Section::Combos => "combos",
                    dto::Section::TapDance => "tap_dance",
                    dto::Section::KeyOverrides => "key_overrides",
                    dto::Section::AltRepeat => "alt_repeat",
                    dto::Section::Macros => "macros",
                    _ => unreachable!(),
                };
                if self.desktop.is_some() && self.snapshot.is_some() {
                    if self.keyboard.observed.is_none() {
                        self.keyboard.observed = self.snapshot.take().map(|v| v.comparison_only());
                    }
                    if self.refresh_settings(s).is_err() {
                        self.stop_session(s);
                        return envelope(
                            s,
                            "failed",
                            Value::Null,
                            Some(("READBACK_MISMATCH", "Shared read failed")),
                        );
                    }
                }
                let Some(snapshot) = self.snapshot.as_ref() else {
                    return envelope(
                        s,
                        "failed",
                        Value::Null,
                        Some(("FULL_READ_REQUIRED", "Open a session with load=full first")),
                    );
                };
                let value = snapshot.section(name).expect("known snapshot section");
                let response = match (section, request.include_values) {
                    (dto::Section::Macros, true) => {
                        let Some(page) =
                            snapshot.macro_page(request.slot.unwrap(), request.offset.unwrap_or(0))
                        else {
                            return envelope(
                                s,
                                "failed",
                                Value::Null,
                                Some((
                                    "INVALID_ARGUMENT",
                                    "Invalid macro offset or unsupported actions in this slot",
                                )),
                            );
                        };
                        page
                    }
                    (dto::Section::Layout, true) => {
                        let Some(layer) = value["layers"].get(request.layer.unwrap()) else {
                            return envelope(
                                s,
                                "failed",
                                Value::Null,
                                Some(("INVALID_ARGUMENT", "Invalid layer")),
                            );
                        };
                        layer.clone()
                    }
                    (dto::Section::Layout, false) => {
                        let layers = &value["layers"];
                        json!({"redacted":true,"layers":layers.as_array().map(Vec::len),
                            "keys_per_layer":layers[0]["keys"].as_array().map(Vec::len),
                            "encoder_directions":layers[0]["encoders"].as_array().map(Vec::len)})
                    }
                    (
                        dto::Section::Combos
                        | dto::Section::TapDance
                        | dto::Section::KeyOverrides
                        | dto::Section::AltRepeat,
                        false,
                    ) => {
                        json!({"redacted":true,"count":value["entries"].as_array().map(Vec::len)})
                    }
                    _ => value,
                };
                if let Some(view) = self.keyboard.observed.as_mut() {
                    view.acknowledge(snapshot, name, request.layer);
                }
                response
            }
            dto::Section::Storage | dto::Section::Connection => {
                if s.mock {
                    s.trace.trace_synthetic_status();
                    let status = super::mock::status().expect("fixed synthetic status script");
                    json!({"synthetic":true,"protocol":"FD01-v1 host fixture","status":status})
                } else {
                    let status = match self.hid.as_ref().unwrap().ak820_diagnostic_status() {
                        Ok(v) => v,
                        Err(error) => {
                            self.stopped = true;
                            if let Some(v) = s.cached.lock().unwrap().session.as_mut() {
                                v["state"] = json!("stopped");
                            }
                            return envelope(
                                s,
                                "failed",
                                Value::Null,
                                Some((
                                    classify(&error),
                                    "Diagnostic status read failed; session stopped",
                                )),
                            );
                        }
                    };
                    if status.ensure_ready().is_err() {
                        self.stopped = true;
                        let mut cache = s.cached.lock().unwrap();
                        if let Some(v) = cache.session.as_mut() {
                            v["state"] = json!("stopped");
                            v["storage"] = serde_json::to_value(&status).unwrap();
                        }
                        return envelope(
                            s,
                            "failed",
                            json!({"storage":status}),
                            Some((
                                "STORAGE_FAULT",
                                "Storage is busy or faulted; session stopped",
                            )),
                        );
                    }
                    serde_json::to_value(status).expect("typed status")
                }
            }
        };
        let mut result = envelope(
            s,
            "ok",
            json!({"device_session_id":id,"session_generation":self.generation,"observation_unix_ms":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(),"value":data}),
            None,
        );
        result["image"] = self.image.clone();
        result["device_session_id"] = json!(id);
        result["session_generation"] = json!(self.generation);
        result
    }
}
fn image_json(source: &crate::ak820_update::Source) -> Value {
    json!({"status":"verified","release":source.tag,
        "profile":source.supports_editor().then_some("main"),
        "modules":source.supports_editor().then_some(crate::ak820_current::MODULES),
        "packed_code_sha256":source.code,"update_only":!source.supports_editor(),
        "provenance":"FD00 and complete packed CODE matched the published identity"})
}

// Only classify local errors. Their potentially private text never leaves the process.
fn classify(error: &anyhow::Error) -> &'static str {
    let message = format!("{error:#}").to_ascii_lowercase();
    if crate::hid::is_transport_disconnect_error(error) {
        "DISCONNECTED"
    } else if message.contains("timeout")
        || message.contains("timed out")
        || message.contains("deadline")
    {
        "TIMEOUT"
    } else if message.contains("malformed")
        || message.contains("reply")
        || message.contains("format")
    {
        "MALFORMED_REPLY"
    } else if message.contains("differs") {
        "IMAGE_MISMATCH"
    } else {
        "UNKNOWN_IMAGE"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct FixtureOwner(Arc<AtomicBool>);
    impl Drop for FixtureOwner {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    fn fixture_shared() -> Arc<Shared> {
        Arc::new(Shared {
            expose_bindings: false,
            control: false,
            mock: false,
            trace: Default::default(),
            nonce: "fixture".into(),
            sequence: AtomicU64::new(1),
            busy: AtomicBool::new(false),
            progress: AtomicU32::new(0),
            hold: Default::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            cached: Mutex::new(Cache::default()),
            sender: Mutex::new(None),
            worker: Mutex::new(None),
        })
    }
    #[test]
    fn backup_cancel_and_publication_are_mutually_exclusive() {
        for cancel_first in [true, false] {
            let backend = Backend::with_access(true, true, false);
            let shared = &backend.inner;
            let op = json!({"stage":"backing_up","state":"running","cancellable_now":true});
            assert!(maintenance::begin_backup_publication(shared).is_err());
            shared
                .cached
                .lock()
                .unwrap()
                .operations
                .push(("test".into(), op));
            let cancel = || {
                let mut cache = shared.cached.lock().unwrap();
                let (_, status) = cache.operations.last_mut().unwrap();
                maintenance::operation(shared, status, true);
                status.clone()
            };
            if cancel_first {
                let op = cancel();
                assert_eq!(op["cancel_requested"], true);
                assert_eq!(
                    maintenance::begin_backup_publication(shared).unwrap_err().0,
                    "CANCELLED"
                );
            } else {
                maintenance::begin_backup_publication(shared).unwrap();
                let op = cancel();
                assert_eq!(op["cancellable_now"], false);
                assert_ne!(op["cancel_requested"], true);
                assert!(!shared.cancel.load(Ordering::Acquire));
                assert!(maintenance::begin_backup_publication(shared).is_err());
            }
            backend.shutdown();
        }
    }

    #[test]
    fn settings_cancellation_and_file_commit_are_mutually_exclusive() {
        for stage in [
            "choosing_backup_folder",
            "importing_preferences",
            "exporting_preferences",
        ] {
            for cancel_first in [true, false] {
                let backend = Backend::with_access(true, true, false);
                let shared = &backend.inner;
                shared.cached.lock().unwrap().operations.push((
                    "test".into(),
                    json!({"stage":stage,"state":"running","cancellable_now":true}),
                ));
                let cancel = || {
                    let cache = shared.cached.lock().unwrap();
                    let mut status = cache.operations.last().unwrap().1.clone();
                    maintenance::operation(shared, &mut status, true);
                    status
                };
                if cancel_first {
                    assert_eq!(cancel()["cancel_requested"], true);
                    assert_eq!(
                        shared.begin_preferences_commit().unwrap_err(),
                        "Operation cancelled"
                    );
                } else {
                    shared.begin_preferences_commit().unwrap();
                    let refused = cancel();
                    assert_eq!(refused["cancellable_now"], false);
                    assert_ne!(refused["cancel_requested"], true);
                    assert!(!shared.cancel.load(Ordering::Acquire));
                }
                backend.shutdown();
            }
        }
    }

    #[test]
    fn usb_permission_must_be_declined_in_the_os_prompt() {
        let backend = Backend::with_access(true, true, false);
        let (release, wait) = std::sync::mpsc::channel();
        let accepted = backend.start_operation(
            "awaiting_usb_permission",
            std::time::Duration::from_secs(10),
            move |_, s| {
                let _ = wait.recv_timeout(std::time::Duration::from_secs(5));
                envelope(s, "ok", json!({}), None)
            },
        );
        assert_eq!(accepted["status"], "accepted");
        let mut status = backend
            .inner
            .cached
            .lock()
            .unwrap()
            .operations
            .last()
            .unwrap()
            .1
            .clone();
        assert_eq!(status["cancellable_now"], false);
        maintenance::operation(&backend.inner, &mut status, true);
        assert!(!backend.inner.cancel.load(Ordering::Acquire));
        release.send(()).unwrap();
        backend.shutdown();
    }

    #[test]
    fn update_progress_reports_hold_samples_and_drops_them_on_cancel() {
        let s = fixture_shared();
        let mut op = json!({"stage":"updating","state":"running","cancellable_now":true});
        s.progress.store(10, Ordering::Release);
        maintenance::operation(&s, &mut op, false);
        assert!(op["progress"]["hold"]["remaining_ms"].is_null());
        let mut sample = [0; 32];
        for ticks in [30u8, 17, 30] {
            sample[..3].copy_from_slice(&[0, 1, ticks]);
            s.hold.record(&sample).unwrap();
            maintenance::operation(&s, &mut op, false);
            assert_eq!(
                op["progress"]["hold"]["remaining_ms"],
                u16::from(ticks) * 100
            );
            assert_eq!(op["cancellable_now"], true);
            assert!(!s.cancel.load(Ordering::Acquire));
        }
        maintenance::operation(&s, &mut op, true);
        assert!(s.cancel.load(Ordering::Acquire));
        assert_eq!(op["cancellable_now"], false);
        assert_eq!(op["progress"]["phase"], "cancelling");
        assert!(op["progress"].get("hold").is_none());
    }
    #[test]
    fn only_a_matching_idle_standalone_session_can_yield_to_the_editor() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let backend = Backend::with_access(false, true, false);
            let device = fixture_device(crate::ak820::VID, crate::ak820::PID);
            let other = device.clone();
            let (hid, recorder) =
                HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
            recorder.bind_device(device.clone());
            backend
                .work(move |e, s| {
                    e.session = Some("old".into());
                    e.hid = Some(hid);
                    e.keyboard.device = Some(other);
                    s.cached.lock().unwrap().session = Some(json!({"device_session_id":"old"}));
                    Value::Null
                })
                .await;
            let mut wrong = device.clone();
            wrong.instance_token.push('2');
            assert!(!backend.yield_idle(wrong, "old".into()).await);
            assert!(!backend.yield_idle(device.clone(), "stale".into()).await);
            backend.inner.busy.store(true, Ordering::Release);
            assert!(!backend.yield_idle(device.clone(), "old".into()).await);
            backend.inner.busy.store(false, Ordering::Release);
            assert!(!backend.can_attach());
            assert!(backend.yield_idle(device, "old".into()).await);
            assert!(backend.can_attach());
            assert_eq!(
                backend.cached_session("old")["error"]["code"],
                "SESSION_STALE"
            );
            assert!(recorder.requests().is_empty());
            backend.shutdown();
        });
    }

    fn fixture_device(vid: u16, pid: u16) -> Device {
        Device {
            name: "fixture".into(),
            vendor_id: vid,
            product_id: pid,
            manufacturer: String::new(),
            serial_number: String::new(),
            bus_type: "USB".into(),
            path: "fixture".into(),
            instance_token: "fixture".into(),
            firmware: crate::firmware::FirmwareProtocol::Vial,
        }
    }
    fn fixture_engine(io: TestIo) -> Engine {
        Engine {
            desktop: None,
            application: Default::default(),
            keyboard: Default::default(),
            preferences: Default::default(),
            annotations: Default::default(),
            keycodes: Default::default(),
            snapshot: None,
            update: None,
            lighting: Default::default(),
            project: Default::default(),
            devices: vec![],
            generation: 0,
            hid: None,
            session: None,
            image: Value::Null,
            stopped: false,
            test_io: Some(io),
            test_owner: None,
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
    fn private_current_mcp_interrupted_macros() {
        use super::super::boundary;
        use std::os::unix::fs::PermissionsExt;
        let config = crate::app::test_config_base_dir().join(crate::APP_ID);
        std::fs::create_dir_all(&config).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(
            config.join("app_settings.json"),
            serde_json::to_vec(&json!({"ak820_backup_folder":root})).unwrap(),
        )
        .unwrap();
        let mut s = fixture_shared();
        let (hid, log) = crate::hid::hid_ak820::factory_tests::interrupted_keyboard();
        let device = fixture_device(crate::ak820::VID, crate::ak820::PID);
        log.bind_device(device.clone());
        let mut hid = Some(hid);
        let mut e = fixture_engine(TestIo {
            candidates: vec![device],
            open: Box::new(move |_| Ok((hid.take().unwrap(), Box::new(())))),
        });
        let l = e.devices(&s, true);
        let result = e.open(
            &s,
            l["data"]["devices"][0]["device_id"].as_str().unwrap(),
            true,
        );
        let session = &result["data"];
        assert_eq!(
            session["state"], "interrupted_macros",
            "{}",
            result["error"]["code"]
        );
        assert_eq!(session["settings_ready"], false);
        assert!(e.snapshot.is_none());
        let reset = |action: &str| {
            let r: maintenance::Request<maintenance::Reset> =
                serde_json::from_value(json!({"device_session_id":session["device_session_id"],
                   "session_generation":session["session_generation"],"action":action}))
                .unwrap();
            r.into()
        };
        let clear = "clear_interrupted_macros";
        assert_eq!(
            e.maintenance(&s, reset("check"))["data"]["repair"]["available"],
            false
        );
        assert_eq!(
            e.maintenance(&s, reset(clear))["error"]["code"],
            "authorization_denied"
        );
        Arc::get_mut(&mut s).unwrap().control = true;
        assert_eq!(
            e.maintenance(&s, reset("check"))["data"]["repair"]["available"],
            true
        );
        assert_eq!(
            e.maintenance(&s, reset("start"))["error"]["code"],
            "INTERRUPTED_MACROS"
        );
        let stale: maintenance::Request<maintenance::Reset> = serde_json::from_value(
            json!({"device_session_id":session["device_session_id"],"session_generation":0,"action":clear})
        ).unwrap();
        assert_eq!(
            e.maintenance(&s, stale.into())["error"]["code"],
            "SESSION_STALE"
        );
        assert!(!log
            .requests()
            .iter()
            .any(|p| p[0] == 16 || p[..2] == [0xfe, 6]));
        let _scope = boundary::ReadScope::new(s.cancel.clone(), std::time::Duration::from_secs(30));
        let _activity = boundary::ControlTrace::new(crate::hid::ReadOnlyHidSession::default());
        let result = e.maintenance(&s, reset(clear));
        assert_eq!(result["status"], "ok", "{}", result["error"]["code"]);
        assert_eq!(result["data"]["memory_copy"], true);
        assert_eq!(result["data"]["factory_reset"], false);
        assert_eq!(result["verification"]["nvm_readback"], "verified");
        assert!(!result.to_string().contains(root.to_str().unwrap()));
        assert!(e.snapshot.is_some() && e.hid.as_ref().unwrap().ak820_editing_ready());
        assert_eq!(
            s.cached.lock().unwrap().session.as_ref().unwrap()["state"],
            "ready"
        );
        assert_eq!(
            e.maintenance(&s, reset(clear))["error"]["code"],
            "NO_INTERRUPTED_MACROS"
        );
        let packets = log.requests();
        assert_eq!(packets.iter().filter(|p| p[0] == 16).count(), 1);
        assert_eq!(packets.iter().filter(|p| p[0] == 6).count(), 0);
        let scan = crate::ak820_backup_files::scan_backup_history(&root).unwrap();
        assert_eq!(scan.entries.len(), 1);
        let entry = &scan.entries[0];
        assert!(entry.interrupted_macros && entry.settings_id.is_none());
        assert!(crate::ak820_backup_files::read_backup_auto(&entry.path, None).is_err());
        let bytes = std::fs::read(entry.path.join("before-full-rom.bin")).unwrap();
        assert_eq!(bytes.len(), 65536);
        assert_eq!(bytes[0xdef0], 1);
        assert!(bytes[0xdf00..0xdf1c] == [b'y'; 28]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
    fn private_current_mcp_maintenance_cycle() {
        use super::super::boundary;
        use std::os::unix::fs::PermissionsExt;
        // The private runner launches this single case in an isolated process.
        let config = crate::app::test_config_base_dir().join(crate::APP_ID);
        std::fs::create_dir_all(&config).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(
            config.join("app_settings.json"),
            serde_json::to_vec(&json!({"ak820_backup_folder":root})).unwrap(),
        )
        .unwrap();
        let mut s = fixture_shared();
        let device = fixture_device(crate::ak820::VID, crate::ak820::PID);
        let mut e = fixture_engine(TestIo {
            candidates: vec![],
            open: Box::new(|_| panic!("unexpected open")),
        });
        let (hid, log) = crate::hid::hid_ak820::factory_tests::modeled_keyboard();
        log.bind_device(device.clone());
        let (source, _) = hid.ak820_diagnostic_bootstrap(&s.cancel).unwrap();
        assert_eq!(source, crate::ak820_update::Source::current());
        e.hid = Some(hid);
        e.keyboard.device = Some(device);
        e.session = Some("session".into());
        e.generation = 12;
        e.image = image_json(&source);
        if e.refresh_settings(&s).is_err() {
            let packets = log.requests();
            let last = packets.last().unwrap();
            panic!(
                "initial full settings load stopped after {} packets at {:02x} {:02x}",
                packets.len(),
                last[0],
                last[1]
            );
        }
        let check_settings = |e: &Engine, expected: &crate::ak820_storage::KeyboardSettings| {
            let settings = e.snapshot.as_ref().unwrap().section("settings").unwrap();
            let rows = settings["qsid"].as_array().unwrap();
            assert_eq!(rows.len(), 30);
            for &key in crate::ak820_storage::SETTING_IDS {
                let namespace = crate::ak820_storage::namespace(key);
                let (_, id) = crate::ak820_storage::selector(key).unwrap();
                let row = rows
                    .iter()
                    .find(|r| r["namespace"] == namespace && r["id"] == id)
                    .unwrap();
                assert_eq!(row["value"], expected.get(key).unwrap(), "field {key}");
            }
        };
        let personal = crate::hid::hid_ak820::factory_tests::personal_settings();
        let factory = crate::ak820_storage::KeyboardSettings::factory().unwrap();
        check_settings(&e, &personal);
        let request = |action: &str| json!({"device_session_id":"session","session_generation":12,"action":action});
        let reset = |action: &str| {
            let r: maintenance::Request<maintenance::Reset> =
                serde_json::from_value(request(action)).unwrap();
            r.into()
        };
        let backup = |action: &str| {
            let r: maintenance::BackupRequest = serde_json::from_value(request(action)).unwrap();
            r.into()
        };
        assert_eq!(
            e.maintenance(&s, reset("check"))["data"]["reason"],
            "control_required"
        );
        assert_eq!(
            e.maintenance(&s, reset("start"))["error"]["code"],
            "authorization_denied"
        );
        assert!(std::fs::read_dir(&root).unwrap().next().is_none());
        Arc::get_mut(&mut s).unwrap().control = true;
        let check = e.maintenance(&s, reset("check"));
        assert_eq!(check["data"]["available"], true);
        assert_eq!(check["data"]["changes_firmware"], false);
        assert_eq!(check["data"]["physical_confirmation"]["seconds"], 3);
        let run = |e: &mut Engine, action| {
            let _scope =
                boundary::ReadScope::new(s.cancel.clone(), std::time::Duration::from_secs(30));
            let _activity = boundary::ControlTrace::new(crate::hid::ReadOnlyHidSession::default());
            let response = e.maintenance(&s, action);
            assert_eq!(response["status"], "ok", "{}", response["error"]["code"]);
            assert!(!response.to_string().contains(root.to_str().unwrap()));
            assert!(!e.stopped && e.snapshot.is_some() && e.hid.is_some());
            response
        };
        s.cached.lock().unwrap().operations.push((
            "capture".into(),
            json!({"stage":"backing_up","state":"running","cancellable_now":true}),
        ));
        let created = run(&mut e, backup("create"));
        let (_, status) = s.cached.lock().unwrap().operations.pop().unwrap();
        assert_eq!(status["cancellable_now"], false);
        let id = &created["data"]["backup_id"];
        assert_eq!(id.as_str().unwrap().len(), 64);
        assert_eq!(created["verification"]["nvm_readback"], "verified");
        assert_eq!(created["verification"]["setters_sent"], 0);
        let copy = crate::ak820_backup_files::publish_install_snapshot(
            &root.join("ak820-install-before-test"),
            &[0x55; 65536],
            None,
        )
        .unwrap();
        let saved = run(&mut e, backup("list"));
        assert_eq!(saved["data"]["backups"][0]["backup_id"], *id);
        assert_eq!(saved["data"]["backups"].as_array().unwrap().len(), 1);
        assert!(saved["data"]["update_copies"][0]["created_utc"].is_string());
        assert_eq!(
            saved["data"]["update_copies"][0].as_object().unwrap().len(),
            1
        );
        for private in [copy.manifest_sha256, copy.rom_sha256] {
            assert!(!saved.to_string().contains(&private));
        }
        let compare = || {
            let mut action = request("compare");
            action["backup_id"] = id.clone();
            let r: maintenance::Restore = serde_json::from_value(action).unwrap();
            r.into()
        };
        let matching = run(&mut e, compare());
        assert_eq!(matching["data"]["different"], false);
        assert_eq!(matching["data"]["sections"], json!([]));
        assert_eq!(matching["verification"]["setters_sent"], 0);
        let changed = run(&mut e, reset("start"));
        assert_eq!(changed["data"]["factory_reset"], true);
        assert_eq!(changed["verification"]["nvm_readback"], "verified");
        check_settings(&e, &factory);
        assert_eq!(
            changed["data"]["safety_backup_id"].as_str().unwrap().len(),
            64
        );
        let sent = log.requests().len();
        let reapplied = run(&mut e, reset("start"));
        assert_eq!(reapplied["data"]["factory_reset"], true);
        assert_eq!(reapplied["verification"]["nvm_readback"], "verified");
        check_settings(&e, &factory);
        let packets = log.requests();
        assert_eq!(packets[sent..].iter().filter(|p| p[0] == 6).count(), 1);
        assert_eq!(
            packets[sent..]
                .iter()
                .filter(|p| p[..2] == [0xfe, 6])
                .count(),
            1
        );
        assert!(!packets[sent..].iter().any(|p| p[0] == 16));
        let before_compare = log.requests().len();
        let delta = run(&mut e, compare());
        assert_eq!(delta["data"]["different"], true);
        let sections = delta["data"]["sections"].as_array().unwrap();
        for section in ["keys", "encoder", "macros", "lighting", "settings"] {
            assert!(
                sections.contains(&json!(section)),
                "missing section {section}"
            );
        }
        assert_eq!(sections.iter().filter(|s| **s == "macros").count(), 1);
        assert_eq!(delta["verification"]["setters_sent"], 0);
        assert!(log.requests()[before_compare..]
            .iter()
            .all(|p| p[..2] != [0xfe, 6]));
        assert_eq!(
            run(&mut e, backup("list"))["data"]["backups"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        let mut restore = request("start");
        restore["backup_id"] = id.clone();
        let r: maintenance::Restore = serde_json::from_value(restore).unwrap();
        let result = run(&mut e, r.into());
        assert_eq!(result["data"]["changed"], true);
        assert_eq!(result["data"]["factory_reset"], false);
        assert_eq!(result["verification"]["nvm_readback"], "verified");
        check_settings(&e, &personal);
        assert_eq!(
            run(&mut e, backup("list"))["data"]["backups"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        let selected = |action: &str, confirm: Option<bool>| {
            let mut input = request(action);
            input["backup_id"] = id.clone();
            if let Some(confirm) = confirm {
                input["confirm_delete"] = json!(confirm);
            }
            let r: maintenance::BackupRequest = serde_json::from_value(input).unwrap();
            r.into()
        };
        let checked = run(&mut e, selected("inspect", None));
        assert_eq!(checked["data"]["validated"], true);
        assert!(checked["data"].get("macros").is_none());
        let count = log.requests().len();
        assert_eq!(
            e.maintenance(&s, selected("delete", Some(false)))["error"]["code"],
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            run(&mut e, selected("delete", Some(true)))["data"]["deleted"],
            true
        );
        assert_eq!(
            e.maintenance(&s, selected("delete", Some(true)))["error"]["code"],
            "BACKUP_UNAVAILABLE"
        );
        assert_eq!(
            run(&mut e, backup("list"))["data"]["backups"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(log.requests().len(), count);
        assert!(!config.join("backups").exists());
        let requests = log.requests();
        assert_eq!(requests.iter().filter(|p| p[0] == 6).count(), 2);
        assert_eq!(requests.iter().filter(|p| p[..2] == [0xfe, 6]).count(), 3);
        crate::hid::hid_ak820::factory_tests::assert_restored_fields(&requests);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated AK820_BETA7_MODEL_ROM"]
    fn private_current_mcp_typed_settings() {
        use super::super::boundary;
        let mut s = fixture_shared();
        Arc::get_mut(&mut s).unwrap().control = true;
        Arc::get_mut(&mut s).unwrap().expose_bindings = true;
        let device = fixture_device(crate::ak820::VID, crate::ak820::PID);
        let mut e = fixture_engine(TestIo {
            candidates: vec![],
            open: Box::new(|_| panic!("unexpected open")),
        });
        let (hid, log) = crate::hid::hid_ak820::factory_tests::modeled_keyboard();
        log.bind_device(device.clone());
        let (source, _) = hid.ak820_diagnostic_bootstrap(&s.cancel).unwrap();
        e.hid = Some(hid);
        e.keyboard.device = Some(device);
        e.session = Some("session".into());
        e.generation = 12;
        e.image = image_json(&source);
        e.refresh_settings(&s).unwrap();
        let run = |e: &mut Engine, command: Value| {
            let _scope =
                boundary::ReadScope::new(s.cancel.clone(), std::time::Duration::from_secs(30));
            let _activity = boundary::ControlTrace::new(crate::hid::ReadOnlyHidSession::default());
            let request = serde_json::from_value(json!({
                "device_session_id":"session","session_generation":12, "command":command,
            }))
            .unwrap();
            e.keyboard_request(&s, request)
        };
        let apply = |e: &mut Engine, edit: Value| run(e, json!({"action":"apply","edit":edit}));
        let light =
            json!({"kind":"rgb","effect":2,"speed":90,"hue":35,"saturation":154,"brightness":128});
        let mut save = light.clone();
        save["save"] = json!(true);
        assert_eq!(apply(&mut e, light)["data"]["scope"], "volatile");
        assert_eq!(
            apply(&mut e, save.clone())["error"]["code"],
            "DEVICE_LOCKED"
        );
        assert!(log.requests().iter().all(|p| p[0] != 9));
        let unlock = run(&mut e, json!({"action":"unlock"}));
        assert_eq!(unlock["data"]["unlocked"], true);
        let mut macros = vec![json!([]); 16];
        macros[0] = json!([{"kind":"tap","value":4},{"kind":"text","value":"demo"}]);
        let edits = [
            json!({"kind":"key","layer":0,"row":0,"column":0,"binding":5}),
            json!({"kind":"encoder","layer":2,"direction":"counterclockwise","binding":9}),
            json!({"kind":"encoder","layer":2,"direction":"clockwise","binding":7}),
            json!({"kind":"macros","slots":macros}),
            json!({"kind":"combo","index":7,"keys":[4,5,6,7],"output":0x5221}),
            json!({"kind":"tap_dance","index":7,"outputs":[4,0xa8,0x7c73,0x5221],"term":250}),
            json!({"kind":"key_override","index":6,"trigger":4,"replacement":7,"layers":63,
                   "trigger_mods":1,"negative_mod_mask":0,"suppressed_mods":0,"options":7}),
            json!({"kind":"qsid","id":2,"value":10000}),
            json!({"kind":"qsid","id":21,"value":513}),
            json!({"kind":"qsid","namespace":"vial","id":22,"value":0}),
            json!({"kind":"qsid","namespace":"vial","id":23,"value":0}),
            json!({"kind":"qsid","namespace":"ak820","id":22,"value":1}),
            json!({"kind":"qsid","namespace":"ak820","id":24,"value":8}),
            json!({"kind":"qsid","namespace":"ak820","id":25,"value":1}),
            json!({"kind":"qsid","namespace":"vial","id":24,"value":0}),
            json!({"kind":"qsid","namespace":"vial","id":25,"value":401}),
            json!({"kind":"alt_repeat","index":7,"keycode":4,"alt_keycode":5,"allowed_mods":3,"options":10}),
            json!({"kind":"qsid","namespace":"ak820","id":23,"value":600}),
            save,
        ];
        let count = edits.len();
        for (index, edit) in edits.into_iter().enumerate() {
            let reply = apply(&mut e, edit);
            assert!(
                reply["status"] == "ok",
                "edit {index} failed with {}",
                reply["error"]["code"]
            );
            assert_eq!(
                reply["verification"]["nvm_readback"], "verified",
                "edit {index}"
            );
            assert!(reply["data"].get("macros").is_none());
        }
        // The inverse of the saved effect comes from NVM even though the
        // live preview differed. Replay all typed rows including both
        // directions and the overlapping Vial and AK820 selectors.
        let mut rev = count;
        assert_eq!(
            run(&mut e, json!({"action":"history"}))["data"]["undo_depth"],
            count
        );
        assert_eq!(
            run(&mut e, json!({"action":"undo","revision":0}))["error"]["code"],
            "HISTORY_STALE"
        );
        for action in ["undo", "redo"] {
            for i in 0..count {
                let reply = run(&mut e, json!({"action":action,"revision":rev}));
                assert_eq!(
                    reply["status"], "ok",
                    "{action} {i} failed with {}",
                    reply["error"]["code"]
                );
                assert_eq!(reply["verification"]["nvm_readback"], "verified");
                rev += 1;
                assert_eq!(reply["data"]["history"]["revision"], rev);
                assert!(reply["data"].get("macros").is_none());
            }
            if action == "undo" {
                let saved = e.snapshot.as_ref().unwrap();
                assert_eq!(saved.section("rgb").unwrap()["effect"], 31);
                assert_eq!(saved.section("macros").unwrap()["lengths"][0], 42);
                assert_eq!(
                    saved.section("layout").unwrap()["layers"][0]["keys"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|k| k["row"] == 0 && k["column"] == 0)
                        .unwrap()["binding"],
                    4
                );
            }
        }
        let lock = run(&mut e, json!({"action":"lock"}));
        assert_eq!(lock["data"]["unlocked"], false);
        let requests = log.requests();
        assert_eq!(requests.iter().filter(|p| p[0] == 9).count(), 3);
        let locked = run(&mut e, json!({"action":"undo","revision":rev}));
        assert_eq!(locked["error"]["code"], "DEVICE_LOCKED");
        assert_eq!(locked["verification"]["setters_sent"], 0);
        assert_eq!(
            run(&mut e, json!({"action":"history"}))["data"]["revision"],
            rev
        );
        assert_eq!(requests.iter().filter(|p| p[..2] == [0xfe, 6]).count(), 1);
        assert!(requests.iter().any(|p| p[..3] == [0xfd, 11, 22]));
        assert!(requests.iter().any(|p| p[..3] == [0xfd, 11, 23]));
        for id in [21, 22, 23] {
            assert!(requests.iter().any(|p| p[..3] == [0xfe, 11, id]));
        }
        assert!(requests.iter().any(|p| p[..4] == [0xfe, 13, 8, 7]));
        // Vial and board settings share numeric IDs but have different values.
        for (prefix, id, value) in [
            (0xfe, 22, 0),
            (0xfe, 23, 0),
            (0xfd, 22, 1),
            (0xfd, 23, 600u16),
            (0xfd, 24, 8),
            (0xfd, 25, 1),
            (0xfe, 24, 0),
            (0xfe, 25, 401),
        ] {
            let [lo, hi] = value.to_le_bytes();
            assert!(requests
                .iter()
                .any(|p| p[..6] == [prefix, 11, id, 0, lo, hi]));
        }
    }

    #[test]
    fn concurrent_edits_require_an_explicit_read_of_the_changed_layer() {
        let mut s = fixture_shared();
        let scoped = Arc::get_mut(&mut s).unwrap();
        scoped.mock = true;
        scoped.control = true;
        scoped.expose_bindings = true;
        let mut e = fixture_engine(TestIo {
            candidates: vec![],
            open: Box::new(|_| panic!("no HID")),
        });
        e.generation = 1;
        e.session = Some("test".into());
        let synthetic = || crate::app::ak820_snapshot::synthetic(true).unwrap();
        e.snapshot = Some(synthetic());
        e.keyboard.observed = Some(synthetic().comparison_only());
        let run = |e: &mut Engine, command: Value| {
            let request = serde_json::from_value(
                json!({"device_session_id":"test","session_generation":1,"command":command}),
            )
            .unwrap();
            e.keyboard_request(&s, request)
        };
        assert_eq!(run(&mut e, json!({"action":"unlock"}))["status"], "ok");
        let key =
            |col, binding| json!({"kind":"key","layer":0,"row":0,"column":col,"binding":binding});
        let external: crate::ak820_edit::Edit = serde_json::from_value(key(0, 7)).unwrap();
        external.simulate(e.snapshot.as_mut().unwrap()).unwrap();
        let apply = |e: &mut Engine, edit| run(e, json!({"action":"apply","edit":edit}));
        assert_eq!(apply(&mut e, key(1, 4))["status"], "ok");
        assert_eq!(apply(&mut e, key(1, 5))["status"], "ok");
        for layer in [1, 0] {
            assert_eq!(apply(&mut e, key(0, 6))["error"]["code"], "EDIT_CONFLICT");
            assert!(external.value_in(e.snapshot.as_ref().unwrap()) == Some(external.clone()));
            let request = serde_json::from_value(json!({"device_session_id":"test",
                "section":"layout","include_values":true,"layer":layer}))
            .unwrap();
            assert_eq!(e.read(&s, &request)["status"], "ok");
        }
        assert_eq!(apply(&mut e, key(0, 6))["status"], "ok");
    }

    #[test]
    fn history_preserves_authorization_bounds_branching_and_stale_device_values() {
        let mut s = fixture_shared();
        let scoped = Arc::get_mut(&mut s).unwrap();
        scoped.mock = true;
        scoped.control = true;
        let mut e = fixture_engine(TestIo {
            candidates: vec![],
            open: Box::new(|_| panic!("no HID")),
        });
        e.generation = 1;
        e.session = Some("test".into());
        e.snapshot = Some(crate::app::ak820_snapshot::synthetic(false).unwrap());
        let run = |e: &mut Engine, command: Value| {
            let request = serde_json::from_value(
                json!({"device_session_id":"test","session_generation":1,"command":command}),
            )
            .unwrap();
            e.keyboard_request(&s, request)
        };
        let term = |v: u16| json!({"kind":"qsid","id":2,"value":v});
        let history = |e: &mut Engine| run(e, json!({"action":"history"}))["data"].clone();
        assert_eq!(run(&mut e, json!({"action":"unlock"}))["status"], "ok");
        for i in 1..=66u16 {
            let output = run(&mut e, json!({"action":"apply","edit":term(i)}));
            assert_eq!(output["data"]["history"]["revision"], i);
        }
        assert_eq!(history(&mut e)["undo_depth"], 64);
        assert_eq!(
            run(&mut e, json!({"action":"undo","revision":65}))["error"]["code"],
            "HISTORY_STALE"
        );
        assert_eq!(
            run(&mut e, json!({"action":"undo","revision":66}))["status"],
            "ok"
        );
        assert_eq!(history(&mut e)["redo_depth"], 1);
        assert_eq!(
            run(&mut e, json!({"action":"apply","edit":term(20000)}))["error"]["code"],
            "INVALID_EDIT"
        );
        assert_eq!(history(&mut e)["redo_depth"], 1);
        assert_eq!(
            run(&mut e, json!({"action":"apply","edit":term(90)}))["status"],
            "ok"
        );
        assert_eq!(history(&mut e)["redo_depth"], 0);
        // An independent change must never be overwritten by an inverse.
        let external: crate::ak820_edit::Edit = serde_json::from_value(term(93)).unwrap();
        external.simulate(e.snapshot.as_mut().unwrap()).unwrap();
        assert_eq!(
            run(&mut e, json!({"action":"undo","revision":68}))["error"]["code"],
            "HISTORY_STALE"
        );
        assert!(external
            .value_in(e.snapshot.as_ref().unwrap())
            .is_some_and(|v| v == external));
        assert_eq!(history(&mut e)["undo_depth"], 0);
        let _ = run(&mut e, json!({"action":"apply","edit":term(54)}));
        assert_eq!(history(&mut e)["undo_depth"], 1);
        let macros = json!({"kind":"macros","slots":vec![json!([]);16]});
        let output = run(&mut e, json!({"action":"apply","edit":macros}));
        assert_eq!(output["data"]["undoable"], false);
        assert_eq!(history(&mut e)["undo_depth"], 0);
        assert_eq!(history(&mut e)["redo_depth"], 0);
        assert!(e.snapshot.as_ref().unwrap().macro_slots().is_none());
        e.stop_session(&s);
        assert_eq!(
            run(&mut e, json!({"action":"history"}))["error"]["code"],
            "SESSION_STOPPED"
        );
    }

    #[test]
    fn update_only_mcp_session_binds_the_exact_offer_reset_and_generation() {
        use crate::ak820_update::{self, Issue, Source};
        let mut s = fixture_shared();
        let mut e = fixture_engine(TestIo {
            candidates: vec![],
            open: Box::new(|_| panic!("unexpected open")),
        });
        let source =
            Source::pinned("cd11665942abb5dc01b3bdce0c73b1520c6e106a9cb8d754b891b12171e4f784")
                .unwrap();
        let offer = Arc::new(ak820_update::test_bundled(&source));
        let device = fixture_device(crate::ak820::VID, crate::ak820::PID);
        let (hid, log) =
            HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        hid.test_set_update_source(source.clone());
        log.bind_device(device.clone());
        e.hid = Some(hid);
        e.keyboard.device = Some(device);
        e.session = Some("session".into());
        e.generation = 12;
        e.image = image_json(&source);
        assert!(e.image["profile"].is_null());
        assert_eq!(e.image["update_only"], true);
        let capabilities = e.capabilities(&s);
        assert_eq!(capabilities["update_check"], true);
        for key in ["update", "writes", "unlock", "settings_ready", "restore"] {
            assert_eq!(capabilities[key], false);
        }
        let start = |generation: u64, id: &str, reset: bool| {
            let input: maintenance::UpdateRequest = serde_json::from_value(json!({
                "device_session_id":"session", "session_generation":generation,
                "action":"start", "offer_id":id, "reset_settings":reset
            }))
            .unwrap();
            input.into()
        };
        let answer = maintenance::publish_update(&mut e.update, &source, Ok(Arc::clone(&offer)));
        assert_eq!(answer["release"], "v0.6.0-beta.5");
        assert_eq!(answer["target"], "v0.7.0-beta.1");
        assert_eq!(answer["offer_id"], offer.id());
        assert_eq!(
            answer["release_notes_url"],
            "https://github.com/dvino/ak820/releases/tag/v0.7.0-beta.1"
        );
        assert_eq!(answer["reset_settings"], true);
        assert_eq!(
            answer["settings_copy_choices"],
            json!(["choose_file", "skip"])
        );
        assert_eq!(answer["message_ru"], offer.effect.message(true));
        assert_eq!(answer["settings_reason"], "no_backward_compatibility");
        assert_eq!(answer["target_editor_supported"], true);
        assert_eq!(answer["target_update_source_supported"], true);
        for declared in [true, false] {
            let future = crate::ak820_update::test_successor_with_protocol(true, declared);
            let current = crate::ak820_update::Source::current();
            let checked = maintenance::publish_update(&mut None, &current, Ok(future));
            assert_eq!(checked["available"], true);
            assert_eq!(checked["reset_settings"], false);
            assert_eq!(checked["settings_copy_choices"], json!([]));
            assert_eq!(checked["target_editor_supported"], false);
            assert_eq!(checked["target_update_source_supported"], declared);
        }
        assert_eq!(answer["physical_confirmation"]["seconds"], 3);
        assert_eq!(
            e.maintenance(&s, start(12, &offer.id(), true))["error"]["code"],
            "authorization_denied"
        );
        Arc::get_mut(&mut s).unwrap().control = true;
        assert_eq!(e.capabilities(&s)["update"], true);
        assert_eq!(
            e.maintenance(&s, start(11, &offer.id(), true))["error"]["code"],
            "SESSION_STALE"
        );
        for (id, reset) in [(offer.id(), false), ("0".repeat(64), true)] {
            e.update = Some(Arc::clone(&offer));
            assert_eq!(
                e.maintenance(&s, start(12, &id, reset))["error"]["code"],
                "OFFER_CHANGED"
            );
            assert_eq!(
                e.maintenance(&s, start(12, &offer.id(), true))["error"]["code"],
                "CHECK_REQUIRED"
            );
        }
        e.update = Some(Arc::clone(&offer));
        assert_eq!(
            e.maintenance(&s, start(12, &offer.id(), true))["error"]["code"],
            "INVALID_ARGUMENT"
        );
        assert!(log.requests().is_empty());
        e.update = Some(Arc::clone(&offer));
        assert!(
            maintenance::accept_update(&mut e.update, &Source::current(), &offer.id(), true)
                .is_err()
        );
        e.update = Some(Arc::clone(&offer));
        let accepted =
            maintenance::accept_update(&mut e.update, &source, &offer.id(), true).unwrap();
        assert_eq!(accepted.id(), offer.id());
        assert!(e.update.is_none());
        e.update = Some(Arc::clone(&offer));
        let unavailable =
            maintenance::publish_update(&mut e.update, &source, Err(Issue::Withdrawn));
        assert_eq!(unavailable["reason"], "withdrawn");
        assert!(unavailable.get("offer_id").is_none());
        assert!(e.update.is_none());
        e.update = Some(offer);
        e.stop_session(&s);
        assert!(e.update.is_none());
        assert_eq!(e.capabilities(&s)["update_check"], false);
        assert!(log.requests().is_empty());
    }

    #[test]
    fn beta7_mcp_cancelled_hold_finishes_locked_and_faults_stop_at_the_first_packet() {
        use crate::mcp::boundary::{ControlTrace, ReadScope};
        for case in [
            "start",
            "deadline_start",
            "deadline_poll",
            "deadline_check",
            "deadline_close",
            "deadline_fault",
            "poll",
            "late",
            "lock_fault",
            "unconfirmed",
            "poll_fault",
            "start_fault",
            "already_cancelled",
            "success",
            "read_only",
        ] {
            let mut s = fixture_shared();
            Arc::get_mut(&mut s).unwrap().control = case != "read_only";
            let mut e = fixture_engine(TestIo {
                candidates: vec![],
                open: Box::new(|_| panic!("unexpected open")),
            });
            let (hid, log) =
                HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
            let stop = s.cancel.clone();
            let mut locked = 0;
            let mut open = false;
            log.respond_by(move |p| {
                let mut reply = [0; 32];
                match p[..2] {
                    [253, 1] => reply[..4].copy_from_slice(&[253, 1, 1, 168]),
                    [254, 8] => {
                        locked += 1;
                        if locked == 2 && case == "deadline_close" {
                            crate::mcp::boundary::expire_request_for_test();
                        }
                        if locked == 2 && case == "lock_fault" {
                            return Some(Err("lock timeout".into()));
                        }
                        open = locked == 2 && case == "unconfirmed";
                        reply = *p;
                    }
                    [254, 5] => {
                        if open && case == "deadline_check" {
                            crate::mcp::boundary::expire_request_for_test();
                        }
                        reply = [255; 32];
                        reply[..6].copy_from_slice(&[open as u8, 0, 0, 0, 0, 5]);
                    }
                    [254, 6] => {
                        if case == "start_fault" {
                            return Some(Err("start timeout".into()));
                        }
                        if case == "deadline_start" {
                            crate::mcp::boundary::expire_request_for_test();
                        }
                        if matches!(
                            case,
                            "start" | "lock_fault" | "unconfirmed" | "deadline_close"
                        ) {
                            stop.store(true, Ordering::Release);
                        }
                        reply = *p;
                    }
                    [254, 7] => {
                        if matches!(case, "deadline_poll" | "deadline_fault") {
                            crate::mcp::boundary::expire_request_for_test();
                        }
                        if matches!(case, "poll_fault" | "deadline_fault") {
                            return Some(Err("poll timeout".into()));
                        }
                        if matches!(case, "poll" | "late") {
                            stop.store(true, Ordering::Release);
                        }
                        open = matches!(case, "late" | "success" | "deadline_check");
                        if open {
                            reply[0] = 1;
                        } else {
                            reply[..3].copy_from_slice(&[0, 1, 23]);
                        }
                    }
                    _ => panic!("Unexpected physical hold packet {p:?}"),
                }
                Some(Ok(reply))
            });
            e.hid = Some(hid);
            e.snapshot = Some(crate::app::ak820_snapshot::synthetic(false).unwrap());
            e.session = Some("test".into());
            let _trace = ControlTrace::new(s.trace.clone());
            let _limit = ReadScope::new(s.cancel.clone(), std::time::Duration::from_secs(5));
            s.cancel
                .store(case == "already_cancelled", Ordering::Release);
            let request=serde_json::from_value(json!({"command":{"action":"unlock"},"session_generation":0,"device_session_id":"test"})).unwrap();
            let result = e.keyboard_request(&s, request);
            let ops = log.requests().iter().map(|p| p[1]).collect::<Vec<_>>();
            let expected: &[u8] = match case {
                "start" | "unconfirmed" | "deadline_start" | "deadline_close" => {
                    &[1, 8, 5, 6, 8, 5]
                }
                "poll" | "late" | "deadline_poll" => &[1, 8, 5, 6, 7, 8, 5],
                "deadline_check" => &[1, 8, 5, 6, 7, 5, 8, 5],
                "lock_fault" => &[1, 8, 5, 6, 8],
                "poll_fault" | "deadline_fault" => &[1, 8, 5, 6, 7],
                "start_fault" => &[1, 8, 5, 6],
                "success" => &[1, 8, 5, 6, 7, 5],
                _ => &[],
            };
            assert_eq!(ops, expected, "{case} {result}");
            let expired = matches!(case, "deadline_start" | "deadline_poll" | "deadline_check");
            if expired || matches!(case, "start" | "poll" | "late" | "deadline_close") {
                if expired {
                    assert_eq!(result["error"]["code"], "TIMEOUT", "{case}");
                    assert_eq!(result["status"], "failed", "{case}");
                } else {
                    assert_eq!(result["status"], "cancelled", "{case}");
                }
                // The trace counts FE07 as a control packet, including the last poll.
                assert_eq!(
                    result["verification"]["setters_sent"],
                    if ops.contains(&7) { 4 } else { 3 }
                );
                let state = e.snapshot.as_ref().unwrap().section("settings").unwrap();
                assert_eq!(state["vial_lock"]["unlocked"], false);
                assert_eq!(state["vial_lock"]["in_progress"], false);
                assert!(!e.stopped);
            } else if case == "success" {
                assert_eq!(result["data"]["unlocked"], true);
            } else if case == "read_only" {
                assert_eq!(result["error"]["code"], "authorization_denied");
            } else if case == "already_cancelled" {
                assert_eq!(result["status"], "cancelled");
            } else {
                assert_eq!(result["status"], "failed", "{case} {result}");
                assert!(e.stopped && e.snapshot.is_none());
            }
        }
    }

    #[test]
    fn beta7_stdio_eof_ends_a_pending_hold_on_the_worker_before_join() {
        let backend = Backend::with_access(false, true, false);
        let (hid, log) =
            HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        let (signal, started) = std::sync::mpsc::sync_channel(1);
        log.respond_by(move |p| {
            let mut r = [0; 32];
            match p[..2] {
                [253, 1] => r[..4].copy_from_slice(&[253, 1, 1, 168]),
                [254, 8] => r = *p,
                [254, 5] => {
                    r = [255; 32];
                    r[..6].copy_from_slice(&[0, 0, 0, 0, 0, 5]);
                }
                [254, 6] => {
                    signal.try_send(()).unwrap();
                    r = *p;
                }
                [254, 7] => r[..3].copy_from_slice(&[0, 1, 30]),
                _ => panic!("Unexpected packet {p:?}"),
            }
            Some(Ok(r))
        });
        backend.start_operation("awaiting_physical_hold", std::time::Duration::from_secs(5), move |e,s|{
            e.hid=Some(hid);
            e.snapshot=Some(crate::app::ak820_snapshot::synthetic(false).unwrap());
            e.session=Some("test".into());
            let request=serde_json::from_value(json!({"command":{"action":"unlock"},"session_generation":0,"device_session_id":"test"})).unwrap();
            e.keyboard_request(s,request)
        });
        started
            .recv_timeout(std::time::Duration::from_secs(4))
            .unwrap();
        backend.shutdown();
        let requests: Vec<_> = log.requests().into_iter().map(|p| p[1]).collect();
        assert_eq!(&requests[..4], &[1, 8, 5, 6]);
        assert!(requests[4..requests.len() - 2].iter().all(|op| *op == 7));
        assert_eq!(&requests[requests.len() - 2..], &[8, 5]);
        let cache = backend.inner.cached.lock().unwrap();
        let op = &cache.operations.last().unwrap().1;
        assert_eq!(op["state"], "cancelled");
        assert_eq!(op["result"]["error"]["details"]["session_stopped"], false);
    }

    #[test]
    fn diagnostic_engine_filters_candidates_and_stops_on_busy_cancel_disconnect() {
        for mode in [
            "busy",
            "cancel_before",
            "cancel_packet",
            "disconnect",
            "open_failure",
        ] {
            let s = fixture_shared();
            let opened = Arc::new(AtomicU64::new(0));
            let held = Arc::new(AtomicBool::new(false));
            let (hid, recorder) = HidDevice::test_ak820_device(false);
            let shared = s.clone();
            recorder.respond_by(move |_| {
                if mode == "cancel_packet" {
                    shared.cancel.store(true, Ordering::Release);
                }
                if mode == "disconnect" {
                    return Some(Err("disconnected".into()));
                }
                Some(Ok([0; 32]))
            });
            let mut device = Some(hid);
            let opens = opened.clone();
            let owner = held.clone();
            let io = TestIo {
                candidates: vec![
                    fixture_device(0x1111, 0x2222),
                    fixture_device(crate::ak820::VID, crate::ak820::PID),
                ],
                open: Box::new(move |_| {
                    opens.fetch_add(1, Ordering::AcqRel);
                    if mode == "busy" || mode == "open_failure" {
                        anyhow::bail!("fixture owner unavailable");
                    }
                    owner.store(true, Ordering::Release);
                    Ok((
                        device.take().unwrap(),
                        Box::new(FixtureOwner(owner.clone())),
                    ))
                }),
            };
            let mut engine = fixture_engine(io);
            let list = engine.devices(&s, true);
            assert_eq!(list["data"]["devices"].as_array().unwrap().len(), 1);
            let id = list["data"]["devices"][0]["device_id"].as_str().unwrap();
            assert_eq!(opened.load(Ordering::Acquire), 0);
            if mode == "cancel_before" {
                s.cancel.store(true, Ordering::Release);
            }
            let result = engine.open(&s, id, false);
            assert_eq!(
                result["error"]["code"],
                match mode {
                    "cancel_before" | "cancel_packet" => "CANCELLED",
                    "disconnect" => "DISCONNECTED",
                    _ => "DEVICE_BUSY",
                }
            );
            assert_eq!(
                opened.load(Ordering::Acquire),
                if mode == "cancel_before" { 0 } else { 1 }
            );
            assert!(!held.load(Ordering::Acquire));
            let count = recorder.requests().len();
            assert_eq!(
                count,
                if mode == "cancel_packet" || mode == "disconnect" {
                    1
                } else {
                    0
                }
            );
            assert!(engine.session.is_none());
            assert_eq!(recorder.requests().len(), count);
        }
    }
    #[test]
    fn forbidden_tools_are_denied_before_arguments_or_backend_access() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for mock in [false, true] {
            let backend = Backend::new(mock);
            rt.block_on(async {
                for name in [
                    "ak820_backup_raw",
                    "ak820_prepare",
                    "ak820_export",
                    "ak820_restore_raw",
                    "ak820_execute",
                    "ak820_hid",
                    "unknown",
                ] {
                    let result = backend.call(name, json!({"invalid": true})).await;
                    assert_eq!(result["error"]["code"], "authorization_denied");
                }
            });
            backend.shutdown();
        }
    }

    #[test]
    fn cancelled_metadata_request_does_not_cancel_worker_and_mock_traces_are_independent() {
        let first = Backend::new(true);
        let second = Backend::new(true);
        let result = first.cancelled_request();
        assert_eq!(result["data"]["worker_cancel_requested"], false);
        assert!(!first.inner.cancel.load(Ordering::Acquire));
        first
            .inner
            .trace
            .trace_start("private-trace".into(), 512, 60)
            .unwrap();
        assert!(second
            .inner
            .trace
            .trace_status("private-trace", false)
            .is_none());
        first.shutdown();
        second.shutdown();
    }
    #[test]
    fn stopped_and_disconnected_workers_do_not_publish_phantom_operations() {
        let backend = Backend::new(true);
        // Model a worker whose receiving end has already gone away.
        let (tx, rx) = mpsc::sync_channel::<Job>(1);
        drop(rx);
        *backend.inner.sender.lock().unwrap() = Some(tx);
        let result = backend.start_open("mock-1".into(), false);
        assert_eq!(result["error"]["code"], "SESSION_STOPPED");
        assert!(!backend.inner.busy.load(Ordering::Acquire));
        assert!(backend.inner.cached.lock().unwrap().operations.is_empty());
        backend.shutdown();
        let result = backend.start_open("mock-1".into(), false);
        assert_eq!(result["error"]["code"], "SESSION_STOPPED");
        assert!(backend.inner.cancel.load(Ordering::Acquire));
        assert!(backend.inner.cached.lock().unwrap().operations.is_empty());
    }
    #[test]
    fn queued_mock_open_cancels_before_access_and_releases_owner() {
        use std::time::Duration;
        let backend = Backend::new(true);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        backend
            .inner
            .sender
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .send(Box::new(move |_, _| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            }))
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let accepted = backend
                .call(
                    "ak820_session",
                    json!({"action":"open","device_id":"mock-1","load":"diagnostics"}),
                )
                .await;
            let op = accepted["data"]["operation_id"].as_str().unwrap();
            let running = backend
                .call(
                    "ak820_operation",
                    json!({"action":"cancel","operation_id":op}),
                )
                .await;
            assert_eq!(running["data"]["state"], "running");
            release_tx.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let result = backend
                        .call(
                            "ak820_operation",
                            json!({"action":"status","operation_id":op}),
                        )
                        .await;
                    if result["data"]["state"] != "running" {
                        assert_eq!(result["data"]["state"], "cancelled");
                        assert_eq!(result["data"]["lease_held"], false);
                        assert_eq!(result["data"]["result"]["error"]["code"], "CANCELLED");
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        });
        backend.shutdown();
    }
    #[test]
    fn mock_selection_session_and_stale_ids_are_process_local() {
        let backend = Backend::new(true);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                let unknown = backend
                    .call(
                        "ak820_session",
                        json!({"action":"open","device_id":"arbitrary-path","load":"diagnostics"}),
                    )
                    .await;
                let op = unknown["data"]["operation_id"].as_str().unwrap().to_owned();
                loop {
                    let result = backend
                        .call(
                            "ak820_operation",
                            json!({"action":"status","operation_id":op}),
                        )
                        .await;
                    if result["data"]["state"] == "failed" {
                        assert_eq!(
                            result["data"]["result"]["error"]["code"],
                            "DEVICE_NOT_FOUND"
                        );
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                let devices = backend.call("ak820_devices", json!({})).await;
                assert_eq!(devices["backend"], "mock");
                assert_eq!(devices["evidence"], "host_model");
                let accepted = backend
                    .call(
                        "ak820_session",
                        json!({"action":"open","device_id":"mock-1","load":"diagnostics"}),
                    )
                    .await;
                let op = accepted["data"]["operation_id"].as_str().unwrap();
                let session = loop {
                    let result = backend
                        .call(
                            "ak820_operation",
                            json!({"action":"status","operation_id":op}),
                        )
                        .await;
                    if result["data"]["state"] == "completed" {
                        assert_eq!(
                            result["data"]["result"]["data"]["image"]["status"],
                            "synthetic"
                        );
                        break result["data"]["result"]["data"]["device_session_id"]
                            .as_str()
                            .unwrap()
                            .to_owned();
                    }
                    tokio::task::yield_now().await;
                };
                let trace = backend.call("ak820_trace", json!({"action":"start","device_session_id":session,"mode":"metadata","max_bytes":1024,"max_seconds":60})).await;
                let trace_id = trace["data"]["trace_id"].as_str().unwrap().to_owned();
                let read = backend
                    .call(
                        "ak820_read",
                        json!({"device_session_id":session,"section":"storage"}),
                    )
                    .await;
                let stopped = backend.call("ak820_trace", json!({"action":"stop","trace_id":trace_id})).await;
                assert_eq!(stopped["data"]["state"], "stopped");
                assert_eq!(stopped["data"]["records"], 1);
                assert!(backend.resource(&format!("ak820://trace/{trace_id}/page/0")).is_some());
                let smoke = backend.call("ak820_tests", json!({"action":"run","device_session_id":session,"suite_id":"protocol.smoke"})).await;
                assert_eq!(smoke["status"], "ok");
                assert_eq!(smoke["evidence"], "host_model");
                assert_eq!(read["verification"]["setters_sent"], 0);
                assert_eq!(read["verification"]["physical_behavior_validated"], false);
                backend
                    .call(
                        "ak820_session",
                        json!({"action":"close","device_session_id":session}),
                    )
                    .await;
                let stale = backend
                    .call(
                        "ak820_read",
                        json!({"device_session_id":session,"section":"identity"}),
                    )
                    .await;
                assert_eq!(stale["error"]["code"], "SESSION_STALE");
                let closed_operation = backend
                    .call(
                        "ak820_operation",
                        json!({"action":"status","operation_id":op}),
                    )
                    .await;
                assert_eq!(closed_operation["data"]["lease_held"], false);
            })
            .await
            .expect("bounded mock workflow");
        });
        backend.shutdown();
    }
}
