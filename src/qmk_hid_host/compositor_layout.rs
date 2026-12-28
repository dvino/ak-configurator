// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only layout sampling. Avoid launching a command ten times per
//! second. A busy compositor, conflicting devices or an unknown language
//! must never silently select English or keep the last indication alive.

use crate::app_discovery::{linux_foreground_backend, LinuxForegroundBackend};
use serde::Deserialize;
use socket2::{Domain, SockAddr, Socket, Type};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_REPLY: usize = 256 * 1024;
const BUDGET: Duration = Duration::from_millis(75);
const GET_INPUTS: u32 = 100;

pub(super) enum Source {
    Sway(PathBuf),
    Hyprland(PathBuf),
}

impl Source {
    pub(super) fn from_session() -> Option<Self> {
        match linux_foreground_backend() {
            LinuxForegroundBackend::Sway => {
                let path = PathBuf::from(std::env::var_os("SWAYSOCK")?);
                path.is_absolute().then_some(Self::Sway(path))
            }
            LinuxForegroundBackend::Hyprland => {
                let root = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
                let instance = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
                hyprland_path(&root, &instance).map(Self::Hyprland)
            }
            _ => None,
        }
    }

    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Sway(_) => "Sway IPC",
            Self::Hyprland(_) => "Hyprland IPC",
        }
    }

    pub(super) fn current_layout_index(&self) -> Option<u8> {
        let path = match self {
            Self::Sway(path) | Self::Hyprland(path) => path,
        };
        let deadline = Instant::now() + BUDGET;
        let mut socket = Socket::new(Domain::UNIX, Type::STREAM, None).ok()?;
        // A blocking connect can stall indefinitely on a full Unix socket queue.
        socket.set_nonblocking(true).ok()?;
        socket.connect(&SockAddr::unix(path).ok()?).ok()?;
        socket.set_nonblocking(false).ok()?;
        socket.set_write_timeout(Some(BUDGET)).ok()?;
        let mut reply = Vec::new();
        match self {
            Self::Sway(_) => {
                // Sway IPC uses a 14-byte header with native-endian u32s.
                let mut header = *b"i3-ipc\0\0\0\0\0\0\0\0";
                header[10..].copy_from_slice(&GET_INPUTS.to_ne_bytes());
                socket.write_all(&header).ok()?;
                let mut received = [0; 14];
                read_exact(&mut socket, &mut received, deadline)?;
                if received[..6] != header[..6] || received[10..] != header[10..] {
                    return None;
                }
                let length = u32::from_ne_bytes(received[6..10].try_into().ok()?) as usize;
                if length > MAX_REPLY {
                    return None;
                }
                reply.resize(length, 0);
                read_exact(&mut socket, &mut reply, deadline)?;
                sway_layout(&reply)
            }
            Self::Hyprland(_) => {
                socket.write_all(b"j/devices").ok()?;
                let mut chunk = [0; 4096];
                loop {
                    let count = read(&mut socket, &mut chunk, deadline)?;
                    if count == 0 {
                        return hyprland_layout(&reply);
                    }
                    if reply.len() + count > MAX_REPLY {
                        return None;
                    }
                    reply.extend_from_slice(&chunk[..count]);
                }
            }
        }
    }
}

fn hyprland_path(root: &Path, instance: &str) -> Option<PathBuf> {
    (root.is_absolute()
        && !instance.is_empty()
        && instance
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then(|| root.join("hypr").join(instance).join(".socket.sock"))
}

fn read(socket: &mut Socket, buf: &mut [u8], deadline: Instant) -> Option<usize> {
    let remaining = deadline.checked_duration_since(Instant::now())?;
    socket.set_read_timeout(Some(remaining)).ok()?;
    socket.read(buf).ok()
}

fn read_exact(socket: &mut Socket, mut buf: &mut [u8], deadline: Instant) -> Option<()> {
    while !buf.is_empty() {
        let count = read(socket, buf, deadline)?;
        if count == 0 {
            return None;
        }
        buf = &mut buf[count..];
    }
    Some(())
}

fn language(name: &str) -> Option<u8> {
    let name = name.trim();
    let base = match name.split_once(" (") {
        Some((base, variant)) if variant.ends_with(')') && variant.len() > 1 => base,
        _ => name,
    };
    match base {
        "English" => super::layout_code_index("en"),
        "Russian" => super::layout_code_index("ru"),
        _ => None,
    }
}

#[derive(Deserialize)]
struct Input {
    #[serde(rename = "type")]
    kind: String,
    xkb_active_layout_name: Option<String>,
    xkb_active_layout_index: Option<usize>,
    xkb_layout_names: Option<Vec<String>>,
}

fn sway_layout(reply: &[u8]) -> Option<u8> {
    let inputs: Vec<Input> = serde_json::from_slice(reply).ok()?;
    let mut layout = None;
    for input in inputs.iter().filter(|input| input.kind == "keyboard") {
        let name = input.xkb_active_layout_name.as_deref()?;
        if let (Some(index), Some(names)) = (input.xkb_active_layout_index, &input.xkb_layout_names)
        {
            if names.get(index)? != name {
                return None;
            }
        }
        let current = language(name)?;
        if layout.replace(current).is_some_and(|last| last != current) {
            return None;
        }
    }
    layout
}

#[derive(Deserialize)]
struct Devices {
    keyboards: Vec<Keyboard>,
}

#[derive(Deserialize)]
struct Keyboard {
    main: bool,
    active_keymap: String,
}

fn hyprland_layout(reply: &[u8]) -> Option<u8> {
    let devices: Devices = serde_json::from_slice(reply).ok()?;
    let mut main = devices.keyboards.iter().filter(|keyboard| keyboard.main);
    let primary = main.next()?;
    if main.next().is_some() {
        return None;
    }
    language(&primary.active_keymap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};

    #[test]
    fn only_a_known_unambiguous_active_layout_is_used() {
        assert_eq!(sway_layout(br#"[{"type":"pointer"},{"type":"keyboard","xkb_active_layout_name":"English (US)","xkb_active_layout_index":0,"xkb_layout_names":["English (US)","Russian"]}]"#), Some(0));
        assert_eq!(sway_layout(br#"[{"type":"keyboard","xkb_active_layout_name":"Russian"},{"type":"keyboard","xkb_active_layout_name":"Russian (phonetic)"}]"#), Some(1));
        for reply in [
            "[]",
            "null",
            "malformed",
            r#"[{"type":"keyboard","xkb_active_layout_name":"Russian","xkb_active_layout_index":1,"xkb_layout_names":["Russian"]}]"#,
            r#"[{"type":"keyboard","xkb_active_layout_name":"English (UK)"},{"type":"keyboard","xkb_active_layout_name":"Russian"}]"#,
            r#"[{"type":"keyboard","xkb_active_layout_name":"German"}]"#,
            r#"[{"type":"keyboard","xkb_active_layout_name":"English-ish"}]"#,
            r#"[{"type":"keyboard"},{"type":"keyboard","xkb_active_layout_name":"Russian"}]"#,
        ] {
            assert_eq!(sway_layout(reply.as_bytes()), None);
        }
        assert_eq!(hyprland_layout(br#"{"keyboards":[{"active_keymap":"Russian","main":true},{"active_keymap":"English (UK)","main":false}]}"#), Some(1));
        for reply in [
            "{}",
            "[]",
            "malformed",
            r#"{"keyboards":[{"active_keymap":"English","main":false}]}"#,
            r#"{"keyboards":[{"active_keymap":"Russian","main":true},{"active_keymap":"English","main":true}]}"#,
            r#"{"keyboards":[{"active_keymap":"German","main":true}]}"#,
        ] {
            assert_eq!(hyprland_layout(reply.as_bytes()), None);
        }
    }

    fn sample(
        make: fn(PathBuf) -> Source,
        serve: impl FnOnce(UnixStream) + Send + 'static,
    ) -> Option<u8> {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("compositor");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || serve(listener.accept().unwrap().0));
        let source = make(path);
        let value = source.current_layout_index();
        server.join().unwrap();
        assert_eq!(source.current_layout_index(), None);
        value
    }

    #[test]
    fn bounded_sway_request_accepts_fragmented_replies_and_checks_the_header() {
        let body = br#"[{"type":"keyboard","xkb_active_layout_name":"Russian"}]"#;
        for (i, result) in [Some(1), None, None, None, None].into_iter().enumerate() {
            let detected = sample(Source::Sway, move |mut stream| {
                let mut header = [0; 14];
                stream.read_exact(&mut header).unwrap();
                assert_eq!(&header[..10], b"i3-ipc\0\0\0\0");
                assert_eq!(header[10..], 100u32.to_ne_bytes());
                let length = match i {
                    3 => MAX_REPLY + 1,
                    4 => body.len() + 1,
                    _ => body.len(),
                };
                header[6..10].copy_from_slice(&(length as u32).to_ne_bytes());
                if i == 1 {
                    header[0] = 0;
                }
                if i == 2 {
                    header[10..].copy_from_slice(&4u32.to_ne_bytes());
                }
                stream.write_all(&header[..7]).unwrap();
                stream.write_all(&header[7..]).unwrap();
                if i == 0 || i == 4 {
                    stream.write_all(body).unwrap();
                }
            });
            assert_eq!(detected, result);
        }
    }

    #[test]
    fn only_a_read_only_hyprland_query_is_sent_and_stalled_replies_expire() {
        for s in ["", "../bad", ".", "a/b"] {
            assert!(hyprland_path(Path::new("/tmp/runtime"), s).is_none());
        }
        let path = hyprland_path(Path::new("/tmp/runtime"), "abcdef_123_456").unwrap();
        assert_eq!(
            path,
            Path::new("/tmp/runtime/hypr/abcdef_123_456/.socket.sock")
        );
        for (i, result) in [Some(0), None, None].into_iter().enumerate() {
            let detected = sample(Source::Hyprland, move |mut stream| {
                let mut request = [0; 9];
                stream.read_exact(&mut request).unwrap();
                assert_eq!(&request, b"j/devices");
                if i == 1 {
                    let _ = stream.write_all(&vec![b' '; MAX_REPLY + 1]);
                    return;
                }
                if i == 2 {
                    std::thread::sleep(BUDGET * 3);
                }
                let _ = stream
                    .write_all(br#"{"keyboards":[{"main":true,"active_keymap":"English (UK)"}]}"#);
            });
            assert_eq!(detected, result);
        }
    }
}
