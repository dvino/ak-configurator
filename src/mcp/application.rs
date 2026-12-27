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

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    About {},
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
        if matches!(request, Request::About {}) {
            let mock = self.inner.mock || cfg!(test);
            let mut result = self.result(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
                "platform_supported": verified::supported_platform(),
                "flatpak_managed": if mock { None } else { Some(flatpak(false)) },
                "synthetic": mock,
                "channels": ["stable", "include_prereleases"],
                "network_accessed": false
            }));
            result["evidence"] = json!("local_application");
            return result;
        }
        if !self.inner.control {
            return self.error(
                "authorization_denied",
                "Application update network access requires --mcp-access=control",
            );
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
            Request::About {} => unreachable!(),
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
                Ok(download_receipt(&download, &release_url))
            }
        }
    }
}

fn download_receipt(download: &verified::VerifiedDownload, release_url: &str) -> Value {
    json!({
        "downloaded": true,
        "integrity": "sha256_matches_release_metadata",
        "release_url": release_url,
        "cache_hint": "Find the archive in the platform application cache under ak-configurator/app-updates",
        "install_hint": download.installer_instructions(crate::i18n::Language::English),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_receipt_shares_the_guide_without_exposing_the_cache_path() {
        let file = verified::VerifiedDownload {
            path: "private-profile-folder/inert-archive".into(),
        };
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
