//! Process-local AK820 lighting editor. No device or external input is opened here.
use crate::ak820_rgb::{Palette, Rgb, LED_COUNT, MAPPING_ID, SLOT_MAP};
use crate::ak820_rgb_apps::{Look, Rules, Target};
use crate::ak820_rgb_compositor::{Axis, Effect, Layer, QuietHours, Scene, LED_POINTS};
use chrono::Timelike;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum EffectInput {
    Solid,
    Gradient,
    Wave,
    Breathing,
    Rain,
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
            },
            color: Rgb(v.color),
            color2: Rgb(v.color2),
            opacity: v.opacity,
            period_ms: v.period_ms,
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
    ExportPalette {},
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

#[derive(Default)]
pub(super) struct Editor {
    scene: Scene,
    revision: u64,
    rules: Rules,
    undo: Vec<(Scene, Rules)>,
    redo: Vec<(Scene, Rules)>,
}
impl Editor {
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
        ));
        self.redo.clear();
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
        let (scene, rules) = source.pop().ok_or("No lighting edit in this direction")?;
        destination.push((
            std::mem::replace(&mut self.scene, scene),
            std::mem::replace(&mut self.rules, rules),
        ));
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
        self.scene
            .render(elapsed_ms, local_minute)
            .map_err(str::to_owned)
    }
    pub(super) fn playback(&self, revision: u64) -> Result<(Scene, Rules), String> {
        self.check(revision)?;
        self.scene.validate().map_err(str::to_owned)?;
        self.rules.compile().map_err(str::to_owned)?;
        Ok((self.scene.clone(), self.rules.clone()))
    }
    pub(super) fn frame(
        &self,
        revision: u64,
        elapsed_ms: u64,
    ) -> Result<crate::ak820_rgb_scheduler::Frame, String> {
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
            Request::LoadDesktop { revision } => {
                self.check(revision)?;
                let saved = prefs.read_lighting(mock)?;
                let scene = saved
                    .rules
                    .desktop_scene()
                    .unwrap_or_else(|| Look::Aurora.scene());
                let mut result = self.update(revision, scene)?;
                self.rules = saved.rules;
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
            Request::SaveDesktop { .. } | Request::LoadDesktop { .. } => {
                Err("Local preferences are unavailable".into())
            }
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
                let mut next = self.rules.clone();
                let index = next.bind(Target::named(&executable)?, preset, &self.scene)?;
                next.compile()?;
                let mut result = self.update(revision, self.scene.clone())?;
                self.rules = next;
                result["index"] = json!(index);
                Ok(result)
            }
            Request::UnbindApp { revision, index } => {
                self.check(revision)?;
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
                        json!({
                            "index":index,"executable":entry.target.executable,"preset":entry.look
                        })
                    })
                    .collect();
                Ok(json!({"revision":self.revision,"apps":entries}))
            }
            Request::PreviewApp {
                revision,
                executable,
                elapsed_ms,
                local_minute,
            } => {
                self.check(revision)?;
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
                let index = rules.resolve(simulated.as_ref());
                let colors = rules.frame(&self.scene, index, elapsed_ms, local_minute)?;
                Ok(json!({"revision":revision,"active":index,"colors":colors.to_vec()}))
            }
            Request::Read {} | Request::Export {} => {
                let preset = self.scene.encode_preset().map_err(str::to_owned)?;
                let value: Value = serde_json::from_str(&preset).map_err(|e| e.to_string())?;
                Ok(
                    json!({"revision": self.revision, "preset": value,"can_undo":!self.undo.is_empty(),"can_redo":!self.redo.is_empty()}),
                )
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
                json!({"revision": revision, "colors": self.frame_at(revision, elapsed_ms, local_minute)?.to_vec()}),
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
    use super::*;
    fn request(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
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
