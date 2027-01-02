// SPDX-License-Identifier: GPL-3.0-or-later
//! Device maintenance has no file-path, image, target, or raw command inputs.
//! Check returns one exact offer. Start echoes its effect and cannot select files.
use super::{envelope, Backend, Engine, Shared};
use crate::ak820::ImageContract;
use crate::ak820_backup_files as files;
use crate::ak820_current as current;
use crate::ak820_install_executor::{self as executor, HANDOFF};
use crate::ak820_update::{self, Failure};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request<A> {
    device_session_id: String,
    session_generation: u64,
    action: A,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum UpdateRequest {
    Check {
        device_session_id: String,
        session_generation: u64,
    },
    Start {
        device_session_id: String,
        session_generation: u64,
        offer_id: String,
        reset_settings: bool,
        /// For reset updates, choose a local settings report or explicitly skip it.
        #[serde(default)]
        settings_copy: Option<SettingsCopy>,
    },
}
pub(super) enum Update {
    Check,
    Start {
        offer_id: String,
        reset_settings: bool,
        settings_copy: Option<SettingsCopy>,
    },
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SettingsCopy {
    ChooseFile,
    Skip,
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reset {
    Check,
    Start,
    ClearInterruptedMacros,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum BackupRequest {
    Check {
        device_session_id: String,
        session_generation: u64,
    },
    List {
        device_session_id: String,
        session_generation: u64,
    },
    Create {
        device_session_id: String,
        session_generation: u64,
    },
    Inspect {
        device_session_id: String,
        session_generation: u64,
        backup_id: String,
    },
    Delete {
        device_session_id: String,
        session_generation: u64,
        backup_id: String,
        confirm_delete: bool,
    },
}

// File-only calls can omit the keyboard session entirely. A partially
// specified or stale session never falls back to local access.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
pub(crate) enum BackupInput {
    Session(BackupRequest),
    Local(LocalBackup),
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum LocalBackup {
    List {},
    Inspect {
        backup_id: String,
    },
    Delete {
        backup_id: String,
        confirm_delete: bool,
    },
}

pub(super) enum Backup {
    Check,
    Create,
    Local(LocalBackup),
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Restore {
    Compare {
        device_session_id: String,
        session_generation: u64,
        backup_id: String,
    },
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
    /// Include the same ordered walkthrough as the native editor.
    #[serde(default)]
    tour: bool,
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
    Compare(String),
    Reset(Reset),
}
impl From<UpdateRequest> for Request<Action> {
    fn from(r: UpdateRequest) -> Self {
        match r {
            UpdateRequest::Check {
                device_session_id,
                session_generation,
            } => Self {
                device_session_id,
                session_generation,
                action: Action::Update(Update::Check),
            },
            UpdateRequest::Start {
                device_session_id,
                session_generation,
                offer_id,
                reset_settings,
                settings_copy,
            } => Self {
                device_session_id,
                session_generation,
                action: Action::Update(Update::Start {
                    offer_id,
                    reset_settings,
                    settings_copy,
                }),
            },
        }
    }
}
impl From<Request<Reset>> for Request<Action> {
    fn from(r: Request<Reset>) -> Self {
        Self {
            device_session_id: r.device_session_id,
            session_generation: r.session_generation,
            action: Action::Reset(r.action),
        }
    }
}
impl From<BackupRequest> for Request<Action> {
    fn from(r: BackupRequest) -> Self {
        let (device_session_id, session_generation, action) = match r {
            BackupRequest::Check {
                device_session_id,
                session_generation,
            } => (device_session_id, session_generation, Backup::Check),
            BackupRequest::List {
                device_session_id,
                session_generation,
            } => (
                device_session_id,
                session_generation,
                Backup::Local(LocalBackup::List {}),
            ),
            BackupRequest::Create {
                device_session_id,
                session_generation,
            } => (device_session_id, session_generation, Backup::Create),
            BackupRequest::Inspect {
                device_session_id,
                session_generation,
                backup_id,
            } => (
                device_session_id,
                session_generation,
                Backup::Local(LocalBackup::Inspect { backup_id }),
            ),
            BackupRequest::Delete {
                device_session_id,
                session_generation,
                backup_id,
                confirm_delete,
            } => (
                device_session_id,
                session_generation,
                Backup::Local(LocalBackup::Delete {
                    backup_id,
                    confirm_delete,
                }),
            ),
        };
        Self {
            device_session_id,
            session_generation,
            action: Action::Backup(action),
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
            Restore::Compare {
                device_session_id,
                session_generation,
                backup_id,
            } => Self {
                device_session_id,
                session_generation,
                action: Action::Compare(backup_id),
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
        let mut data = json!({"topics":matches});
        if request.tour {
            data["tour"] = crate::app::ak820_tour_steps(lang)
                .into_iter()
                .map(|(title, text)| json!({"title":title,"text":text}))
                .collect();
        }
        let mut reply = self.result(data);
        reply["evidence"] = json!("local_help");
        reply
    }

    pub(super) async fn backup(&self, input: BackupInput) -> Value {
        match input {
            BackupInput::Session(request) => self.maintenance(request.into()).await,
            BackupInput::Local(action) => {
                self.work(move |_, s| {
                    let mut reply = match local_backup(s, &action) {
                        Ok(data) => envelope(s, "ok", data, None),
                        Err(error) => envelope(s, "failed", Value::Null, Some(error)),
                    };
                    if !s.mock {
                        reply["evidence"] = json!("local_backup");
                    }
                    reply
                })
                .await
            }
        }
    }

    pub(super) async fn maintenance(&self, request: Request<Action>) -> Value {
        let stage = match &request.action {
            Action::Update(Update::Start { .. }) => "updating",
            Action::Backup(Backup::Create) => "backing_up",
            Action::Compare(_) => "comparing",
            Action::Restore(Some(_)) => "restoring",
            Action::Reset(Reset::Start) => "resetting",
            Action::Reset(Reset::ClearInterruptedMacros) => "clearing_macros",
            _ => {
                return self
                    .work(move |e, s| e.with_device(s, |e, s| e.maintenance(s, request)))
                    .await
            }
        };
        if !self.inner.control {
            return self.error(
                "authorization_denied",
                "Device control requires --mcp-access=control",
            );
        }
        // A large restore can require hundreds of individually verified writes,
        // each with a full settings readback. The hold and packet timeouts stay short.
        let timeout = match request.action {
            Action::Restore(Some(_)) => Duration::from_secs(1800),
            _ => Duration::from_secs(300),
        };
        self.start_operation(stage, timeout, move |e, s| {
            e.with_device(s, |e, s| e.maintenance(s, request))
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
    } else if matches!(
        op["stage"].as_str(),
        Some("restoring" | "resetting" | "clearing_macros")
    ) {
        let phase = match p {
            0..=9 => "checking",
            10..=19 => "backup",
            20 => "physical_hold",
            21..=29 => "confirming",
            30..=94 => "writing",
            _ => "verifying",
        };
        op["progress"] = json!({"phase":phase,"percent":p.min(100)});
        if p == 20 {
            op["progress"]["hold"] = hold_instructions();
            op["progress"]["hold"]["remaining_ms"] = json!(s.hold.remaining_ms());
        }
    } else if op["stage"] == "backing_up" || op["stage"] == "comparing" {
        op["progress"] = json!({"percent":p.min(100)});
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

/// The same lock guards ak820_operation.cancel. After this point a standalone
/// backup must finish publication and validation, even if the client leaves.
pub(super) fn begin_backup_publication(s: &Shared) -> Result<(), Error> {
    let mut cache = s.cached.lock().unwrap();
    check_cancel(s)?;
    let (_, op) = cache.operations.last_mut().ok_or(UNAVAILABLE)?;
    if op["state"] != "running" || op["stage"] != "backing_up" || op["cancellable_now"] != true {
        return Err(UNAVAILABLE);
    }
    op["cancellable_now"] = json!(false);
    Ok(())
}

/// This is the only bridge from a read-only check to a start. A new
/// negative answer always clears the old offer, including on network errors.
pub(super) fn publish_update(
    slot: &mut Option<Arc<ak820_update::Offer>>,
    source: &ak820_update::Source,
    response: Result<Arc<ak820_update::Offer>, ak820_update::Issue>,
) -> Value {
    *slot = None;
    let mut answer = json!({"available":response.is_ok(),"release":source.tag,"target":null,
        "synthetic":false,"requires_control":true,"physical_confirmation":hold_instructions()});
    match response {
        Ok(offer) => {
            answer["target"] = json!(offer.target());
            answer["release_notes_url"] = json!(ak820_update::release_notes_url(offer.target()));
            answer["offer_id"] = json!(offer.id());
            answer["reset_settings"] = json!(offer.effect.reset());
            answer["settings_copy_choices"] = if offer.effect.reset() {
                json!(["choose_file", "skip"])
            } else {
                json!([])
            };
            answer["settings_reason"] = json!(offer.effect.code());
            answer["message"] = json!(offer.effect.message(false));
            answer["message_ru"] = json!(offer.effect.message(true));
            answer["offline"] = json!(offer.offline);
            answer["target_editor_supported"] = json!(offer.target_editable());
            answer["target_update_source_supported"] =
                json!(offer.target_update_source_supported());
            *slot = Some(offer);
        }
        Err(issue) => {
            answer["reason"] = json!(issue.code());
            answer["message"] = json!(issue.message(false));
            answer["message_ru"] = json!(issue.message(true));
        }
    }
    answer
}

pub(super) fn accept_update(
    slot: &mut Option<Arc<ak820_update::Offer>>,
    source: &ak820_update::Source,
    offer_id: &str,
    reset: bool,
) -> Result<Arc<ak820_update::Offer>, Error> {
    let offer = slot
        .take()
        .ok_or(("CHECK_REQUIRED", "Check the keyboard update first"))?;
    if &offer.source != source || offer_id != offer.id() || reset != offer.effect.reset() {
        return Err((
            "OFFER_CHANGED",
            "Check again and confirm the exact effect on settings",
        ));
    }
    Ok(offer)
}

fn update_evidence(reply: &mut Value, activity: super::super::boundary::InstallActivity) {
    let verified = reply["status"] == "ok" && activity.erase_requested;
    let readback = if verified {
        "verified"
    } else if activity.erase_requested {
        "unverified"
    } else {
        "not_requested"
    };
    reply["verification"]["full_rom_readback"] = json!(readback);
    reply["verification"]["nvm_readback"] = json!(readback);
    reply["verification"]["installer"] = json!({
        "control_requests": activity.control_requests,
        "handoff_requested": activity.handoff_requested,
        "erase_requested": activity.erase_requested,
        "accepted_blocks": activity.accepted_blocks,
    });
    if reply["error"].is_object() {
        // Closing the old session is required even on an ordinary preflight
        // cancellation. Only a failed handoff or later stage needs inspection.
        reply["error"]["recovery_required"] = json!(activity.handoff_requested);
    }
}

fn open_by_id(
    s: &Shared,
    root: &std::path::Path,
    id: &str,
) -> Result<(files::LoadedBackup, std::path::PathBuf), Error> {
    if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(("INVALID_ARGUMENT", "Use the exact backup ID"));
    }
    let history = files::scan_backup_history(root).map_err(|_| UNAVAILABLE)?;
    check_cancel(s)?;
    let mut matching = history
        .entries
        .into_iter()
        .filter(|e| e.settings_id.as_deref() == Some(id));
    let entry = matching.next().ok_or(UNAVAILABLE)?;
    if matching.next().is_some() {
        return Err(UNAVAILABLE);
    }
    let source = files::read_backup_auto(&entry.path, Some(id)).map_err(|_| UNAVAILABLE)?;
    check_cancel(s)?;
    Ok((source, entry.path))
}

fn local_backup(s: &Shared, action: &LocalBackup) -> Result<Value, Error> {
    if !s.control {
        return Err(("authorization_denied", "Control access is required"));
    }
    if s.mock {
        return Err(NOT_AUTHORIZED);
    }
    check_cancel(s)?;
    let root = crate::app::ak820_configured_backup_folder().ok_or(UNAVAILABLE)?;
    match action {
        LocalBackup::List {} => {
            if crate::app::ak820_default_backup_folder().as_ref() == Some(&root)
                && matches!(root.try_exists(), Ok(false))
            {
                return Ok(json!({"backups":[], "update_copies":[]}));
            }
            let mut history = files::scan_backup_history(&root).map_err(|_| UNAVAILABLE)?;
            check_cancel(s)?;
            history
                .entries
                .sort_by(|a, b| b.created_utc.cmp(&a.created_utc));
            let mut backups = Vec::new();
            let mut update_copies = Vec::new();
            let mut interrupted = Vec::new();
            for entry in history.entries {
                if let Some(id) = entry.settings_id {
                    backups.push(json!({"backup_id":id, "created_utc":entry.created_utc}));
                } else if entry.interrupted_macros {
                    interrupted.push(json!({"created_utc":entry.created_utc}));
                } else {
                    update_copies.push(json!({"created_utc":entry.created_utc}));
                }
            }
            let mut result = json!({"backups":backups, "update_copies":update_copies});
            if !interrupted.is_empty() {
                result["interrupted_macro_copies"] = json!(interrupted);
            }
            Ok(result)
        }
        LocalBackup::Inspect { backup_id: id } => {
            let (source, _) = open_by_id(s, &root, id)?;
            let identity = &source.archive().source;
            Ok(json!({
                "backup_id":id, "created_utc":source.archive().manifest["created_utc"],
                "validated":true, "schema":identity.schema, "ihx_sha256":identity.ihx_sha256,
                "packed_code_sha256":identity.code_sha256, "definition_sha256":identity.definition_sha256,
                "layers":6, "keys":83, "encoder_assignments":12, "macro_slots":16,
                "includes_direct_palette":false
            }))
        }
        LocalBackup::Delete {
            backup_id: id,
            confirm_delete,
        } => {
            if !confirm_delete {
                return Err((
                    "INVALID_ARGUMENT",
                    "Confirm deletion of the selected backup",
                ));
            }
            let (_, path) = open_by_id(s, &root, id)?;
            // Reopen under the same identity and remove only the validated archive.
            files::delete_validated_archive(&path, id).map_err(|_| UNAVAILABLE)?;
            Ok(json!({"backup_id":id, "deleted":true}))
        }
    }
}

impl Engine {
    pub(super) fn maintenance(&mut self, s: &Shared, request: Request<Action>) -> Value {
        let repair = matches!(request.action, Action::Reset(_))
            && self
                .hid
                .as_ref()
                .and_then(|h| h.ak820_interrupted_macros())
                .is_some();
        let ready = if (matches!(request.action, Action::Update(_)) || repair) && !s.mock {
            self.require_live_session(&request.device_session_id, request.session_generation)
        } else {
            self.require_session(&request.device_session_id, request.session_generation)
        };
        let result = ready.and_then(|_| {
            if self.desktop.as_ref().is_some_and(|d| d.continuous)
                && !matches!(request.action, Action::Update(Update::Check))
            {
                return Err((
                    "DEVICE_BUSY",
                    "Stop desktop lighting playback before maintenance",
                ));
            }
            self.run_maintenance(s, &request.action)
        });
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
            if matches!(request.action, Action::Backup(Backup::Local(_))) {
                reply["evidence"] = json!("local_backup");
            }
            reply["verification"]["setters_sent"] = json!(super::super::boundary::attempts());
            if matches!(request.action, Action::Update(Update::Start { .. })) {
                update_evidence(&mut reply, super::super::boundary::install_activity());
            } else if matches!(
                request.action,
                Action::Reset(Reset::Start | Reset::ClearInterruptedMacros)
                    | Action::Compare(_)
                    | Action::Restore(Some(_))
                    | Action::Backup(Backup::Create)
            ) {
                if reply["status"] == "ok" {
                    reply["verification"]["nvm_readback"] = json!("verified");
                } else if reply["verification"]["setters_sent"].as_u64().unwrap_or(0) > 0 {
                    reply["verification"]["nvm_readback"] = json!("unverified");
                }
            }
        }
        reply
    }

    fn run_update(&mut self, s: &Shared, action: &Update) -> Result<Value, Error> {
        if s.mock {
            return match action {
                Update::Check => Ok(
                    json!({"available":false,"synthetic":true,"release":current::RELEASE,
                    "target":null,"reason":"no_approved_operation","requires_control":true,
                    "physical_confirmation":hold_instructions()}),
                ),
                _ => Err(NOT_AUTHORIZED),
            };
        }
        let hid = self.hid.as_ref().ok_or(STOPPED)?;
        let Some(source) = hid.ak820_update_source().filter(|_| {
            hid.is_transport_available()
                && self
                    .keyboard
                    .device
                    .as_ref()
                    .is_some_and(|dev| hid.is_bound_to(dev))
        }) else {
            self.stop_session(s);
            return Err(STOPPED);
        };
        let Update::Start {
            offer_id,
            reset_settings,
            settings_copy,
        } = action
        else {
            let response = ak820_update::check(&source, &s.cancel);
            return Ok(publish_update(&mut self.update, &source, response));
        };
        if !s.control || !hid.ak820_update_control() {
            return Err(("authorization_denied", "Control access is required"));
        }
        let offer = accept_update(&mut self.update, &source, offer_id, *reset_settings)?;
        let selection = update_copy_decision(offer.effect.reset(), *settings_copy)?;
        let path = if selection {
            check_cancel(s)?;
            let selected = crate::app::ak820_preferences_api::choose_update_report(&s.cancel)
                .map_err(|_| {
                    match check_cancel(s) {
                        Err(error) => error,
                        Ok(()) => (
                            "DIALOG_UNAVAILABLE",
                            "Could not open the local settings report dialog",
                        ),
                    }
                })?;
            check_cancel(s)?;
            Some(selected.ok_or(CANCELLED)?)
        } else {
            None
        };
        let copy = ak820_update::InstallCopy::once(path);
        let observation = crate::app::read_release_observation()
            .map_err(|_| {
                (
                    "RELEASE_UNAVAILABLE",
                    "Could not check the local release status",
                )
            })?
            .unwrap_or_default();
        check_cancel(s)?;
        // Playback cannot run alongside this worker. Retire its last
        // restore token without sending another lighting command.
        self.keyboard.stream = None;
        let result = ak820_update::run(
            hid,
            &offer,
            &copy,
            &observation,
            &s.cancel,
            &s.progress,
            &s.hold,
        );
        self.stop_session(s);
        match result {
            Ok(()) => Ok(
                json!({"version":offer.target(),"settings":if offer.effect.reset(){"reset"}else{"preserved"},
                "reset_settings":offer.effect.reset(),"settings_reason":offer.effect.code(),"session":"stopped"}),
            ),
            Err(Failure::Cancelled) => Err(CANCELLED),
            Err(Failure::Timeout) => Err(("TIMEOUT", Failure::Timeout.message(false))),
            Err(Failure::Release(issue)) => Err(("OFFER_CHANGED", issue.message(false))),
            Err(Failure::Safety) => Err(("UPDATE_STOPPED", "Could not save the settings report. Check the update again and choose a new path or explicitly start without a backup.")),
            Err(failure) => Err(("UPDATE_STOPPED", failure.message(false))),
        }
    }

    fn repair_macros(
        &mut self,
        s: &Shared,
        plan: Arc<crate::ak820_restore_plan::RestorePlan>,
    ) -> Result<Value, Error> {
        if !s.control || s.mock {
            return Err(("authorization_denied", "Control access is required"));
        }
        let hid = self.hid.as_ref().ok_or(STOPPED)?;
        if !hid.ak820_update_control()
            || self.keyboard.stream.is_some()
            || !self
                .keyboard
                .device
                .as_ref()
                .is_some_and(|dev| hid.is_bound_to(dev))
        {
            return Err(STOPPED);
        }
        check_cancel(s)?;
        let root = crate::app::ak820_configured_backup_folder().ok_or(UNAVAILABLE)?;
        let op =
            crate::app::ak820_restore_request::PreparedRestore::interrupted_macros(plan, &root);
        if let Err(error) = op.run(hid, &s.cancel, &s.progress, &s.hold) {
            self.stop_session(s);
            return Err(maintenance_failure(&error));
        }
        if self.refresh_settings(s).is_err() {
            self.stop_session(s);
            return Err(STOPPED);
        }
        self.clear_edit_history();
        if let Some(session) = &mut s.cached.lock().unwrap().session {
            session["settings_ready"] = json!(true);
            session["allowed_operations"] = json!(self.read_sections());
            session["state"] = json!("ready");
        }
        Ok(
            json!({"changed":true, "settings":"verified", "session":"ready",
            "factory_reset":false, "cleared":["macros"], "memory_copy":true}),
        )
    }

    fn run_maintenance(&mut self, s: &Shared, action: &Action) -> Result<Value, Error> {
        if let Action::Update(action) = action {
            return self.run_update(s, action);
        }
        if let Action::Reset(reset) = action {
            if let Some(plan) = self
                .hid
                .as_ref()
                .and_then(|hid| hid.ak820_interrupted_macros())
            {
                return match reset {
                    Reset::Check => Ok(json!({"available":false,"reason":"interrupted_macros",
                        "repair":{"action":"clear_interrupted_macros", "available":s.control && !s.mock,
                            "clears":["macros"], "memory_copy":true, "restorable":false},
                        "requires_control":true, "changes_firmware":false,
                        "physical_confirmation":hold_instructions()})),
                    Reset::Start => Err((
                        "INTERRUPTED_MACROS",
                        "Clear the interrupted macros before a full reset",
                    )),
                    Reset::ClearInterruptedMacros => self.repair_macros(s, plan),
                };
            }
            if matches!(reset, Reset::ClearInterruptedMacros) {
                return Err((
                    "NO_INTERRUPTED_MACROS",
                    "No verified interrupted upload in this session",
                ));
            }
        }
        let image = ImageContract::CurrentMain;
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
        let eligible = !s.mock
            && image.backup_authorized()
            && self
                .hid
                .as_ref()
                .is_some_and(|h| h.ak820_saved_writes_allowed());
        if matches!(
            action,
            Action::Backup(Backup::Check) | Action::Restore(None) | Action::Reset(Reset::Check)
        ) {
            let reason = if s.mock {
                Some("no_approved_operation")
            } else if !s.control {
                Some("control_required")
            } else if !eligible {
                Some("unsupported_image")
            } else if self.keyboard.stream.is_some() {
                Some("lighting_active")
            } else {
                None
            };
            let mut state = json!({"available":reason.is_none(), "release":current::RELEASE,
                "synthetic":s.mock, "requires_control":true, "reason":reason});
            if !matches!(action, Action::Backup(_)) {
                state["physical_confirmation"] = hold_instructions();
                state["safety_backup"] = json!(true);
            }
            if matches!(action, Action::Reset(_)) {
                state["resets"] = json!([
                    "keys",
                    "encoder",
                    "layout",
                    "macros",
                    "combos",
                    "tap_dance",
                    "key_overrides",
                    "alt_repeat",
                    "settings",
                    "saved_lighting"
                ]);
                state["changes_firmware"] = json!(false);
            }
            return Ok(state);
        }
        if s.mock {
            return Err(NOT_AUTHORIZED);
        }
        if !s.control {
            return Err(("authorization_denied", "Control access is required"));
        }
        if !eligible {
            return Err(NOT_AUTHORIZED);
        }
        if self.keyboard.stream.is_some() {
            return Err(("LIGHTING_ACTIVE", "End the live lighting preview first"));
        }
        if let Action::Backup(Backup::Local(action)) = action {
            return local_backup(s, action);
        }
        let root = crate::app::ak820_configured_backup_folder().ok_or(UNAVAILABLE)?;
        check_cancel(s)?;
        let hid = self.hid.as_ref().ok_or(STOPPED)?;
        let source = match action {
            Action::Compare(id) | Action::Restore(Some(id)) => Some(open_by_id(s, &root, id)?),
            _ => None,
        };
        crate::app::ensure_ak820_backup_folder(&root).map_err(|_| UNAVAILABLE)?;
        check_cancel(s)?;
        let scratch = AtomicU32::new(0);
        let resetting = matches!(action, Action::Reset(Reset::Start));
        let progress = if (source.is_some() && !matches!(action, Action::Compare(_))) || resetting {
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
        if source.is_some() || resetting {
            use crate::app::ak820_restore_request::PreparedRestore;
            let file = source.as_ref().map(|(file, _)| file);
            if file.is_some_and(|file| file.archive().source != *capture.identity()) {
                return Err(NOT_AUTHORIZED);
            }
            let plan =
                crate::ak820_restore_plan::plan_for_capture(&capture, file).map_err(|_| {
                    (
                        "INCOMPATIBLE_SETTINGS",
                        "The saved settings cannot be applied to this keyboard",
                    )
                })?;
            if let Action::Compare(id) = action {
                check_cancel(s)?;
                return Ok(json!({
                    "backup_id":id, "different":!plan.steps().is_empty(), "sections":plan.changed_sections(),
                }));
            }
            if plan.steps().is_empty() {
                return Ok(json!({"changed":false,"settings":"verified"}));
            }
            let operation = if let Some((source, path)) = source {
                PreparedRestore::new(Arc::new(plan), source, path, &root)
            } else {
                PreparedRestore::factory_defaults(Arc::new(plan), capture.profile(), &root)
            }
            .map_err(|_| UNAVAILABLE)?;
            let result = operation.run(hid, &s.cancel, &s.progress, &s.hold);
            if let Err(error) = result {
                self.stop_session(s);
                return Err(maintenance_failure(&error));
            }
            if self.refresh_settings(s).is_err() {
                self.stop_session(s);
                return Err(STOPPED);
            }
            self.clear_edit_history();
            return Ok(
                json!({"changed":true,"settings":"verified","session":"ready",
                "safety_backup_id": operation.safety_id(),"factory_reset":resetting}),
            );
        }
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
        begin_backup_publication(s)?;
        let archive = files::publish_validated_archive(
            &root.join(format!("ak820-{stamp}")),
            capture.profile(),
            capture.files(),
        )
        .map_err(|_| UNAVAILABLE)?;
        Ok(json!({"backup_id":archive.manifest_sha256}))
    }
}

fn update_copy_decision(reset: bool, choice: Option<SettingsCopy>) -> Result<bool, Error> {
    match (reset, choice) {
        (true, Some(SettingsCopy::ChooseFile)) => Ok(true),
        (true, Some(SettingsCopy::Skip)) | (false, None) => Ok(false),
        (true, None) => Err((
            "INVALID_ARGUMENT",
            "Choose settings_copy: choose_file or skip",
        )),
        (false, Some(_)) => Err((
            "INVALID_ARGUMENT",
            "settings_copy is only available for reset updates",
        )),
    }
}

#[cfg(test)]
mod update_copy_tests {
    use super::*;

    #[test]
    fn reset_requires_an_explicit_choice_and_preservation_needs_none() {
        assert_eq!(
            update_copy_decision(true, None).unwrap_err().0,
            "INVALID_ARGUMENT"
        );
        assert!(update_copy_decision(true, Some(SettingsCopy::ChooseFile)).unwrap());
        assert!(!update_copy_decision(true, Some(SettingsCopy::Skip)).unwrap());
        assert!(!update_copy_decision(false, None).unwrap());
        assert!(update_copy_decision(false, Some(SettingsCopy::Skip)).is_err());
    }

    #[test]
    fn update_request_rejects_paths_and_unknown_choices() {
        let base = json!({"action":"start", "device_session_id":"s", "session_generation":1,
            "offer_id":"offer", "reset_settings":true});
        for choice in ["skip", "choose_file"] {
            let mut input = base.clone();
            input["settings_copy"] = json!(choice);
            assert!(serde_json::from_value::<UpdateRequest>(input).is_ok());
        }
        for (field, value) in [
            ("path", json!("/tmp/report")),
            ("settings_copy", json!("/tmp/report")),
        ] {
            let mut input = base.clone();
            input[field] = value;
            assert!(serde_json::from_value::<UpdateRequest>(input).is_err());
        }
        assert!(serde_json::from_value::<UpdateRequest>(base).is_ok());
    }
}

#[cfg(test)]
mod update_tests {
    use super::super::super::boundary;
    use super::*;
    use crate::hid::hid_ak820::WireCommand;

    #[test]
    fn closing_a_session_is_not_itself_a_recovery_event_and_blocks_stay_private() {
        let _scope = boundary::ControlTrace::new(crate::hid::ReadOnlyHidSession::default());
        let reply = |ok: bool| {
            let mut r = if ok {
                json!({"status":"ok","error":null})
            } else {
                json!({"status":"failed","error":{"recovery_required":true}})
            };
            update_evidence(&mut r, boundary::install_activity());
            r
        };
        boundary::record_install(
            &WireCommand::Read {
                address: 0,
                count: 24,
            },
            true,
        );
        boundary::record_install(
            &WireCommand::Bind {
                id: "hidden".into(),
                confirmation: "hidden".into(),
            },
            true,
        );
        assert_eq!(boundary::attempts(), 0);
        for command in [
            WireCommand::Lock,
            WireCommand::StartHold,
            WireCommand::PollHold,
            WireCommand::CancelHold,
        ] {
            boundary::record_install(&command, true);
        }
        let cancelled = reply(false);
        assert_eq!(cancelled["error"]["recovery_required"], false);
        assert_eq!(
            cancelled["verification"]["full_rom_readback"],
            "not_requested"
        );
        assert_eq!(boundary::attempts(), 4);
        boundary::record_install(&WireCommand::Transition, true);
        assert_eq!(reply(false)["error"]["recovery_required"], true);
        boundary::record_install(
            &WireCommand::Loader {
                command: 2,
                checksum: 0,
            },
            true,
        );
        let block = WireCommand::Block {
            bytes: vec![0xa5; 64],
        };
        boundary::record_install(&block, true);
        boundary::record_install(&block, false);
        let failed = reply(false);
        assert_eq!(failed["verification"]["full_rom_readback"], "unverified");
        assert_eq!(failed["verification"]["installer"]["accepted_blocks"], 1);
        assert_eq!(failed["verification"]["installer"]["control_requests"], 8);
        assert!(!failed.to_string().contains("hidden"));
        assert!(!failed.to_string().contains("165,165"));
        assert_eq!(reply(true)["verification"]["nvm_readback"], "verified");
        {
            let _other = boundary::ControlTrace::new(crate::hid::ReadOnlyHidSession::default());
            assert_eq!(boundary::attempts(), 0);
            assert!(!boundary::install_activity().handoff_requested);
        }
        assert_eq!(boundary::attempts(), 8);
    }
}
