//! Local AK820 lighting editor. Running-app discovery needs control and explicit consent.
use crate::ak820_rgb::{Palette, Rgb, LED_COUNT, MAPPING_ID, SLOT_MAP};
use crate::ak820_rgb_apps::{Look, Rules, Target};
use crate::ak820_rgb_compositor::{Advanced, Axis, Effect, Layer, QuietHours, Scene, LED_POINTS};
use chrono::Timelike;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::hash::BuildHasher;
use std::time::{Duration, Instant};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum EffectInput {
    Solid,
    Gradient,
    Wave,
    Breathing,
    Rain,
    Spectrum,
    Bass,
    #[serde(rename = "openrgb")]
    OpenRgb,
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AxisInput {
    Horizontal,
    Vertical,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct LayerInput {
    name: String,
    enabled: bool,
    mask: Vec<usize>,
    effect: EffectInput,
    color: [u8; 3],
    color2: [u8; 3],
    opacity: u8,
    period_ms: u32,
    axis: AxisInput,
    #[serde(default)]
    advanced: Option<Advanced>,
}
impl From<LayerInput> for Layer {
    fn from(v: LayerInput) -> Self {
        Self {
            name: v.name,
            enabled: v.enabled,
            mask: v.mask,
            effect: match v.effect {
                EffectInput::Solid => Effect::Solid,
                EffectInput::Gradient => Effect::Gradient,
                EffectInput::Wave => Effect::Wave,
                EffectInput::Breathing => Effect::Breathing,
                EffectInput::Rain => Effect::Rain,
                EffectInput::Spectrum => Effect::Spectrum,
                EffectInput::Bass => Effect::Bass,
                EffectInput::OpenRgb => Effect::OpenRgb,
            },
            color: Rgb(v.color),
            color2: Rgb(v.color2),
            opacity: v.opacity,
            period_ms: v.period_ms,
            advanced: v.advanced,
            axis: match v.axis {
                AxisInput::Horizontal => Axis::Horizontal,
                AxisInput::Vertical => Axis::Vertical,
            },
        }
    }
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct QuietInput {
    start_minute: u16,
    end_minute: u16,
    brightness: u8,
}
#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Read {},
    /// Replace the local draft with the saved desktop scene and application rules.
    LoadDesktop {
        revision: u64,
    },
    LoadApp {
        revision: u64,
        index: usize,
    },
    SaveApp {
        revision: u64,
        index: usize,
        preferences_revision: String,
    },
    DiscoverApps {
        revision: u64,
        opt_in: bool,
    },
    BindDiscoveredApp {
        revision: u64,
        selection: String,
        preset: Option<Look>,
    },
    /// Persist the local draft. Both revisions must still match.
    SaveDesktop {
        revision: u64,
        preferences_revision: String,
        music: Option<crate::ak820_rgb_audio::Options>,
    },
    Undo {
        revision: u64,
    },
    Redo {
        revision: u64,
    },
    Mapping {},
    Presets {},
    BuiltinEffects {},
    PreviewBuiltin {
        settings: crate::ak820_rgb_builtin::Builtin,
        elapsed_ms: u64,
        pressed: Option<Vec<usize>>,
    },
    SetPreset {
        revision: u64,
        preset: Look,
    },
    BindApp {
        revision: u64,
        executable: String,
        preset: Option<Look>,
    },
    UnbindApp {
        revision: u64,
        index: usize,
    },
    Apps {},
    PreviewApp {
        revision: u64,
        /// Select an exact saved rule, including apps sharing one executable.
        index: Option<usize>,
        executable: Option<String>,
        elapsed_ms: u64,
        local_minute: u16,
    },
    Export {},
    Import {
        revision: u64,
        preset: String,
    },
    ImportPalette {
        revision: u64,
        preset: String,
    },
    /// Export the uncomposited base palette, even when layers are present.
    ExportPalette {},
    /// Export the local preview at the requested time as a flat palette.
    /// External inputs use synthetic data. This never opens a device.
    ExportFrame {
        revision: u64,
        elapsed_ms: u64,
        local_minute: u16,
    },
    /// Edit a flat palette or add a removable solid top layer over effects.
    /// A full stack is rejected before any layer can be changed.
    SetColors {
        revision: u64,
        indices: Vec<usize>,
        color: [u8; 3],
    },
    SetBrightness {
        revision: u64,
        brightness: u8,
    },
    SetLayer {
        revision: u64,
        index: usize,
        layer: LayerInput,
    },
    RemoveLayer {
        revision: u64,
        index: usize,
    },
    SetQuietHours {
        revision: u64,
        quiet_hours: Option<QuietInput>,
    },
    Preview {
        revision: u64,
        elapsed_ms: u64,
        local_minute: u16,
    },
    PreviewAudio {
        revision: u64,
        local_minute: u16,
        bars: Vec<u8>,
        display: AudioDisplay,
        colors: Option<crate::ak820_rgb_audio::Colors>,
        color: [u8; 3],
    },
    PreviewOpenRgb {
        revision: u64,
        local_minute: u16,
        colors: Vec<[u8; 3]>,
    },
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AudioDisplay {
    Spectrum,
    Pulse,
    Bass,
}

impl Request {
    pub(super) fn requires_control(&self) -> bool {
        matches!(
            self,
            Self::SaveDesktop { .. }
                | Self::SaveApp { .. }
                | Self::DiscoverApps { .. }
                | Self::BindDiscoveredApp { .. }
        )
    }
    pub(super) fn is_discovery(&self) -> bool {
        matches!(
            self,
            Self::DiscoverApps { .. } | Self::BindDiscoveredApp { .. }
        )
    }
}

struct Selection {
    token: String,
    target: Target,
    revision: u64,
    expires: Instant,
}
type AppOrigin = Option<(usize, String, Target)>;

#[derive(Default)]
pub(super) struct Editor {
    scene: Scene,
    revision: u64,
    rules: Rules,
    undo: Vec<(Scene, Rules, AppOrigin)>,
    redo: Vec<(Scene, Rules, AppOrigin)>,
    app_origin: AppOrigin,
    selections: Vec<Selection>,
}
impl Editor {
    fn discover_from(
        &mut self,
        revision: u64,
        apps: Vec<crate::application_layouts::DetectedApplication>,
    ) -> Result<Value, String> {
        // Do not merge overlapping platform identities: that could bind an
        // unrelated application. Omit every member of an ambiguous group.
        if apps.len() > 256 {
            return Err("too many running applications".into());
        }
        let mut choices = Vec::new();
        for (i, target) in Target::choices(&apps).iter().enumerate() {
            if choices.len() == 64 {
                break;
            }
            let token_part = || {
                std::collections::hash_map::RandomState::new().hash_one((
                    revision,
                    i,
                    Instant::now(),
                ))
            };
            let token = format!("{:016x}{:016x}", token_part(), token_part());
            let name = target.choice_name();
            choices.push(json!({"selection":token,"name":name}));
            self.selections.push(Selection {
                token,
                target: target.clone(),
                revision,
                expires: Instant::now() + Duration::from_secs(60),
            });
        }
        Ok(json!({"revision":revision,"apps":choices,"expires_in_seconds":60}))
    }
    fn check(&self, revision: u64) -> Result<(), String> {
        if self.revision != revision {
            return Err("stale lighting revision".into());
        }
        Ok(())
    }
    fn update(&mut self, revision: u64, scene: Scene) -> Result<Value, String> {
        self.check(revision)?;
        scene.validate().map_err(str::to_owned)?;
        let next = self
            .revision
            .checked_add(1)
            .ok_or("lighting revision exhausted")?;
        if self.undo.len() == 32 {
            self.undo.remove(0);
        }
        self.undo.push((
            std::mem::replace(&mut self.scene, scene),
            self.rules.clone(),
            self.app_origin.clone(),
        ));
        self.redo.clear();
        self.selections.clear();
        self.revision = next;
        Ok(json!({"revision": self.revision}))
    }
    fn history(&mut self, revision: u64, redo: bool) -> Result<Value, String> {
        self.check(revision)?;
        let next = revision
            .checked_add(1)
            .ok_or("lighting revision exhausted")?;
        let (source, destination) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let (scene, rules, origin) = source.pop().ok_or("No lighting edit in this direction")?;
        destination.push((
            std::mem::replace(&mut self.scene, scene),
            std::mem::replace(&mut self.rules, rules),
            std::mem::replace(&mut self.app_origin, origin),
        ));
        self.selections.clear();
        self.revision = next;
        Ok(json!({"revision":next}))
    }
    fn frame_at(
        &self,
        revision: u64,
        elapsed_ms: u64,
        local_minute: u16,
    ) -> Result<[[u8; 3]; LED_COUNT], String> {
        self.check(revision)?;
        if self.app_origin.is_some() {
            let desktop = self
                .rules
                .desktop_scene()
                .unwrap_or_else(|| Look::Aurora.scene());
            self.scene.render_capped(
                elapsed_ms,
                local_minute,
                desktop.brightness_at(local_minute),
            )
        } else {
            self.scene.render(elapsed_ms, local_minute)
        }
        .map_err(str::to_owned)
    }
    pub(super) fn playback(&self, revision: u64) -> Result<(Scene, Rules), String> {
        self.check(revision)?;
        if self.app_origin.is_some() {
            return Err("load the desktop scene before playback".into());
        }
        self.scene.validate().map_err(str::to_owned)?;
        self.rules.compile().map_err(str::to_owned)?;
        Ok((self.scene.clone(), self.rules.clone()))
    }
    pub(super) fn device_frame(
        &self,
        revision: u64,
        elapsed_ms: u64,
    ) -> Result<crate::ak820_rgb_scheduler::Frame, String> {
        self.check(revision)?;
        if self.scene.feeds().any() {
            return Err("Use layered playback for scenes with audio or OpenRGB inputs".into());
        }
        let now = chrono::Local::now();
        self.frame_at(
            revision,
            elapsed_ms,
            (now.hour() * 60 + now.minute()) as u16,
        )
    }
    pub(super) fn with_preferences(
        &mut self,
        request: Request,
        prefs: &mut crate::app::ak820_preferences_api::Editor,
        mock: bool,
        control: bool,
    ) -> Result<Value, String> {
        use crate::app::ak820_preferences_api::DesktopLighting;
        match request {
            Request::LoadApp { revision, index } => {
                self.check(revision)?;
                let saved = prefs.read_lighting(mock)?;
                saved.rules.compile()?;
                let scene = saved
                    .rules
                    .entries
                    .get(index)
                    .ok_or("unknown application binding")?
                    .scene()?;
                let target = saved.rules.entries[index].target.clone();
                let mut result = self.update(revision, scene)?;
                self.rules = saved.rules;
                self.app_origin = Some((index, saved.revision.clone(), target));
                result["preferences_revision"] = json!(saved.revision);
                result["index"] = json!(index);
                Ok(result)
            }
            Request::SaveApp {
                revision,
                index,
                preferences_revision,
            } => {
                self.check(revision)?;
                if !control {
                    return Err("control access required".into());
                }
                let (loaded_index, loaded_revision, loaded_target) = self
                    .app_origin
                    .as_ref()
                    .ok_or("load the application scene first")?;
                if *loaded_index != index || loaded_revision != &preferences_revision {
                    return Err("application draft does not match the saved revision".into());
                }
                let saved = prefs.read_lighting(mock)?;
                if saved.revision != preferences_revision {
                    return Err("stale preferences revision".into());
                }
                let expected = self
                    .rules
                    .entries
                    .get(index)
                    .ok_or("unknown application binding")?;
                let actual = saved
                    .rules
                    .entries
                    .get(index)
                    .ok_or("unknown application binding")?;
                if expected.target != actual.target || &actual.target != loaded_target {
                    return Err("application binding changed".into());
                }
                let mut rules = saved.rules;
                rules.set_scene(index, &self.scene)?;
                rules.compile()?;
                let changed = prefs.save_lighting(
                    mock,
                    control,
                    DesktopLighting {
                        revision: preferences_revision.clone(),
                        rules: rules.clone(),
                        music: saved.music,
                    },
                )?;
                // Undo changes a local draft, never the saved file. The
                // revision we just wrote is also the base for older drafts
                // of that very same application, until an external change.
                for (.., origin) in self.undo.iter_mut().chain(self.redo.iter_mut()) {
                    if origin == &self.app_origin {
                        if let Some((_, rev, _)) = origin {
                            *rev = changed.clone();
                        }
                    }
                }
                self.rules = rules;
                if let Some(origin) = self.app_origin.as_mut() {
                    origin.1 = changed.clone();
                }
                Ok(
                    json!({"revision":revision,"preferences_revision":changed,"index":index,"saved":true}),
                )
            }
            Request::DiscoverApps { revision, opt_in } => {
                self.check(revision)?;
                if !control || !opt_in {
                    return Err("control access and explicit discovery opt-in required".into());
                }
                self.selections.clear();
                let apps = if mock {
                    Vec::new()
                } else {
                    crate::app_discovery::lighting_application_choices()?
                };
                self.discover_from(revision, apps)
            }
            Request::BindDiscoveredApp {
                revision,
                selection,
                preset,
            } => {
                self.check(revision)?;
                if !control {
                    return Err("control access required".into());
                }
                if self.app_origin.is_some() {
                    return Err("load the desktop scene before editing application rules".into());
                }
                if selection.len() != 32 {
                    return Err("invalid or expired application selection".into());
                }
                let target = self
                    .selections
                    .iter()
                    .find(|s| {
                        s.token == selection && s.revision == revision && Instant::now() < s.expires
                    })
                    .map(|s| s.target.clone())
                    .ok_or("invalid or expired application selection")?;
                if self
                    .rules
                    .entries
                    .iter()
                    .any(|entry| entry.target.same(&target))
                {
                    return Err("application identity overlaps an existing binding".into());
                }
                let mut rules = self.rules.clone();
                let index = rules.bind(target, preset, &self.scene)?;
                rules.compile()?;
                let mut result = self.update(revision, self.scene.clone())?;
                self.rules = rules;
                self.selections.clear();
                result["index"] = json!(index);
                Ok(result)
            }
            Request::LoadDesktop { revision } => {
                self.check(revision)?;
                let saved = prefs.read_lighting(mock)?;
                let scene = saved
                    .rules
                    .desktop_scene()
                    .unwrap_or_else(|| Look::Aurora.scene());
                let mut result = self.update(revision, scene)?;
                self.rules = saved.rules;
                self.app_origin = None;
                result["preferences_revision"] = json!(saved.revision);
                result["music"] = json!(saved.music);
                result["app_count"] = json!(self.rules.entries.len());
                Ok(result)
            }
            Request::SaveDesktop {
                revision,
                preferences_revision,
                music,
            } => {
                self.check(revision)?;
                if self.app_origin.is_some() {
                    return Err("load the desktop scene first".into());
                }
                let mut rules = self.rules.clone();
                rules.desktop = Some(self.scene.encode_preset()?);
                let changed = prefs.save_lighting(
                    mock,
                    control,
                    DesktopLighting {
                        revision: preferences_revision,
                        rules,
                        music,
                    },
                )?;
                Ok(json!({"revision":revision,"preferences_revision":changed,"saved":true}))
            }
            other => self.call(other),
        }
    }

    pub(super) fn call(&mut self, request: Request) -> Result<Value, String> {
        match request {
            Request::SaveDesktop { .. }
            | Request::LoadDesktop { .. }
            | Request::LoadApp { .. }
            | Request::SaveApp { .. }
            | Request::DiscoverApps { .. }
            | Request::BindDiscoveredApp { .. } => Err("Local preferences are unavailable".into()),
            Request::Undo { revision } => self.history(revision, false),
            Request::Redo { revision } => self.history(revision, true),
            Request::BuiltinEffects {} => {
                let modes: Vec<_> = crate::ak820_current::RGB_MODES
                    .iter()
                    .map(|&effect| {
                        json!({"effect":effect,"name":crate::ak820_rgb_builtin::label(effect,false),
                   "name_ru":crate::ak820_rgb_builtin::label(effect,true),"uses_palette":effect==1})
                    })
                    .collect();
                Ok(json!({"effects":modes,"max_brightness":crate::ak820_rgb::RGB_MAX_BRIGHTNESS}))
            }
            Request::PreviewBuiltin {
                settings,
                elapsed_ms,
                pressed,
            } => {
                let mut taps = [None; LED_COUNT];
                for i in pressed.unwrap_or_default() {
                    if i >= LED_COUNT || taps[i].is_some() || settings.effect != 31 {
                        return Err("select unique physical LEDs for the reactive effect".into());
                    }
                    taps[i] = Some(0);
                }
                Ok(json!({"colors":settings.frame(elapsed_ms,&taps)?.to_vec(),"preview":true}))
            }
            Request::Presets {} => Ok(json!({"presets": Look::ALL})),
            Request::SetPreset { revision, preset } => {
                self.update(revision, preset.with_limits(&self.scene))
            }
            Request::BindApp {
                revision,
                executable,
                preset,
            } => {
                self.check(revision)?;
                if self.app_origin.is_some() {
                    return Err("load the desktop scene before editing application rules".into());
                }
                let mut next = self.rules.clone();
                if executable.contains(['/', '\\']) {
                    return Err("use the application name without a path".into());
                }
                let target = Target::named(&executable)?;
                if next
                    .entries
                    .iter()
                    .any(|entry| entry.target.same(&target) && entry.shared_scene.is_some())
                {
                    return Err(
                        "detach the shared scene in the application before editing this rule"
                            .into(),
                    );
                }
                let index = next.bind(target, preset, &self.scene)?;
                next.compile()?;
                let mut result = self.update(revision, self.scene.clone())?;
                self.rules = next;
                result["index"] = json!(index);
                Ok(result)
            }
            Request::UnbindApp { revision, index } => {
                self.check(revision)?;
                if self.app_origin.is_some() {
                    return Err("load the desktop scene before editing application rules".into());
                }
                let mut next = self.rules.clone();
                next.remove(index)?;
                let result = self.update(revision, self.scene.clone())?;
                self.rules = next;
                Ok(result)
            }
            Request::Apps {} => {
                let entries: Vec<_> = self
                    .rules
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| {
                        let mut item = json!({
                            "index":index,"executable":entry.target.short_name(),"preset":entry.look
                        });
                        let name = entry.target.choice_name();
                        if name != entry.target.short_name() {
                            item["name"] = json!(name);
                        }
                        item
                    })
                    .collect();
                Ok(json!({"revision":self.revision,"apps":entries}))
            }
            Request::PreviewApp {
                revision,
                index,
                executable,
                elapsed_ms,
                local_minute,
            } => {
                self.check(revision)?;
                if index.is_some() && executable.is_some() {
                    return Err("select either a rule index or an executable".into());
                }
                if index.is_some_and(|i| i >= self.rules.entries.len()) {
                    return Err("unknown application binding".into());
                }
                let rules = self.rules.compile()?;
                let simulated = executable
                    .map(|name| {
                        Target::named(&name).map(|t| {
                            crate::application_layouts::DetectedApplication {
                                executable: t.executable,
                                ..Default::default()
                            }
                        })
                    })
                    .transpose()?;
                let index = index.or_else(|| rules.resolve(simulated.as_ref()));
                let (colors, synthetic) = if let Some((editing, _, _)) = &self.app_origin {
                    if index == Some(*editing) {
                        (self.frame_at(revision, elapsed_ms, local_minute)?, self.scene.feeds().any())
                    } else {
                        let desktop = self
                            .rules
                            .desktop_scene()
                            .unwrap_or_else(|| Look::Aurora.scene());
                        (rules.frame(&desktop, index, elapsed_ms, local_minute)?,
                         rules.selected(&desktop, index)?.feeds().any())
                    }
                } else {
                    (rules.frame(&self.scene, index, elapsed_ms, local_minute)?,
                     rules.selected(&self.scene, index)?.feeds().any())
                };
                Ok(json!({"revision":revision,"active":index,"colors":colors.to_vec(),"synthetic_inputs":synthetic}))
            }
            Request::Read {} | Request::Export {} => {
                let preset = self.scene.encode_preset().map_err(str::to_owned)?;
                let value: Value = serde_json::from_str(&preset).map_err(|e| e.to_string())?;
                Ok(
                    json!({"revision": self.revision, "preset": value,"can_undo":!self.undo.is_empty(),"can_redo":!self.redo.is_empty(),
                        "editing_app":self.app_origin.as_ref().map(|(index,_,_)|index)}),
                )
            }
            Request::ExportFrame { revision, elapsed_ms, local_minute } => {
                let frame = self.frame_at(revision, elapsed_ms, local_minute)?;
                let preset = Palette::from_frame(frame)?.encode_preset()?;
                let value: Value = serde_json::from_str(&preset).map_err(|e| e.to_string())?;
                Ok(json!({"revision": self.revision, "preset": value, "synthetic_inputs":self.scene.feeds().any()}))
            }
            Request::ExportPalette {} => {
                let preset = self.scene.base.encode_preset().map_err(str::to_owned)?;
                let value: Value = serde_json::from_str(&preset).map_err(|e| e.to_string())?;
                Ok(json!({"revision": self.revision, "preset": value}))
            }
            Request::Mapping {} => Ok(
                json!({"mapping": MAPPING_ID, "led_count": LED_COUNT, "slots": SLOT_MAP.as_slice(), "points": LED_POINTS.as_slice(), "encoder_press_has_led": false}),
            ),
            Request::Import { revision, preset } => {
                self.check(revision)?;
                let scene = Scene::decode_preset(&preset).map_err(str::to_owned)?;
                self.update(revision, scene)
            }
            Request::ImportPalette { revision, preset } => {
                self.check(revision)?;
                let mut scene = self.scene.clone();
                scene.base = Palette::decode_preset(&preset).map_err(str::to_owned)?;
                scene.layers.clear();
                self.update(revision, scene)
            }
            Request::SetColors {
                revision,
                indices,
                color,
            } => {
                self.check(revision)?;
                let mut scene = self.scene.clone();
                scene.paint(&indices, Rgb(color))?;
                self.update(revision, scene)
            }
            Request::SetBrightness {
                revision,
                brightness,
            } => {
                let mut scene = self.scene.clone();
                scene.base.brightness = brightness;
                self.update(revision, scene)
            }
            Request::SetLayer {
                revision,
                index,
                layer,
            } => {
                self.check(revision)?;
                let mut scene = self.scene.clone();
                if index > scene.layers.len() || index >= 16 {
                    return Err("layer index out of range".into());
                }
                if index == scene.layers.len() {
                    scene.layers.push(layer.into());
                } else {
                    scene.layers[index] = layer.into();
                }
                self.update(revision, scene)
            }
            Request::RemoveLayer { revision, index } => {
                self.check(revision)?;
                let mut scene = self.scene.clone();
                if index >= scene.layers.len() {
                    return Err("layer index out of range".into());
                }
                scene.layers.remove(index);
                self.update(revision, scene)
            }
            Request::SetQuietHours {
                revision,
                quiet_hours,
            } => {
                let mut scene = self.scene.clone();
                scene.quiet_hours = quiet_hours.map(|q| QuietHours {
                    start_minute: q.start_minute,
                    end_minute: q.end_minute,
                    brightness: q.brightness,
                });
                self.update(revision, scene)
            }
            Request::Preview {
                revision,
                elapsed_ms,
                local_minute,
            } => Ok(
                json!({"revision": revision, "colors": self.frame_at(revision, elapsed_ms, local_minute)?.to_vec(),
                       "synthetic_inputs": self.scene.feeds().any()}),
            ),
            Request::PreviewAudio {
                revision,
                local_minute,
                bars,
                display,
                colors,
                color,
            } => {
                self.check(revision)?;
                if local_minute >= 1440 {
                    return Err("local minute must be below 1440".into());
                }
                let bars: [u8; crate::ak820_rgb_audio::BAR_COUNT] = bars
                    .try_into()
                    .map_err(|_| "audio input must contain exactly 16 bars")?;
                let options = crate::ak820_rgb_audio::Options {
                    colors: colors.unwrap_or_default(),
                    color,
                    display: match display {
                        AudioDisplay::Spectrum => crate::ak820_rgb_audio::Display::Spectrum,
                        AudioDisplay::Pulse => crate::ak820_rgb_audio::Display::Pulse,
                        AudioDisplay::Bass => crate::ak820_rgb_audio::Display::Bass,
                    },
                    ..Default::default()
                };
                let colors = crate::ak820_rgb_audio::render(
                    &bars,
                    &options,
                    self.scene.brightness_at(local_minute),
                );
                Ok(json!({"revision": revision, "colors": colors.to_vec()}))
            }
            Request::PreviewOpenRgb {
                revision,
                local_minute,
                colors,
            } => {
                self.check(revision)?;
                if local_minute >= 1440 || colors.len() != LED_COUNT {
                    return Err("expected 82 colors and local minute below 1440".into());
                }
                let frame = colors.try_into().map_err(|_| "expected 82 colors")?;
                let colors = crate::ak820_rgb_source::scale_input(
                    frame,
                    self.scene.brightness_at(local_minute),
                )
                .to_vec();
                Ok(json!({"revision": revision, "colors": colors}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn advanced_layer_input_remains_optional_and_rejects_unknown_fields() {
        let base = serde_json::json!({"name":"wave", "enabled":true, "mask":[0], "effect":"wave", "color":[255,0,0], "color2":[0,0,0], "opacity":255, "period_ms":1000, "axis":"horizontal"});
        let old: super::LayerInput = serde_json::from_value(base.clone()).unwrap();
        assert!(super::Layer::from(old).advanced.is_none());
        let mut advanced = base;
        advanced["advanced"] = serde_json::json!({"wave_reverse":true,"wave_phase":511});
        let layer: super::LayerInput = serde_json::from_value(advanced.clone()).unwrap();
        assert!(super::Layer::from(layer).advanced.unwrap().wave_reverse);
        advanced["advanced"]["unknown"] = serde_json::json!(1);
        assert!(serde_json::from_value::<super::LayerInput>(advanced).is_err());
    }

    use super::*;
    fn request(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
    }
    #[test]
    fn selections_are_private_expiring_and_revision_checked() {
        use crate::application_layouts::DetectedApplication;
        let mut editor = Editor::default();
        let app = DetectedApplication {
            executable: "/private/path/editor".into(),
            window_title: "secret title".into(),
            ..Default::default()
        };
        let result = editor.discover_from(0, vec![app.clone(), app]).unwrap();
        let text = result.to_string();
        assert!(!text.contains("private") && !text.contains("secret"));
        assert_eq!(result["apps"].as_array().unwrap().len(), 1);
        assert_eq!(result["apps"][0]["name"], "editor");
        assert_eq!(editor.selections[0].revision, 0);
        editor.selections[0].expires = Instant::now();
        assert!(Instant::now() >= editor.selections[0].expires);
        assert!(
            request(json!({"action":"discover_apps","revision":0,"opt_in":true}))
                .requires_control()
        );
        assert!(
            request(json!({"action":"discover_apps","revision":0,"opt_in":true})).is_discovery()
        );
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn distinct_app_ids_on_one_runtime_can_be_bound_and_previewed_independently() {
        use crate::application_layouts::DetectedApplication;
        let mut editor = Editor::default();
        let mut prefs = crate::app::ak820_preferences_api::Editor::default();
        let apps: Vec<_> = ["org.test.Writer", "org.test.Editor"]
            .into_iter()
            .map(|class| DetectedApplication {
                executable: "/private/path/electron".into(),
                display_name: "secret display".into(),
                window_title: "secret title".into(),
                identities: vec!["electron".into(), class.into()],
            })
            .collect();
        for (i, preset) in ["game", "sunset"].into_iter().enumerate() {
            let discovery = editor.discover_from(i as u64, apps.clone()).unwrap();
            let items = discovery["apps"].as_array().unwrap();
            assert_eq!(items.len(), 2);
            assert_ne!(items[0]["name"], items[1]["name"]);
            assert!(!discovery.to_string().contains("private"));
            assert!(!discovery.to_string().contains("secret"));
            let bind = request(json!({"action":"bind_discovered_app","revision":i,
                "selection":items[i]["selection"],"preset":preset}));
            let result = editor
                .with_preferences(bind, &mut prefs, true, true)
                .unwrap();
            assert_eq!(result["index"], i);
        }
        let rules = editor.call(request(json!({"action":"apps"}))).unwrap();
        assert_ne!(rules["apps"][0]["name"], rules["apps"][1]["name"]);
        assert!(!rules.to_string().contains("private"));
        assert!(!rules.to_string().contains("secret"));
        let preview = |index: usize| {
            json!({"action":"preview_app","revision":2,
            "index":index,"elapsed_ms":500,"local_minute":60})
        };
        let playback = editor.rules.compile().unwrap();
        for (i, app) in apps.iter().enumerate() {
            let result = editor.call(request(preview(i))).unwrap();
            assert_eq!(result["active"], i);
            assert_eq!(playback.resolve(Some(app)), Some(i));
        }
        let mut ambiguous = preview(0);
        ambiguous["executable"] = json!("electron");
        assert!(editor.call(request(ambiguous)).is_err());
        assert!(editor.call(request(preview(2))).is_err());
    }

    #[test]
    fn discovery_requires_opt_in_and_selection_cannot_be_reused() {
        use crate::application_layouts::DetectedApplication;
        let mut editor = Editor::default();
        let mut prefs = crate::app::ak820_preferences_api::Editor::default();
        let discover = || request(json!({"action":"discover_apps","revision":0,"opt_in":true}));
        assert!(editor
            .with_preferences(discover(), &mut prefs, true, false)
            .is_err());
        assert!(editor
            .with_preferences(
                request(json!({"action":"discover_apps","revision":0,"opt_in":false})),
                &mut prefs,
                true,
                true
            )
            .is_err());
        assert_eq!(
            editor
                .with_preferences(discover(), &mut prefs, true, true)
                .unwrap()["apps"],
            json!([])
        );
        let result = editor
            .discover_from(
                0,
                vec![DetectedApplication {
                    executable: "editor".into(),
                    ..Default::default()
                }],
            )
            .unwrap();
        let token = result["apps"][0]["selection"].as_str().unwrap();
        let bind = || {
            request(
                json!({"action":"bind_discovered_app","revision":0,"selection":token,"preset":"game"}),
            )
        };
        assert!(editor
            .with_preferences(bind(), &mut prefs, true, false)
            .is_err());
        assert!(editor
            .with_preferences(bind(), &mut prefs, true, true)
            .is_ok());
        assert!(editor
            .with_preferences(bind(), &mut prefs, true, true)
            .is_err());
    }
    #[test]
    fn per_app_scene_update_preserves_identity_and_desktop() {
        let mut rules = Rules::default();
        let desktop = Look::Aurora.scene();
        rules.desktop = Some(desktop.encode_preset().unwrap());
        rules
            .bind(Target::named("editor").unwrap(), Some(Look::Game), &desktop)
            .unwrap();
        rules
            .bind(
                Target::named("browser").unwrap(),
                Some(Look::Tide),
                &desktop,
            )
            .unwrap();
        let before = rules.clone();
        let scene = Look::Sunset.scene();
        rules.set_scene(0, &scene).unwrap();
        assert_eq!(rules.entries[0].target, before.entries[0].target);
        assert_eq!(rules.entries[1], before.entries[1]);
        assert_eq!(rules.desktop_scene(), Some(desktop));
        assert_eq!(rules.entries[0].scene().unwrap(), scene);
        assert!(rules.set_scene(2, &scene).is_err());
    }
    #[test]
    fn app_draft_save_checks_revisions_and_retains_history() {
        let mut editor = Editor::default();
        let mut prefs = crate::app::ak820_preferences_api::Editor::default();
        let loaded = editor
            .with_preferences(
                request(json!({"action":"load_desktop","revision":0})),
                &mut prefs,
                true,
                true,
            )
            .unwrap();
        editor
            .call(request(
                json!({"action":"bind_app","revision":1,"executable":"editor","preset":"game"}),
            ))
            .unwrap();
        let saved = editor.with_preferences(request(json!({"action":"save_desktop","revision":2,"preferences_revision":loaded["preferences_revision"],"music":null})), &mut prefs, true, true).unwrap();
        let desktop = prefs.read_lighting(true).unwrap().rules.desktop;
        let app = editor
            .with_preferences(
                request(json!({"action":"load_app","revision":2,"index":0})),
                &mut prefs,
                true,
                true,
            )
            .unwrap();
        assert_eq!(app["preferences_revision"], saved["preferences_revision"]);
        let original = editor.rules.desktop.clone();
        let mut night = Look::Aurora.scene();
        night.quiet_hours = Some(crate::ak820_rgb_compositor::QuietHours {
            start_minute: 1320,
            end_minute: 360,
            brightness: 3,
        });
        editor.rules.desktop = Some(night.encode_preset().unwrap());
        let playback = editor.rules.compile().unwrap();
        let expected = playback.frame(&night, Some(0), 750, 30).unwrap();
        assert_ne!(expected, editor.scene.render(750, 30).unwrap());
        for command in [
            json!({"action":"preview_app","index":0,"revision":3,"elapsed_ms":750,"local_minute":30}),
            json!({"action":"preview","revision":3,"elapsed_ms":750,"local_minute":30}),
        ] {
            let result = editor.call(request(command)).unwrap();
            assert_eq!(result["colors"], json!(expected.to_vec()));
        }
        editor.rules.desktop = original;
        editor
            .call(request(
                json!({"action":"set_brightness","revision":3,"brightness":20}),
            ))
            .unwrap();
        let save = || {
            request(
                json!({"action":"save_app","revision":4,"index":0,"preferences_revision":app["preferences_revision"]}),
            )
        };
        assert!(editor
            .with_preferences(save(), &mut prefs, true, false)
            .is_err());
        editor
            .with_preferences(save(), &mut prefs, true, true)
            .unwrap();
        assert!(editor
            .with_preferences(save(), &mut prefs, true, true)
            .is_err());
        let rules = prefs.read_lighting(true).unwrap().rules;
        assert_eq!(rules.desktop, desktop);
        assert_eq!(rules.entries[0].scene().unwrap().base.brightness, 20);
        editor
            .call(request(json!({"action":"undo","revision":4})))
            .unwrap();
        editor
            .call(request(json!({"action":"redo","revision":5})))
            .unwrap();
    }
    #[test]
    fn closed_schema_and_bounds() {
        assert!(serde_json::from_value::<Request>(json!({"action":"read","extra":1})).is_err());
        let mut editor = Editor::default();
        assert!(editor
            .call(request(
                json!({"action":"set_brightness","revision":0,"brightness":161})
            ))
            .is_err());
        assert!(editor
            .call(request(
                json!({"action":"set_colors","revision":0,"indices":[82],"color":[1,2,3]})
            ))
            .is_err());
        assert!(editor.call(request(json!({"action":"preview_audio","revision":0,"local_minute":0,"bars":[],"display":"pulse","color":[1,2,3]}))).is_err());
        assert_eq!(editor.revision, 0);
    }
    #[test]
    fn fixed_colors_do_not_erase_effects_and_local_frame_exports_reimport_exactly() {
        let mut editor = Editor::default();
        for look in Look::ALL {
            editor.scene = look.scene();
            let original = editor.scene.clone();
            let rev = editor.revision;
            let source = editor.frame_at(rev, 730, 765).unwrap();
            let flat = editor.call(request(json!({"action":"export_frame","revision":rev,"elapsed_ms":730,"local_minute":765}))).unwrap();
            assert_eq!(editor.revision, rev);
            assert_eq!(flat["synthetic_inputs"], original.feeds().any());
            assert_eq!(Palette::decode_preset(&flat["preset"].to_string()).unwrap().rgb_frame().unwrap(), source);
            assert!(source.iter().flatten().any(|&v| v != 0));
            editor.call(request(json!({"action":"set_colors","revision":rev,"indices":[0,1],"color":[255,0,0]}))).unwrap();
            assert_eq!(original.base, editor.scene.base);
            assert_eq!(original.layers, editor.scene.layers[..original.layers.len()]);
            assert!(editor.call(request(json!({"action":"export_frame","revision":rev,"elapsed_ms":730,"local_minute":765}))).is_err());
            editor.scene.layers.resize(16, Layer::default());
            let full = editor.scene.clone();
            assert!(editor.call(request(json!({"action":"set_colors","revision":rev+1,"indices":[2],"color":[0,0,0]}))).is_err());
            assert_eq!(editor.revision, rev+1);
            assert_eq!(editor.scene, full);
        }
    }

    #[test]
    fn mapping_roundtrip_and_preview() {
        let mut editor = Editor::default();
        editor
            .call(request(
                json!({"action":"set_colors","revision":0,"indices":[0,81],"color":[255,0,0]}),
            ))
            .unwrap();
        assert!(editor
            .call(request(
                json!({"action":"set_brightness","revision":0,"brightness":10})
            ))
            .is_err());
        let mapping = editor.call(request(json!({"action":"mapping"}))).unwrap();
        assert_eq!(mapping["slots"][0], SLOT_MAP[0]);
        assert_eq!(mapping["slots"][81], SLOT_MAP[81]);
        let preview = editor
            .call(request(
                json!({"action":"preview","revision":1,"elapsed_ms":0,"local_minute":0}),
            ))
            .unwrap();
        assert_eq!(preview["colors"][0], json!([160, 0, 0]));
        let exported = editor.call(request(json!({"action":"export"}))).unwrap();
        let preset = exported["preset"].to_string();
        editor
            .call(request(
                json!({"action":"import","revision":1,"preset":preset}),
            ))
            .unwrap();
        assert_eq!(
            editor
                .call(request(
                    json!({"action":"preview","revision":2,"elapsed_ms":0,"local_minute":0})
                ))
                .unwrap()["colors"],
            preview["colors"]
        );
    }
}
