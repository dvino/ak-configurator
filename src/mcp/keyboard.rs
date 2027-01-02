//! Typed session operations. All commands execute on the same thread that
//! opened the selected endpoint. No operation accepts a USB path or raw packet.
use super::{envelope, Engine, Shared};
use crate::ak820::ImageContract;
use crate::ak820_os_indicator::{Scheduler as IndicatorSchedule, Settings as IndicatorSettings};
use crate::ak820_rgb::direct::Snapshot as Palette;
use crate::ak820_rgb_audio::{Capture, Colors, Display, Options};
use crate::ak820_rgb_scheduler::{Frame, FRAME_INTERVAL_MS, SUSPEND_GAP_MS};
use crate::ak820_rgb_source::Input;
use crate::hid::{Ak820RgbRestoreResult, Ak820RgbStream, Ak820RgbStreamResult};
use crate::mcp::boundary;
use chrono::Timelike;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

#[path = "history.rs"]
mod history;

#[derive(Default)]
pub(super) struct State {
    history: history::History,
    pub(super) observed: Option<crate::app::ak820_snapshot::Snapshot>,
    pub(super) device: Option<crate::device::Device>,
    pub(super) stream: Option<Ak820RgbStream>,
    simulated_palette: Option<Palette>,
    simulated_previous: Option<Palette>,
    simulated_unlocked: bool,
    simulated_previous_mode: Option<Value>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    device_session_id: String,
    session_generation: u64,
    command: Command,
    #[serde(skip)]
    #[schemars(skip)]
    shared: Option<Box<SharedLighting>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    UnlockStatus {},
    Lock {},
    Unlock {},
    Indicator {
        mode: crate::ak820_os_indicator::Mode,
    },
    /// Temporarily follow the active layout using the saved indicator settings.
    FollowLayout {
        duration_ms: u64,
    },
    Apply {
        edit: crate::ak820_edit::Edit,
    },
    /// Only revision and stack depths are returned, never saved values.
    History {},
    Undo {
        revision: u64,
    },
    Redo {
        revision: u64,
    },
    ReadPalette {},
    LoadPalette {
        preset: String,
    },
    ShowFrame {
        revision: u64,
        elapsed_ms: u64,
    },
    LightsOff {},
    Play {
        revision: u64,
        source: Source,
        duration_ms: u64,
        #[serde(default)]
        follow_layout: bool,
    },
    /// Update the visualizer without stopping audio capture or the test source.
    UpdateMusic {
        operation_id: String,
        playback_revision: u64,
        display: Display,
        colors: Colors,
        color: [u8; 3],
    },
    /// Keep a running play or follow_layout operation active for this many
    /// milliseconds from now. The remaining time may never exceed one hour.
    RenewPlayback {
        operation_id: String,
        playback_revision: u64,
        duration_ms: u64,
    },
    RestoreEffect {},
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Source {
    Scene {},
    Applications {},
    /// Play a mixed scene. Include exactly the external sources it uses.
    Layered {
        #[serde(default)]
        applications: bool,
        audio: Option<Options>,
        openrgb_port: Option<u16>,
    },
    SpectrumTest {
        #[serde(default)]
        options: Options,
    },
    SystemAudio {
        #[serde(default)]
        options: Options,
    },
    OpenRgb {
        port: u16,
    },
}

const MAX_PLAYBACK_MS: u64 = 3_600_000;

#[derive(Clone, Copy, serde::Serialize)]
struct Visuals {
    display: Display,
    colors: Colors,
    color: [u8; 3],
}

#[derive(Clone, Copy)]
pub(super) struct Playback {
    start: Instant,
    duration: Duration,
    revision: u64,
    music: Option<Visuals>,
}

// Both the worker and the control path must make the expiry decision
// while holding the same cache lock. Once expired a lease cannot be renewed.
fn active_playback(slot: &mut Option<Playback>, now: Instant) -> Option<&mut Playback> {
    if slot
        .as_ref()
        .is_some_and(|p| now.saturating_duration_since(p.start) >= p.duration)
    {
        *slot = None;
    }
    slot.as_mut()
}

// A single immutable render input for this operation. Never copy preferences,
// application discovery results or the client's undo history to the desktop.
enum SharedLighting {
    Frame(Frame),
    Play(
        crate::ak820_rgb_compositor::Scene,
        crate::ak820_rgb_apps::Rules,
    ),
}

#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Transfer {
    Frame(Vec<[u8; 3]>),
    Play {
        preset: String,
        rules: crate::ak820_rgb_apps::Rules,
    },
}

impl Request {
    pub(super) fn export_input(&self, editor: &crate::mcp::lighting::Editor) -> Option<Value> {
        let input = match &self.command {
            Command::ShowFrame {
                revision,
                elapsed_ms,
            } => Transfer::Frame(editor.device_frame(*revision, *elapsed_ms).ok()?.to_vec()),
            Command::Play {
                revision, source, ..
            } => {
                let (scene, rules) = editor.playback(*revision).ok()?;
                Transfer::Play {
                    preset: scene.encode_preset().ok()?,
                    rules: if matches!(
                        source,
                        Source::Applications {}
                            | Source::Layered {
                                applications: true,
                                ..
                            }
                    ) {
                        rules
                    } else {
                        Default::default()
                    },
                }
            }
            _ => return None,
        };
        serde_json::to_value(input).ok()
    }

    pub(super) fn attach_input(&mut self, input: Option<Value>) -> Option<()> {
        let input = input
            .map(serde_json::from_value::<Transfer>)
            .transpose()
            .ok()?;
        let shared = match (&self.command, input) {
            (Command::ShowFrame { .. }, Some(Transfer::Frame(colors))) => {
                let frame: Frame = colors.try_into().ok()?;
                crate::ak820_rgb::validate_frame(&frame).ok()?;
                SharedLighting::Frame(frame)
            }
            (Command::Play { .. }, Some(Transfer::Play { preset, rules })) => {
                rules.compile().ok()?;
                SharedLighting::Play(
                    crate::ak820_rgb_compositor::Scene::decode_preset(&preset).ok()?,
                    rules,
                )
            }
            (Command::ShowFrame { .. } | Command::Play { .. }, _) => return None,
            (_, None) => return Some(()),
            _ => return None,
        };
        self.shared = Some(Box::new(shared));
        Some(())
    }
}

impl Request {
    /// Playback owns the only device worker. Only bounded visual controls and
    /// lease renewal can be queued here, under the operation status lock.
    pub(super) fn playback_control(&self, s: &Shared) -> Option<Value> {
        let (id, revision) = match &self.command {
            Command::UpdateMusic {
                operation_id,
                playback_revision,
                ..
            }
            | Command::RenewPlayback {
                operation_id,
                playback_revision,
                ..
            } => (operation_id, *playback_revision),
            _ => return None,
        };
        let mut cache = s.cached.lock().unwrap();
        let error = |code: &str, message: &str| {
            Some(envelope(s, "failed", Value::Null, Some((code, message))))
        };
        if !s.control {
            return error(
                "authorization_denied",
                "Device control requires --mcp-access=control",
            );
        }
        if !cache.session.as_ref().is_some_and(|session| {
            session["device_session_id"] == self.device_session_id
                && session["session_generation"] == self.session_generation
                && session["state"] == "ready"
        }) {
            return error(
                "SESSION_STALE",
                "The session or generation is no longer current",
            );
        }
        if s.cancel.load(Ordering::Acquire)
            || !cache.operations.last().is_some_and(|(key, op)| {
                key == id
                    && op["state"] == "running"
                    && matches!(op["stage"].as_str(), Some("playing" | "following_layout"))
            })
        {
            return error(
                "PLAYBACK_INACTIVE",
                "Wait for the matching playback operation to be running",
            );
        }
        let now = Instant::now();
        let Some(active) = active_playback(&mut cache.playback, now) else {
            return error("PLAYBACK_INACTIVE", "Playback is no longer active");
        };
        let elapsed = now.saturating_duration_since(active.start);
        if active.revision != revision {
            return error("PLAYBACK_STALE", "Read the current playback revision");
        }
        let Some(next) = revision.checked_add(1) else {
            return error("REVISION_EXHAUSTED", "Start a new playback operation");
        };
        match self.command {
            Command::UpdateMusic {
                display,
                colors,
                color,
                ..
            } => {
                if active.music.is_none() {
                    return error(
                        "INVALID_LIGHTING",
                        "Only an active music source has visualizer controls",
                    );
                }
                active.music = Some(Visuals {
                    display,
                    colors,
                    color,
                });
            }
            Command::RenewPlayback { duration_ms, .. } => {
                if !(100..=MAX_PLAYBACK_MS).contains(&duration_ms) {
                    return error(
                        "INVALID_ARGUMENT",
                        "Choose a remaining time from 100 to 3600000 milliseconds",
                    );
                }
                let duration = elapsed + Duration::from_millis(duration_ms);
                if duration <= active.duration {
                    return error(
                        "INVALID_ARGUMENT",
                        "A renewal must extend the current playback time",
                    );
                }
                active.duration = duration;
            }
            _ => unreachable!(),
        }
        active.revision = next;
        let mut reply = envelope(
            s,
            "ok",
            json!({"operation_id":id,"playback_revision":next,"queued":true,
            "duration_ms":active.duration.as_millis(),"device_session_id":self.device_session_id,"session_generation":self.session_generation}),
            None,
        );
        if !s.mock {
            reply["evidence"] = json!("local_playback_control");
        }
        Some(reply)
    }

    pub(super) fn read_only(&self) -> bool {
        matches!(
            self.command,
            Command::UnlockStatus {} | Command::ReadPalette {} | Command::History {}
        )
    }
    pub(super) fn stage(&self) -> &'static str {
        match self.command {
            Command::Unlock {} => "awaiting_physical_hold",
            Command::Lock {} | Command::UnlockStatus {} => "checking_lock",
            Command::Indicator { .. } | Command::FollowLayout { .. } => "indicator",
            Command::Apply { .. }
            | Command::History {}
            | Command::Undo { .. }
            | Command::Redo { .. } => "checking_edit",
            Command::ReadPalette {} => "reading_palette",
            Command::LoadPalette { .. } => "loading_palette",
            Command::ShowFrame { .. } | Command::Play { .. } | Command::LightsOff {} => "lighting",
            Command::UpdateMusic { .. } | Command::RenewPlayback { .. } => "playback_control",
            Command::RestoreEffect {} => "restoring_effect",
        }
    }
    pub(super) fn timeout(&self) -> Duration {
        match self.command {
            Command::Play { duration_ms, .. } | Command::FollowLayout { duration_ms } => {
                Duration::from_millis(duration_ms.min(MAX_PLAYBACK_MS) + 10_000)
            }
            Command::Unlock {} => Duration::from_secs(65),
            _ => Duration::from_secs(120),
        }
    }
}

struct Failure {
    code: &'static str,
    text: &'static str,
    stop: bool,
}
type Result<T> = std::result::Result<T, Failure>;
fn deny(code: &'static str, text: &'static str) -> Failure {
    Failure {
        code,
        text,
        stop: false,
    }
}
fn failed() -> Failure {
    Failure {
        code: "DEVICE_ERROR",
        text: "Device operation stopped. Close the session and read again before continuing.",
        stop: true,
    }
}
fn cancelled() -> Failure {
    deny("CANCELLED", "Stopped without automatic retry or restore")
}
fn revision() -> Failure {
    deny(
        "INVALID_LIGHTING",
        "Check the scene, revision and selected source",
    )
}
fn progress(s: &Shared, stage: &str, detail: Value) {
    if let Some((_, operation)) = s.cached.lock().unwrap().operations.last_mut() {
        if operation["state"] == "running" {
            operation["stage"] = json!(stage);
            operation["progress"] = detail;
            operation["lease_held"] = json!(!s.mock);
        }
    }
}
fn check(s: &Shared) -> Result<()> {
    if s.cancel.load(Ordering::Acquire) {
        return Err(cancelled());
    }
    boundary::check().map_err(|_| Failure {
        code: "TIMEOUT",
        text: "Operation deadline exceeded",
        stop: true,
    })
}
impl Engine {
    pub(super) fn capabilities(&self, s: &Shared) -> Value {
        let full = self.snapshot.is_some() && !self.stopped;
        let control = full && s.control;
        let saved = control
            && self
                .hid
                .as_ref()
                .is_some_and(|h| h.ak820_saved_writes_allowed());
        json!({"settings_ready":full,"reads":self.read_sections(),"writes":saved,"unlock":control && !s.mock,
            "control":s.control,"current_only":true,"synthetic":s.mock,"simulated_edits":control && s.mock,
            "direct_v1":full,"volatile_lighting":control,"indicator":control,"follow_layout":control,
            "backup":saved, "restore":saved, "factory_reset":saved,
            "clear_interrupted_macros": s.control && !s.mock && !self.stopped
                && self.hid.as_ref().is_some_and(|hid| hid.ak820_update_control() && hid.ak820_interrupted_macros().is_some()),
            "update":s.control && !s.mock && !self.stopped && self.update.is_some(),
            "update_check":!s.mock && !self.stopped && self.hid.as_ref().is_some_and(|h| h.ak820_update_source().is_some()),
            "physical_behavior_validated":false})
    }

    pub(super) fn require_session(
        &self,
        id: &str,
        generation: u64,
    ) -> std::result::Result<(), (&'static str, &'static str)> {
        self.require_live_session(id, generation)?;
        if self.snapshot.is_none() {
            return Err(("FULL_READ_REQUIRED", "Open a session with load=full first"));
        }
        Ok(())
    }
    pub(super) fn require_live_session(
        &self,
        id: &str,
        generation: u64,
    ) -> std::result::Result<(), (&'static str, &'static str)> {
        if self.session.as_deref() != Some(id) || generation != self.generation {
            return Err((
                "SESSION_STALE",
                "The session or generation is no longer current",
            ));
        }
        if self.stopped {
            return Err((
                "SESSION_STOPPED",
                "Close this session before reading the keyboard again",
            ));
        }
        Ok(())
    }
    pub(super) fn clear_edit_history(&mut self) {
        self.keyboard.history.invalidate();
        self.keyboard.observed = None;
    }

    pub(super) fn stop_session(&mut self, s: &Shared) {
        self.clear_edit_history();
        self.stopped = true;
        self.update = None;
        self.keyboard.stream = None;
        self.snapshot = None;
        if let Some(session) = s.cached.lock().unwrap().session.as_mut() {
            session["state"] = json!("stopped");
            session["settings_ready"] = json!(false);
            session["allowed_operations"] = json!([]);
        }
    }
    pub(super) fn keyboard_request(&mut self, s: &Shared, request: Request) -> Value {
        let stage = request.stage();
        if let Err(error) =
            self.require_session(&request.device_session_id, request.session_generation)
        {
            return envelope(s, "failed", Value::Null, Some(error));
        }
        if !request.read_only() && !s.control {
            return envelope(
                s,
                "failed",
                Value::Null,
                Some(("authorization_denied", "Control access is required")),
            );
        }
        if !s.mock
            && !self.hid.as_ref().is_some_and(|h| {
                h.ak820_image() == Some(ImageContract::CurrentMain) && h.ak820_editing_ready()
            })
        {
            self.stop_session(s);
            return envelope(
                s,
                "failed",
                Value::Null,
                Some(("SESSION_STOPPED", "Verified keyboard state is unavailable")),
            );
        }
        let physical_hold = matches!(&request.command, Command::Unlock {});
        let persistent = matches!(&request.command, Command::Apply { edit } if !edit.volatile())
            || matches!(
                &request.command,
                Command::Undo { .. } | Command::Redo { .. }
            );
        progress(s, stage, json!({}));
        let result = check(s)
            .and_then(|_| self.run_keyboard(s, request.command, request.shared.map(|v| *v)));
        let sent = boundary::attempts();
        let mut reply = match result {
            Ok(data) => envelope(s, "ok", data, None),
            Err(mut error) => {
                if error.stop || self.hid.as_ref().is_some_and(|h| !h.ak820_editing_ready()) {
                    self.stop_session(s);
                }
                if error.stop && s.cancel.load(Ordering::Acquire) && !physical_hold {
                    error = cancelled();
                }
                let mut value = envelope(
                    s,
                    if error.code == "CANCELLED" {
                        "cancelled"
                    } else {
                        "failed"
                    },
                    Value::Null,
                    Some((error.code, error.text)),
                );
                value["error"]["stage"] = json!(stage);
                value["error"]["details"] =
                    json!({"session_stopped":self.stopped,"partial_change_possible":sent>0});
                value
            }
        };
        reply["verification"]["setters_sent"] = json!(sent);
        reply["verification"]["nvm_readback"] = json!(if persistent && !s.mock && sent > 0 {
            if reply["status"] == "ok" {
                "verified"
            } else {
                "unknown"
            }
        } else {
            "not_requested"
        });
        reply["image"] = self.image.clone();
        reply["device_session_id"] = json!(request.device_session_id);
        reply["session_generation"] = json!(self.generation);
        if s.mock && reply["data"].is_object() {
            reply["data"]["synthetic"] = json!(true);
        }
        reply
    }

    fn run_keyboard(
        &mut self,
        s: &Shared,
        command: Command,
        shared: Option<SharedLighting>,
    ) -> Result<Value> {
        if matches!(
            &command,
            Command::Apply {
                edit: crate::ak820_edit::Edit::Rgb { .. }
            } | Command::LoadPalette { .. }
                | Command::ShowFrame { .. }
                | Command::LightsOff {}
                | Command::Play { .. }
                | Command::RestoreEffect {}
        ) {
            self.require_idle_lighting()?;
        }
        match command {
            Command::Apply { edit } => self.apply_edit(s, edit),
            Command::History {} => Ok(self.keyboard.history.status()),
            Command::Undo { revision } => self.replay_edit(s, revision, false),
            Command::Redo { revision } => self.replay_edit(s, revision, true),
            Command::Lock {} | Command::Unlock {} | Command::UnlockStatus {} => {
                self.lock_command(s, command)
            }
            Command::Indicator { mode } => {
                if let Some(hid) = &self.hid {
                    hid.ak820_os_indicator_set(mode).map_err(|_| failed())?;
                }
                Ok(json!({"mode":mode,"volatile":true}))
            }
            Command::ReadPalette {} => {
                let snapshot = if let Some(hid) = &self.hid {
                    hid.ak820_direct_snapshot_with_cancel(&s.cancel)
                        .map_err(|_| failed())?
                } else {
                    self.simulated_palette()
                };
                let text = snapshot.encode().map_err(|_| failed())?;
                Ok(
                    json!({"preset":serde_json::from_str::<Value>(&text).map_err(|_|failed())?,"generation":snapshot.generation}),
                )
            }
            Command::LoadPalette { preset } => {
                let mut snapshot = Palette::decode(&preset)
                    .map_err(|_| deny("INVALID_LIGHTING", "Invalid Direct v1 palette"))?;
                self.keyboard.stream = None;
                self.keyboard.simulated_previous = None;
                self.keyboard.simulated_previous_mode = None;
                if let Some(hid) = &self.hid {
                    hid.ak820_restore_direct_palette_with_cancel(&snapshot, &s.cancel)
                        .map_err(|_| failed())?;
                } else {
                    let before = self.simulated_palette();
                    snapshot.generation = before.generation.wrapping_add(1);
                    snapshot.flags = before.flags;
                    self.keyboard.simulated_palette = Some(snapshot);
                }
                Ok(json!({"volatile":true,"mode_changed":false}))
            }
            Command::LightsOff {} => self.show(s, [[0; 3]; crate::ak820_rgb::LED_COUNT]),
            Command::ShowFrame {
                revision: rev,
                elapsed_ms,
            } => {
                let frame = match shared {
                    Some(SharedLighting::Frame(frame)) => frame,
                    _ => self
                        .lighting
                        .device_frame(rev, elapsed_ms)
                        .map_err(|_| revision())?,
                };
                self.show(s, frame)
            }
            Command::Play {
                revision,
                source,
                duration_ms,
                follow_layout,
            } => self.play(
                s,
                Some((revision, source, shared)),
                duration_ms,
                follow_layout,
            ),
            Command::FollowLayout { duration_ms } => self.play(s, None, duration_ms, true),
            Command::UpdateMusic { .. } | Command::RenewPlayback { .. } => Err(deny(
                "PLAYBACK_INACTIVE",
                "Use an active playback operation",
            )),
            Command::RestoreEffect {} => self.restore_effect(s),
        }
    }

    fn require_idle_lighting(&self) -> Result<()> {
        if self.desktop.as_ref().is_some_and(|d| d.continuous) {
            return Err(deny(
                "DEVICE_BUSY",
                "Stop desktop lighting playback before changing lighting",
            ));
        }
        Ok(())
    }

    fn lock_command(&mut self, s: &Shared, command: Command) -> Result<Value> {
        let mut stopped = None;
        let (unlocked, in_progress, keys) = if let Some(hid) = &self.hid {
            if matches!(command, Command::Unlock {} | Command::Lock {}) {
                hid.ak820_storage_check().map_err(|_| failed())?;
                let locked_keys = hid.ak820_lock_verified().map_err(|_| failed())?;
                if matches!(command, Command::Unlock {}) {
                    check(s)?;
                    hid.unlock_start().map_err(|_| failed())?;
                    use crate::ak820_update::{wait_for_hold, HoldExit};
                    let outcome = wait_for_hold(
                        &s.cancel,
                        || {
                            let (unlocked, active, count) =
                                hid.unlock_poll().map_err(|_| failed())?;
                            if active {
                                progress(
                                    s,
                                    "awaiting_physical_hold",
                                    json!({"keys":["Escape","Left Control"],"hold_ms":3000,"counter":count,"remaining_ms":u16::from(count)*100}),
                                );
                                return Ok(false);
                            }
                            if !unlocked || count != 0 {
                                return Err(failed());
                            }
                            if s.cancel.load(Ordering::Acquire) || boundary::request_expired() {
                                return Ok(false);
                            }
                            let (open, waiting, _) = hid
                                .get_unlock_status_with_progress()
                                .map_err(|_| failed())?;
                            if !open || waiting {
                                return Err(failed());
                            }
                            Ok(true)
                        },
                        || hid.ak820_lock_verified().map(|_| ()).map_err(|_| failed()),
                    )?;
                    stopped = match outcome {
                        HoldExit::Confirmed => None,
                        HoldExit::Cancelled => Some(deny(
                            "CANCELLED",
                            "Physical hold cancelled. Keyboard locked.",
                        )),
                        HoldExit::Expired => {
                            Some(deny("TIMEOUT", "The hold window expired. Keyboard locked."))
                        }
                    };
                    (outcome == HoldExit::Confirmed, false, locked_keys)
                } else {
                    (false, false, locked_keys)
                }
            } else {
                hid.get_unlock_status_with_progress()
                    .map_err(|_| failed())?
            }
        } else {
            if matches!(command, Command::Unlock {}) {
                self.keyboard.simulated_unlocked = true;
            }
            if matches!(command, Command::Lock {}) {
                self.keyboard.simulated_unlocked = false;
            }
            (
                self.keyboard.simulated_unlocked,
                false,
                vec![(0, 0), (0, 5)],
            )
        };
        let lock =
            json!({"unlocked":unlocked&&!in_progress,"in_progress":in_progress,"unlock_keys":keys});
        if let Some(settings) = self
            .snapshot
            .as_mut()
            .and_then(|v| v.section_mut("settings"))
        {
            settings["vial_lock"] = lock.clone();
        }
        if let Some(desktop) = &mut self.desktop {
            desktop.updates.lock = Some((unlocked && !in_progress, keys));
        }
        if let Some(error) = stopped {
            return Err(error);
        }
        Ok(lock)
    }

    fn apply_edit(&mut self, s: &Shared, edit: crate::ak820_edit::Edit) -> Result<Value> {
        edit.validate()
            .map_err(|_| deny("INVALID_EDIT", "Invalid action or value for 0.7.0-beta.1"))?;
        if edit.volatile() {
            if let Some(hid) = self.hid.as_ref() {
                edit.execute(hid, &s.cancel).map_err(|_| failed())?;
            }
            self.keyboard.stream = None;
            self.keyboard.simulated_previous = None;
            self.keyboard.simulated_previous_mode = None;
            edit.simulate(self.snapshot.as_mut().ok_or_else(failed)?)
                .map_err(|_| failed())?;
            if let Some(desktop) = &mut self.desktop {
                desktop.updates.preview = Some(edit);
            }
            return Ok(
                json!({"scope":if s.mock {"simulation"}else{"volatile"},"volatile":true,"readback":if s.mock {"model_only"}else{"verified"}}),
            );
        }
        self.record_edit(s, edit)
    }

    pub(super) fn refresh_settings(&mut self, s: &Shared) -> std::result::Result<(), ()> {
        let device = self.keyboard.device.as_ref().ok_or(())?;
        let hid = self.hid.take().ok_or(())?;
        let check = || boundary::check().map_err(|_| "stopped".into());
        let (owner, snapshot) = if let Some(desktop) = &mut self.desktop {
            // A passive refresh must not retire the client's last frame.
            // Restore still verifies the original token, mode and generation.
            if self.keyboard.stream.is_some() {
                hid.ak820_shared_frame_gap(true);
            }
            let (mut result, snapshot) =
                crate::app::ak820_snapshot::load_shared(device, hid, s.expose_bindings, check)
                    .map_err(|_| ())?;
            let owner = result
                .hid_device
                .take()
                .ok_or(())?
                .into_vial()
                .map_err(|_| ())?;
            owner.ak820_shared_frame_gap(desktop.continuous);
            desktop.updates.settings = Some(Box::new(result));
            (owner, snapshot)
        } else {
            crate::app::ak820_snapshot::load(device, hid, s.expose_bindings, check)
                .map_err(|_| ())?
        };
        self.hid = Some(owner);
        self.snapshot = Some(snapshot);
        if self.desktop.is_none() {
            self.keyboard.stream = None;
        }
        Ok(())
    }

    fn simulated_palette(&self) -> Palette {
        self.keyboard.simulated_palette.clone().unwrap_or(Palette {
            generation: 0,
            flags: 0,
            hsv: [[0; 3]; crate::ak820_rgb::LED_COUNT],
        })
    }

    fn set_cached_mode(&mut self, values: [u8; 6]) {
        if let Some(desktop) = &mut self.desktop {
            desktop.updates.preview = Some(crate::ak820_edit::Edit::Rgb {
                effect: u16::from_le_bytes([values[0], values[1]]),
                speed: values[2],
                hue: values[3],
                saturation: values[4],
                brightness: values[5],
                save: false,
            });
        }
        if let Some(rgb) = self.snapshot.as_mut().and_then(|v| v.section_mut("rgb")) {
            rgb["effect"] = json!(u16::from_le_bytes([values[0], values[1]]));
            for (name, value) in ["speed", "hue", "saturation", "brightness"]
                .iter()
                .zip(&values[2..])
            {
                rgb[*name] = json!(value);
            }
        }
    }

    fn show(&mut self, s: &Shared, frame: Frame) -> Result<Value> {
        check(s)?;
        crate::ak820_rgb::validate_frame(&frame).map_err(|_| revision())?;
        if let Some(hid) = &self.hid {
            let stream = self.keyboard.stream.take();
            match hid
                .ak820_stream_rgb_frame(&frame, stream.as_ref(), &s.cancel)
                .map_err(|_| failed())?
            {
                Ak820RgbStreamResult::Applied(owner) => {
                    self.set_cached_mode(owner.mode_values());
                    self.keyboard.stream = Some(owner);
                }
                Ak820RgbStreamResult::Cancelled => return Err(cancelled()),
                Ak820RgbStreamResult::OwnershipLost => {
                    return Err(deny(
                        "OWNERSHIP_LOST",
                        "Lighting was changed externally. Start again explicitly.",
                    ))
                }
            }
        } else {
            let old = self.simulated_palette();
            let rgb = self
                .snapshot
                .as_mut()
                .and_then(|v| v.section_mut("rgb"))
                .ok_or_else(failed)?;
            if self.keyboard.simulated_previous.is_none() {
                self.keyboard.simulated_previous = Some(old.clone());
                self.keyboard.simulated_previous_mode = Some(rgb.clone());
            }
            rgb["effect"] = json!(1);
            self.keyboard.simulated_palette = Some(Palette {
                generation: old.generation.wrapping_add(1),
                flags: 3,
                hsv: frame.map(crate::ak820_rgb::rgb_to_hsv),
            });
        }
        Ok(json!({"volatile":true,"frames":1,"restore_available":true}))
    }

    fn restore_effect(&mut self, s: &Shared) -> Result<Value> {
        let missing = || deny("NO_CAPTURE", "No retained lighting state in this session");
        if let Some(hid) = &self.hid {
            let stream = self.keyboard.stream.take().ok_or_else(missing)?;
            match hid
                .ak820_restore_rgb_stream(&stream, &s.cancel)
                .map_err(|_| failed())?
            {
                Ak820RgbRestoreResult::Restored(mode) => self.set_cached_mode(mode),
                Ak820RgbRestoreResult::Cancelled => return Err(cancelled()),
                Ak820RgbRestoreResult::Unavailable => return Err(missing()),
                Ak820RgbRestoreResult::OwnershipLost => {
                    return Err(deny(
                        "OWNERSHIP_LOST",
                        "Current lighting no longer matches the retained state",
                    ))
                }
            }
        } else {
            let mut original = self
                .keyboard
                .simulated_previous
                .take()
                .ok_or_else(missing)?;
            original.generation = self.simulated_palette().generation.wrapping_add(1);
            self.keyboard.simulated_palette = Some(original);
            let mode = self
                .keyboard
                .simulated_previous_mode
                .take()
                .ok_or_else(missing)?;
            *self
                .snapshot
                .as_mut()
                .and_then(|v| v.section_mut("rgb"))
                .ok_or_else(failed)? = mode;
        }
        Ok(json!({"volatile":true,"restored":true,"restore_available":false}))
    }

    fn play(
        &mut self,
        s: &Shared,
        lighting: Option<(u64, Source, Option<SharedLighting>)>,
        duration_ms: u64,
        follow_layout: bool,
    ) -> Result<Value> {
        if !(100..=MAX_PLAYBACK_MS).contains(&duration_ms) {
            return Err(deny(
                "INVALID_ARGUMENT",
                "Playback duration is 100..3600000 milliseconds",
            ));
        }
        let mut follower = if follow_layout {
            let settings = self
                .preferences
                .indicator(s.mock)
                .map_err(|_| deny("PREFERENCES_UNAVAILABLE", "Cannot load indicator settings"))?;
            if !settings.active() {
                return Err(deny(
                    "INDICATOR_DISABLED",
                    "Enable an input language option in preferences first",
                ));
            }
            Some(Follower::new(settings, s.mock, self.generation))
        } else {
            None
        };
        let mut lighting = if let Some((rev, source, shared)) = lighting {
            let (desktop, rules) = match shared {
                Some(SharedLighting::Play(scene, rules)) => (scene, rules),
                _ => self.lighting.playback(rev).map_err(|_| revision())?,
            };
            let input = match source {
                Source::Scene {} if desktop.feeds().any() => {
                    return Err(deny(
                        "INVALID_LIGHTING",
                        "Use layered playback and confirm the scene inputs",
                    ))
                }
                Source::Scene {} => Input::Scene,
                Source::Layered {
                    applications,
                    audio,
                    openrgb_port,
                } => {
                    use crate::ak820_rgb_source::{Grants, LiveFeeds};
                    if s.mock {
                        return Err(deny(
                            "SIMULATION_ONLY",
                            "Live inputs are disabled in the simulator",
                        ));
                    }
                    if applications && rules.entries.is_empty() {
                        return Err(deny("INVALID_LIGHTING", "Assign an application first"));
                    }
                    let book = applications
                        .then(|| rules.compile())
                        .transpose()
                        .map_err(|_| revision())?;
                    let needs = book
                        .as_ref()
                        .map_or_else(|| desktop.feeds(), |rules| rules.feeds(&desktop));
                    let grants = Grants {
                        audio,
                        port: openrgb_port,
                    };
                    if !needs.any() || !grants.permits(needs) {
                        return Err(deny(
                            "INVALID_LIGHTING",
                            "Confirm exactly the inputs used by the layers",
                        ));
                    }
                    let feeds = LiveFeeds::start(needs, &grants)
                        .map_err(|_| deny("SOURCE_UNAVAILABLE", "Cannot start layered inputs"))?;
                    match book {
                        Some(rules) => Input::Applications {
                            rules,
                            feeds: Some(feeds),
                            demo: false,
                            active: None,
                        },
                        None => Input::Layered(feeds),
                    }
                }
                Source::Applications {} => {
                    if rules.entries.is_empty() {
                        return Err(deny(
                            "INVALID_LIGHTING",
                            "Assign at least one app before starting",
                        ));
                    }
                    let rules = rules.compile().map_err(|_| revision())?;
                    if !s.mock && rules.feeds(&desktop).any() {
                        return Err(deny(
                            "INVALID_LIGHTING",
                            "Use layered playback and confirm the application inputs",
                        ));
                    }
                    Input::Applications {
                        rules,
                        feeds: None,
                        demo: s.mock,
                        active: None,
                    }
                }
                Source::SpectrumTest { options } => {
                    options.validate().map_err(|_| revision())?;
                    Input::MusicDemo(options)
                }
                Source::SystemAudio { options } => {
                    if s.mock {
                        return Err(deny(
                            "SIMULATION_ONLY",
                            "System capture is disabled in the simulator",
                        ));
                    }
                    options.validate().map_err(|_| revision())?;
                    let capture = Capture::start(&options).map_err(|_| {
                        deny("SOURCE_UNAVAILABLE", "Cannot start the local audio helper")
                    })?;
                    Input::Music { capture, options }
                }
                Source::OpenRgb { port } => {
                    if s.mock {
                        return Err(deny(
                            "SIMULATION_ONLY",
                            "Network input is disabled in the simulator",
                        ));
                    }
                    if port == 0 {
                        return Err(deny("INVALID_ARGUMENT", "Choose a nonzero loopback port"));
                    }
                    let bridge =
                        crate::ak820_openrgb_bridge::Bridge::start(port).map_err(|_| {
                            deny(
                                "SOURCE_UNAVAILABLE",
                                "Cannot start the local OpenRGB listener",
                            )
                        })?;
                    Input::OpenRgb { bridge, last: None }
                }
            };
            Some((desktop, input))
        } else {
            None
        };
        let mut duration = Duration::from_millis(duration_ms);
        let start = Instant::now();
        let music = match lighting.as_ref().map(|(_, i)| i) {
            Some(Input::Music { options, .. } | Input::MusicDemo(options)) => Some(Visuals {
                display: options.display,
                colors: options.colors,
                color: options.color,
            }),
            _ => None,
        };
        s.cached.lock().unwrap().playback = Some(Playback {
            start,
            duration,
            revision: 0,
            music,
        });
        let mut last_time = start;
        let mut last_wall = SystemTime::now();
        let mut count = 0u64;
        loop {
            check(s)?;
            let active = {
                let mut cache = s.cached.lock().unwrap();
                let Some(active) = active_playback(&mut cache.playback, Instant::now()) else {
                    break;
                };
                *active
            };
            if !self.acquire_frame() {
                return Err(deny(
                    "DEVICE_BUSY",
                    "Playback stopped because the editor is busy or the keyboard changed",
                ));
            }
            check(s)?;
            if lighting.is_some() {
                self.require_idle_lighting()?;
            }
            if active.duration > duration {
                duration = active.duration;
                boundary::extend_playback(start + duration + Duration::from_secs(10))
                    .map_err(|_| failed())?;
            }
            if let (Some(visuals), Some(Input::Music { options, .. } | Input::MusicDemo(options))) =
                (active.music, lighting.as_mut().map(|(_, i)| i))
            {
                options.display = visuals.display;
                options.colors = visuals.colors;
                options.color = visuals.color;
            }
            let now = Instant::now();
            let wall = SystemTime::now();
            let limit = Duration::from_millis(SUSPEND_GAP_MS);
            if now.duration_since(last_time) > limit
                || wall
                    .duration_since(last_wall)
                    .map_or(true, |gap| gap > limit)
            {
                return Err(deny(
                    "PLAYBACK_PAUSED",
                    "Restart explicitly after suspension or clock changes",
                ));
            }
            last_time = now;
            last_wall = wall;
            let elapsed = now.duration_since(start).as_millis() as u64;
            if let Some(follower) = &mut follower {
                let mode = follower.pending(elapsed, || self.preferences.indicator(s.mock))?;
                check(s)?;
                if now.elapsed() > limit {
                    return Err(deny("PLAYBACK_PAUSED", "Input language sample expired"));
                }
                if start.elapsed() >= duration {
                    continue;
                }
                if let Some(mode) = mode {
                    if let Some(hid) = &self.hid {
                        hid.ak820_os_indicator_set(mode).map_err(|_| failed())?;
                    }
                    follower.sent(elapsed, mode);
                }
            }
            if let Some((desktop, input)) = &mut lighting {
                let clock = chrono::Local::now();
                let minute = (clock.hour() * 60 + clock.minute()) as u16;
                let frame = input
                    .frame(desktop, elapsed, minute)
                    .map_err(|_| deny("SOURCE_STOPPED", "Lighting input stopped"))?;
                if let Some(frame) = frame {
                    check(s)?;
                    if now.elapsed() > limit {
                        return Err(deny("PLAYBACK_PAUSED", "Lighting sample expired"));
                    }
                    if start.elapsed() >= duration {
                        continue;
                    }
                    self.show(s, frame)?;
                    count += 1;
                }
            }
            progress(
                s,
                if lighting.is_some() {
                    "playing"
                } else {
                    "following_layout"
                },
                json!({"frames":count,"elapsed_ms":elapsed,"duration_ms":duration.as_millis(),
                    "playback_revision":active.revision,"music":active.music}),
            );
            self.finish_frame();
            // No queued frames. A slow read consumes its own frame budget.
            let interval = if lighting.is_some() {
                FRAME_INTERVAL_MS
            } else {
                crate::ak820_os_indicator::SAMPLE_INTERVAL_MS
            };
            let delay = Duration::from_millis(interval).saturating_sub(now.elapsed());
            std::thread::sleep(delay.min(duration.saturating_sub(start.elapsed())));
        }
        check(s)?;
        if lighting.is_some() && count == 0 {
            return Err(deny("SOURCE_EMPTY", "The source produced no frames"));
        }
        let mut result = json!({"frames":count,"volatile":true,"restore_available":self.keyboard.stream.is_some() || self.keyboard.simulated_previous.is_some()});
        if let Some(follower) = follower {
            if !follower.available && lighting.is_none() {
                return Err(deny(
                    "INPUT_LANGUAGE_UNAVAILABLE",
                    "No supported input language was observed",
                ));
            }
            result["indicator"] = json!({"available":follower.available,"updates":follower.updates,"expires_automatically":true});
        }
        Ok(result)
    }
}

/// Keep the OS detector on the HID owner thread. The volatile indicator lease
/// expires on its own. Do not send cleanup packets on cancel, timeout or fault.
struct Follower {
    detector: Option<crate::qmk_hid_host::Ak820LayoutDetector>,
    settings: IndicatorSettings,
    scheduler: IndicatorSchedule,
    available: bool,
    updates: u64,
}

impl Follower {
    fn new(settings: IndicatorSettings, mock: bool, generation: u64) -> Self {
        let mut scheduler = IndicatorSchedule::default();
        scheduler.bind(generation);
        Self {
            detector: (!mock).then(crate::qmk_hid_host::Ak820LayoutDetector::new),
            settings,
            scheduler,
            available: false,
            updates: 0,
        }
    }
    fn pending(
        &mut self,
        elapsed: u64,
        read_settings: impl FnOnce() -> std::result::Result<IndicatorSettings, String>,
    ) -> Result<Option<crate::ak820_os_indicator::Lease>> {
        let layout = match &mut self.detector {
            Some(detector) => detector.current(),
            None => Some("en"),
        };
        let Some(lease) = self.settings.lease(layout) else {
            self.scheduler.pause();
            return Ok(None);
        };
        self.available |= layout.is_some();
        if !self.scheduler.due(elapsed, lease) {
            return Ok(None);
        }
        // Check after potentially blocking detection. Never renew a revoked
        // lease or adopt permissions granted after this playback began.
        let current = read_settings().map_err(|_| {
            deny("PREFERENCES_UNAVAILABLE", "Cannot confirm input language settings")
        })?;
        if self.settings != current || !current.active() {
            return Err(deny(
                "INDICATOR_SETTINGS_CHANGED",
                "Input language settings changed. Restart playback to use them",
            ));
        }
        Ok(Some(lease))
    }
    fn sent(&mut self, elapsed: u64, mode: crate::ak820_os_indicator::Lease) {
        self.scheduler.completed(elapsed, mode, true);
        self.updates += 1;
    }
}

#[cfg(test)]
mod playback_tests {
    use super::*;
    #[test]
    fn follower_renews_only_with_unchanged_input_consent() {
        let original = IndicatorSettings {
            enabled: true,
            sync_caps_word: true,
            ..Default::default()
        };
        let mut f = Follower::new(original.clone(), true, 1);
        let Ok(Some(initial)) = f.pending(0, || Ok(original.clone())) else { panic!() };
        f.sent(0, initial);
        assert!(matches!(f.pending(100, || panic!("idle sample must not read the file")), Ok(None)));
        let mut changed = original.clone();
        changed.sync_caps_word = false;
        assert!(f.pending(1000, || Ok(changed.clone())).is_err());
        assert!(f.pending(1000, || Err("read failed".into())).is_err());
        changed.enabled = false;
        assert!(f.pending(1000, || Ok(changed)).is_err());
        assert_eq!(f.updates, 1);
    }

    #[test]
    fn layered_wire_input_is_strict_and_defaults_application_control_off() {
        let parse = |source| serde_json::from_value::<Source>(source);
        assert!(matches!(parse(json!({"kind":"layered"})), Ok(Source::Layered {
            applications: false, audio: None, openrgb_port: None
        })));
        assert!(matches!(parse(json!({"kind":"layered","applications":true,"openrgb_port":6742})),
            Ok(Source::Layered { applications: true, openrgb_port: Some(6742), .. })));
        for invalid in [
            json!({"kind":"layered","applications":"true"}),
            json!({"kind":"layered","openrgb_port":65536}),
            json!({"kind":"layered","audio":{ "unexpected":true }}),
            json!({"kind":"layered","unexpected":true}),
            json!({"kind":"open_rgb"}),
        ] {
            assert!(parse(invalid).is_err());
        }
    }

    #[test]
    fn shared_layered_play_exports_application_rules_only_when_requested() {
        let mut editor = crate::mcp::lighting::Editor::default();
        editor.call(serde_json::from_value(json!({"action":"bind_app","revision":0,
            "executable":"game.exe","preset":"game"})).unwrap()).unwrap();
        for applications in [false, true] {
            let request: Request = serde_json::from_value(json!({
                "device_session_id":"test","session_generation":1,
                "command":{"action":"play","revision":1,"duration_ms":100,
                    "source":{"kind":"layered","applications":applications}}
            })).unwrap();
            let input: Transfer = serde_json::from_value(request.export_input(&editor).unwrap()).unwrap();
            let Transfer::Play { rules, .. } = input else { panic!() };
            assert_eq!(rules.entries.len(), usize::from(applications));
        }
    }

    #[test]
    fn shared_play_uses_the_exported_revision_and_rejects_mismatched_input() {
        let mut editor = crate::mcp::lighting::Editor::default();
        editor
            .call(
                serde_json::from_value(
                    json!({"action":"set_preset","revision":0,"preset":"sunset"}),
                )
                .unwrap(),
            )
            .unwrap();
        let request = |revision| {
            serde_json::from_value::<Request>(json!({
            "device_session_id":"test","session_generation":1,
            "command":{"action":"play","revision":revision,"duration_ms":100,"source":{"kind":"scene"}}
        })).unwrap()
        };
        assert!(request(0).export_input(&editor).is_none());
        let mut play = request(1);
        let input = play.export_input(&editor).unwrap();
        assert!(play.attach_input(None).is_none());
        assert!(play.attach_input(Some(json!({"Frame":[]}))).is_none());
        play.attach_input(Some(input)).unwrap();
        let SharedLighting::Play(scene, rules) = *play.shared.unwrap() else {
            panic!()
        };
        assert_eq!(scene, editor.playback(1).unwrap().0);
        assert!(rules.entries.is_empty());
    }

    #[test]
    fn renewal_at_the_expiry_boundary_is_linearized_with_closing_the_lease() {
        let start = Instant::now();
        let length = Duration::from_secs(1);
        let playback = Playback {
            start,
            duration: length,
            revision: 0,
            music: None,
        };
        let deadline = start + length;
        let mut slot = Some(playback);
        let before = deadline - Duration::from_millis(1);
        // An update accepted after the previous frame snapshot must be
        // honored even when the frame ended at the old deadline.
        let prior = *active_playback(&mut slot, before).unwrap();
        active_playback(&mut slot, before).unwrap().duration += length;
        assert_eq!(prior.duration, length);
        assert_eq!(
            active_playback(&mut slot, deadline).unwrap().duration,
            2 * length
        );
        // Expiry wins the race in the other order. No later request can
        // queue against the operation even before the terminal report.
        slot = Some(playback);
        assert!(active_playback(&mut slot, deadline).is_none());
        assert!(active_playback(&mut slot, before).is_none());
    }
}
