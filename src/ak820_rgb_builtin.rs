//! Approximate colors for the on-screen board. Model only the advertised
//! AK820 modes. Animation time is local. No hardware pixels are inferred.
use crate::ak820_rgb::{LED_COUNT, RGB_MAX_BRIGHTNESS};
use crate::ak820_rgb_compositor::LED_POINTS;
use crate::ak820_rgb_scheduler::Frame;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct Builtin {
    pub effect: u16,
    pub hue: u8,
    pub saturation: u8,
    pub brightness: u8,
    pub speed: u8,
}

pub(crate) fn label(effect: u16, ru: bool) -> &'static str {
    match (effect, ru) {
        (0, true) => "Выключено",
        (0, false) => "Off",
        (1, true) => "По клавишам",
        (1, false) => "Per key",
        (2, true) => "Один цвет",
        (2, false) => "Solid color",
        (6, true) => "Дыхание",
        (6, false) => "Breathing",
        (13, true) => "Смена цветов",
        (13, false) => "Color cycle",
        (14, true) => "Радужная волна",
        (14, false) => "Rainbow wave",
        (31, true) => "При нажатии",
        (31, false) => "On keypress",
        (_, true) => "Неизвестный эффект",
        (_, false) => "Unknown effect",
    }
}

pub(crate) fn hsv([h, s, v]: [u8; 3]) -> [u8; 3] {
    let h = u32::from(h) * 6;
    let s = u32::from(s);
    let v = u32::from(v.min(RGB_MAX_BRIGHTNESS));
    let offset = h % 256;
    let mix = |n: u32| (v * (255 * 255 - s * n) / (255 * 255)) as u8;
    let (a, b, c, d) = (v as u8, mix(255), mix(offset), mix(255 - offset));
    match h / 256 {
        0 => [a, d, b],
        1 => [c, a, b],
        2 => [b, a, d],
        3 => [b, c, a],
        4 => [d, b, a],
        _ => [a, b, c],
    }
}

impl Builtin {
    pub(crate) fn reactive_duration(self) -> u64 {
        2048 >> (self.speed >> 6)
    }

    pub(crate) fn frame(
        self,
        elapsed_ms: u64,
        taps: &[Option<u64>; LED_COUNT],
    ) -> Result<Frame, &'static str> {
        if self.brightness > RGB_MAX_BRIGHTNESS
            || !crate::ak820_current::RGB_MODES.contains(&self.effect)
        {
            return Err("unsupported effect or brightness");
        }
        if self.effect == 1 {
            return Err("Direct colors require a separate palette");
        }
        // The device accumulates speed + 32 once per completed frame. This
        // preview uses the nominal 16 ms interval, independent of display FPS.
        let frames = (elapsed_ms / 16) % 65536;
        let phase = ((frames * (u64::from(self.speed) + 32)) >> 8) as u8;
        let v = self.brightness;
        Ok(std::array::from_fn(|i| {
            let (h, v) = match self.effect {
                0 => (0, 0),
                6 => {
                    let t = f32::from(phase) * std::f32::consts::TAU / 256.;
                    (
                        self.hue,
                        (f32::from(v) * (0.5 - 0.5 * t.cos())).round() as u8,
                    )
                }
                13 => (self.hue.wrapping_add(phase), v),
                14 => (
                    self.hue
                        .wrapping_add(LED_POINTS[i].0 as u8)
                        .wrapping_sub(phase),
                    v,
                ),
                31 => {
                    let duration = self.reactive_duration();
                    let remaining = taps[i]
                        .and_then(|t| elapsed_ms.checked_sub(t))
                        .map_or(0, |age| duration.saturating_sub(age));
                    (self.hue, (u64::from(v) * remaining / duration) as u8)
                }
                _ => (self.hue, v),
            };
            hsv([h, self.saturation, v])
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example(effect: u16) -> Builtin {
        Builtin {
            effect,
            hue: 0,
            saturation: 255,
            speed: 130,
            brightness: 160,
        }
    }
    #[test]
    fn only_listed_builtin_modes_have_previews_and_direct_is_never_guessed() {
        for n in 0..=50 {
            let result = example(n).frame(u64::MAX, &[None; LED_COUNT]);
            assert_eq!(
                result.is_ok(),
                crate::ak820_current::RGB_MODES.contains(&n) && n != 1
            );
            if let Ok(frame) = result {
                crate::ak820_rgb::validate_frame(&frame).unwrap();
            }
        }
        assert_eq!(
            example(2).frame(8, &[None; LED_COUNT]).unwrap(),
            [[160, 0, 0]; LED_COUNT]
        );
        assert_eq!(
            example(0).frame(1, &[None; LED_COUNT]).unwrap(),
            [[0; 3]; LED_COUNT]
        );
        assert_eq!(hsv([127, 0, 132]), [132; 3]);
        assert!(Builtin {
            brightness: 161,
            ..example(2)
        }
        .frame(1, &[None; LED_COUNT])
        .is_err());
    }
    #[test]
    fn previews_distinguish_simultaneous_and_spatial_color_cycles() {
        let a = example(13).frame(1700, &[None; LED_COUNT]).unwrap();
        assert_ne!(a, example(13).frame(0, &[None; LED_COUNT]).unwrap());
        assert!(a.iter().all(|c| *c == a[0]));
        let b = example(14).frame(1700, &[None; LED_COUNT]).unwrap();
        assert_ne!(b[0], b[1]);
        assert_eq!(b[0], b[14]);
    }
    #[test]
    fn reactive_effect_tracks_per_key_clicks_with_four_decay_bands() {
        for (speed, duration) in [(0, 2048), (63, 2048), (64, 1024), (128, 512), (255, 256)] {
            let fx = Builtin {
                speed,
                ..example(31)
            };
            let mut taps = [None; LED_COUNT];
            taps[4] = Some(100);
            taps[5] = Some(100 + duration / 2);
            let f = fx.frame(100 + duration / 2, &taps).unwrap();
            assert_eq!((f[3], f[4], f[5]), ([0; 3], [80, 0, 0], [160, 0, 0]));
            assert_eq!(fx.frame(100 + duration, &taps).unwrap()[4], [0; 3]);
        }
    }
}
