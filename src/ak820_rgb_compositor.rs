//! Deterministic, bounded host-side scene composition for the AK820's 82 RGB LEDs.
//! Preset format is deliberately separate from the stable v1 static palette format.

use crate::ak820_rgb::{Palette, Rgb, LED_COUNT, MAPPING_ID, RGB_MAX_BRIGHTNESS};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_SCENE_BYTES: usize = 64 * 1024;
pub(crate) const MAX_LAYERS: usize = 16;
const MODEL: &str = "AK820";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Effect {
    Solid,
    Gradient,
    Wave,
    Breathing,
    Rain,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Axis {
    Horizontal,
    Vertical,
}

/// Optional controls. Absence preserves the version 2 renderer exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub(crate) enum BlendMode {
    #[default]
    Normal,
    Additive,
    Multiply,
    Screen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Advanced {
    pub blend: BlendMode,
    pub wave_reverse: bool,
    /// Wave phase in 1/512 of a cycle.
    pub wave_phase: u16,
    /// Equally spaced intermediate gradient stops.
    pub gradient_colors: Vec<[u8; 3]>,
    /// Number of alternating rain lanes (1..=16).
    pub rain_density: Option<u8>,
    /// Rain trail length in 1/256 of the axis (1..=255).
    pub rain_trail: Option<u8>,
    /// Fractions of the period; attack and release must be nonzero and sum with hold to 255.
    pub breathing: Option<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layer {
    pub name: String,
    pub enabled: bool,
    pub mask: Vec<usize>,
    pub effect: Effect,
    pub color: Rgb,
    pub color2: Rgb,
    pub opacity: u8,
    pub period_ms: u32,
    pub axis: Axis,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_advanced"
    )]
    pub advanced: Option<Advanced>,
}

// Only an omitted field denotes a plain layer. An explicit null is invalid,
// including in a v2 file. Parse once to preserve serde's duplicate-field checks.
fn present_advanced<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Advanced>, D::Error> {
    Advanced::deserialize(d).map(Some)
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            name: "Layer".into(),
            enabled: true,
            mask: (0..LED_COUNT).collect(),
            effect: Effect::Solid,
            color: Rgb([255, 255, 255]),
            color2: Rgb([0, 0, 0]),
            opacity: 255,
            period_ms: 1000,
            axis: Axis::Horizontal,
            advanced: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct QuietHours {
    pub start_minute: u16,
    pub end_minute: u16,
    pub brightness: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Scene {
    pub base: Palette,
    pub layers: Vec<Layer>,
    pub quiet_hours: Option<QuietHours>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenePreset {
    format: String,
    version: u8,
    model: String,
    mapping: String,
    base: PaletteData,
    layers: Vec<Layer>,
    quiet_hours: Option<QuietHours>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PaletteData {
    colors: Vec<Rgb>,
    brightness: u8,
}
impl From<&Palette> for PaletteData {
    fn from(p: &Palette) -> Self {
        Self {
            colors: p.colors.to_vec(),
            brightness: p.brightness,
        }
    }
}
impl PaletteData {
    fn into_palette(self) -> Result<Palette, &'static str> {
        let colors: [Rgb; LED_COUNT] = self
            .colors
            .try_into()
            .map_err(|_| "base palette must contain exactly 82 colors")?;
        let p = Palette {
            colors,
            brightness: self.brightness,
        };
        p.validate()?;
        Ok(p)
    }
}

impl Scene {
    /// A fixed color takes precedence on the chosen physical keys. Remove
    /// only those keys from effect masks so no other pixel changes.
    pub(crate) fn paint(&mut self, indices: &[usize], color: Rgb) -> Result<(), &'static str> {
        if indices.is_empty() || indices.len() > LED_COUNT {
            return Err("selection must contain 1..82 LED indices");
        }
        let mut selected = [false; LED_COUNT];
        for &i in indices {
            if i >= LED_COUNT || selected[i] {
                return Err("invalid or duplicate LED index");
            }
            selected[i] = true;
        }
        for &i in indices {
            self.base.colors[i] = color;
        }
        for layer in &mut self.layers {
            layer
                .mask
                .retain(|i| !selected.get(*i).copied().unwrap_or(false));
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        self.base.validate()?;
        if self.layers.len() > MAX_LAYERS {
            return Err("scene exceeds 16 layers");
        }
        for l in &self.layers {
            if l.name.len() > 64 || l.name.chars().any(char::is_control) {
                return Err("layer name is invalid");
            }
            if l.mask.len() > LED_COUNT {
                return Err("layer mask exceeds 82 LEDs");
            }
            let mut seen = [false; LED_COUNT];
            for &i in &l.mask {
                if i >= LED_COUNT {
                    return Err("layer mask index out of range");
                }
                if seen[i] {
                    return Err("layer mask contains duplicates");
                }
                seen[i] = true;
            }
            if let Some(a) = &l.advanced {
                if *a == Advanced::default() {
                    return Err("empty advanced configuration");
                }
                if a.wave_phase >= 512
                    || ((a.wave_reverse || a.wave_phase != 0) && l.effect != Effect::Wave)
                {
                    return Err("invalid wave options");
                }
                if a.gradient_colors.len() > 3
                    || (!a.gradient_colors.is_empty() && l.effect != Effect::Gradient)
                {
                    return Err("invalid gradient stops");
                }
                if a.rain_density.is_some_and(|v| !(1..=16).contains(&v))
                    || a.rain_trail == Some(0)
                    || ((a.rain_density.is_some() || a.rain_trail.is_some())
                        && l.effect != Effect::Rain)
                {
                    return Err("invalid rain options");
                }
                if let Some([attack, hold, release]) = a.breathing {
                    if l.effect != Effect::Breathing
                        || attack == 0
                        || release == 0
                        || u16::from(attack) + u16::from(hold) + u16::from(release) != 255
                    {
                        return Err("invalid breathing envelope");
                    }
                }
            }
            if !(250..=60_000).contains(&l.period_ms) {
                return Err("layer period must be 250..60000 ms");
            }
        }
        if let Some(q) = &self.quiet_hours {
            if q.start_minute >= 1440 || q.end_minute >= 1440 {
                return Err("quiet hours minute must be below 1440");
            }
            if q.start_minute == q.end_minute {
                return Err("quiet hours endpoints must differ");
            }
            if q.brightness > RGB_MAX_BRIGHTNESS {
                return Err("quiet hours brightness exceeds firmware limit");
            }
        }
        Ok(())
    }

    pub(crate) fn render(
        &self,
        elapsed_ms: u64,
        local_minute: u16,
    ) -> Result<[[u8; 3]; LED_COUNT], &'static str> {
        self.render_capped(elapsed_ms, local_minute, RGB_MAX_BRIGHTNESS)
    }

    pub(crate) fn render_capped(
        &self,
        elapsed_ms: u64,
        local_minute: u16,
        limit: u8,
    ) -> Result<[[u8; 3]; LED_COUNT], &'static str> {
        self.render_view(elapsed_ms, local_minute, limit, None)
    }

    /// The inspector can isolate one layer over the unmodified base. Neither
    /// its mask nor its enabled state is persisted by this preview.
    pub(crate) fn render_view(
        &self,
        elapsed_ms: u64,
        local_minute: u16,
        limit: u8,
        solo: Option<usize>,
    ) -> Result<[[u8; 3]; LED_COUNT], &'static str> {
        self.validate()?;
        if local_minute >= 1440 {
            return Err("local minute must be below 1440");
        }
        let mut frame = std::array::from_fn(|i| self.base.colors[i].0);
        let layers = match solo {
            Some(i) => std::slice::from_ref(self.layers.get(i).ok_or("unknown preview layer")?),
            None => self.layers.as_slice(),
        };
        for layer in layers {
            if (solo.is_none() && !layer.enabled) || layer.opacity == 0 || layer.mask.is_empty() {
                continue;
            }
            // Compute time only for a moving effect, once for the whole layer.
            let step = |span| {
                let period = u64::from(layer.period_ms);
                ((elapsed_ms % period) * span / period) as u32
            };
            let options = layer.advanced.as_ref();
            let a = layer.color.0;
            let b = layer.color2.0;
            let coords = |i: usize| {
                let (x, y) = NORMALIZED[i];
                match layer.axis {
                    Axis::Horizontal => (x, y),
                    Axis::Vertical => (y, x),
                }
            };
            match layer.effect {
                Effect::Solid => paint_layer(&mut frame, layer, |_| a),
                Effect::Breathing => {
                    let gain = match options.and_then(|v| v.breathing) {
                        Some(envelope) => envelope_gain(step(255), envelope),
                        None => {
                            let t = step(510);
                            t.min(510 - t)
                        }
                    };
                    let value = a.map(|c| (u32::from(c) * gain / 255) as u8);
                    paint_layer(&mut frame, layer, |_| value);
                }
                Effect::Gradient => {
                    let stops = options.map_or(&[][..], |v| v.gradient_colors.as_slice());
                    if stops.is_empty() {
                        paint_layer(&mut frame, layer, |i| mix(a, b, coords(i).0));
                    } else {
                        let segments = stops.len() + 1;
                        // Build consecutive color pairs once. At the last
                        // coordinate the final pair has weight 255.
                        let mut pairs = [(a, b); 4];
                        for (i, &stop) in stops.iter().enumerate() {
                            pairs[i].1 = stop;
                            pairs[i + 1].0 = stop;
                        }
                        paint_layer(&mut frame, layer, |i| {
                            let scaled = coords(i).0 * segments as u32;
                            let index = (scaled / 255).min(segments as u32 - 1);
                            let (from, to) = pairs[index as usize];
                            mix(from, to, scaled - 255 * index)
                        });
                    }
                }
                Effect::Wave => {
                    let t = step(512);
                    let offset = options.map_or(t, |v| {
                        u32::from(v.wave_phase) + if v.wave_reverse { 512 - t } else { t }
                    });
                    paint_layer(&mut frame, layer, |i| {
                        let phase = (coords(i).0 + offset) % 512;
                        mix(a, b, phase.min(512 - phase).min(255))
                    });
                }
                Effect::Rain => {
                    let t = step(256);
                    let trail = u32::from(options.and_then(|v| v.rain_trail).unwrap_or(48));
                    let density = options.and_then(|v| v.rain_density).map(u32::from);
                    paint_layer(&mut frame, layer, |i| {
                        let (axis, orth) = coords(i);
                        let lane = rain_offset(orth, density);
                        let behind = (t + lane + 256 - axis) % 256;
                        if behind >= trail {
                            b
                        } else {
                            mix(b, a, (trail - behind) * 255 / trail)
                        }
                    });
                }
            }
        }
        let brightness = self.brightness_at(local_minute).min(limit);
        Ok(frame.map(|rgb| rgb.map(|v| (u16::from(v) * u16::from(brightness) / 255) as u8)))
    }

    /// Shared cap for native scenes, CAVA bars and OpenRGB input.
    pub(crate) fn brightness_at(&self, local_minute: u16) -> u8 {
        let mut brightness = self.base.brightness;
        if let Some(q) = &self.quiet_hours {
            let active = if q.start_minute < q.end_minute {
                local_minute >= q.start_minute && local_minute < q.end_minute
            } else {
                local_minute >= q.start_minute || local_minute < q.end_minute
            };
            if active {
                brightness = brightness.min(q.brightness);
            }
        }
        brightness.min(RGB_MAX_BRIGHTNESS)
    }
    pub(crate) fn encode_preset(&self) -> Result<String, &'static str> {
        self.validate()?;
        let s = serde_json::to_string(&ScenePreset {
            format: "ak820-rgb-scene".into(),
            version: if self.layers.iter().any(|l| l.advanced.is_some()) {
                3
            } else {
                2
            },
            model: MODEL.into(),
            mapping: MAPPING_ID.into(),
            base: PaletteData::from(&self.base),
            layers: self.layers.clone(),
            quiet_hours: self.quiet_hours.clone(),
        })
        .map_err(|_| "could not encode scene")?;
        if s.len() > MAX_SCENE_BYTES {
            return Err("scene preset exceeds size limit");
        }
        Ok(s)
    }
    pub(crate) fn decode_preset(text: &str) -> Result<Self, &'static str> {
        if text.len() > MAX_SCENE_BYTES {
            return Err("scene preset exceeds size limit");
        }
        let p: ScenePreset = serde_json::from_str(text).map_err(|_| "invalid scene preset")?;
        if p.format != "ak820-rgb-scene"
            || !matches!(p.version, 2 | 3)
            || (p.version == 2 && p.layers.iter().any(|l| l.advanced.is_some()))
            || p.model != MODEL
            || p.mapping != MAPPING_ID
        {
            return Err("preset does not match this AK820 scene format");
        }
        let scene = Self {
            base: p.base.into_palette()?,
            layers: p.layers,
            quiet_hours: p.quiet_hours,
        };
        scene.validate()?;
        Ok(scene)
    }
}

// Exact physical LED centers, aligned by index with the beta.7 SLOT_MAP. Source:
// firmware v0.6.0-beta.2 keymap.c ak820_led_points[] at commit
// 2990ef877c5c6c54013b8821450c5a91878b8c3a.
pub(crate) const LED_POINTS: [(u16, u16); LED_COUNT] = [
    (7, 0),
    (25, 0),
    (39, 0),
    (53, 0),
    (68, 0),
    (85, 0),
    (100, 0),
    (114, 0),
    (128, 0),
    (146, 0),
    (160, 0),
    (174, 0),
    (188, 0),
    (203, 0),
    (7, 13),
    (21, 13),
    (36, 13),
    (50, 13),
    (64, 13),
    (78, 13),
    (92, 13),
    (107, 13),
    (121, 13),
    (135, 13),
    (149, 13),
    (164, 13),
    (178, 13),
    (199, 13),
    (224, 13),
    (11, 26),
    (28, 26),
    (43, 26),
    (57, 26),
    (71, 26),
    (85, 26),
    (100, 26),
    (114, 26),
    (128, 26),
    (142, 26),
    (156, 26),
    (171, 26),
    (185, 26),
    (203, 26),
    (224, 26),
    (12, 38),
    (32, 38),
    (46, 38),
    (60, 38),
    (75, 38),
    (89, 38),
    (103, 38),
    (117, 38),
    (132, 38),
    (146, 38),
    (160, 38),
    (174, 38),
    (197, 38),
    (224, 38),
    (16, 51),
    (39, 51),
    (53, 51),
    (68, 51),
    (82, 51),
    (96, 51),
    (110, 51),
    (124, 51),
    (139, 51),
    (153, 51),
    (167, 51),
    (187, 51),
    (210, 51),
    (224, 51),
    (9, 64),
    (27, 64),
    (44, 64),
    (98, 64),
    (149, 64),
    (164, 64),
    (178, 64),
    (196, 64),
    (210, 64),
    (224, 64),
];
// The board geometry is fixed. Keep the integer rounding of the preset format.
const NORMALIZED: [(u32, u32); LED_COUNT] = {
    let mut points = [(0, 0); LED_COUNT];
    let mut i = 0;
    while i < LED_COUNT {
        let (x, y) = LED_POINTS[i];
        points[i] = ((x as u32 - 7) * 255 / 217, y as u32 * 255 / 64);
        i += 1;
    }
    points
};

fn mix(a: [u8; 3], b: [u8; 3], amount: u32) -> [u8; 3] {
    std::array::from_fn(|c| {
        ((u32::from(a[c]) * (255 - amount) + u32::from(b[c]) * amount) / 255) as u8
    })
}

fn rain_offset(orth: u32, density: Option<u32>) -> u32 {
    // At most 16 lanes. A quantized lane starts at 0..=240, where
    // floor(x * 128 / 255) == floor(x / 2). Combine the two divisions.
    density.map_or(orth * 128 / 255, |n| (orth * n / 256) * 128 / n)
}

fn envelope_gain(t: u32, [attack, hold, release]: [u8; 3]) -> u32 {
    if t < u32::from(attack) {
        t * 255 / u32::from(attack)
    } else if t < u32::from(attack) + u32::from(hold) {
        255
    } else {
        (255 - t) * 255 / u32::from(release)
    }
}

#[inline(always)]
fn paint_layer(frame: &mut [[u8; 3]; LED_COUNT], layer: &Layer, color: impl Fn(usize) -> [u8; 3]) {
    let blend = layer
        .advanced
        .as_ref()
        .map_or(BlendMode::Normal, |v| v.blend);
    if blend != BlendMode::Normal {
        for &i in &layer.mask {
            let below = frame[i];
            let top = color(i);
            let blended = std::array::from_fn(|c| match blend {
                BlendMode::Normal => top[c],
                BlendMode::Additive => below[c].saturating_add(top[c]),
                BlendMode::Multiply => (u16::from(below[c]) * u16::from(top[c]) / 255) as u8,
                BlendMode::Screen => {
                    255 - ((255 - u16::from(below[c])) * (255 - u16::from(top[c])) / 255) as u8
                }
            });
            frame[i] = if layer.opacity == 255 {
                blended
            } else {
                mix(below, blended, u32::from(layer.opacity))
            };
        }
    } else if layer.opacity == 255 {
        for &i in &layer.mask {
            frame[i] = color(i);
        }
    } else {
        for &i in &layer.mask {
            frame[i] = mix(frame[i], color(i), u32::from(layer.opacity));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantized_rain_offsets_keep_the_original_two_roundings() {
        for position in 0..=255 {
            assert_eq!(rain_offset(position, None), position * 128 / 255);
            for lanes in 1..=16 {
                let quantized = (position * lanes / 256) * 256 / lanes;
                assert_eq!(rain_offset(position, Some(lanes)), quantized * 128 / 255);
            }
        }
    }

    #[test]
    fn multistop_gradients_cover_both_endpoints_and_each_segment() {
        let stops = [[217, 51, 2], [110, 125, 176], [40, 191, 248]];
        let start = [201, 202, 220];
        let end = [0, 15, 25];
        for count in 1..=stops.len() {
            let mut scene = Scene::default();
            scene.layers.push(Layer {
                color: Rgb(start),
                color2: Rgb(end),
                effect: Effect::Gradient,
                advanced: Some(Advanced {
                    gradient_colors: stops[..count].to_vec(),
                    ..Default::default()
                }),
                ..Default::default()
            });
            let colors: Vec<_> = [start]
                .into_iter()
                .chain(stops[..count].iter().copied())
                .chain([end])
                .collect();
            for axis in [Axis::Horizontal, Axis::Vertical] {
                scene.layers[0].axis = axis;
                let frame = scene.render(u64::MAX, 600).unwrap();
                for (i, &(x, y)) in NORMALIZED.iter().enumerate() {
                    let pos = if axis == Axis::Horizontal { x } else { y };
                    let at = pos as usize * (count + 1);
                    let left = (at / 255).min(count);
                    let amount = (at - left * 255) as u32;
                    let rgb = mix(colors[left], colors[left + 1], amount);
                    assert_eq!(frame[i], rgb.map(|c| (u32::from(c) * 160 / 255) as u8));
                }
            }
        }
    }

    #[test]
    fn solo_is_local_and_keeps_base_brightness_and_other_layers_intact() {
        let mut scene = Scene::default();
        scene.base.brightness = 160;
        scene.base.colors[0] = Rgb([255, 0, 0]);
        scene.quiet_hours = Some(QuietHours {
            start_minute: 10,
            end_minute: 60,
            brightness: 45,
        });
        scene.layers.push(Layer {
            enabled: false,
            mask: vec![1],
            color: Rgb([0, 255, 0]),
            ..Default::default()
        });
        scene.layers.push(Layer {
            color: Rgb([0, 0, 255]),
            ..Default::default()
        });
        let original = scene.clone();
        let frame = scene.render_view(24, 18, 160, Some(0)).unwrap();
        assert_eq!(frame[0], [45, 0, 0]);
        assert_eq!(frame[1], [0, 45, 0]);
        assert!(scene.render_view(24, 18, 160, Some(2)).is_err());
        assert_eq!(scene.render(24, 18).unwrap()[1], [0, 0, 45]);
        assert_eq!(scene, original);
    }

    #[test]
    fn advanced_versions_validation_and_boundaries() {
        let mut scene = Scene::default();
        scene.layers.push(Layer {
            effect: Effect::Wave,
            ..Default::default()
        });
        let old = scene.encode_preset().unwrap();
        assert!(old.contains("\"version\":2"));
        assert_eq!(Scene::decode_preset(&old).unwrap(), scene);
        let injected = old.replacen(
            "\"axis\":\"Horizontal\"",
            "\"axis\":\"Horizontal\",\"advanced\":null",
            1,
        );
        assert!(Scene::decode_preset(&injected).is_err());
        scene.layers[0].advanced = Some(Advanced {
            wave_reverse: true,
            wave_phase: 511,
            ..Default::default()
        });
        let encoded = scene.encode_preset().unwrap();
        assert!(encoded.contains("\"version\":3"));
        assert_eq!(Scene::decode_preset(&encoded).unwrap(), scene);
        assert!(
            Scene::decode_preset(&encoded.replace("\"wave_phase\":511", "\"wave_phase\":512"))
                .is_err()
        );
        assert!(Scene::decode_preset(
            &encoded.replace("\"wave_phase\":511", "\"wave_phase\":511,\"unknown\":1")
        )
        .is_err());
        assert!(Scene::decode_preset(&" ".repeat(MAX_SCENE_BYTES + 1)).is_err());
        scene.layers[0].advanced = Some(Advanced::default());
        assert!(scene.validate().is_err());
        scene.layers[0].advanced = Some(Advanced {
            gradient_colors: vec![[0; 3]],
            ..Default::default()
        });
        assert!(scene.validate().is_err());
        scene.layers[0].effect = Effect::Gradient;
        scene.layers[0].advanced.as_mut().unwrap().gradient_colors = vec![[0; 3]; 4];
        assert!(scene.validate().is_err());
        scene.layers[0].effect = Effect::Rain;
        scene.layers[0].advanced = Some(Advanced {
            rain_density: Some(0),
            ..Default::default()
        });
        assert!(scene.validate().is_err());
        scene.layers[0].advanced = Some(Advanced {
            rain_density: Some(16),
            rain_trail: Some(255),
            ..Default::default()
        });
        assert!(scene.validate().is_ok());
        scene.layers[0].effect = Effect::Breathing;
        scene.layers[0].advanced = Some(Advanced {
            breathing: Some([1, 253, 1]),
            ..Default::default()
        });
        assert!(scene.validate().is_ok());
        scene.layers[0].advanced.as_mut().unwrap().breathing = Some([0, 254, 1]);
        assert!(scene.validate().is_err());
    }

    #[test]
    fn advanced_effects_are_periodic_and_reverse_wave_time() {
        let mut scene = Scene::default();
        scene.layers.push(Layer {
            effect: Effect::Wave,
            advanced: Some(Advanced {
                wave_phase: 17,
                ..Default::default()
            }),
            ..Default::default()
        });
        let forward = scene.render(125, 0).unwrap();
        assert_eq!(forward, scene.render(1125, 0).unwrap());
        scene.layers[0].advanced.as_mut().unwrap().wave_reverse = true;
        assert_eq!(forward, scene.render(875, 0).unwrap());
        scene.layers[0].axis = Axis::Vertical;
        assert_ne!(forward, scene.render(875, 0).unwrap());
        for effect in [Effect::Gradient, Effect::Rain, Effect::Breathing] {
            scene.layers[0].effect = effect;
            scene.layers[0].advanced = Some(match effect {
                Effect::Gradient => Advanced {
                    gradient_colors: vec![[255, 0, 0], [0, 255, 0], [0, 0, 255]],
                    ..Default::default()
                },
                Effect::Rain => Advanced {
                    rain_density: Some(4),
                    rain_trail: Some(100),
                    ..Default::default()
                },
                _ => Advanced {
                    breathing: Some([64, 127, 64]),
                    ..Default::default()
                },
            });
            assert_eq!(
                scene.render(123, 0).unwrap(),
                scene.render(1123, 0).unwrap()
            );
        }
    }

    #[test]
    fn advanced_blends_and_quiet_hours_apply_once() {
        let mut scene = Scene::default();
        scene.base.colors[0] = Rgb([100, 100, 100]);
        scene.base.brightness = 160;
        scene.quiet_hours = Some(QuietHours {
            start_minute: 0,
            end_minute: 60,
            brightness: 100,
        });
        scene.layers.push(Layer {
            mask: vec![0],
            color: Rgb([200, 128, 0]),
            advanced: Some(Advanced {
                blend: BlendMode::Additive,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(scene.render(0, 0).unwrap()[0], [100, 89, 39]);
        scene.layers[0].advanced.as_mut().unwrap().blend = BlendMode::Multiply;
        assert_eq!(scene.render(0, 0).unwrap()[0], [30, 19, 0]);
        scene.layers[0].advanced.as_mut().unwrap().blend = BlendMode::Screen;
        assert_eq!(scene.render(0, 0).unwrap()[0], [87, 69, 39]);
    }

    // Independent reference for the original effect math and composition order.
    fn geometry(i: usize) -> (u16, u16) {
        LED_POINTS[i]
    }
    fn normalize(value: u16, min: u16, max: u16) -> u32 {
        (u32::from(value.saturating_sub(min)) * 255 / u32::from(max - min)).min(255)
    }
    fn lerp(a: u8, b: u8, n: u32, d: u32) -> u8 {
        ((u32::from(a) * (d - n) + u32::from(b) * n) / d) as u8
    }
    fn effect_color(l: &Layer, t: u64, p: u64, axis: u32, orth: u32) -> [u8; 3] {
        match l.effect {
            Effect::Solid => l.color.0,
            Effect::Gradient => {
                std::array::from_fn(|c| lerp(l.color.0[c], l.color2.0[c], axis, 255))
            }
            Effect::Wave => {
                // One smooth triangle crosses the selected physical axis. The 512-step
                // temporal phase closes at the period boundary without a phase jump.
                let phase = (axis + (t * 512 / p) as u32) % 512;
                let n = if phase <= 256 {
                    phase.min(255)
                } else {
                    (512 - phase).min(255)
                };
                std::array::from_fn(|c| lerp(l.color.0[c], l.color2.0[c], n, 255))
            }
            Effect::Breathing => {
                let u = (t * 510 / p) as u32;
                let gain = if u <= 255 { u } else { 510 - u };
                l.color.0.map(|v| (u32::from(v) * gain / 255) as u8)
            }
            Effect::Rain => {
                // Lane timing varies across the perpendicular physical axis. Each head
                // wraps continuously and leaves a short, linearly fading 48/256 trail.
                let head = ((t * 256 / p) as u32 + orth * 128 / 255) % 256;
                let behind = (head + 256 - axis) % 256;
                let amount = if behind < 48 {
                    (48 - behind) * 255 / 48
                } else {
                    0
                };
                std::array::from_fn(|c| lerp(l.color2.0[c], l.color.0[c], amount, 255))
            }
        }
    }

    fn reference_render(
        s: &Scene,
        elapsed: u64,
        minute: u16,
        limit: u8,
    ) -> Result<[[u8; 3]; LED_COUNT], &'static str> {
        s.validate()?;
        if minute >= 1440 {
            return Err("local minute must be below 1440");
        }
        let mut frame = std::array::from_fn(|i| s.base.colors[i].0);
        for layer in &s.layers {
            if !layer.enabled {
                continue;
            }
            let p = u64::from(layer.period_ms);
            let t = elapsed % p;
            for &i in &layer.mask {
                let (x, y) = geometry(i);
                let (axis, orth) = match layer.axis {
                    Axis::Horizontal => (normalize(x, 7, 224), normalize(y, 0, 64)),
                    Axis::Vertical => (normalize(y, 0, 64), normalize(x, 7, 224)),
                };
                let value = effect_color(layer, t, p, axis, orth);
                let alpha = u32::from(layer.opacity);
                for c in 0..3 {
                    frame[i][c] = ((u32::from(frame[i][c]) * (255 - alpha)
                        + u32::from(value[c]) * alpha)
                        / 255) as u8;
                }
            }
        }
        let brightness = s.brightness_at(minute).min(limit);
        Ok(frame.map(|rgb| rgb.map(|v| (u16::from(v) * u16::from(brightness) / 255) as u8)))
    }

    #[test]
    fn optimized_composition_matches_original_loop() {
        for effect in [
            Effect::Solid,
            Effect::Gradient,
            Effect::Wave,
            Effect::Breathing,
            Effect::Rain,
        ] {
            for axis in [Axis::Horizontal, Axis::Vertical] {
                for period in [250, 1000, 60_000] {
                    for opacity in [0, 1, 127, 254, 255] {
                        let mut scene = Scene::default();
                        scene.base.brightness = RGB_MAX_BRIGHTNESS;
                        scene.base.colors =
                            std::array::from_fn(|i| Rgb([i as u8, 255 - i as u8, (i * 3) as u8]));
                        let layer = Layer {
                            effect,
                            axis,
                            period_ms: period,
                            opacity,
                            color: Rgb([255, 17, 93]),
                            color2: Rgb([3, 201, 140]),
                            ..Default::default()
                        };
                        scene.layers = vec![
                            layer.clone(),
                            Layer {
                                mask: (0..LED_COUNT).step_by(2).collect(),
                                opacity: 127,
                                ..layer.clone()
                            },
                            Layer {
                                mask: vec![],
                                ..layer
                            },
                        ];
                        scene.quiet_hours = Some(QuietHours {
                            start_minute: 1380,
                            end_minute: 360,
                            brightness: 37,
                        });
                        for elapsed in [0, 1, u64::from(period) - 1, u64::from(period), u64::MAX] {
                            for (minute, limit) in [(0, 0), (120, 255), (500, 64), (1440, 255)] {
                                assert_eq!(
                                    scene.render_capped(elapsed, minute, limit),
                                    reference_render(&scene, elapsed, minute, limit)
                                );
                            }
                        }
                    }
                }
            }
        }
        let mut invalid = Scene::default();
        invalid.layers.push(Layer {
            opacity: 0,
            mask: vec![LED_COUNT],
            ..Default::default()
        });
        assert_eq!(
            invalid.render_capped(0, 1440, 255),
            reference_render(&invalid, 0, 1440, 255)
        );
    }
    #[test]
    fn fixed_color_always_shows_above_every_builtin_scene_and_does_not_change_other_keys() {
        use crate::ak820_rgb_apps::Look;
        for look in Look::ALL {
            let mut scene = look.scene();
            let original = scene.clone();
            for wrong in [vec![], vec![3, 3], vec![LED_COUNT], vec![0, usize::MAX]] {
                assert!(scene.paint(&wrong, Rgb([255, 0, 0])).is_err());
                assert_eq!(scene, original);
            }
            scene
                .paint(&[0, 4, LED_COUNT - 1], Rgb([255, 0, 0]))
                .unwrap();
            for t in [0, 400, 12300, u64::MAX] {
                let mut expected = original.render(t, 0).unwrap();
                for i in [0, 4, LED_COUNT - 1] {
                    expected[i] = [scene.base.brightness, 0, 0];
                }
                assert_eq!(scene.render(t, 0).unwrap(), expected);
            }
            assert_eq!(
                Scene::decode_preset(&scene.encode_preset().unwrap()).unwrap(),
                scene
            );
        }
    }

    #[test]
    fn composition_is_ordered_and_masked() {
        let mut s = Scene::default();
        s.base.colors[0] = Rgb([20, 0, 0]);
        s.base.brightness = 160;
        let a = Layer {
            color: Rgb([255, 0, 0]),
            mask: vec![0],
            ..Default::default()
        };
        let b = Layer {
            color: Rgb([0, 0, 255]),
            mask: vec![0],
            ..Default::default()
        };
        s.layers = vec![a, b];
        let f = s.render(0, 0).unwrap();
        assert_eq!(f[0], [0, 0, 160]);
        assert_eq!(f[1], [0, 0, 0]);
    }
    #[test]
    fn brightness_applied_once_and_quiet_hours_wrap() {
        let mut s = Scene::default();
        s.base.brightness = 128;
        s.base.colors[0] = Rgb([255; 3]);
        s.quiet_hours = Some(QuietHours {
            start_minute: 1380,
            end_minute: 360,
            brightness: 64,
        });
        assert_eq!(s.render(0, 120).unwrap()[0], [64; 3]);
        assert_eq!(s.render(0, 500).unwrap()[0], [128; 3]);
    }
    #[test]
    fn effects_progress_and_u64_extreme_is_safe() {
        let mut s = Scene::default();
        let l = Layer {
            effect: Effect::Breathing,
            color: Rgb([255; 3]),
            ..Default::default()
        };
        s.layers.push(l);
        assert_ne!(s.render(0, 0).unwrap(), s.render(500, 0).unwrap());
        let _ = s.render(u64::MAX, 1439).unwrap();
    }
    #[test]
    fn spatial_gradient_uses_physical_led_coordinates() {
        let mut s = Scene::default();
        let l = Layer {
            effect: Effect::Gradient,
            color: Rgb([0; 3]),
            color2: Rgb([255; 3]),
            mask: vec![1, 13],
            ..Default::default()
        };
        s.layers.push(l);
        let f = s.render(0, 0).unwrap();
        assert!(f[1][0] < f[13][0]);
        assert_eq!(geometry(1), (25, 0));
        assert_eq!(geometry(13), (203, 0));
    }
    #[test]
    fn wave_is_a_smooth_spatial_phase_and_closes_its_period() {
        let mut s = Scene::default();
        let l = Layer {
            effect: Effect::Wave,
            color: Rgb([0; 3]),
            color2: Rgb([255; 3]),
            ..Default::default()
        };
        s.layers.push(l);
        let start = s.render(0, 0).unwrap();
        let end = s.render(1000, 0).unwrap();
        let almost = s.render(999, 0).unwrap();
        assert_ne!(start[0], start[13]);
        assert_eq!(start, end);
        assert!(start
            .iter()
            .zip(almost.iter())
            .all(|(a, b)| a.iter().zip(b).all(|(x, y)| (*x).abs_diff(*y) <= 1)));
    }
    #[test]
    fn rain_has_staggered_orthogonal_lanes_and_repeats_deterministically() {
        let mut s = Scene::default();
        let l = Layer {
            effect: Effect::Rain,
            color: Rgb([255, 0, 0]),
            color2: Rgb([0, 0, 0]),
            axis: Axis::Horizontal,
            ..Default::default()
        };
        s.layers.push(l);
        let start = s.render(0, 0).unwrap();
        assert_ne!(start[0], start[14]); // both x=7; y selects a different lane phase
        assert_eq!(start, s.render(1000, 0).unwrap());
        assert_ne!(start, s.render(250, 0).unwrap());
    }
    #[test]
    fn strict_bounded_preset_roundtrip() {
        let s = Scene::default();
        let encoded = s.encode_preset().unwrap();
        assert_eq!(Scene::decode_preset(&encoded).unwrap(), s);
        let extra = encoded.replacen("\"version\":2", "\"version\":2,\"oops\":0", 1);
        assert!(Scene::decode_preset(&extra).is_err());
        let duplicate = encoded.replacen("\"base\":", "\"base\":{},\"base\":", 1);
        assert!(Scene::decode_preset(&duplicate).is_err());
    }
    #[test]
    fn bounds_and_quiet_hours_invalid_values_rejected() {
        let mut s = Scene::default();
        s.layers.push(Layer::default());
        s.layers[0].mask = vec![2, 2];
        assert!(s.validate().is_err());
        s.layers[0].mask = vec![0];
        s.quiet_hours = Some(QuietHours {
            start_minute: 2,
            end_minute: 2,
            brightness: 1,
        });
        assert!(s.validate().is_err());
    }
}
