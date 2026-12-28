// SPDX-License-Identifier: GPL-3.0-or-later
//! Executable/package smoke probe. This module has no device or network path.
use crate::ak820_settings_backup::sha256;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::PathBuf;

const USAGE: &str = "Usage: ak-configurator --self-check [--output NEW_JSON_FILE]";

fn parse_request(args: &[OsString]) -> Result<Option<Option<PathBuf>>, &'static str> {
    if !args.iter().skip(1).any(|arg| arg == "--self-check") {
        return Ok(None);
    }
    match &args[1..] {
        [flag] if flag == "--self-check" => Ok(Some(None)),
        [flag, output, path]
            if flag == "--self-check"
                && output == "--output"
                && !path.is_empty()
                && path != OsStr::new("--self-check") =>
        {
            Ok(Some(Some(PathBuf::from(path))))
        }
        _ => Err(USAGE),
    }
}

fn candidate_definition_sha256(bytes: &[u8]) -> Result<String, String> {
    let digest = sha256(bytes);
    if digest != crate::ak820_current::DEFINITION_SHA256 {
        return Err("Bundled beta.7 candidate definition differs from its pin".into());
    }
    Ok(digest)
}

fn report() -> Result<serde_json::Value, String> {
    let definition_sha256 =
        candidate_definition_sha256(include_bytes!("../assets/ak820/beta7-main.json"))?;
    // The editor definition and the separate update archive have different
    // scopes. Neither check reads a keyboard or authorizes an installation.
    let (release_catalog, bundle) = crate::ak820_update::bundled_identity()?;
    let _ = (
        crate::ak820_current::matrix(),
        crate::ak820_current::limits(),
    );
    let icon = crate::app_icon::egui_icon(32);
    if icon.rgba.len() != 32 * 32 * 4 || icon.width != 32 || icon.height != 32 {
        return Err("Invalid bundled application icon".into());
    }
    let architecture = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => return Err("Unsupported package architecture".into()),
    };
    if !matches!(std::env::consts::OS, "linux" | "windows" | "macos") {
        return Err("Unsupported package operating system".into());
    }
    Ok(serde_json::json!({
        "format": "ak-configurator-self-check-2",
        "application_version": env!("CARGO_PKG_VERSION"),
        "platform": format!("{}-{architecture}", std::env::consts::OS),
        "candidate_release": crate::ak820_current::RELEASE,
        "candidate_profile": "main",
        "candidate_modules": crate::ak820_current::MODULES,
        "candidate_definition_sha256": definition_sha256,
        "embedded_release_catalog_sha256": release_catalog,
        "embedded_bundle_sha256": bundle,
        "candidate_ihx_sha256": crate::ak820_current::IHX_SHA256,
        "candidate_packed_code_sha256": crate::ak820_current::PACKED_CODE_SHA256,
        "hardware_access": false,
        "network_access": false,
        "status": "passed",
    }))
}

fn publish(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut file =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| "Cannot create self-check report")?;
    file.write_all(bytes)
        .map_err(|_| "Cannot write self-check report")?;
    file.as_file()
        .sync_all()
        .map_err(|_| "Cannot sync self-check report")?;
    file.persist_noclobber(path)
        .map_err(|_| "Cannot publish self-check report; output must not exist")?;
    Ok(())
}

pub(crate) fn run_if_requested(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let args = args.into_iter().collect::<Vec<_>>();
    let request = match parse_request(&args) {
        Ok(None) => return None,
        Ok(Some(request)) => request,
        Err(error) => {
            eprintln!("{error}");
            return Some(2);
        }
    };
    let result = report().and_then(|value| {
        let mut bytes =
            serde_json::to_vec_pretty(&value).map_err(|_| "Cannot encode self-check report")?;
        bytes.push(b'\n');
        if let Some(path) = request {
            publish(&path, &bytes)
        } else {
            std::io::stdout()
                .lock()
                .write_all(&bytes)
                .map_err(|_| "Cannot write self-check report".into())
        }
    });
    Some(match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Package self-check failed: {error}");
            1
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn self_check_cannot_be_combined_with_device_or_gui_commands() {
        assert_eq!(parse_request(&args(&["app", "--demo-ak820"])), Ok(None));
        assert_eq!(
            parse_request(&args(&["app", "--self-check"])),
            Ok(Some(None))
        );
        for request in [
            vec!["app", "--self-check", "--ak820-helper"],
            vec!["app", "--self-check", "--output"],
            vec!["app", "--self-check", "--output", "", "--self-check"],
            vec!["app", "--minimized", "--self-check"],
        ] {
            assert!(parse_request(&args(&request)).is_err());
        }
    }

    #[test]
    fn self_check_validates_the_pinned_candidate_without_hardware() {
        let result = report().unwrap();
        assert_eq!(result["format"], "ak-configurator-self-check-2");
        assert_eq!(
            result["embedded_release_catalog_sha256"],
            sha256(include_bytes!("../assets/ak820/beta7-release-catalog.json"))
        );
        assert_eq!(
            result["embedded_bundle_sha256"],
            sha256(include_bytes!("../assets/ak820/beta7-firmware-bundle.zip"))
        );
        assert_eq!(result["candidate_release"], crate::ak820_current::RELEASE);
        assert_eq!(result["candidate_profile"], "main");
        assert_eq!(
            result["candidate_modules"],
            serde_json::json!(crate::ak820_current::MODULES)
        );
        assert_eq!(
            result["candidate_definition_sha256"],
            crate::ak820_current::DEFINITION_SHA256
        );
        assert_eq!(
            result["candidate_ihx_sha256"],
            crate::ak820_current::IHX_SHA256
        );
        assert_eq!(
            result["candidate_packed_code_sha256"],
            crate::ak820_current::PACKED_CODE_SHA256.unwrap()
        );
        assert_eq!(result["hardware_access"], false);
        assert_eq!(result["network_access"], false);
        assert_eq!(result["status"], "passed");
        assert!(candidate_definition_sha256(b"modified candidate").is_err());
    }

    #[test]
    fn report_publication_never_replaces_an_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("report.json");
        publish(&output, b"original\n").unwrap();
        assert!(publish(&output, b"replacement\n").is_err());
        assert_eq!(std::fs::read(&output).unwrap(), b"original\n");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
