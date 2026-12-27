// SPDX-License-Identifier: GPL-3.0-or-later
//! Public main releases can declare the wired update protocol directly.
//! For older catalogs, require an approved build record for the control
//! path. This is evidence from the publisher, never a device identity,
//! simulation of the board or substitute for the live physical hold.
use super::{
    catalog::{digest, SCHEMA},
    Issue,
};
use crate::ak820_settings_backup::{parse_json, sha256};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) const REPORT: &str = "reports/build-report.json";
// Computed by control_inputs from the approved beta.6 build report. It
// covers the complete input and object inventories, including generated
// headers, toolchain, firmware build configuration, matrix scan, debounce,
// board IRQ, timer, Vial, USB and loader. Host tools do not grant access.
const CONTROL_INPUTS: &str = "95b034f10e1ab724bc7bdc2bc619b7989641dfde2cde994c70b463344b1d30df";
const OBJECTS: &str = ".build/ci-profiles/main/dce-input/";

// These two standalone units convert colors and define brightness tables.
// The board renderer also writes EEPROM. Its implementation, shared LED
// state, board interrupts and USB commands must remain covered.
fn color_math(unit: &str) -> bool {
    matches!(unit, "quantum/color" | "quantum/led_tables")
}

fn file(item: &Value) -> Result<(&str, &str), Issue> {
    let path = item["path"].as_str().ok_or(Issue::Invalid)?;
    let hash = item["sha256"]
        .as_str()
        .filter(|s| digest(s))
        .ok_or(Issue::Invalid)?;
    Ok((path, hash))
}

fn control_inputs(policy: &Value, report: &Value, ihx: &str, map: &str) -> Result<String, Issue> {
    let mut sources = BTreeMap::new();
    for input in report["sources"].as_array().ok_or(Issue::Invalid)? {
        let (path, hash) = file(input)?;
        let origin = input["origin"].as_str().ok_or(Issue::Invalid)?;
        if origin == "source" && !path.starts_with(".build/") {
            let name = format!("qmk-8051-ak820/{path}");
            if policy["source_files"][name]["sha256"] != hash {
                return Err(Issue::Invalid);
            }
        }
        let pin = if path.strip_suffix(".c").is_some_and(color_math) {
            ""
        } else {
            hash
        };
        if sources.insert(path, (origin, pin)).is_some() {
            return Err(Issue::Invalid);
        }
    }
    let mut objects = BTreeMap::new();
    let mut found = [false; 2];
    for item in report["artifacts"].as_array().ok_or(Issue::Invalid)? {
        let (path, hash) = file(item)?;
        if let Some(unit) = path
            .strip_prefix(OBJECTS)
            .and_then(|s| s.strip_suffix(".rel"))
        {
            let pin = if color_math(unit) { "" } else { hash };
            if objects.insert(unit, pin).is_some() {
                return Err(Issue::Invalid);
            }
        }
        for (i, suffix, expected) in [
            (0, "/ajazz_ak820_vial.ihx", ihx),
            (1, "/ajazz_ak820_vial.map", map),
        ] {
            if path.ends_with(suffix) {
                if found[i] || hash != expected {
                    return Err(Issue::Invalid);
                }
                found[i] = true;
            }
        }
    }
    if found != [true, true] {
        return Err(Issue::Invalid);
    }
    // Exclude per-run diagnostics, optimization reports and output sizes.
    // Unknown configuration fields cannot silently grant compatibility.
    let mut config = BTreeMap::new();
    for (name, value) in report.as_object().ok_or(Issue::Invalid)? {
        if !matches!(
            name.as_str(),
            "sources"
                | "artifacts"
                | "commands"
                | "parameter_spills"
                | "register_saves"
                | "tail_share"
                | "tail_share_xmod"
                | "short_calls"
                | "outlining"
                | "code_min"
                | "code_max_inclusive"
                | "code_bytes"
                | "code_main_bytes"
                | "code_low_bytes"
                | "hardware_validated"
                | "packed_device_update"
        ) {
            config.insert(name, value);
        }
    }
    Ok(sha256(
        &serde_json::to_vec(&(config, sources, objects)).map_err(|_| Issue::Invalid)?,
    ))
}

pub(super) fn check(
    bytes: &[u8],
    attestation: &[u8],
    report: &[u8],
    ihx: &str,
    map: &str,
) -> Result<(), Issue> {
    let policy = parse_json(bytes).map_err(|_| Issue::Invalid)?;
    let attested = parse_json(attestation).map_err(|_| Issue::Invalid)?;
    if policy["format"] != "ak820-ci-program-policy-1"
        || attested["format"] != "ak820-ci-build-attestation-1"
    {
        return Err(Issue::NewApp);
    }
    let program = &policy["program"];
    if attested["policy_sha256"] != sha256(bytes)
        || attested["build"]["build_report_sha256"] != sha256(report)
        || attested["build"]["ihx_sha256"] != ihx
        || attested["build"]["map_sha256"] != map
        || program["ihx_sha256"] != ihx
        || program["schema"] != SCHEMA
        || program["keyboard"] != "ajazz/ak820"
        || program["keymap"] != "vial"
    {
        return Err(Issue::Invalid);
    }
    let report = parse_json(report).map_err(|_| Issue::Invalid)?;
    if control_inputs(&policy, &report, ihx, map)? != CONTROL_INPUTS {
        return Err(Issue::NewApp);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    struct Evidence {
        policy: Value,
        report: Value,
        attestation: Value,
        ihx: String,
        map: String,
    }

    impl Evidence {
        fn published() -> Self {
            let zip = include_bytes!("../../assets/ak820/beta6-firmware-bundle.zip");
            let mut archive = zip::ZipArchive::new(Cursor::new(zip.as_slice())).unwrap();
            let mut read = |name| {
                let mut bytes = Vec::new();
                archive
                    .by_name(&format!("profiles/main/{name}"))
                    .unwrap()
                    .read_to_end(&mut bytes)
                    .unwrap();
                parse_json(&bytes).unwrap()
            };
            let attestation = read("reports/build-attestation.json");
            Self {
                policy: read("reviews/program-policy.json"),
                report: read(REPORT),
                ihx: crate::ak820_current::IHX_SHA256.into(),
                map: attestation["build"]["map_sha256"].as_str().unwrap().into(),
                attestation,
            }
        }

        fn inputs(&self) -> Result<String, Issue> {
            control_inputs(&self.policy, &self.report, &self.ihx, &self.map)
        }

        fn verify(&self, broken: Option<&str>) -> Result<(), Issue> {
            let mut proof = self.attestation.clone();
            let policy = serde_json::to_vec(&self.policy).unwrap();
            let report = serde_json::to_vec(&self.report).unwrap();
            proof["policy_sha256"] = sha256(&policy).into();
            proof["build"]["build_report_sha256"] = sha256(&report).into();
            if let Some(path) = broken {
                *proof.pointer_mut(path).unwrap() = "1".repeat(64).into();
            }
            check(
                &policy,
                &serde_json::to_vec(&proof).unwrap(),
                &report,
                &self.ihx,
                &self.map,
            )
        }

        fn changed_input(&mut self, path: &str) {
            let input = self.report["sources"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["path"] == path)
                .unwrap();
            input["sha256"] = "2".repeat(64).into();
            self.policy["source_files"][format!("qmk-8051-ak820/{path}")]["sha256"] =
                input["sha256"].clone();
        }

        fn changed_object(&mut self, unit: &str) {
            let path = format!("{OBJECTS}{unit}.rel");
            let item = self.report["artifacts"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["path"] == path)
                .unwrap();
            item["sha256"] = "3".repeat(64).into();
        }
    }

    #[test]
    fn attestation_binds_the_policy_report_and_both_build_files() {
        let mut data = Evidence::published();
        assert_eq!(data.verify(None), Ok(()));
        for path in [
            "/policy_sha256",
            "/build/ihx_sha256",
            "/build/map_sha256",
            "/build/build_report_sha256",
        ] {
            assert_eq!(data.verify(Some(path)), Err(Issue::Invalid), "{path}");
        }
        data.policy["program"]["ihx_sha256"] = "3".repeat(64).into();
        assert_eq!(data.verify(None), Err(Issue::Invalid));
    }

    #[test]
    fn unchanged_host_tools_cannot_substitute_for_matrix_clock_and_usb_inputs() {
        let mut data = Evidence::published();
        let original = data.inputs().unwrap();
        assert_eq!(original, CONTROL_INPUTS);
        for name in [
            "keyboards/ajazz/ak820/matrix.c",
            "keyboards/ajazz/ak820/ak820_timer.c",
            "keyboards/ajazz/ak820/ak820_board.c",
            "keyboards/ajazz/ak820/ak820_rgb.c",
            "keyboards/ajazz/ak820/ak820_rgb_shared.c",
            "keyboards/ajazz/ak820/ak820_boot.c",
            "keyboards/ajazz/ak820/config.h",
            "keyboards/ajazz/ak820/keymaps/vial/config.h",
            "quantum/debounce/sym_defer_g.c",
            "quantum/vial.c",
            "quantum/vial.h",
            "quantum/via.c",
            "quantum/via.h",
            "tmk_core/protocol/ch555/usb_ak820.c",
        ] {
            let policy_key = format!("qmk-8051-ak820/{name}");
            let saved = data.policy["source_files"]
                .as_object_mut()
                .unwrap()
                .remove(&policy_key)
                .unwrap();
            assert_eq!(data.inputs(), Err(Issue::Invalid), "{name}");
            data.changed_input(name);
            assert_ne!(data.inputs().unwrap(), original, "{name}");
            data.report["sources"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["path"] == name)
                .unwrap()["sha256"] = saved["sha256"].clone();
            data.policy["source_files"][policy_key] = saved;
        }
        data.changed_input("keyboards/ajazz/ak820/matrix.c");
        data.changed_object("matrix");
        assert_eq!(data.verify(None), Err(Issue::NewApp));
    }

    #[test]
    fn only_color_calculations_and_tables_can_change_without_a_declaration() {
        let mut data = Evidence::published();
        for unit in ["quantum/color", "quantum/led_tables"] {
            data.changed_input(&format!("{unit}.c"));
            data.changed_object(unit);
        }
        assert_eq!(data.verify(None), Ok(()));
        data.changed_object("ak820_timer");
        assert_eq!(data.verify(None), Err(Issue::NewApp));
        let mut data = Evidence::published();
        data.report["compiler_extra_flags"] = "-DOTHER_OPTIONS".into();
        assert_ne!(data.inputs().unwrap(), CONTROL_INPUTS);
    }

    #[test]
    fn renderer_that_also_persists_settings_must_match_source_and_object() {
        let mut data = Evidence::published();
        let unit = "keyboards/ajazz/ak820/ak820_rgb";
        data.changed_object(unit);
        assert_ne!(data.inputs().unwrap(), CONTROL_INPUTS);
        data.changed_input(&format!("{unit}.c"));
        assert_eq!(data.verify(None), Err(Issue::NewApp));
    }
}
