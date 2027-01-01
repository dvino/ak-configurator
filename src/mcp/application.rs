// SPDX-License-Identifier: GPL-3.0-or-later
//! Application release delivery; independent of keyboard firmware and settings.
use super::{envelope, Backend, Engine, Shared};
use crate::app::app_update::{
    self,
    verified::{self, Channel, Offer},
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TesterLanguage {
    English,
    Russian,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    About {},
    /// A redacted local snapshot, optionally for a tracked operation.
    Report {
        #[serde(default)]
        operation_id: Option<String>,
    },
    /// Open a separate local window. Keystrokes cannot be read over MCP.
    OpenKeyTester {
        confirm_open_window: bool,
        #[serde(default)]
        language: Option<TesterLanguage>,
    },
    CloseKeyTester {},
    Check {
        #[serde(default)]
        include_prereleases: bool,
    },
    Download {
        offer_id: String,
    },
}

#[derive(Default)]
pub(super) struct State {
    offer: Option<(String, Option<Offer>)>,
    tester: Option<TesterWindow>,
}

fn flatpak(mock: bool) -> bool {
    if mock || cfg!(test) {
        false
    } else {
        app_update::app_updates_managed_by_flatpak()
    }
}

impl Backend {
    pub(super) fn application(&self, request: Request) -> Value {
        if let Request::Report { operation_id } = request {
            return self.support_report(operation_id.as_deref());
        }
        if matches!(request, Request::About {}) {
            let mock = self.inner.mock || cfg!(test);
            let mut result = self.result(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
                "platform_supported": verified::supported_platform(),
                "flatpak_managed": if mock { None } else { Some(flatpak(false)) },
                "synthetic": mock,
                "channels": ["stable", "include_prereleases"],
                "network_accessed": false,
                "key_tester":{"menu":"Config > Key tester", "demo":true,"input_exposed":false}
            }));
            result["evidence"] = json!("local_application");
            return result;
        }
        if !self.inner.control {
            return self.error(
                "authorization_denied",
                "This action requires --mcp-access=control",
            );
        }
        if matches!(
            request,
            Request::OpenKeyTester { .. } | Request::CloseKeyTester {}
        ) {
            if matches!(
                request,
                Request::OpenKeyTester {
                    confirm_open_window: false,
                    ..
                }
            ) {
                return self.error(
                    "INVALID_ARGUMENT",
                    "Confirm opening an isolated test window first",
                );
            }
            let mut reply =
                self.start_operation("key_tester", Duration::from_secs(20), move |e, s| {
                    e.application(s, request)
                });
            reply["evidence"] = json!(if self.inner.mock || cfg!(test) {
                "host_model"
            } else {
                "local_application"
            });
            return reply;
        }
        if flatpak(self.inner.mock || cfg!(test)) {
            return self.error(
                "MANAGED_BY_FLATPAK",
                "Update this application through Flatpak",
            );
        }
        if !verified::supported_platform() {
            return self.error(
                "UNSUPPORTED_PLATFORM",
                "Application updates are unavailable on this platform",
            );
        }
        let mut reply = self.start_operation(
            "application_update",
            Duration::from_secs(300),
            move |e, s| e.application(s, request),
        );
        reply["evidence"] = json!(if self.inner.mock || cfg!(test) {
            "host_model"
        } else {
            "local_application"
        });
        reply
    }
}

impl Engine {
    fn application(&mut self, s: &Shared, request: Request) -> Value {
        let local = matches!(
            request,
            Request::OpenKeyTester { .. } | Request::CloseKeyTester {}
        );
        let result = self.run_application(s, request);
        let (status, data, error) = match result {
            Ok(data) => ("ok", data, None),
            Err((code, message)) => (
                if code == "CANCELLED" {
                    "cancelled"
                } else {
                    "failed"
                },
                Value::Null,
                Some((code, message)),
            ),
        };
        let mut reply = envelope(s, status, data, error);
        reply["evidence"] = json!(if s.mock || cfg!(test) {
            "host_model"
        } else if local {
            "local_application"
        } else {
            "application_release_metadata"
        });
        reply
    }

    fn run_application(
        &mut self,
        s: &Shared,
        request: Request,
    ) -> Result<Value, (&'static str, &'static str)> {
        let cancelled = || s.cancel.load(Ordering::Acquire);
        if cancelled() {
            return Err(("CANCELLED", "Operation cancelled"));
        }
        let synthetic = s.mock || cfg!(test);
        match request {
            Request::About {} | Request::Report { .. } => unreachable!(),
            Request::OpenKeyTester { language, .. } => {
                if self
                    .application
                    .tester
                    .as_ref()
                    .is_some_and(TesterWindow::running)
                {
                    return Err(("OPERATION_BUSY", "Close the current test window first"));
                }
                self.application.tester = None;
                let window = if synthetic {
                    TesterWindow::Model
                } else {
                    TesterWindow::open(language, &cancelled)?
                };
                if cancelled() {
                    drop(window);
                    return Err(("CANCELLED", "Operation cancelled"));
                }
                self.application.tester = Some(window);
                Ok(json!({"synthetic":synthetic,"window_open":true,"input_exposed":false}))
            }
            Request::CloseKeyTester {} => {
                if let Some(window) = self.application.tester.take() {
                    window.close()?;
                }
                Ok(json!({"synthetic":synthetic,"window_open":false,"input_exposed":false}))
            }
            Request::Check {
                include_prereleases,
            } => {
                self.application.offer = None;
                if synthetic {
                    let id = format!(
                        "app-offer-{}-{}",
                        s.nonce,
                        s.sequence.fetch_add(1, Ordering::Relaxed)
                    );
                    self.application.offer = Some((id.clone(), None));
                    return Ok(
                        json!({"synthetic":true,"offer_id":id,"include_prereleases":include_prereleases,"update_available":true}),
                    );
                }
                let channel = if include_prereleases {
                    Channel::IncludePrereleases
                } else {
                    Channel::Stable
                };
                let offer = verified::check_sync(channel, &s.cancel).map_err(|_| {
                    if cancelled() {
                        ("CANCELLED", "Operation cancelled")
                    } else {
                        ("UPDATE_CHECK_FAILED", "Application update check failed")
                    }
                })?;
                if cancelled() {
                    return Err(("CANCELLED", "Operation cancelled"));
                }
                let Some(offer) = offer else {
                    return Ok(json!({"update_available":false,"prereleases_only":true}));
                };
                if !verified::is_newer(&offer) {
                    return Ok(json!({"update_available":false}));
                }
                let id = format!(
                    "app-offer-{}-{}",
                    s.nonce,
                    s.sequence.fetch_add(1, Ordering::Relaxed)
                );
                let data = json!({"update_available":true,"offer_id":id,"version":offer.version,"filename":offer.name,"size":offer.size,"sha256":offer.sha256,"release_url":offer.release_url});
                self.application.offer = Some((id, Some(offer)));
                Ok(data)
            }
            Request::Download { offer_id } => {
                let Some((id, offer)) = self.application.offer.as_ref() else {
                    return Err(("OFFER_STALE", "Check for an application update first"));
                };
                if id != &offer_id {
                    return Err((
                        "OFFER_STALE",
                        "Application update offer is stale or unknown",
                    ));
                }
                if synthetic {
                    return Ok(json!({"synthetic":true,"downloaded":false,"verified":false}));
                }
                let offer = offer.clone().ok_or((
                    "OFFER_STALE",
                    "Application update offer is stale or unknown",
                ))?;
                let release_url = offer.release_url.clone();
                let download = verified::download_sync(offer, &s.cancel).map_err(|_| {
                    if cancelled() {
                        ("CANCELLED", "Operation cancelled")
                    } else {
                        (
                            "UPDATE_DOWNLOAD_FAILED",
                            "Application update download failed; check again",
                        )
                    }
                })?;
                #[cfg(windows)]
                let download = {
                    let mut download = download;
                    download.keep_installer();
                    download
                };
                Ok(download_receipt(&download, &release_url))
            }
        }
    }
}

/// Keep the test process independent of the HID worker. Its output is a
/// single ready byte. Closing stdin on request or server shutdown dismisses
/// the window. A waiter reaps the process even if the user closes it first.
enum TesterWindow {
    Model,
    Native {
        stop: Option<std::sync::mpsc::Sender<()>>,
        waiter: Option<std::thread::JoinHandle<bool>>,
    },
}

/// Both startup failures and the normal waiter own a cleanup guard. The child
/// creates its isolated preferences under this parent-owned directory, so a
/// failed graphics driver that requires termination cannot strand them.
struct ManagedTester {
    child: std::process::Child,
    _storage: tempfile::TempDir,
}

impl ManagedTester {
    fn stop(&mut self) -> bool {
        drop(self.child.stdin.take());
        let start = std::time::Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if start.elapsed() < Duration::from_secs(2) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => return false,
            }
        }
    }

    fn wait(mut self, stop: std::sync::mpsc::Receiver<()>) -> bool {
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return true,
                Err(_) => return false,
                Ok(None) => {}
            }
            if !matches!(
                stop.recv_timeout(Duration::from_millis(200)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                return self.stop();
            }
        }
    }
}

impl Drop for ManagedTester {
    fn drop(&mut self) {
        if self.child.stdin.is_some() && self.stop() {
            return;
        }
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

type WindowFailure = (&'static str, &'static str);
const UNAVAILABLE: WindowFailure = ("TESTER_UNAVAILABLE", "Could not open the local test window");

impl TesterWindow {
    fn running(&self) -> bool {
        match self {
            Self::Model => true,
            Self::Native { waiter, .. } => {
                waiter.as_ref().is_some_and(|handle| !handle.is_finished())
            }
        }
    }

    fn open(
        language: Option<TesterLanguage>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, WindowFailure> {
        use std::{
            io::Read,
            process::{Command, Stdio},
            sync::mpsc,
            time::Instant,
        };
        let argument = match language {
            Some(TesterLanguage::English) => "--key-tester=en",
            Some(TesterLanguage::Russian) => "--key-tester=ru",
            None => "--key-tester",
        };
        let storage = tempfile::Builder::new()
            .prefix("ak820-test-window-")
            .tempdir()
            .map_err(|_| UNAVAILABLE)?;
        let child = Command::new(std::env::current_exe().map_err(|_| UNAVAILABLE)?)
            .arg(argument)
            .env("AK820_TESTER_MANAGED", "1")
            .env("TMPDIR", storage.path())
            .env("TMP", storage.path())
            .env("TEMP", storage.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| UNAVAILABLE)?;
        let mut process = ManagedTester {
            child,
            _storage: storage,
        };
        let mut output = process.child.stdout.take().expect("piped tester stdout");
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("tester-ready".into())
            .spawn(move || {
                let mut byte = [0];
                let _ = tx.send(output.read_exact(&mut byte).is_ok() && byte == *b"1");
            });
        let start = Instant::now();
        let ready = loop {
            if cancelled() || start.elapsed() >= Duration::from_secs(15) {
                break false;
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(ok) => break ok,
                Err(mpsc::RecvTimeoutError::Disconnected) => break false,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        if !ready || cancelled() {
            return Err(if cancelled() {
                ("CANCELLED", "Operation cancelled")
            } else {
                UNAVAILABLE
            });
        }
        let (stop, closed) = mpsc::channel();
        let waiter = std::thread::Builder::new()
            .name("tester-exit".into())
            .spawn(move || process.wait(closed))
            .map_err(|_| UNAVAILABLE)?;
        Ok(Self::Native {
            stop: Some(stop),
            waiter: Some(waiter),
        })
    }

    fn close(mut self) -> Result<(), WindowFailure> {
        self.finish()
    }

    fn finish(&mut self) -> Result<(), WindowFailure> {
        if let Self::Native { stop, waiter } = self {
            drop(stop.take());
            if let Some(waiter) = waiter.take() {
                if !matches!(waiter.join(), Ok(true)) {
                    return Err(("TIMEOUT", "The test window has not confirmed closing"));
                }
            }
        }
        Ok(())
    }
}

impl Drop for TesterWindow {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn download_receipt(download: &verified::VerifiedDownload, release_url: &str) -> Value {
    #[cfg(windows)]
    let hint = format!(r"%TEMP%\{}\{}",
        download.path.parent().and_then(std::path::Path::file_name)
            .and_then(|name| name.to_str()).filter(|name| name.starts_with("AK-Configurator-")).unwrap_or("AK-Configurator-*"),
        download.path.file_name().unwrap_or_default().to_string_lossy());
    #[cfg(not(windows))]
    let hint = "Find the archive in the platform application cache under ak-configurator/app-updates";
    json!({
        "downloaded": true,
        "integrity": "sha256_matches_release_metadata",
        "release_url": release_url,
        "cache_hint": hint,
        "install_hint": download.installer_instructions(crate::i18n::Language::English),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn failed_tester_startup_reaps_the_process_and_cleans_nested_storage() {
        use std::process::{Command, Stdio};
        for (command, graceful) in [("read -r _", true), ("exec sleep 30", false)] {
            let storage = tempfile::tempdir().unwrap();
            let root = storage.path().to_owned();
            std::fs::create_dir(root.join("ak-configurator-offline-starting")).unwrap();
            let child = Command::new("/bin/sh")
                .args(["-c", command])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let mut process = ManagedTester {
                child,
                _storage: storage,
            };
            assert_eq!(process.stop(), graceful);
            drop(process);
            assert!(!root.exists());
        }
    }

    #[test]
    fn download_receipt_shares_the_guide_without_exposing_the_cache_path() {
        let file = verified::VerifiedDownload::new("private-profile-folder/inert-archive".into());
        let page = "https://github.com/dvino/ak-configurator/releases/tag/v99.0.0";
        let result = download_receipt(&file, page);
        assert_eq!(result["release_url"], page);
        assert_eq!(
            result["install_hint"],
            file.installer_instructions(crate::i18n::Language::English)
        );
        assert!(!result.to_string().contains("private-profile-folder"));
    }

    #[test]
    fn strict_requests_and_prerelease_default() {
        assert!(matches!(
            serde_json::from_value::<Request>(json!({"action":"check"})).unwrap(),
            Request::Check {
                include_prereleases: false
            }
        ));
        for bad in [
            json!({"action":"check","url":"https://example.com"}),
            json!({"action":"download","offer_id":"x","path":"x"}),
            json!({"action":"install"}),
            json!({"action":"about","url":"https://example.com"}),
        ] {
            assert!(serde_json::from_value::<Request>(bad).is_err());
        }
    }
    fn finished(backend: &Backend, accepted: Value) -> Value {
        let id = accepted["data"]["operation_id"].as_str().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let cache = backend.inner.cached.lock().unwrap();
            let op = cache
                .operations
                .iter()
                .find(|(key, _)| key == id)
                .unwrap()
                .1
                .clone();
            drop(cache);
            if op["state"] != "running" {
                return op["result"].clone();
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    #[test]
    fn admission_synthetic_offers_and_stale_selectors() {
        let denied = Backend::with_access(true, false, false);
        assert_eq!(
            denied.application(Request::Check {
                include_prereleases: false
            })["error"]["code"],
            "authorization_denied"
        );
        assert_eq!(
            denied.application(Request::Download {
                offer_id: "unknown".into()
            })["error"]["code"],
            "authorization_denied"
        );
        denied.shutdown();
        let backend = Backend::with_access(true, true, false);
        let first = finished(
            &backend,
            backend.application(Request::Check {
                include_prereleases: false,
            }),
        );
        let first_id = first["data"]["offer_id"].as_str().unwrap().to_owned();
        let download = finished(
            &backend,
            backend.application(Request::Download {
                offer_id: first_id.clone(),
            }),
        );
        assert_eq!(download["data"]["synthetic"], true);
        assert_eq!(download["data"]["verified"], false);
        let second = finished(
            &backend,
            backend.application(Request::Check {
                include_prereleases: true,
            }),
        );
        assert_ne!(second["data"]["offer_id"], first_id);
        let stale = finished(
            &backend,
            backend.application(Request::Download { offer_id: first_id }),
        );
        assert_eq!(stale["error"]["code"], "OFFER_STALE");
        backend.shutdown();
    }
}
