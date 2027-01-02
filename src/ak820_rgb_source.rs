//! Shared volatile lighting inputs for the desktop and stdio owners.
use crate::ak820_openrgb_bridge::{Bridge, Status as BridgeStatus};
use crate::ak820_rgb_audio::{self as audio, Capture, Options as AudioOptions};
use crate::ak820_rgb_compositor::Scene;
use crate::ak820_rgb_scheduler::Frame;
pub(crate) enum Input {
    Scene,
    Applications {
        rules: crate::ak820_rgb_apps::Playback,
        demo: bool,
        active: Option<usize>,
    },
    Static(Frame),
    Music {
        capture: Capture,
        options: AudioOptions,
    },
    MusicDemo(AudioOptions),
    OpenRgb {
        bridge: Bridge,
        last: Option<Frame>,
    },
}

pub(crate) fn scale_input(frame: Frame, brightness: u8) -> Frame {
    let cap = u16::from(brightness.min(crate::ak820_rgb::RGB_MAX_BRIGHTNESS));
    frame.map(|rgb| rgb.map(|value| (u16::from(value) * cap / 255) as u8))
}

impl Input {
    pub(crate) fn brightness_at(&self, scene: &Scene, minute: u16) -> u8 {
        match self {
            Self::Applications { rules, active, .. } => rules.brightness_at(scene, *active, minute),
            _ => scene.brightness_at(minute),
        }
    }

    pub(crate) fn frame(
        &mut self,
        scene: &Scene,
        elapsed: u64,
        minute: u16,
    ) -> Result<Option<Frame>, String> {
        self.playback_frame(scene, elapsed, minute, false)
    }

    pub(crate) fn playback_frame(
        &mut self,
        scene: &Scene,
        elapsed: u64,
        minute: u16,
        sample_layers: bool,
    ) -> Result<Option<Frame>, String> {
        let brightness = scene.brightness_at(minute);
        match self {
            Self::Applications {
                rules,
                demo,
                active,
            } => {
                if !*demo {
                    *active = rules.resolve(crate::app_discovery::lighting_foreground().as_ref());
                }
                rules
                    .frame(scene, *active, elapsed, minute)
                    .map(Some)
                    .map_err(str::to_owned)
            }
            Self::Static(frame) => Ok(Some(*frame)),
            Self::Scene => scene
                .render(elapsed, minute)
                .map(Some)
                .map_err(str::to_owned),
            Self::Music { capture, options } => {
                let bars = if sample_layers {
                    capture.poll_spectrum(true)?
                } else {
                    capture.poll()?
                };
                Ok(bars.map(|bars| audio::render(&bars, options, brightness)))
            }
            Self::MusicDemo(options) => Ok(Some(audio::render(
                &audio::demo_bars(elapsed),
                options,
                brightness,
            ))),
            Self::OpenRgb { bridge, last } => {
                let snapshot = bridge.poll();
                match snapshot.status {
                    BridgeStatus::Listening | BridgeStatus::Connected => {
                        if snapshot.frame.is_some() {
                            *last = snapshot.frame;
                        }
                        Ok(last.map(|frame| scale_input(frame, brightness)))
                    }
                    BridgeStatus::Fault(error) => Err(format!("OpenRGB: {error}")),
                    BridgeStatus::Disconnected | BridgeStatus::Stopped => {
                        Err("OpenRGB source disconnected".into())
                    }
                }
            }
        }
    }
}
