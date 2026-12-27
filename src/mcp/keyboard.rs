//! Typed session operations. All commands execute on the same thread that
//! opened the selected endpoint. No operation accepts a USB path or raw packet.
use super::{envelope, Engine, Shared};
use crate::ak820::ImageContract;
use crate::ak820_os_indicator::{Scheduler as IndicatorSchedule, Settings as IndicatorSettings};
use crate::ak820_rgb::direct::Snapshot as Palette;
use crate::ak820_rgb_audio::{Capture, Options};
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

#[derive(Default)]
pub(super) struct State {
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
    RestoreEffect {},
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Source {
    Scene {},
    Applications {},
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

impl Request {
    pub(super) fn read_only(&self) -> bool {
        matches!(
            self.command,
            Command::UnlockStatus {} | Command::ReadPalette {}
        )
    }
    pub(super) fn stage(&self) -> &'static str {
        match self.command {
            Command::Unlock {} => "awaiting_physical_hold",
            Command::Lock {} | Command::UnlockStatus {} => "checking_lock",
            Command::Indicator { .. } | Command::FollowLayout { .. } => "indicator",
            Command::Apply { .. } => "checking_edit",
            Command::ReadPalette {} => "reading_palette",
            Command::LoadPalette { .. } => "loading_palette",
            Command::ShowFrame { .. } | Command::Play { .. } | Command::LightsOff {} => "lighting",
            Command::RestoreEffect {} => "restoring_effect",
        }
    }
    pub(super) fn timeout(&self) -> Duration {
        match self.command {
            Command::Play { duration_ms, .. } | Command::FollowLayout { duration_ms } => {
                Duration::from_millis(duration_ms.min(3_600_000) + 10_000)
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
    pub(super) fn stop_session(&mut self, s: &Shared) {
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
                h.ak820_image() == Some(ImageContract::Beta6) && h.ak820_editing_ready()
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
        let persistent = matches!(&request.command, Command::Apply { edit } if !edit.volatile());
        progress(s, stage, json!({}));
        let result = check(s).and_then(|_| self.run_keyboard(s, request.command));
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

    fn run_keyboard(&mut self, s: &Shared, command: Command) -> Result<Value> {
        match command {
            Command::Apply { edit } => self.apply_edit(s, edit),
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
                let frame = self
                    .lighting
                    .frame(rev, elapsed_ms)
                    .map_err(|_| revision())?;
                self.show(s, frame)
            }
            Command::Play {
                revision,
                source,
                duration_ms,
                follow_layout,
            } => self.play(s, Some((revision, source)), duration_ms, follow_layout),
            Command::FollowLayout { duration_ms } => self.play(s, None, duration_ms, true),
            Command::RestoreEffect {} => self.restore_effect(s),
        }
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
                            let (open, waiting, _) =
                                hid.get_unlock_status_with_progress().map_err(|_| failed())?;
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
                        HoldExit::Expired => Some(deny(
                            "TIMEOUT",
                            "The hold window expired. Keyboard locked.",
                        )),
                    };
                    (outcome == HoldExit::Confirmed, false, locked_keys)
                } else {
                    (false, false, locked_keys)
                }
            } else {
                hid.get_unlock_status_with_progress().map_err(|_| failed())?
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
        if let Some(error) = stopped {
            return Err(error);
        }
        Ok(lock)
    }

    fn apply_edit(&mut self, s: &Shared, edit: crate::ak820_edit::Edit) -> Result<Value> {
        edit.validate()
            .map_err(|_| deny("INVALID_EDIT", "Invalid action or value for beta.6"))?;
        if edit.volatile() {
            if let Some(hid) = self.hid.as_ref() {
                edit.execute(hid, &s.cancel).map_err(|_| failed())?;
            }
            self.keyboard.stream = None;
            self.keyboard.simulated_previous = None;
            self.keyboard.simulated_previous_mode = None;
            edit.simulate(self.snapshot.as_mut().ok_or_else(failed)?)
                .map_err(|_| failed())?;
            return Ok(
                json!({"scope":if s.mock {"simulation"}else{"volatile"},"volatile":true,"readback":if s.mock {"model_only"}else{"verified"}}),
            );
        }
        if s.mock {
            if !self.keyboard.simulated_unlocked {
                return Err(deny("DEVICE_LOCKED", "The synthetic keyboard is locked"));
            }
            edit.simulate(self.snapshot.as_mut().ok_or_else(failed)?)
                .map_err(|_| deny("INVALID_EDIT", "Invalid synthetic edit"))?;
            return Ok(json!({"scope":"simulation","readback":"model_only"}));
        }
        let hid = self.hid.as_ref().ok_or_else(failed)?;
        if !hid.ak820_saved_writes_allowed() {
            return Err(deny(
                "POLICY_BLOCKED",
                "This exact image does not admit saved changes",
            ));
        }
        match edit.execute(hid, &s.cancel) {
            Ok(()) => {}
            Err(message) if message == "device_locked" => {
                return Err(deny("DEVICE_LOCKED", "Request physical unlock first"))
            }
            Err(_) => return Err(failed()),
        }
        progress(s, "verifying_settings", json!({}));
        self.refresh_settings(s).map_err(|_| failed())?;
        Ok(json!({"scope":"saved","readback":"verified"}))
    }

    pub(super) fn refresh_settings(&mut self, s: &Shared) -> std::result::Result<(), ()> {
        let device = self.keyboard.device.as_ref().ok_or(())?;
        let hid = self.hid.take().ok_or(())?;
        let (owner, snapshot) =
            crate::app::ak820_snapshot::load(device, hid, s.expose_bindings, || {
                boundary::check().map_err(|_| "stopped".into())
            })
            .map_err(|_| ())?;
        self.hid = Some(owner);
        self.snapshot = Some(snapshot);
        self.keyboard.stream = None;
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
        lighting: Option<(u64, Source)>,
        duration_ms: u64,
        follow_layout: bool,
    ) -> Result<Value> {
        if !(100..=3_600_000).contains(&duration_ms) {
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
            if !settings.enabled {
                return Err(deny(
                    "INDICATOR_DISABLED",
                    "Enable the layout indicator in preferences first",
                ));
            }
            Some(Follower::new(settings, s.mock, self.generation))
        } else {
            None
        };
        let mut lighting = if let Some((rev, source)) = lighting {
            let (desktop, rules) = self.lighting.playback(rev).map_err(|_| revision())?;
            let input = match source {
                Source::Scene {} => Input::Scene,
                Source::Applications {} => {
                    if rules.entries.is_empty() {
                        return Err(deny(
                            "INVALID_LIGHTING",
                            "Assign at least one app before starting",
                        ));
                    }
                    Input::Applications {
                        rules: rules.compile().map_err(|_| revision())?,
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
        let duration = Duration::from_millis(duration_ms);
        let start = Instant::now();
        let mut last_time = start;
        let mut last_wall = SystemTime::now();
        let mut count = 0u64;
        while start.elapsed() < duration {
            check(s)?;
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
                let mode = follower.pending(elapsed);
                check(s)?;
                if now.elapsed() > limit {
                    return Err(deny("PLAYBACK_PAUSED", "Input language sample expired"));
                }
                if start.elapsed() >= duration {
                    break;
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
                        break;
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
                json!({"frames":count,"elapsed_ms":elapsed,"duration_ms":duration_ms}),
            );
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
    fn pending(&mut self, elapsed: u64) -> Option<crate::ak820_os_indicator::Mode> {
        let layout = match &mut self.detector {
            Some(detector) => detector.current(),
            None => Some("en"),
        };
        let Some(mode) = self.settings.mode(layout) else {
            self.scheduler.pause();
            return None;
        };
        self.available = true;
        self.scheduler.due(elapsed, mode).then_some(mode)
    }
    fn sent(&mut self, elapsed: u64, mode: crate::ak820_os_indicator::Mode) {
        self.scheduler.completed(elapsed, mode, true);
        self.updates += 1;
    }
}
