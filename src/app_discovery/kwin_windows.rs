//! Resolve each normal window like the foreground monitor. KWin sends the
//! class and PID to the local receiver. Titles are never requested, and the
//! PID is discarded after resolving the executable through the kernel.
use super::{
    add_window_identities, kwin_connection, kwin_scripting_proxy, linux_app_from_pid,
    strict_application_identity, unload_kwin_script, DetectedApplication,
};
use std::{io::Write, sync::mpsc, time::Duration};

const PATH: &str = "/org/ergohaven/Entropy/KWinWindows1";
const ERROR: &str = "KWin window discovery unavailable";
const TIMEOUT: Duration = Duration::from_millis(350);
const MAX_PAYLOAD: usize = 65536;
const MAX_WINDOWS: usize = 512;
const SCRIPT: &str = r#"
const windows = workspace.windowList();
if (windows.length > 512) throw new Error("Too many windows");
const result = [];
for (let i = 0; i < windows.length && i < 512; i++) {
    const w = windows[i];
    if (w && w.normalWindow && !w.deleted) {
        const name = String(w.resourceClass || "");
        const pid = Number(w.pid);
        if (name.length <= 256 && pid > 0) result.push([name, pid]);
    }
}
callDBus("@BUS@", "/org/ergohaven/Entropy/KWinWindows1",
         "org.ergohaven.Entropy.KWinWindows1", "Windows", JSON.stringify(result));
"#;

struct Receiver {
    kwin: zbus::names::OwnedUniqueName,
    sender: mpsc::SyncSender<String>,
}

#[zbus::interface(name = "org.ergohaven.Entropy.KWinWindows1")]
impl Receiver {
    fn windows(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        payload: String,
    ) -> zbus::fdo::Result<()> {
        if header.sender().map(|name| name.as_str()) != Some(self.kwin.as_str()) {
            return Err(zbus::fdo::Error::AccessDenied(
                "Only KWin can report windows".into(),
            ));
        }
        if payload.len() > MAX_PAYLOAD {
            return Err(zbus::fdo::Error::LimitsExceeded(
                "Window list too large".into(),
            ));
        }
        let _ = self.sender.try_send(payload);
        Ok(())
    }
}

fn parse(payload: &str) -> Result<Vec<DetectedApplication>, &'static str> {
    parse_with(payload, |pid| linux_app_from_pid(pid, ""))
}

fn parse_with(
    payload: &str,
    resolve: impl Fn(u32) -> Option<DetectedApplication>,
) -> Result<Vec<DetectedApplication>, &'static str> {
    if payload.len() > MAX_PAYLOAD {
        return Err(ERROR);
    }
    let value: serde_json::Value = serde_json::from_str(payload).map_err(|_| ERROR)?;
    let value = match value {
        serde_json::Value::String(inner) => serde_json::from_str(&inner).map_err(|_| ERROR)?,
        value => value,
    };
    let windows: Vec<(String, u32)> = serde_json::from_value(value).map_err(|_| ERROR)?;
    if windows.len() > MAX_WINDOWS {
        return Err(ERROR);
    }
    let mut apps = Vec::new();
    for (name, pid) in windows {
        if name.len() > 256
            || name
                .chars()
                .any(|c| c.is_control() || c == '/' || c == '\\')
        {
            return Err(ERROR);
        }
        let name = name.trim();
        if name.is_empty() || pid == 0 {
            continue;
        }
        // Never save a class-only rule for a disappeared or inaccessible
        // process. An unrelated window may use exactly the same class.
        let Some(mut app) = resolve(pid) else {
            continue;
        };
        add_window_identities(&mut app, [name]);
        if !apps
            .iter()
            .any(|other| strict_application_identity(other, &app))
        {
            apps.push(app);
        }
    }
    Ok(apps)
}

struct LoadedScript<'a> {
    scripting: &'a zbus::blocking::Proxy<'static>,
    name: String,
}
impl Drop for LoadedScript<'_> {
    fn drop(&mut self) {
        unload_kwin_script(self.scripting, &self.name);
    }
}

pub(super) fn scan() -> Result<Vec<DetectedApplication>, &'static str> {
    let connection = kwin_connection(zbus::blocking::connection::Builder::session(), TIMEOUT)
        .map_err(|_| ERROR)?;
    let bus_name = connection.unique_name().ok_or(ERROR)?.to_string();
    if !bus_name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b":._-".contains(&b))
    {
        return Err(ERROR);
    }
    let bus = zbus::blocking::Proxy::new(
        &connection,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .map_err(|_| ERROR)?;
    let kwin = bus
        .call("GetNameOwner", &("org.kde.KWin",))
        .map_err(|_| ERROR)?;
    let (sender, received) = mpsc::sync_channel(1);
    connection
        .object_server()
        .at(PATH, Receiver { kwin, sender })
        .map_err(|_| ERROR)?;
    let scripting = kwin_scripting_proxy(&connection).map_err(|_| ERROR)?;
    // NamedTempFile creates a private, unique file and deletes it on every exit.
    let mut file = tempfile::Builder::new()
        .prefix("entropy-kwin-windows-")
        .suffix(".js")
        .tempfile()
        .map_err(|_| ERROR)?;
    file.write_all(SCRIPT.replace("@BUS@", &bus_name).as_bytes())
        .map_err(|_| ERROR)?;
    let name = file
        .path()
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or(ERROR)?
        .to_owned();
    // Install the guard before load: even a timed-out load gets a queued unload.
    let guard = LoadedScript {
        scripting: &scripting,
        name,
    };
    let path = file.path().to_str().ok_or(ERROR)?;
    let id: i32 = scripting
        .call("loadScript", &(path, &guard.name))
        .map_err(|_| ERROR)?;
    if id < 0 {
        return Err(ERROR);
    }
    let script = zbus::blocking::Proxy::new(
        &connection,
        "org.kde.KWin",
        format!("/Scripting/Script{id}"),
        "org.kde.kwin.Script",
    )
    .map_err(|_| ERROR)?;
    script.call::<_, _, ()>("run", &()).map_err(|_| ERROR)?;
    let payload = received.recv_timeout(TIMEOUT).map_err(|_| ERROR)?;
    parse(&payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_focus_and_keeps_classes_distinct_on_one_executable() {
        let pid = std::process::id();
        let data = serde_json::json!([
            ["org.example.App", pid],
            ["org.example.App", pid],
            ["", pid],
            ["Other", pid],
            ["Missing", 0]
        ]);
        let apps = parse(&data.to_string()).unwrap();
        assert_eq!(apps.len(), 2);
        let status = super::super::kwin_window_status("KWin", "", "org.example.App", pid);
        let super::super::ForegroundState::Focused(focus) = status.state else {
            panic!("no focused process")
        };
        assert!(strict_application_identity(&apps[0], &focus));
        assert!(!strict_application_identity(&apps[1], &focus));
        assert!(apps
            .iter()
            .all(|app| app.window_title.is_empty() && app.executable.starts_with('/')));
        assert_eq!(
            parse(&serde_json::to_string(&data.to_string()).unwrap())
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn unrelated_processes_with_a_shared_class_do_not_share_a_rule() {
        let apps = parse_with(
            r#"[["Editor",1],["Editor",2],["Editor",3],["Editor",4]]"#,
            |pid| {
                let (path, name) = match pid {
                    1 | 2 => ("/opt/a/writer", "writer"),
                    3 => ("/opt/b/notes", "notes"),
                    _ => return None,
                };
                Some(DetectedApplication {
                    executable: path.into(),
                    display_name: name.into(),
                    identities: vec![name.into()],
                    window_title: String::new(),
                })
            },
        )
        .unwrap();
        assert_eq!(apps.len(), 2);
        let targets = crate::ak820_rgb_apps::Target::choices(&apps);
        assert_eq!(targets.len(), 2);
        assert!(!targets[0].same(&targets[1]));
        assert!(targets.iter().all(|t| !t.choice_name().contains('/')));
        assert!(parse_with(r#"[["Editor",1]]"#, |_| None)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn rejects_invalid_or_unbounded_payloads() {
        assert!(parse("{}").is_err());
        assert!(parse(r#"[["/private/path",1]]"#).is_err());
        assert!(parse(r#"[["App",-1]]"#).is_err());
        assert!(parse(r#"[["App",4294967296]]"#).is_err());
        assert!(parse(&format!(
            "[{}]",
            vec![r#"["App",1]"#; MAX_WINDOWS + 1].join(",")
        ))
        .is_err());
        assert!(parse(&"x".repeat(MAX_PAYLOAD + 1)).is_err());
    }
    #[test]
    fn script_requests_class_and_pid_without_titles() {
        assert!(SCRIPT.contains("workspace.windowList()"));
        assert!(!SCRIPT.contains("caption"));
        assert!(SCRIPT.contains("Number(w.pid)"));
    }
}
