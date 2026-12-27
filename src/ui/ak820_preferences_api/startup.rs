// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop startup preferences. Discovery is explicit and separate. No paths,
//! commands, USB serials or arbitrary device identities cross the tool boundary.
use super::{process, revision, Editor, Request as Preferences};
use crate::app::{AppSettings, EntropyApp, StartupDevicePreference};
use crate::device::Device;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Read {},
    SetDevice {
        revision: String,
        device_id: String,
    },
    ClearDevice {
        revision: String,
    },
    SetLaunch {
        revision: String,
        launch_at_startup: bool,
        launch_minimized: bool,
    },
}

impl Request {
    pub(crate) fn changes_settings(&self) -> bool {
        !matches!(self, Self::Read {})
    }
}

type Candidates = [(String, Device)];

fn unique_id<'a>(
    preference: &StartupDevicePreference,
    candidates: &'a Candidates,
) -> Option<&'a str> {
    if candidates.len() > 32 {
        return None;
    }
    let mut ids = candidates
        .iter()
        .filter(|(_, device)| device.is_ak820() && preference.identity.matches(device))
        .map(|(id, _)| id.as_str());
    let first = ids.next()?;
    ids.next().is_none().then_some(first)
}

fn settings(data: &[u8]) -> Result<AppSettings, String> {
    // Match the duplicate, size and shape checks used by ak820_preferences.
    process(data, Preferences::Read {})?;
    serde_json::from_slice(data).map_err(|_| "Invalid local preferences".to_owned())
}

fn output(data: &[u8], candidates: &Candidates) -> Result<Value, String> {
    let saved = settings(data)?;
    let choice = saved.preferred_startup_device.as_ref();
    Ok(json!({
        "revision":revision(data),
        "launch_at_startup":saved.launch_at_startup,
        "launch_minimized":saved.launch_minimized,
        "preferred_device_set":choice.is_some(),
        "device_id":choice.and_then(|p|unique_id(p,candidates)),
    }))
}

// The device choice is a desktop preference for when several boards are
// present. With a single wired candidate the GUI always selects that board.
fn prepare(
    data: &[u8],
    req: &Request,
    candidates: &Candidates,
) -> Result<(Value, Vec<u8>), String> {
    let expected = match req {
        Request::SetDevice { revision, .. }
        | Request::ClearDevice { revision }
        | Request::SetLaunch { revision, .. } => revision,
        Request::Read {} => return Err("Missing startup change".into()),
    };
    if revision(data) != *expected {
        return Err("Local preferences changed; read them again".into());
    }
    settings(data)?;
    let mut value =
        crate::ak820_settings_backup::parse_json(data).map_err(|_| "Invalid local preferences")?;
    match req {
        Request::SetDevice { device_id, .. } => {
            let device = candidates
                .iter()
                .find(|(id, _)| id == device_id)
                .map(|(_, d)| d)
                .filter(|d| d.is_ak820())
                .ok_or("Unknown device. Refresh the keyboard list")?;
            let preference = StartupDevicePreference::from_device(device);
            if unique_id(&preference, candidates) != Some(device_id.as_str()) {
                return Err("The startup device must be uniquely identifiable".into());
            }
            value["preferred_startup_device"] = json!(preference);
        }
        Request::ClearDevice { .. } => value["preferred_startup_device"] = Value::Null,
        Request::SetLaunch {
            launch_at_startup,
            launch_minimized,
            ..
        } => {
            value["launch_at_startup"] = json!(launch_at_startup);
            value["launch_minimized"] = json!(launch_minimized);
        }
        Request::Read {} => unreachable!(),
    }
    let updated =
        serde_json::to_vec_pretty(&value).map_err(|_| "Cannot encode startup preferences")?;
    Ok((output(&updated, candidates)?, updated))
}

fn save_launch(
    original: &[u8],
    updated: &[u8],
    mut save: impl FnMut(&[u8]) -> Result<(), String>,
    register: impl FnOnce(bool, bool) -> bool,
) -> Result<(), String> {
    let old = settings(original)?;
    let new = settings(updated)?;
    let change = new.launch_at_startup != old.launch_at_startup
        || (new.launch_at_startup && new.launch_minimized != old.launch_minimized);
    save(updated)?;
    if change && !register(new.launch_at_startup, new.launch_minimized) {
        // The native guard still covers both writes. A failed OS request must
        // not leave the next desktop launch claiming the option was applied.
        save(original).map_err(|_| {
            "Startup registration failed and the previous preference could not be restored"
        })?;
        return Err("The system could not change startup registration".into());
    }
    Ok(())
}

impl Editor {
    pub(crate) fn startup(
        &mut self,
        req: Request,
        mock: bool,
        control: bool,
        candidates: &Candidates,
    ) -> Result<Value, String> {
        if !req.changes_settings() {
            return self.view(mock, |data| output(data, candidates));
        }
        if !control {
            return Err("Changing startup preferences requires explicit control".into());
        }
        if !mock && matches!(req, Request::SetLaunch { .. }) {
            return crate::app::with_mcp_settings_guard(|| {
                let path = crate::app::app_storage::app_settings_path();
                let original = super::read_file(&path)?;
                let (response, updated) = prepare(&original, &req, candidates)?;
                save_launch(
                    &original,
                    &updated,
                    |bytes| super::write_file(&path, bytes),
                    EntropyApp::update_launch_registration,
                )?;
                Ok(response)
            });
        }
        self.transaction(mock, |data| {
            let (response, updated) = prepare(data, &req, candidates)?;
            Ok((response, Some(updated)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: &str, serial: &str) -> (String, Device) {
        (
            id.to_owned(),
            Device {
                vendor_id: crate::ak820::VID,
                product_id: crate::ak820::PID,
                name: "Private label".into(),
                manufacturer: "Local".into(),
                serial_number: serial.into(),
                bus_type: "Usb".into(),
                path: format!("/private/{id}"),
                instance_token: id.into(),
                firmware: crate::firmware::FirmwareProtocol::Vial,
            },
        )
    }

    #[test]
    fn only_a_unique_ak820_can_be_preferred_and_only_opaque_ids_leave_the_editor() {
        let data = super::super::default_data();
        let req = Request::SetDevice {
            revision: revision(&data),
            device_id: "one".into(),
        };
        let candidates = [candidate("one", "S-991"), candidate("two", "S-992")];
        let (reply, saved) = prepare(&data, &req, &candidates).unwrap();
        assert_eq!(reply["device_id"], "one");
        assert_eq!(reply["preferred_device_set"], true);
        let text = reply.to_string();
        for secret in ["Private label", "/private/", "S-991", "Local"] {
            assert!(!text.contains(secret));
        }
        let ambiguous = [candidate("one", "S-991"), candidate("two", "S-991")];
        assert!(prepare(&data, &req, &ambiguous).is_err());
        assert!(output(&saved, &ambiguous).unwrap()["device_id"].is_null());
        let mut wrong = candidate("one", "S-991");
        wrong.1.product_id = 0;
        assert!(prepare(&data, &req, &[wrong]).is_err());
        assert!(prepare(&data, &req, &[]).is_err());
        let mut too_many = candidates.to_vec();
        too_many.resize(33, candidate("two", "S-992"));
        assert!(prepare(&data, &req, &too_many).is_err());
        let (result, _) = prepare(
            &saved,
            &Request::ClearDevice {
                revision: revision(&saved),
            },
            &[],
        )
        .unwrap();
        assert_eq!(result["preferred_device_set"], false);
    }

    #[test]
    fn registration_is_after_preference_save_and_failure_restores_original() {
        let data = super::super::default_data();
        let set = |enabled| Request::SetLaunch {
            revision: revision(&data),
            launch_at_startup: enabled,
            launch_minimized: true,
        };
        let (_, on) = prepare(&data, &set(true), &[]).unwrap();
        let (_, off) = prepare(&data, &set(false), &[]).unwrap();
        assert!(save_launch(&data, &on, |_| Err("no space".into()), |_, _| panic!()).is_err());
        save_launch(&data, &off, |_| Ok(()), |_, _| panic!()).unwrap();
        let mut calls = Vec::new();
        assert!(save_launch(
            &data,
            &on,
            |b| {
                calls.push(b.to_vec());
                Ok(())
            },
            |enabled, minimized| {
                assert!(enabled && minimized);
                false
            }
        )
        .is_err());
        assert_eq!(calls, [on, data]);
    }
}
