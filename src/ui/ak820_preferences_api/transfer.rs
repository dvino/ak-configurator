// SPDX-License-Identifier: GPL-3.0-or-later
//! The operator picks the file. The client never supplies a path, sees
//! file contents or inherits the operator's consent on another machine.
use super::{process, revision, Editor, Request};
use crate::app::ak820_portable_preferences::{Error, Portable};
use crate::app::AppSettings;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Export,
    Import,
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Operation cancelled".into());
    }
    if crate::mcp::boundary::request_expired() {
        return Err("Settings dialog timed out".into());
    }
    Ok(())
}

impl Editor {
    pub(super) fn transfer(
        &mut self,
        direction: Direction,
        mock: bool,
        expected: &str,
        confirm: bool,
        cancel: &AtomicBool,
        begin_commit: &dyn Fn() -> Result<(), String>,
    ) -> Result<Value, String> {
        if !confirm {
            return Err("Confirm opening the settings file dialog first".into());
        }
        self.check_revision(mock, expected)?;
        check_cancel(cancel)?;
        let file = if mock {
            None
        } else {
            let path = select_file(Dialog::Settings(direction), cancel)?;
            check_cancel(cancel)?;
            let Some(path) = path else {
                return Ok(json!({"cancelled":true,"synthetic":false}));
            };
            Some(path)
        };
        let incoming = match (direction, file.as_deref()) {
            (Direction::Export, _) => None,
            (Direction::Import, Some(path)) => Some(Portable::read(path).map_err(Error::mcp)?),
            (Direction::Import, None) => Some(
                Portable::decode(
                    self.mock_transfer
                        .as_deref()
                        .ok_or("Export synthetic settings first")?,
                )
                .map_err(Error::mcp)?,
            ),
        };
        let mut exported = None;
        let mut backup = None;
        // A dialog can remain open while another writer commits changes.
        // Recheck the revision under the desktop lock after it closes.
        let result = self.transaction(mock, |bytes| {
            process(bytes, Request::Read {})?;
            if revision(bytes) != expected {
                return Err("Local preferences changed. Read them again".into());
            }
            check_cancel(cancel)?;
            let mut settings: AppSettings =
                serde_json::from_slice(bytes).map_err(|_| "Invalid local preferences")?;
            crate::app::app_storage::apply_app_settings_migrations(
                &mut settings,
                std::str::from_utf8(bytes).ok(),
            );
            let current = Portable::from_settings(&settings).map_err(Error::mcp)?;
            let updated = if let Some(incoming) = incoming {
                let raw = crate::ak820_settings_backup::parse_json(bytes)
                    .map_err(|_| "Invalid local preferences")?;
                let patched = incoming.merge(raw).map_err(Error::mcp)?;
                let updated =
                    serde_json::to_vec_pretty(&patched).map_err(|_| "Cannot encode preferences")?;
                process(&updated, Request::Read {})?;
                begin_commit()?;
                if mock {
                    backup = Some(current.encode().map_err(Error::mcp)?);
                } else {
                    current.backup().map_err(Error::mcp)?;
                }
                Some(updated)
            } else {
                begin_commit()?;
                if let Some(path) = file {
                    current.save(&path).map_err(Error::mcp)?;
                } else {
                    exported = Some(current.encode().map_err(Error::mcp)?);
                }
                None
            };
            let next = updated.as_deref().map(revision);
            Ok((
                json!({
                    "revision": next.as_deref().unwrap_or(expected),
                    "backup_created": updated.is_some(),
                    "cancelled": false,
                    "synthetic": mock,
                }),
                updated,
            ))
        })?;
        if exported.is_some() {
            self.mock_transfer = exported;
        }
        if backup.is_some() {
            self.mock_backup = backup;
        }
        Ok(result)
    }
}

enum Dialog {
    BackupFolder,
    Settings(Direction),
    UpdateReport,
}

pub(crate) fn choose_update_report(cancel: &AtomicBool) -> Result<Option<PathBuf>, String> {
    select_file(Dialog::UpdateReport, cancel)
}

pub(super) fn choose_folder(cancel: &AtomicBool) -> Result<Option<PathBuf>, String> {
    select_file(Dialog::BackupFolder, cancel)
}

const CANCEL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

#[cfg(not(target_os = "macos"))]
fn select_file(dialog: Dialog, cancel: &AtomicBool) -> Result<Option<PathBuf>, String> {
    // The stdio worker must be able to finish on cancellation or EOF even
    // while the desktop owns the dialog. Drop any late selection.
    let picker = async move {
        let picker = rfd::AsyncFileDialog::new();
        let selection = match dialog {
            Dialog::BackupFolder => picker.pick_folder().await,
            Dialog::UpdateReport => {
                picker
                .add_filter("Settings report", &["json"])
                .set_file_name("ak820-settings-report.json")
                    .save_file()
                    .await
            }
            Dialog::Settings(direction) => {
                let picker = picker.add_filter("AK Configurator settings", &["entsettings"]);
                match direction {
                    Direction::Import => picker.pick_file().await,
                    Direction::Export => {
                        picker
                            .set_file_name("ak-configurator.entsettings")
                            .save_file()
                            .await
                    }
                }
            }
        };
        selection.map(|file| file.path().to_owned())
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|_| "Cannot open settings dialog")?;
    runtime.block_on(async {
        tokio::pin!(picker);
        loop {
            check_cancel(cancel)?;
            tokio::select! {
                selected = &mut picker => return Ok(selected),
                _ = tokio::time::sleep(CANCEL_INTERVAL) => {}
            }
        }
    })
}

#[cfg(target_os = "macos")]
fn select_file(dialog: Dialog, cancel: &AtomicBool) -> Result<Option<PathBuf>, String> {
    use std::process::{Command, Stdio};
    // The stdio worker is not the Cocoa main thread. The scripts take no
    // arguments from the client and never interpolate the selected file.
    let command = match dialog {
        Dialog::BackupFolder => {
            r#"POSIX path of (choose folder with prompt "Choose the AK Configurator backup folder")"#
        }
        Dialog::UpdateReport => {
            r#"POSIX path of (choose file name with prompt "Save AK820 settings report" default name "ak820-settings-report.json")"#
        }
        Dialog::Settings(Direction::Import) => {
            r#"POSIX path of (choose file with prompt "Import AK Configurator settings")"#
        }
        Dialog::Settings(Direction::Export) => {
            r#"POSIX path of (choose file name with prompt "Export AK Configurator settings" default name "ak-configurator.entsettings")"#
        }
    };
    let mut child = Command::new("/usr/bin/osascript")
        .args(["-e", command])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot open settings dialog")?;
    loop {
        let progress = check_cancel(cancel).and_then(|_| {
            child
                .try_wait()
                .map_err(|_| "Cannot complete settings dialog".into())
        });
        match progress {
            Ok(Some(_)) => break,
            Ok(None) => std::thread::sleep(CANCEL_INTERVAL),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|_| "Cannot complete settings dialog")?;
    if !output.status.success() {
        if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
            return Ok(None);
        }
        return Err("Cannot complete settings dialog".into());
    }
    let text = std::str::from_utf8(&output.stdout)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| s.starts_with('/') && s.len() <= 4096 && !s.chars().any(char::is_control))
        .ok_or("Invalid selection")?;
    Ok(Some(PathBuf::from(text)))
}
