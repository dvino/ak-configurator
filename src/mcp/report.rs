// SPDX-License-Identifier: GPL-3.0-or-later
//! Read cached control state only, including during a running operation.
//! Only values matched to constants can cross from operation envelopes.
use super::{Backend, Cache};
use crate::ak820_report::{Operation, Report};
use serde_json::{json, Value};

fn approved(value: &Value, labels: &[&'static str]) -> Option<&'static str> {
    let candidate = value.as_str()?;
    labels.iter().copied().find(|&label| label == candidate)
}

fn snapshot(cache: &Cache, mock: bool, operation_id: Option<&str>) -> Option<Report> {
    let mut report = Report::new(if mock { "mcp_model" } else { "mcp" });
    if let Some(session) = &cache.session {
        report.checks.device_session = true;
        report.checks.settings_loaded = session["settings_ready"] == true;
        report.checks.storage_failed = session["storage"]["storage_failed"].as_bool();
        report.checks.operation_stopped = session["state"] == "stopped";
        if !mock && session["image"]["status"] == "verified" {
            if let Some(version) = session["image"]["release"].as_str() {
                report.set_verified_version(version);
            }
        }
    }
    report.checks.lighting_active = cache.playback.is_some();
    let operation = match operation_id {
        Some(id) => Some(cache.operations.iter().find(|(key, _)| key == id)?),
        None => cache.operations.last(),
    };
    if let Some((_, op)) = operation {
        let kind = if op["stage"] == "terminal" {
            &op["operation"]
        } else {
            &op["stage"]
        };
        let stage = approved(
            kind,
            &[
                "identifying",
                "reading_code",
                "reading_settings",
                "checking_lock",
                "awaiting_physical_hold",
                "checking_edit",
                "indicator",
                "lighting",
                "reading_palette",
                "loading_palette",
                "restoring_effect",
                "playback_control",
                "updating",
                "backing_up",
                "comparing",
                "restoring",
                "resetting",
                "clearing_macros",
                "application_update",
                "key_tester",
                "awaiting_usb_permission",
                "choosing_backup_folder",
                "exporting_preferences",
                "importing_preferences",
            ],
        )
        .unwrap_or("operation");
        let state = approved(
            &op["state"],
            &["completed", "failed", "cancelled", "running"],
        )
        .unwrap_or("unknown");
        let reason = if op["result"]["error"].is_object() {
            Some(
                approved(
                    &op["result"]["error"]["code"],
                    &[
                        "ACCESS_DENIED",
                        "BACKUP_UNAVAILABLE",
                        "CANCELLED",
                        "CHECK_REQUIRED",
                        "DEVICE_BUSY",
                        "DEVICE_ERROR",
                        "DEVICE_LOCKED",
                        "DEVICE_NOT_FOUND",
                        "DISCONNECTED",
                        "FULL_READ_REQUIRED",
                        "HISTORY_STALE",
                        "IMAGE_MISMATCH",
                        "IMAGE_POLICY",
                        "INCOMPATIBLE_SETTINGS",
                        "INDICATOR_DISABLED",
                        "INPUT_LANGUAGE_UNAVAILABLE",
                        "INTERRUPTED_MACROS",
                        "INVALID_ARGUMENT",
                        "INVALID_EDIT",
                        "INVALID_LIGHTING",
                        "LIGHTING_ACTIVE",
                        "LIMIT_EXCEEDED",
                        "MALFORMED_REPLY",
                        "NO_CAPTURE",
                        "NO_INTERRUPTED_MACROS",
                        "OFFER_CHANGED",
                        "OFFER_STALE",
                        "OPERATION_BUSY",
                        "OWNERSHIP_LOST",
                        "PLAYBACK_INACTIVE",
                        "PLAYBACK_PAUSED",
                        "PLAYBACK_STALE",
                        "PREFERENCES_UNAVAILABLE",
                        "READBACK_MISMATCH",
                        "RELEASE_UNAVAILABLE",
                        "REVISION_EXHAUSTED",
                        "SESSION_STALE",
                        "SESSION_STOPPED",
                        "SIMULATION_ONLY",
                        "SOURCE_EMPTY",
                        "SOURCE_STOPPED",
                        "SOURCE_UNAVAILABLE",
                        "STORAGE_FAULT",
                        "TESTER_UNAVAILABLE",
                        "TIMED_OUT",
                        "TIMEOUT",
                        "UNKNOWN_IMAGE",
                        "UNSUPPORTED_FEATURE",
                        "UNSUPPORTED_PLATFORM",
                        "UPDATE_CHECK_FAILED",
                        "UPDATE_DOWNLOAD_FAILED",
                        "UPDATE_STOPPED",
                    ],
                )
                .unwrap_or("OTHER"),
            )
        } else {
            None
        };
        report.operation = Some(Operation {
            stage,
            state,
            reason,
        });
    }
    Some(report)
}

impl Backend {
    pub(super) fn support_report(&self, operation_id: Option<&str>) -> Value {
        let report = snapshot(
            &self.inner.cached.lock().unwrap(),
            self.inner.mock,
            operation_id,
        );
        let Some(report) = report else {
            return self.error("INVALID_ARGUMENT", "Unknown operation ID");
        };
        let mut reply = self.result(json!(report));
        reply["evidence"] = json!("local_application");
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_preserves_session_read_progress() {
        let mut cache = Cache::default();
        for stage in ["reading_code", "reading_settings"] {
            cache
                .operations
                .push((stage.into(), json!({"state": "running", "stage": stage})));
            let value = json!(snapshot(&cache, false, Some(stage)).unwrap());
            assert_eq!(value["operation"]["stage"], stage);
            assert_eq!(value["operation"]["state"], "running");
        }
    }

    #[test]
    fn report_excludes_every_private_or_unrecognized_field() {
        let mut cache = Cache {
            session: Some(
                json!({"device_session_id":"secret","storage":{"storage_failed":true,"arbitrary":"secret"},"state":"stopped","settings_ready":true,"image":{"status":"verified","release":"v1.0.0-secret"}}),
            ),
            ..Default::default()
        };
        cache.operations.push(("secret-id".into(),json!({"state":"failed","operation":"resetting","stage":"terminal","operation_id":"secret","result":{"error":{"code":"STORAGE_FAULT","message":"secret","path":"/secret","details":{"macro":"secret"}},"data":{"layout":"secret"}}})));
        let v = json!(snapshot(&cache, false, Some("secret-id")).unwrap());
        assert_eq!(v["operation"]["reason"], "STORAGE_FAULT");
        assert_eq!(v["operation"]["stage"], "resetting");
        assert_eq!(v["checks"]["storage_failed"], true);
        assert!(v["verified_firmware"].is_null());
        assert!(!v.to_string().contains("secret"));
        assert!(snapshot(&cache, false, Some("unknown")).is_none());
        cache.operations.push((
            "second".into(),
            json!({"state":"secret","stage":"secret","result":{"error":{"code":"secret"}}}),
        ));
        assert!(!json!(snapshot(&cache, false, None).unwrap())
            .to_string()
            .contains("secret"));
    }
}
