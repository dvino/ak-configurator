//! Shared volatile lighting inputs for the desktop and stdio owners.
use crate::ak820_openrgb_bridge::{Bridge, Status as BridgeStatus};
use crate::ak820_rgb_audio::{self as audio, Capture, Options as AudioOptions};
use crate::ak820_rgb_compositor::{Feeds, Scene, Signals};
use crate::ak820_rgb_scheduler::Frame;

/// One explicit start grants this exact set of sources only. A scene file,
/// a newly enabled layer or a foreground change cannot grant access.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Grants {
    pub(crate) audio: Option<AudioOptions>,
    pub(crate) port: Option<u16>,
}
impl Grants {
    pub(crate) fn permits(&self, needs: Feeds) -> bool {
        needs.audio == self.audio.is_some()
            && needs.openrgb == self.port.is_some()
            && self.port.is_none_or(|port| port >= 1024)
            && self
                .audio
                .as_ref()
                .is_none_or(|options| options.validate().is_ok())
    }
}

/// A single capture and a single loopback listener serve every scene layer.
pub(crate) struct LiveFeeds {
    capture: Option<Capture>,
    bridge: Option<Bridge>,
    last: Option<Frame>,
}
impl LiveFeeds {
    pub(crate) fn start(needs: Feeds, grants: &Grants) -> Result<Box<Self>, String> {
        if !needs.any() || !grants.permits(needs) {
            return Err("Confirm the exact inputs used by the scene".into());
        }
        let bridge = grants
            .port
            .map(Bridge::start)
            .transpose()
            .map_err(|e| e.to_string())?;
        let capture = grants.audio.as_ref().map(Capture::start).transpose()?;
        Ok(Box::new(Self {
            capture,
            bridge,
            last: None,
        }))
    }

    pub(crate) fn needs(&self) -> Feeds {
        Feeds {
            audio: self.capture.is_some(),
            openrgb: self.bridge.is_some(),
        }
    }

    pub(crate) fn bridge(&self) -> Option<&Bridge> {
        self.bridge.as_ref()
    }

    fn frame(
        &mut self,
        scene: &Scene,
        elapsed: u64,
        minute: u16,
        cap: u8,
    ) -> Result<Frame, String> {
        let needs = self.needs();
        if needs.union(scene.feeds()) != needs {
            return Err("Scene inputs changed".into());
        }
        let bars = self
            .capture
            .as_mut()
            .map(|capture| capture.poll_spectrum(true))
            .transpose()?
            .flatten();
        if let Some(bridge) = &self.bridge {
            update_openrgb(bridge, &mut self.last)?;
        }
        scene
            .render_signals(
                elapsed,
                minute,
                cap,
                None,
                Signals {
                    bars: bars.as_ref(),
                    openrgb: self.last.as_ref(),
                },
            )
            .map_err(str::to_owned)
    }
}

fn update_openrgb(bridge: &Bridge, last: &mut Option<Frame>) -> Result<(), String> {
    let snapshot = bridge.poll();
    match snapshot.status {
        BridgeStatus::Listening | BridgeStatus::Connected => {
            if snapshot.frame.is_some() {
                *last = snapshot.frame;
            }
            Ok(())
        }
        BridgeStatus::Fault(error) => Err(format!("OpenRGB: {error}")),
        BridgeStatus::Disconnected | BridgeStatus::Stopped => {
            Err("OpenRGB source disconnected".into())
        }
    }
}

pub(crate) enum Input {
    Scene,
    Layered(Box<LiveFeeds>),
    Applications {
        feeds: Option<Box<LiveFeeds>>,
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
    pub(crate) fn live_feeds(&self) -> Option<&LiveFeeds> {
        match self {
            Self::Layered(feeds)
            | Self::Applications {
                feeds: Some(feeds), ..
            } => Some(feeds),
            _ => None,
        }
    }

    pub(crate) fn accepts_scene(&self, scene: &Scene) -> bool {
        match self {
            Self::Scene => !scene.feeds().any(),
            Self::Layered(feeds) => feeds.needs() == scene.feeds(),
            Self::Applications {
                rules, feeds, demo, ..
            } => {
                *demo || rules.feeds(scene) == feeds.as_ref().map(|f| f.needs()).unwrap_or_default()
            }
            // These inputs only use desktop brightness and quiet hours.
            _ => true,
        }
    }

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
                feeds,
            } => {
                if !*demo {
                    *active = rules.resolve(crate::app_discovery::lighting_foreground().as_ref());
                    let selected = rules.selected(scene, *active)?;
                    if let Some(feeds) = feeds {
                        return feeds.frame(selected, elapsed, minute, brightness).map(Some);
                    }
                    if selected.feeds().any() {
                        return Err("Start the required external inputs first".into());
                    }
                }
                rules
                    .frame(scene, *active, elapsed, minute)
                    .map(Some)
                    .map_err(str::to_owned)
            }
            Self::Layered(feeds) => feeds.frame(scene, elapsed, minute, brightness).map(Some),
            Self::Scene if scene.feeds().any() => {
                Err("Start the required external inputs first".into())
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
                update_openrgb(bridge, last)?;
                Ok(last.map(|frame| scale_input(frame, brightness)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820_rgb_apps::Look;

    #[cfg(target_os = "linux")]
    #[test]
    fn mixed_live_feeds_render_retain_and_stop_on_bridge_fault() {
        use std::io::{Read, Write};
        use std::net::{Ipv4Addr, TcpListener, TcpStream};
        use std::time::{Duration, Instant};

        let directory = tempfile::tempdir().unwrap();
        let helper = directory.path().join("fake-cava");
        std::fs::write(&helper, b"#!/usr/bin/python3\nimport sys,time\nsys.stdout.write('255;' * 16 + '\\n'); sys.stdout.flush()\ntime.sleep(30)\n").unwrap();
        let (capture, pid) = Capture::fake_for_test(&helper).unwrap();
        let bridge = Bridge::start(0).unwrap();
        let port = bridge.port();
        let mut input = Input::Layered(Box::new(LiveFeeds {
            capture: Some(capture),
            bridge: Some(bridge),
            last: None,
        }));
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let send = |client: &mut TcpStream, id: u32, payload: &[u8]| {
            let mut packet = b"ORGB".to_vec();
            packet.extend_from_slice(&0u32.to_le_bytes());
            packet.extend_from_slice(&id.to_le_bytes());
            packet.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            packet.extend_from_slice(payload);
            client.write_all(&packet).unwrap();
        };
        let source = [[255, 0, 0]; crate::ak820_rgb::LED_COUNT];
        let mut payload = vec![0; 4];
        payload.extend_from_slice(&(source.len() as u16).to_le_bytes());
        for color in source {
            payload.extend_from_slice(&[color[0], color[1], color[2], 0]);
        }
        let len = payload.len() as u32;
        payload[..4].copy_from_slice(&len.to_le_bytes());
        send(&mut client, 1050, &payload);
        // The ordered response is a barrier for the preceding update.
        send(&mut client, 0, &[]);
        let mut response = [0; 20];
        client.read_exact(&mut response).unwrap();
        assert_eq!(&response[..4], b"ORGB");
        assert_eq!(&response[16..], &1u32.to_le_bytes());

        let mut scene = Look::Studio.scene();
        scene.base.brightness = 160;
        assert_eq!(scene.feeds(), Feeds { audio: true, openrgb: true });
        let bars = [255; 16];
        let expected = scene.render_signals(0, 0, 160, None, Signals {
            bars: Some(&bars), openrgb: Some(&source),
        }).unwrap();
        // Verify that each source layer and an ordinary layer contribute to
        // the composed result, rather than only checking feed acquisition.
        for index in [1, 5, 6, 7] {
            let mut reduced = scene.clone();
            reduced.layers[index].enabled = false;
            assert_ne!(expected, reduced.render_signals(0, 0, 160, None, Signals {
                bars: Some(&bars), openrgb: Some(&source),
            }).unwrap(), "layer {index} did not contribute");
        }
        let without_audio = scene.render_signals(0, 0, 160, None, Signals {
            bars: None, openrgb: Some(&source),
        }).unwrap();
        assert_ne!(expected, without_audio);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if input.frame(&scene, 0, 0).unwrap().unwrap() == expected { break; }
            assert!(Instant::now() < deadline, "fake CAVA sample was not received");
            std::thread::yield_now();
        }
        // Both sources must remain available after their one-shot updates.
        assert_eq!(input.frame(&scene, 0, 0).unwrap(), Some(expected));
        assert_eq!(input.frame(&scene, 0, 0).unwrap(), Some(expected));

        send(&mut client, u32::MAX, &[]);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Err(error) = input.frame(&scene, 0, 0) {
                assert!(error.starts_with("OpenRGB: "), "{error}");
                break;
            }
            assert!(Instant::now() < deadline, "bridge fault was not reported");
            std::thread::yield_now();
        }
        assert!(input.frame(&scene, 0, 0).is_err());
        drop(input);
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
        let _listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    }

    #[test]
    fn a_preset_is_not_a_grant_and_never_plays_a_demo_frame_as_live_data() {
        let scene = Look::Studio.scene();
        let both = scene.feeds();
        let mut grants = Grants::default();
        assert!(!grants.permits(both));
        grants.audio = Some(AudioOptions::default());
        assert!(!grants.permits(both));
        grants.port = Some(1023);
        assert!(!grants.permits(both));
        grants.port = Some(6742);
        assert!(grants.permits(both));
        assert!(!grants.permits(Feeds {
            audio: true,
            openrgb: false
        }));
        assert!(!grants.permits(Feeds::default()));
        grants.audio.as_mut().unwrap().sensitivity = 0;
        assert!(!grants.permits(both));
        let mut input = Input::Scene;
        assert!(!input.accepts_scene(&scene));
        assert!(input.frame(&scene, 0, 0).is_err());
        assert!(input.accepts_scene(&Look::Game.scene()));
    }
}
