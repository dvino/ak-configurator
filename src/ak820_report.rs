// SPDX-License-Identifier: GPL-3.0-or-later
//! A small, allowlisted support snapshot. No free-form diagnostic text,
//! configuration, identifiers, paths, input events or log contents.
use serde::Serialize;

pub(crate) const ISSUE_URL: &str = "https://github.com/dvino/ak-configurator/issues/new";

#[derive(Serialize)]
pub(crate) struct Report {
    format: &'static str,
    application: &'static str,
    os: &'static str,
    architecture: &'static str,
    bundled_firmware: &'static str,
    verified_firmware: Option<String>,
    source: &'static str,
    pub checks: Checks,
    pub operation: Option<Operation>,
    issue_url: &'static str,
}

#[derive(Default, Serialize)]
pub(crate) struct Checks {
    pub device_session: bool,
    pub settings_loaded: bool,
    pub storage_failed: Option<bool>,
    pub operation_stopped: bool,
    pub update_check: Option<&'static str>,
    pub indicator_error: Option<&'static str>,
    pub logging_error: bool,
    pub lighting_active: bool,
    pub physical_behavior_verified: bool,
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Operation {
    pub stage: &'static str,
    pub state: &'static str,
    pub reason: Option<&'static str>,
}

impl Operation {
    pub fn running(stage: &'static str) -> Self {
        Self {
            stage,
            state: "running",
            reason: None,
        }
    }

    pub fn failed(stage: &'static str, reason: &'static str) -> Self {
        Self {
            stage,
            state: "failed",
            reason: Some(reason),
        }
    }
}

impl Report {
    pub fn new(source: &'static str) -> Self {
        Self {
            format: "ak820-support-1",
            application: env!("CARGO_PKG_VERSION"),
            os: std::env::consts::OS,
            architecture: std::env::consts::ARCH,
            bundled_firmware: crate::ak820_current::RELEASE,
            verified_firmware: None,
            source,
            checks: Checks {
                logging_error: crate::diagnostics::failed(),
                ..Default::default()
            },
            operation: None,
            issue_url: ISSUE_URL,
        }
    }

    // Only canonical public version forms can enter the exported string.
    // Unknown prerelease labels might carry arbitrary text, so omit them.
    pub fn set_verified_version(&mut self, tag: &str) {
        self.verified_firmware = None;
        if crate::ak820_update::release_notes_url(tag).is_none() {
            return;
        }
        if let Some((_, suffix)) = tag.split_once('-') {
            let Some((channel, number)) = suffix.split_once('.') else {
                return;
            };
            if !matches!(channel, "alpha" | "beta" | "rc") || number.parse::<u32>().is_err() {
                return;
            }
        }
        self.verified_firmware = Some(tag.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_rejects_non_release_and_untrusted_version_strings() {
        let mut r = Report::new("desktop");
        for version in ["v0.6.0-beta.7", "v1.0.0", "v0.6.0-rc.3"] {
            r.set_verified_version(version);
            assert_eq!(r.verified_firmware.as_deref(), Some(version));
        }
        for version in [
            "token",
            "v1.2.3-personal",
            "v1.2.3+secret",
            "v1.2.3-rc.private",
            "v1.0.0-beta.7/home/user",
            "1.0.0",
        ] {
            r.set_verified_version(version);
            assert!(r.verified_firmware.is_none());
        }
    }
}
