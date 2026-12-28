// SPDX-License-Identifier: GPL-3.0-or-later
//! For a catalog without an explicit wired protocol, check the publisher's
//! policy, linked artifacts and wired target. New implementation bytes are
//! expected on every release. This validates an installation target only.
//! A new running image needs the publisher's wired protocol declaration.
use super::{
    catalog::{digest, SCHEMA},
    Issue,
};
use crate::ak820_settings_backup::{parse_json, sha256};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) const REPORT: &str = "reports/build-report.json";
const WIRED_UNITS: &[(&str, &str)] = &[
    ("keyboards/ajazz/ak820/ak820_boot.c", "ak820_boot"),
    ("quantum/vial.c", "quantum/vial"),
    ("quantum/via.c", "quantum/via"),
    (
        "tmk_core/protocol/ch555/usb_ak820.c",
        "protocol/ch555/usb_ak820",
    ),
];

fn file(item: &Value) -> Result<(&str, &str), Issue> {
    let path = item["path"].as_str().ok_or(Issue::Invalid)?;
    if path.contains(['\\', '\0']) || path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err(Issue::Invalid);
    }
    let hash = item["sha256"]
        .as_str()
        .filter(|s| digest(s))
        .ok_or(Issue::Invalid)?;
    Ok((path, hash))
}

fn control_inputs(policy: &Value, report: &Value, ihx: &str, map: &str) -> Result<(), Issue> {
    let board = &report["configuration"];
    if report["keyboard"] != "ajazz/ak820"
        || report["keymap"] != "vial"
        || board["profile"] != "main"
        || report["build_id"] != SCHEMA
        || report["code_window"] != serde_json::json!([0x3027, crate::ak820_storage::START])
        || report["binary_load_address"] != 0x28a0
        || !report["external_roots"].as_array().is_some_and(|roots| {
            ["_USB_DeviceInterrupt", "_ak820_timer_irq"]
                .iter()
                .all(|symbol| roots.iter().any(|name| name == symbol))
        })
    {
        return Err(Issue::NewApp);
    }
    let mut sources = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for input in report["sources"].as_array().ok_or(Issue::Invalid)? {
        let (path, hash) = file(input)?;
        let origin = input["origin"].as_str().ok_or(Issue::Invalid)?;
        if !seen.insert(path) {
            return Err(Issue::Invalid);
        }
        if origin == "source" && !path.starts_with(".build/") {
            if policy["source_files"][format!("qmk-8051-ak820/{path}")]["sha256"] != hash {
                return Err(Issue::Invalid);
            }
            sources.insert(path);
        }
    }
    let mut artifacts = BTreeSet::new();
    let mut roots = [None; 2];
    for item in report["artifacts"].as_array().ok_or(Issue::Invalid)? {
        let (path, hash) = file(item)?;
        if !artifacts.insert(path) {
            return Err(Issue::Invalid);
        }
        for (i, suffix, expected) in [
            (0, "/ajazz_ak820_vial.ihx", ihx),
            (1, "/ajazz_ak820_vial.map", map),
        ] {
            if let Some(root) = path.strip_suffix(suffix) {
                if roots[i].replace(root).is_some() || hash != expected {
                    return Err(Issue::Invalid);
                }
            }
        }
    }
    // The CI working directory can change. All four wired objects must
    // belong to the same build as the attested IHX and MAP.
    let root = roots[0].ok_or(Issue::Invalid)?;
    if !root.starts_with(".build/") || roots[1] != Some(root) {
        return Err(Issue::Invalid);
    }
    for &(path, unit) in WIRED_UNITS {
        if !sources.contains(path)
            || !artifacts.contains(format!("{root}/dce-input/{unit}.rel").as_str())
        {
            return Err(Issue::NewApp);
        }
    }
    Ok(())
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
    control_inputs(&policy, &report, ihx, map)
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
            let zip = include_bytes!("../../assets/ak820/beta7-firmware-bundle.zip");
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

        fn build_root(&self) -> String {
            self.report["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .find_map(|row| row["path"].as_str()?.strip_suffix("/ajazz_ak820_vial.ihx"))
                .unwrap()
                .to_owned()
        }

        fn changed_object(&mut self, unit: &str) {
            let path = format!("{}/dce-input/{unit}.rel", self.build_root());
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
    fn target_build_inputs_are_accepted_only_with_matching_evidence() {
        let mut data = Evidence::published();
        for &(name, unit) in WIRED_UNITS {
            data.changed_input(name);
            data.changed_object(unit);
            assert_eq!(data.verify(None), Ok(()));
            let key = format!("qmk-8051-ak820/{name}");
            let record = data.policy["source_files"]
                .as_object_mut()
                .unwrap()
                .remove(&key)
                .unwrap();
            assert_eq!(data.verify(None), Err(Issue::Invalid));
            data.policy["source_files"][&key] = record;
        }
        data.changed_input("keyboards/ajazz/ak820/ak820_rgb.c");
        data.changed_input("quantum/color.c");
        data.report["compiler_extra_flags"] = "-DNEW_OPTIONS".into();
        assert_eq!(data.verify(None), Ok(()));
    }

    #[test]
    fn wired_objects_and_linked_files_follow_one_build_directory() {
        let mut data = Evidence::published();
        let original = data.build_root();
        for row in data.report["artifacts"].as_array_mut().unwrap() {
            row["path"] = row["path"]
                .as_str()
                .unwrap()
                .replacen(&original, ".build/next/main", 1)
                .into();
        }
        assert_eq!(data.verify(None), Ok(()));
        for (file, issue) in [
            ("ajazz_ak820_vial.map", Issue::Invalid),
            ("dce-input/quantum/vial.rel", Issue::NewApp),
        ] {
            let path = format!(".build/next/main/{file}");
            for root in [".build/other", ".build/next/main/../main"] {
                let mut changed = data.report.clone();
                let item = changed["artifacts"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["path"] == path)
                    .unwrap();
                item["path"] = format!("{root}/{file}").into();
                std::mem::swap(&mut changed, &mut data.report);
                let expected = if root.contains("..") {
                    Issue::Invalid
                } else {
                    issue
                };
                assert_eq!(data.verify(None), Err(expected));
                data.report = changed;
            }
        }
    }

    #[test]
    fn unrelated_hardware_or_absent_wired_transport_is_not_a_release_match() {
        for field in [
            "/keyboard",
            "/keymap",
            "/configuration/profile",
            "/build_id",
            "/binary_load_address",
            "/code_window",
            "/external_roots",
        ] {
            let mut data = Evidence::published();
            *data.report.pointer_mut(field).unwrap() = Value::Null;
            assert_eq!(data.verify(None), Err(Issue::NewApp), "{field}");
        }
        let mut data = Evidence::published();
        let vial = format!("{}/dce-input/quantum/vial.rel", data.build_root());
        data.report["artifacts"]
            .as_array_mut()
            .unwrap()
            .retain(|o| o["path"] != vial);
        assert_eq!(data.verify(None), Err(Issue::NewApp));
        let mut data = Evidence::published();
        let duplicate = data.report["sources"][0].clone();
        data.report["sources"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        assert_eq!(data.verify(None), Err(Issue::Invalid));
    }
}
