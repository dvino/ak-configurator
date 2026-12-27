// SPDX-License-Identifier: GPL-3.0-or-later
//! Device maintenance has no file-path, image, target, or raw command inputs.
//! The existing owner and the compiled release policy are the only authorities.
use super::{envelope, Backend, Engine, Shared};
use crate::ak820::ImageContract;
use crate::ak820_backup_files as files;
use crate::ak820_current as current;
use crate::ak820_install_executor::{self as executor, HANDOFF};
use crate::ak820_update::{self, Availability, Failure};
use crate::app::ak820_profile::ProfileId;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request<A> {
    device_session_id: String,
    session_generation: u64,
    action: A,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Update {
    Check,
    Start,
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Backup {
    Check,
    List,
    Create,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Restore {
    Check {
        device_session_id: String,
        session_generation: u64,
    },
    Start {
        device_session_id: String,
        session_generation: u64,
        backup_id: String,
    },
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Help {
    language: Language,
    #[serde(default)]
    query: String,
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Language {
    En,
    Ru,
}

pub(super) enum Action {
    Update(Update),
    Backup(Backup),
    Restore(Option<String>),
}
impl From<Request<Update>> for Request<Action> {
    fn from(r: Request<Update>) -> Self {
        Self {
            device_session_id: r.device_session_id,
            session_generation: r.session_generation,
            action: Action::Update(r.action),
        }
    }
}
impl From<Request<Backup>> for Request<Action> {
    fn from(r: Request<Backup>) -> Self {
        Self {
            device_session_id: r.device_session_id,
            session_generation: r.session_generation,
            action: Action::Backup(r.action),
        }
    }
}
impl From<Restore> for Request<Action> {
    fn from(r: Restore) -> Self {
        match r {
            Restore::Check {
                device_session_id,
                session_generation,
            } => Self {
                device_session_id,
                session_generation,
                action: Action::Restore(None),
            },
            Restore::Start {
                device_session_id,
                session_generation,
                backup_id,
            } => Self {
                device_session_id,
                session_generation,
                action: Action::Restore(Some(backup_id)),
            },
        }
    }
}

impl Backend {
    pub(super) fn help(&self, request: Help) -> Value {
        if request.query.len() > 512 {
            return self.error("INVALID_ARGUMENT", "Use a shorter help query");
        }
        let lang = match request.language {
            Language::En => crate::i18n::Language::English,
            Language::Ru => crate::i18n::Language::Russian,
        };
        let topics = crate::ak820_help::topics(lang);
        let matches = crate::ak820_help::matching_topics(topics, &request.query)
            .into_iter()
            .map(|index| {
                let topic = &topics[index];
                json!({"id":topic.id,"title":topic.title,"text":topic.body})
            })
            .collect::<Vec<_>>();
        let mut reply = self.result(json!({"topics":matches}));
        reply["evidence"] = json!("local_help");
        reply
    }

    pub(super) async fn maintenance(&self, request: Request<Action>) -> Value {
        let stage = match &request.action {
            Action::Update(Update::Start) => "updating",
            Action::Backup(Backup::Create) => "backing_up",
            Action::Restore(Some(_)) => "restoring",
            _ => return self.work(move |e, s| e.maintenance(s, request)).await,
        };
        if !self.inner.control && stage != "backing_up" {
            return self.error(
                "authorization_denied",
                "Device control requires --mcp-access=control",
            );
        }
        self.start_operation(stage, Duration::from_secs(300), move |e, s| {
            e.maintenance(s, request)
        })
    }
}

/// Read the same atomics as the desktop. An operation ID must still refer to
/// the running operation under the cache lock before this can signal a worker.
pub(super) fn operation(s: &Shared, op: &mut Value, cancel: bool) {
    if op["state"] != "running" {
        return;
    }
    let updating = op["stage"] == "updating";
    if cancel && op["cancellable_now"] == true {
        if updating {
            executor::request_cancel(&s.progress, &s.cancel);
        } else {
            s.cancel.store(true, Ordering::Release);
        }
    }
    let p = s.progress.load(Ordering::Acquire);
    if s.cancel.load(Ordering::Acquire) {
        op["cancel_requested"] = json!(true);
    }
    if updating {
        op["cancellable_now"] = json!(p < HANDOFF && !s.cancel.load(Ordering::Acquire));
        let phase = match p {
            p if executor::cancelling(p) => "cancelling",
            0..=4 => "checking",
            5..=9 => "backup",
            10 => "physical_hold",
            11..=19 => "confirming",
            20..=89 => "installing",
            _ => "verifying",
        };
        op["progress"] = json!({"phase":phase,"percent":if p<=100 {Some(p)}else{None}});
        if p == 10 {
            op["progress"]["hold"] = hold_instructions();
            op["progress"]["hold"]["remaining_ms"] = json!(s.hold.remaining_ms());
        }
    } else if op["stage"] == "restoring" || op["stage"] == "backing_up" {
        op["progress"] = json!({"percent":p.min(100)});
        if op["stage"] == "restoring" && p == 20 {
            op["progress"]["hold"] = hold_instructions();
        }
    }
}
fn hold_instructions() -> Value {
    json!({"keys":["Esc","Left Ctrl"],"seconds":3,"release_first":true})
}

type Error = (&'static str, &'static str);
const NOT_AUTHORIZED: Error = (
    "IMAGE_POLICY",
    "No approved operation for this exact keyboard image",
);
const UNAVAILABLE: Error = (
    "BACKUP_UNAVAILABLE",
    "Private backup storage is unavailable or validation failed",
);
const STOPPED: Error = (
    "SESSION_STOPPED",
    "Operation stopped. Reconnect and verify the keyboard",
);
const CANCELLED: Error = ("CANCELLED", "Operation cancelled");
// Do not hide a failed status read or lock behind a concurrent cancellation.
fn maintenance_failure(error: &anyhow::Error) -> Error {
    if crate::hid::HidDevice::ak820_cancelled(error) {
        CANCELLED
    } else {
        STOPPED
    }
}

fn check_cancel(s: &Shared) -> Result<(), Error> {
    if s.cancel.load(Ordering::Acquire) {
        Err(CANCELLED)
    } else {
        super::super::boundary::check().map_err(|_| ("TIMEOUT", "Operation timed out"))
    }
}

impl Engine {
    fn maintenance(&mut self, s: &Shared, request: Request<Action>) -> Value {
        let result = self
            .require_session(&request.device_session_id, request.session_generation)
            .and_then(|_| self.run_maintenance(s, &request.action));
        let mut reply = match result {
            Ok(data) => envelope(s, "ok", data, None),
            Err(e) => envelope(
                s,
                if e.0 == "CANCELLED" {
                    "cancelled"
                } else {
                    "failed"
                },
                Value::Null,
                Some(e),
            ),
        };
        if reply["error"].is_object() {
            reply["error"]["stage"] = json!("maintenance");
            reply["error"]["recovery_required"] = json!(self.stopped);
        }
        if self.session.as_deref() == Some(request.device_session_id.as_str())
            && self.generation == request.session_generation
        {
            reply["device_session_id"] = json!(self.session);
            reply["session_generation"] = json!(self.generation);
            reply["image"] = self.image.clone();
        }
        if !s.mock {
            reply["verification"]["setters_sent"] = json!(super::super::boundary::attempts());
            if matches!(request.action, Action::Update(Update::Start)) && self.stopped {
                reply["verification"]["full_rom_readback"] = json!(if reply["status"] == "ok" {
                    "verified"
                } else {
                    "unverified"
                });
            }
        }
        reply
    }

    fn run_maintenance(&mut self, s: &Shared, action: &Action) -> Result<Value, Error> {
        let image = ImageContract::Beta6;
        if !s.mock
            && !self.hid.as_ref().is_some_and(|hid| {
                hid.ak820_image() == Some(image)
                    && hid.ak820_editing_ready()
                    && self
                        .keyboard
                        .device
                        .as_ref()
                        .is_some_and(|dev| hid.is_bound_to(dev))
            })
        {
            self.stop_session(s);
            return Err(STOPPED);
        }
        let backup = image.backup_authorized() && !s.mock;
        let restore = backup && current::RESTORE_AUTHORIZED && current::SAVED_WRITES_AUTHORIZED;
        let mut observation = crate::ak820_release::ReleaseObservation::default();
        if matches!(action, Action::Update(_)) && !s.mock {
            observation = crate::app::read_release_observation()
                .map_err(|_| {
                    (
                        "RELEASE_UNAVAILABLE",
                        "Could not check the local release status",
                    )
                })?
                .unwrap_or_default();
        }
        let availability = ak820_update::availability(Some(image), &observation);
        let target = match availability {
            Availability::Available(version) if !s.mock => Some(version),
            _ => None,
        };
        let available = match action {
            Action::Update(_) => target.is_some(),
            Action::Backup(_) => backup,
            Action::Restore(_) => restore,
        };
        if matches!(
            action,
            Action::Update(Update::Check) | Action::Backup(Backup::Check) | Action::Restore(None)
        ) {
            let mut state = json!({"available":available,"release":current::RELEASE,"synthetic":s.mock,
                "requires_control":!matches!(action,Action::Backup(_)),
                "reason":if available {None}else if availability==Availability::Withdrawn && matches!(action,Action::Update(_)){Some("withdrawn")}else{Some("no_approved_operation")}});
            if matches!(action, Action::Update(_)) {
                state["target"] = json!(target)
            }
            if !matches!(action, Action::Backup(_)) {
                state["physical_confirmation"] = hold_instructions()
            }
            return Ok(state);
        }
        if !available {
            return Err(NOT_AUTHORIZED);
        }
        if !s.control && !matches!(action, Action::Backup(_)) {
            return Err(("authorization_denied", "Control access is required"));
        }
        if self.keyboard.stream.is_some() {
            return Err(("LIGHTING_ACTIVE", "End the live lighting preview first"));
        }
        let root = crate::app::ak820_default_backup_folder().ok_or(UNAVAILABLE)?;
        if let Action::Backup(Backup::List) = action {
            let history = files::scan_backup_history(&root).map_err(|_| UNAVAILABLE)?;
            let entries: Vec<_> = history
                .entries
                .iter()
                .filter(|e| e.source_profile == Some(ProfileId::Main))
                .map(|e| json!({"backup_id":e.manifest_sha256,"created_utc":e.created_utc}))
                .collect();
            return Ok(json!({"backups":entries}));
        }
        check_cancel(s)?;
        let hid = self.hid.as_ref().ok_or(STOPPED)?;
        if let Action::Update(Update::Start) = action {
            let result =
                ak820_update::run(hid, &root, &observation, &s.cancel, &s.progress, &s.hold);
            self.stop_session(s);
            return match result {
                Ok(()) => Ok(json!({"version":target,"settings":"verified","session":"stopped"})),
                Err(Failure::Cancelled) => Err(CANCELLED),
                Err(failure) => Err(("UPDATE_STOPPED", failure.message(false))),
            };
        }
        let source = if let Action::Restore(Some(id)) = action {
            if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(("INVALID_ARGUMENT", "Use the exact backup ID"));
            }
            let history = files::scan_backup_history(&root).map_err(|_| UNAVAILABLE)?;
            let mut matching = history
                .entries
                .into_iter()
                .filter(|e| e.manifest_sha256 == *id && e.source_profile == Some(ProfileId::Main));
            let entry = matching.next().ok_or(UNAVAILABLE)?;
            if matching.next().is_some() {
                return Err(UNAVAILABLE);
            }
            let source = files::read_backup_auto(&entry.path, Some(id)).map_err(|_| UNAVAILABLE)?;
            Some((source, entry.path))
        } else {
            None
        };
        crate::app::ensure_ak820_backup_folder(&root).map_err(|_| UNAVAILABLE)?;
        check_cancel(s)?;
        let scratch = AtomicU32::new(0);
        let progress = if source.is_some() {
            &scratch
        } else {
            &s.progress
        };
        let capture = match hid.ak820_capture_backup(&s.cancel, progress) {
            Ok(capture) => capture,
            Err(error) => {
                self.stop_session(s);
                return Err(maintenance_failure(&error));
            }
        };
        check_cancel(s)?;
        if let Some((source, path)) = source {
            if source.archive().source != *capture.identity() {
                return Err(NOT_AUTHORIZED);
            }
            let plan = crate::ak820_restore_plan::plan_restore(
                source.archive(),
                source.nvm(),
                ProfileId::Main,
                capture.identity(),
                capture.nvm(),
            )
            .map_err(|_| NOT_AUTHORIZED)?;
            if plan.steps().is_empty() {
                return Ok(json!({"changed":false}));
            }
            let operation = crate::app::ak820_restore_request::PreparedRestore::new(
                std::sync::Arc::new(plan),
                source,
                path,
                &root,
            )
            .map_err(|_| UNAVAILABLE)?;
            let result = operation.run(hid, &s.cancel, &s.progress);
            self.stop_session(s);
            if let Err(error) = result {
                return Err(maintenance_failure(&error));
            }
            return Ok(json!({"changed":true,"settings":"verified","session":"stopped"}));
        }
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
        let archive = files::publish_validated_archive(
            &root.join(format!("ak820-{stamp}")),
            capture.profile(),
            capture.files(),
        )
        .map_err(|_| UNAVAILABLE)?;
        Ok(json!({"backup_id":archive.manifest_sha256}))
    }
}
