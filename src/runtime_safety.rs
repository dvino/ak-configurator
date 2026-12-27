//! Process-wide isolation selected before any application services start.
//!
//! Never switch an already running process back to live access. TempDir owns
//! fresh storage; no preference, session token or cache is copied from a user.
use std::{ffi::OsString, path::PathBuf, sync::OnceLock};

struct Sandbox {
    // Retain ownership even when a test uses its separate config root.
    _root: tempfile::TempDir,
    smoke: bool,
}

static SANDBOX: OnceLock<Sandbox> = OnceLock::new();

pub(crate) fn isolated() -> bool {
    SANDBOX.get().is_some()
}

pub(crate) fn smoke_requested() -> bool {
    SANDBOX.get().is_some_and(|sandbox| sandbox.smoke)
}

pub(crate) fn config_dir() -> Option<PathBuf> {
    SANDBOX
        .get()
        .map(|sandbox| sandbox._root.path().join("config"))
}

pub(crate) fn initialize(args: impl IntoIterator<Item = OsString>) -> Result<(), String> {
    let args: Vec<_> = args.into_iter().skip(1).collect();
    // The upstream .entlayout command cannot represent the AK820 project or
    // authorize a device backup. Reject even an inline form before dispatching
    // any UI, proxy, discovery, storage, or single-instance operation.
    if args.iter().any(|arg| {
        let text = arg.to_string_lossy();
        text == "--export-layout" || text.starts_with("--export-layout=")
    }) {
        return Err(
            "AK820 does not support --export-layout. Use the local project editor in the demo."
                .into(),
        );
    }
    let entry_points = [
        "--self-check",
        "--entropy-hid-proxy",
        "--ak820-install-proxy",
        "--mcp-stdio",
        "--demo-ak820",
        "--runtime-smoke",
        "--ak820-helper",
    ];
    if args
        .iter()
        .filter(|arg| entry_points.iter().any(|mode| arg == mode))
        .count()
        > 1
    {
        return Err("Application entry points cannot be combined".into());
    }
    if args
        .iter()
        .any(|arg| arg.to_string_lossy().starts_with("--mcp-"))
        && args
            .iter()
            .any(|arg| !arg.to_string_lossy().starts_with("--mcp-"))
    {
        return Err("MCP cannot be combined with GUI or private helper arguments".into());
    }
    let smoke = args.iter().any(|arg| arg == "--runtime-smoke");
    let demo = args.iter().any(|arg| arg == "--demo-ak820");
    if !smoke && !demo {
        return Ok(());
    }
    // Offline GUI modes are deliberately not combined with helper/export/MCP
    // modes. In particular a malformed smoke invocation cannot start live HID.
    if args.len() != 1 {
        return Err("Use --runtime-smoke or --demo-ak820 as the only argument".into());
    }
    let root = tempfile::Builder::new()
        .prefix("ak-configurator-offline-")
        .tempdir()
        .map_err(|_| "Cannot create isolated application storage")?;
    SANDBOX
        .set(Sandbox { _root: root, smoke })
        .map_err(|_| "Application isolation was already initialized".to_owned())
}

pub(crate) const EXIT_INSTANCE_RUNNING: i32 = 3;
pub(crate) const EXIT_USAGE: i32 = 64;

/// Keep the native device picker shortcut without enabling Entropy exports.
pub(crate) fn gui_device(
    args: impl IntoIterator<Item = OsString>,
) -> Result<Option<String>, String> {
    let mut device = None;
    let mut args = args.into_iter().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy();
        let value = if arg == "--device" {
            args.next().and_then(|value| value.into_string().ok())
        } else if let Some(value) = arg.strip_prefix("--device=") {
            Some(value.to_owned())
        } else if arg == "--timeout" || arg.starts_with("--timeout=") {
            return Err("AK820 does not support --timeout".into());
        } else {
            continue;
        };
        let Some(value) = value.filter(|v| !v.trim().is_empty() && !v.starts_with("--")) else {
            return Err("--device requires one non-empty keyboard filter".into());
        };
        if device.replace(value).is_some() {
            return Err("--device can only be used once".into());
        }
    }
    Ok(device)
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_launch_still_accepts_one_device_filter() {
        let parse = |args: &[&str]| super::gui_device(args.iter().map(Into::into));
        for args in [
            vec!["app", "--device", "AK820"],
            vec!["app", "--minimized", "--device=AK820"],
        ] {
            assert_eq!(parse(&args).unwrap().as_deref(), Some("AK820"));
        }
        assert_eq!(parse(&["app", "--minimized"]).unwrap(), None);
        for args in [
            vec!["app", "--device"],
            vec!["app", "--device="],
            vec!["app", "--device", "  "],
            vec!["app", "--device", "--minimized"],
            vec!["app", "--device=A", "--device=B"],
            vec!["app", "--timeout=5"],
        ] {
            assert!(parse(&args).is_err());
        }
    }

    #[test]
    fn upstream_layout_exports_stop_before_any_service_starts() {
        for args in [
            vec!["app", "--export-layout", "-"],
            vec!["app", "--export-layout=~/private.entlayout"],
            vec!["app", "--minimized", "--export-layout=-"],
            vec!["app", "--device=AK820", "--export-layout", "layout"],
        ] {
            let reason = super::initialize(args.into_iter().map(Into::into)).unwrap_err();
            assert!(reason.contains("AK820"));
            assert!(!reason.contains("private.entlayout"));
        }
        assert!(!super::isolated());
    }

    #[test]
    fn conflicting_offline_modes_fail_before_initialization() {
        for args in [
            vec!["app", "--runtime-smoke", "--ak820-helper"],
            vec!["app", "--demo-ak820", "--entropy-hid-proxy"],
            vec!["app", "--runtime-smoke", "--mcp-stdio"],
        ] {
            assert!(super::initialize(args.into_iter().map(Into::into)).is_err());
        }
        assert!(!super::isolated());
        assert!(super::config_dir().is_none());
        assert!(crate::isolated_runtime());
    }
}
