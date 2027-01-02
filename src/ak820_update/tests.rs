// SPDX-License-Identifier: GPL-3.0-or-later
use super::catalog::*;
use super::discovery::{bundled, discover};
use super::github::Fetch;
use super::history::History;
use super::{Inputs, Issue, SettingsEffect};
use crate::ak820_release::ReleaseObservation;
use crate::ak820_settings_backup::{parse_json, sha256};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn previous() -> Source {
    Source::pinned("cd11665942abb5dc01b3bdce0c73b1520c6e106a9cb8d754b891b12171e4f784").unwrap()
}
use crate::ak820_current::{BUNDLE as BUNDLED, CAPABILITIES as CURRENT_CAPS,
                           CATALOG as CURRENT_CATALOG, MATRIX as CURRENT_MATRIX};

#[test]
fn actual_beta5_images_have_one_target_and_no_editor_access() {
    let bytes = include_bytes!("../../assets/ak820/beta5-release-catalog.json");
    assert_eq!(sha256(bytes), previous().catalog);
    let source = parse_json(bytes).unwrap();
    assert_eq!(source["release_approved"], true);
    assert_eq!(source["flashing_authorized"], true);
    let rows = source["flashing_authorized_images"].as_array().unwrap();
    assert_eq!(rows.len(), 10);
    for row in rows {
        let image = Source::pinned(row["code_sha256"].as_str().unwrap()).unwrap();
        assert_eq!(image.ihx, row["ihx_sha256"]);
        assert!(!image.settings_compatible);
        let offer = bundled(&image, false).unwrap();
        assert_eq!(offer.target(), BASE_TAG);
        assert!(offer.target_editable());
        assert_eq!(offer.effect, SettingsEffect::Reset);
        assert_eq!(
            offer.effect.message(true),
            "Нет обратной совместимости. Настройки клавиатуры будут сброшены."
        );
    }
    assert!(Source::pinned(&"0".repeat(64)).is_none());
    assert_eq!(
        bundled(&Source::current(), false).unwrap_err(),
        Issue::Current
    );
}

#[test]
fn actual_beta6_main_is_update_only_and_warns_before_reset() {
    let bytes = include_bytes!("../../assets/ak820/beta6-release-catalog.json");
    let row = &parse_json(bytes).unwrap()["flashing_authorized_images"][0];
    let source = Source::pinned(row["code_sha256"].as_str().unwrap()).unwrap();
    assert_eq!(source.tag, "v0.6.0-beta.6");
    assert_eq!(source.catalog, sha256(bytes));
    assert_eq!(source.ihx, row["ihx_sha256"]);
    assert_eq!(source.schema(), 0x082003);
    assert!(!source.settings_compatible);
    let offer = bundled(&source, false).unwrap();
    assert_eq!(offer.target(), BASE_TAG);
    assert_eq!(offer.effect, SettingsEffect::Reset);
    assert!(offer.target_editable());
    assert!(Inputs::read(&offer, BUNDLED).is_ok());
}

#[test]
fn factory_settings_keymap_and_both_encoder_directions_must_match_the_editor() {
    let factory = super::current_defaults().unwrap();
    assert!(super::verify_editor_defaults(&factory[..100]).is_err());
    for offset in [3, 5, 0x40, 0x23f, 0x640, 0x642, 0x644, 0x646, 0x780] {
        let mut changed = factory.to_vec();
        changed[offset] ^= if offset == 5 { 4 } else { 1 };
        assert!(super::verify_editor_defaults(&changed).is_err());
    }
}

#[test]
fn real_package_uses_only_checked_linked_sources_and_canonical_layout() {
    let offer = bundled(&previous(), false).unwrap();
    let bytes = Inputs::read(&offer, BUNDLED).unwrap();
    assert_eq!(
        sha256(bytes.ihx.as_bytes()),
        crate::ak820_current::IHX_SHA256
    );
    assert_eq!(
        sha256(bytes.map.as_bytes()),
        crate::ak820_current::matrix().identity.map_sha256
    );
    assert!(Inputs::read(&offer, &BUNDLED[1..]).is_err());
    let mut corrupt = BUNDLED.to_vec();
    corrupt[1000] ^= 1;
    assert!(Inputs::read(&offer, &corrupt).is_err());
}

struct Site(BTreeMap<String, Vec<u8>>);
impl Fetch for Site {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, Issue> {
        let bytes = self.0.get(url).ok_or(Issue::Offline)?;
        if bytes.len() as u64 > max {
            return Err(Issue::Invalid);
        }
        Ok(bytes.clone())
    }
}
const INDEX: &str = "https://api.github.com/repos/dvino/ak820/releases?per_page=20&page=1";

fn published_predecessors() -> Vec<Source> {
    let mut sources = BTreeMap::new();
    let mut catalogs = vec![
        include_bytes!("../../assets/ak820/beta5-release-catalog.json").as_slice(),
        include_bytes!("../../assets/ak820/beta6-release-catalog.json").as_slice(),
        include_bytes!("../../assets/ak820/stable-release-catalog.json").as_slice(),
    ];
    let count = match BASE_TAG {
        "v0.7.0-beta.1" => 12,
        "v0.7.0-beta.2" => {
            catalogs.push(include_bytes!("../../assets/ak820/beta0701-release-catalog.json"));
            13
        }
        other => panic!("review the exact predecessors for {other}"),
    };
    for bytes in catalogs {
        let catalog = parse_json(bytes).unwrap();
        for row in catalog["flashing_authorized_images"].as_array().unwrap() {
            let code = row["code_sha256"].as_str().unwrap();
            let source = Source::pinned(code).unwrap();
            assert!(!source.supports_editor());
            assert_eq!(source.catalog, sha256(bytes));
            assert_eq!(source.ihx, row["ihx_sha256"]);
            assert!(sources.insert(code.to_owned(), source).is_none());
        }
    }
    assert_eq!(sources.len(), count);
    sources.into_values().collect()
}

#[test]
fn network_failures_are_distinct_from_current_and_cannot_clear_a_block() {
    let site = Site(BTreeMap::new());
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let obs = ReleaseObservation::default();
    let sources = published_predecessors();
    for source in &sources {
        let available = discover(source, &obs, &site, &history).unwrap();
        assert!(available.offline);
        assert_eq!(available.id(), bundled(source, false).unwrap().id());
        assert_eq!(available.effect, SettingsEffect::Reset);
    }
    assert_eq!(
        discover(&Source::current(), &obs, &site, &history).unwrap_err(),
        Issue::Offline
    );
    history.block(BASE_TAG).unwrap();
    for source in &sources {
        assert_eq!(
            discover(source, &obs, &site, &history).unwrap_err(),
            Issue::Withdrawn
        );
    }
}

#[test]
#[ignore = "requires the isolated tagged packers in scripts/test_ak820_update_model.py"]
fn private_approved_updates_match_tagged_packers() {
    use crate::ak820_image_pack::{APP_END, APP_START};
    use crate::ak820_install_executor::PreparedInstallation;
    let read = |key| {
        std::fs::read(std::env::var_os(key).expect("missing anonymous model"))
            .expect("unreadable model")
    };
    let sources = read("AK820_UPDATE_SOURCES");
    let expected = read("AK820_UPDATE_TARGET");
    let approved = published_predecessors();
    assert_eq!(sources.len(), approved.len() * 65536);
    assert_eq!(expected.len(), APP_END - APP_START);
    let mut original = read("AK820_UPDATE_ORIGINAL");
    assert_eq!(original.len(), 65536);
    for profile in [0, 1] {
        original[0xa040] = profile;
        let factory = super::first_install::Plan::prepare(original.clone())
            .expect("exact factory model");
        assert!(factory.original() == original);
        assert!(factory.payload() == expected, "first install differs from tagged packer");
        let mut after = original.clone();
        after[APP_START..APP_END].copy_from_slice(&expected);
        assert!(factory.verify_readback(&after).is_ok());
        for pos in [0, 0x27c0, 0x27c4, 0x27ff, APP_START, 0x2830, 0xe650, APP_END, 0xffff] {
            after[pos] ^= 1;
            assert!(factory.verify_readback(&after).is_err());
            after[pos] ^= 1;
        }
    }
    let mut installed = sources[..65536].to_vec();
    installed[APP_START..APP_END].copy_from_slice(&expected);
    crate::hid::hid_ak820::exercise_update_connection(&installed, &Source::current());
    validate_modeled_successor(installed, read("AK820_UPDATE_MODEL"));
    let mut seen = std::collections::BTreeSet::new();
    for rom in sources.chunks_exact(65536) {
        let source = approved.iter().find(|source| {
            let end = crate::ak820_storage::nvm_start(source.schema()).unwrap();
            sha256(&rom[APP_START..end]) == source.code
        }).cloned().expect("exact predecessor CODE at its own schema boundary");
        assert!(seen.insert(source.code.clone()));
        // The anonymous, exact predecessor includes settings but never leaves
        // this process. No OEM loader, executable or tail belongs in a report.
        let bytes = super::reset_report::render(&source, rom).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let start = crate::ak820_storage::nvm_start(source.schema()).unwrap();
        let nvm = &rom[start..crate::ak820_storage::END];
        assert_eq!(report["source"]["code_sha256"], source.code);
        assert!(report["raw_nvm"]["sha256"] == sha256(nvm));
        assert!(report["raw_nvm"]["hex"].as_str().unwrap().len() == nvm.len() * 2);
        assert_eq!(report["layers"].as_array().unwrap().len(), 6);
        assert_eq!(report["macros"]["entries"].as_array().unwrap().len(), 16);
        assert!(bytes.len() < 2 * 1024 * 1024);
        let mut changed = rom.to_vec();
        for offset in [0x27c0, APP_START, start, 0xef40, APP_END] {
            changed[offset] ^= 1;
            assert!(super::reset_report::render(&source, &changed).is_err());
            changed[offset] ^= 1;
        }
        crate::hid::hid_ak820::exercise_update_connection(rom, &source);
        let offer = bundled(&source, false).unwrap();
        assert_eq!(offer.effect, SettingsEffect::Reset);
        let inputs = Inputs::read(&offer, BUNDLED).unwrap();
        let plan =
            PreparedInstallation::prepare(rom.to_vec(), &inputs, &offer).expect("prepare update");
        assert!(plan.source_matches(rom));
        assert!(
            plan.payload() == expected,
            "target application differs from the tagged packer"
        );
        assert!(plan.validate(&source, &offer).is_ok());
        let mut after = rom.to_vec();
        after[APP_START..APP_END].copy_from_slice(&expected);
        assert!(plan.verify_readback(&after).is_ok());
        for offset in [0, 0x27bf, 0x27c0, 0x27c4, 0x27ff, APP_START, APP_END - 1, APP_END, 65535] {
            after[offset] ^= 1;
            assert!(plan.verify_readback(&after).is_err());
            after[offset] ^= 1;
        }
        let tmp = tempfile::tempdir().unwrap();
        let history = History(tmp.path().into());
        let obs = ReleaseObservation::default();
        let offline = Site(BTreeMap::new());
        let (_, sealed) = super::bind_snapshot(
            rom,
            &offer.id(),
            plan.confirmation(),
            &offline,
            &history,
            &obs,
        )
        .expect("independent helper binding");
        assert!(sealed.payload() == expected);
        crate::hid::hid_ak820::exercise_install_wire(
            rom,
            &offer,
            &plan,
            sealed,
            &inputs,
            seen.len() == 1,
        );
        if seen.len() == 1 {
            let site = Site::new();
            assert!(
                super::bind_snapshot(rom, &offer.id(), &"0".repeat(64), &site, &history, &obs)
                    .is_err()
            );
            assert!(super::bind_snapshot(
                rom,
                &"0".repeat(64),
                plan.confirmation(),
                &site,
                &history,
                &obs
            )
            .is_err());
            history.block(BASE_TAG).unwrap();
            assert!(super::bind_snapshot(
                rom,
                &offer.id(),
                plan.confirmation(),
                &site,
                &history,
                &obs
            )
            .is_err());
        }
        assert!(plan.validate(&Source::current(), &offer).is_err());
        let mut changed = offer.clone();
        changed.effect = SettingsEffect::Preserve;
        assert!(plan.validate(&source, &changed).is_err());
        assert!(PreparedInstallation::prepare(rom.to_vec(), &inputs, &changed).is_err());
        for pos in [
            0x100, 0x27c1, 0x2840, 0x4080, 0xc700, 0xef42, 0xef90, 0xfffe,
        ] {
            let mut bad = rom.to_vec();
            bad[pos] ^= 1;
            assert!(PreparedInstallation::prepare(bad, &inputs, &offer).is_err());
        }
        let (hid, recorder) = crate::hid::HidDevice::test_ak820_device(false);
        let copy = rom.to_vec();
        recorder.respond_by(move |p| {
            let mut out = [0; 32];
            match (p[0], p[1]) {
                (0xfd, 0) => {
                    let addr = u16::from_be_bytes([p[2], p[3]]) as usize;
                    let len = p[4] as usize;
                    out[..5].copy_from_slice(&p[..5]);
                    out[5..5 + len].copy_from_slice(&copy[addr..addr + len]);
                }
                (0xfd, 1) => out[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
                (1, 0) => {
                    out[0] = 1;
                    out[2] = 9;
                }
                (0xfe, 0) => {
                    out[..4].copy_from_slice(&6u32.to_le_bytes());
                    out[4..12].copy_from_slice(&crate::ak820::VIAL_UID.to_le_bytes());
                }
                _ => panic!("unexpected getter or device operation during update-only recognition"),
            }
            Some(Ok(out))
        });
        hid.verify_ak820_firmware(|_| Ok(())).unwrap();
        assert_eq!(hid.ak820_update_source().as_ref(), Some(&source));
        assert!(hid.ak820_image().is_none());
        assert!(hid.ak820_enable_settings().is_err());
        assert!(!hid.ak820_control_session() && !hid.ak820_saved_writes_allowed());
        assert_eq!(
            recorder
                .requests()
                .iter()
                .filter(|p| p[0] == 0xfd && p[1] == 0)
                .map(|p| p[4] as usize)
                .sum::<usize>(),
            // The manifest is followed by the complete CODE region for that source.
            64 + match source.schema() {
                0x082003 => 40_704,
                0x082004 => 44_800,
                _ => panic!("unknown predecessor schema"),
            }
        );
    }
    assert_eq!(seen.len(), approved.len());
}

/// Models the next release in memory; no fixture is an installable input.
fn validate_modeled_successor(mut installed: Vec<u8>, model: Vec<u8>) {
    use crate::ak820_install_executor::PreparedInstallation;
    use std::io::{Cursor, Read};
    let mut zip = zip::ZipArchive::new(Cursor::new(model)).unwrap();
    let mut read = |name| {
        let mut data = Vec::new();
        zip.by_name(name)
            .unwrap()
            .take(1024 * 1024)
            .read_to_end(&mut data)
            .unwrap();
        data
    };
    let files = BTreeMap::from([
        (CATALOG, read(CATALOG)),
        (CAPS, read(CAPS)),
        (MATRIX, read(MATRIX)),
        (BUNDLE, read(BUNDLE)),
    ]);
    let v = "v0.7.0-beta.8";
    // A real user edit no longer matches the original NVM digest. The packed
    // CODE must still match exactly, as checked by the production path.
    installed[0xd740..0xd742].copy_from_slice(&[0, 4]);
    let source = Source::current();
    for reset in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let history = History(tmp.path().into());
        let mut site = Site::new();
        let mut data = files.clone();
        if reset {
            let mut catalog = parse_json(&data[CATALOG]).unwrap();
            catalog["update_policy"] = json!({"settings_backward_compatible":false});
            data.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
        }
        site.add(v, data);
        let offer = discover(&source, &ReleaseObservation::default(), &site, &history)
            .expect("modeled release");
        assert_eq!(offer.effect.reset(), reset);
        let inputs = offer.inputs(&site).expect("modeled package");
        let plan = PreparedInstallation::prepare(installed.clone(), &inputs, &offer)
            .expect("modeled output");
        assert!(plan.validate(&source, &offer).is_ok());
        let (_, sealed) = super::bind_snapshot(
            &installed,
            &offer.id(),
            plan.confirmation(),
            &site,
            &history,
            &ReleaseObservation::default(),
        )
        .expect("modeled helper binding");
        let expected = read(if reset { "reset" } else { "kept" });
        assert!(sealed.payload() == expected);
        crate::hid::hid_ak820::exercise_install_wire(
            &installed, &offer, &plan, sealed, &inputs, false,
        );
        assert!(
            plan.payload() == expected,
            "model output differs from tagged reference"
        );
        assert_eq!(
            plan.payload()[0xaf00..0xc700] == installed[0xd700..0xef00],
            !reset
        );
        assert!(!offer.target_editable());
        // Both targets can be installed from the known source. The reset case
        // intentionally lacks the publisher's wired protocol declaration.
        assert_eq!(offer.target_update_source_supported(), !reset);
        let target = &offer.release.image;
        let receipt = super::discovery::Receipt::from_verified(&offer).unwrap();
        let obs = ReleaseObservation::default();
        let warm = receipt.matches(&target.code, &obs, &history);
        let cold = super::github::resolve(&site, &history, &target.code);
        if reset {
            assert_eq!(warm, Err(Issue::NewApp));
            assert_eq!(cold, Err(Issue::NewApp));
        } else {
            assert_eq!(warm, Ok(Some(target.clone())));
            assert_eq!(cold, Ok(target.clone()));
        }
        assert_eq!(plan.payload()[0xaf00 + 0x786], if reset { 41 } else { 40 });
        for fill in [0, 0xff] {
            let mut blank = installed.clone();
            blank[crate::ak820_storage::RANGE][crate::ak820_storage::QS].fill(fill);
            let plan = PreparedInstallation::prepare(blank.clone(), &inputs, &offer)
                .expect("blank source with known effective defaults");
            assert!(plan.validate(&source, &offer).is_ok());
            assert!(plan.source_matches(&blank));
            assert!(plan.payload() == expected);
        }
        if !reset {
            let mut successor = installed.clone();
            successor[crate::ak820_image_pack::APP_START..crate::ak820_image_pack::APP_END]
                .copy_from_slice(plan.payload());
            validate_next_transfer(
                &mut site,
                &history,
                successor,
                read("next"),
                &files,
                &installed,
            );
            for offset in [3, 0x780, 0x7b2] {
                let mut bad = installed.clone();
                bad[crate::ak820_storage::START + offset] ^= 1;
                assert!(PreparedInstallation::prepare(bad, &inputs, &offer).is_err());
            }
        }
        let mut bad = installed.clone();
        bad[0xd700] = 0;
        assert!(PreparedInstallation::prepare(bad, &inputs, &offer).is_err());
    }
}

/// The installed successor uses 41 ms when its QS record is erased.
/// The editor image uses 40 ms and the second successor would use 42 ms.
fn validate_next_transfer(
    site: &mut Site,
    history: &History,
    mut rom: Vec<u8>,
    model: Vec<u8>,
    first_release: &BTreeMap<&str, Vec<u8>>,
    original: &[u8],
) {
    use crate::{ak820_image_pack as pack, ak820_install_executor::PreparedInstallation};
    use std::io::{Cursor, Read};

    let mut zip = zip::ZipArchive::new(Cursor::new(model)).unwrap();
    let mut read = |name| {
        let mut data = Vec::new();
        zip.by_name(name)
            .unwrap()
            .take(1024 * 1024)
            .read_to_end(&mut data)
            .unwrap();
        data
    };
    let next = "v0.7.0-beta.9";
    let next_files: BTreeMap<_, _> = [CATALOG, CAPS, MATRIX, BUNDLE]
        .map(|name| (name, read(name)))
        .into();
    site.add(next, next_files.clone());
    let code = sha256(&rom[pack::APP_START..crate::ak820_storage::START]);
    let installed = super::github::resolve(site, history, &code).unwrap();
    assert!(!installed.supports_editor());
    let obs = ReleaseObservation::default();
    let offer = discover(&installed, &obs, site, history).unwrap();
    assert_eq!(offer.target(), next);
    assert_eq!(offer.effect, SettingsEffect::Preserve);
    let inputs = offer.inputs(site).unwrap();
    for fill in [None, Some(0), Some(0xff)] {
        if let Some(byte) = fill {
            rom[crate::ak820_storage::RANGE][crate::ak820_storage::QS].fill(byte);
        }
        let expected = read(if fill.is_some() { "implicit" } else { "kept" });
        let plan = PreparedInstallation::prepare(rom.clone(), &inputs, &offer)
            .expect("valid future source with known effective settings");
        assert!(plan.validate(&installed, &offer).is_ok());
        assert!(plan.payload() == expected);
        let (_, sealed) =
            super::bind_snapshot(&rom, &offer.id(), plan.confirmation(), site, history, &obs)
                .expect("independent helper checks the same future source defaults");
        assert!(sealed.payload() == expected);
    }

    // Model a build that applies 43 ms at boot but still contains a unique
    // 41 ms table. Its published field default is bound to the exact image.
    // Reject the contradiction as either a target or a blank source.
    let mut files = first_release.clone();
    let mut caps = parse_json(&files[CAPS]).unwrap();
    let combo = &mut caps["images"][0]["module_storage"]["modules"]["qmk_settings"]["fields"][1];
    assert_eq!(combo["qsid"], 2);
    assert_eq!(combo["default"], 41);
    combo["default"] = json!(43);
    let bytes = serde_json::to_vec(&caps).unwrap();
    let mut catalog = parse_json(&files[CATALOG]).unwrap();
    catalog["assets"][CAPS] = json!({"size":bytes.len(),"sha256":sha256(&bytes)});
    files.insert(CAPS, bytes);
    files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Site::new();
    site.add(&installed.tag, files);
    let target = discover(&Source::current(), &obs, &site, &history).unwrap();
    let inputs = target.inputs(&site).unwrap();
    let rejected = PreparedInstallation::prepare(original.to_vec(), &inputs, &target);
    assert_eq!(
        rejected.err().as_deref(),
        Some("Linked defaults differ from the release catalog")
    );
    site.add(next, next_files);
    let installed = super::github::resolve(&site, &history, &code).unwrap();
    let offer = discover(&installed, &obs, &site, &history).unwrap();
    assert_eq!(offer.effect, SettingsEffect::Preserve);
    let inputs = offer.inputs(&site).unwrap();
    let rejected = PreparedInstallation::prepare(rom, &inputs, &offer);
    assert_eq!(
        rejected.err().as_deref(),
        Some("Installed defaults differ from the release catalog")
    );
}

fn base_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        (CATALOG, CURRENT_CATALOG.to_vec()),
        (MATRIX, CURRENT_MATRIX.to_vec()),
        (CAPS, CURRENT_CAPS.to_vec()),
        (BUNDLE, BUNDLED.to_vec()),
    ])
}

/// Artificial future release metadata for selection tests only. The actual
/// package still has the old bytes, so it cannot produce an accepted image.
fn future_files(tag: &str, policy: Value, transfer: bool) -> BTreeMap<&'static str, Vec<u8>> {
    let mut catalog = parse_json(CURRENT_CATALOG).unwrap();
    let mut matrix = parse_json(CURRENT_MATRIX).unwrap();
    let mut caps = parse_json(CURRENT_CAPS).unwrap();
    catalog["update_policy"] = if policy.is_null() { json!({}) } else { policy };
    if catalog["update_policy"].get("update_protocol").is_none() {
        catalog["update_policy"]["update_protocol"] = json!(UPDATE_PROTOCOL);
    }
    // Do not carry the bundled release's no-migration policy into a simulated release.
    caps["images"][0]["module_storage"]["migration"]
        .as_object_mut()
        .unwrap()
        .remove("scope");
    matrix
        .as_object_mut()
        .unwrap()
        .remove("compatibility_scope");
    let next = sha256(tag.as_bytes());
    catalog["tag"] = json!(tag);
    catalog["flashing_authorized_images"][0]["code_sha256"] = json!(next);
    let target = sha256(format!("{tag}-ihx").as_bytes());
    catalog["flashing_authorized_images"][0]["ihx_sha256"] = json!(target);
    catalog["assets"]["profiles/main/firmware/application.ihx"]["sha256"] = json!(target);
    matrix["profiles"][0]["identity"]["ihx_sha256"] = json!(target);
    matrix["profiles"][0]["settings_identity"]["ihx_sha256"] = json!(target);
    matrix["profiles"][0]["settings_identity"]["code_sha256"] = json!(next);
    caps["images"][0]["build_identity"]["ihx_sha256"] = json!(target);
    matrix["settings_transitions"] = if transfer {
        json!([{"source":Source::current().ihx,"target":target}])
    } else {
        json!([])
    };
    let mut files = base_files();
    for (name, value) in [(MATRIX, matrix), (CAPS, caps)] {
        let bytes = serde_json::to_vec(&value).unwrap();
        catalog["assets"][name] = json!({"size":bytes.len(),"sha256":sha256(&bytes)});
        files.insert(name, bytes);
    }
    files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
    files
}

impl Site {
    fn new() -> Self {
        let mut site = Self(BTreeMap::new());
        site.add(BASE_TAG, base_files());
        site
    }
    fn add(&mut self, tag: &str, files: BTreeMap<&str, Vec<u8>>) {
        let mut index: Vec<Value> = self
            .0
            .get(INDEX)
            .map(|i| serde_json::from_slice(i).unwrap())
            .unwrap_or_default();
        let mut assets = Vec::new();
        for (name, data) in files {
            let url = format!("https://github.com/dvino/ak820/releases/download/{tag}/{name}");
            let digest = format!("sha256:{}", sha256(&data));
            assets.push(json!({"name":name,"size":data.len(),"state":"uploaded","digest":digest,"browser_download_url":url}));
            self.0.insert(url, data);
        }
        index.push(json!({"tag_name":tag,"draft":false,"html_url":format!("https://github.com/dvino/ak820/releases/tag/{tag}"),
            "prerelease":tag.contains('-'),"published_at":"2026-12-27T00:00:00Z","assets":assets}));
        self.0
            .insert(INDEX.into(), serde_json::to_vec(&index).unwrap());
    }
    fn edit_index(&mut self, f: impl FnOnce(&mut Vec<Value>)) {
        let mut index = serde_json::from_slice(&self.0[INDEX]).unwrap();
        f(&mut index);
        self.0
            .insert(INDEX.into(), serde_json::to_vec(&index).unwrap());
    }
}

/// Display-only future offer. Its bundle intentionally cannot pass preparation.
pub(crate) fn test_successor(transfer: bool) -> std::sync::Arc<super::Offer> {
    test_successor_with_protocol(transfer, true)
}

pub(crate) fn test_successor_with_protocol(
    transfer: bool,
    declared: bool,
) -> std::sync::Arc<super::Offer> {
    let v = "v0.7.0-beta.8";
    let tmp = tempfile::tempdir().unwrap();
    let mut site = Site::new();
    let mut files = future_files(v, Value::Null, transfer);
    if !declared {
        let mut catalog = parse_json(&files[CATALOG]).unwrap();
        catalog.as_object_mut().unwrap().remove("update_policy");
        files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
    }
    site.add(v, files);
    discover(
        &Source::current(),
        &ReleaseObservation::default(),
        &site,
        &History(tmp.path().into()),
    )
    .unwrap()
}

#[test]
fn no_per_version_rebuild_or_settings_whitelist_for_installation() {
    let temp = tempfile::tempdir().unwrap();
    let history = History(temp.path().into());
    let obs = ReleaseObservation::default();
    let installed = Source::current();
    let mut site = Site::new();
    assert_eq!(
        discover(&installed, &obs, &site, &history).unwrap_err(),
        Issue::Current
    );
    let base = discover(&previous(), &obs, &site, &history).unwrap();
    assert!(!base.offline && base.effect.reset());
    let v8 = "v0.7.0-beta.8";
    site.add(v8, future_files(v8, Value::Null, true));
    let eight = discover(&installed, &obs, &site, &history).unwrap();
    assert_eq!(eight.target(), v8);
    assert_eq!(eight.effect, SettingsEffect::Preserve);
    assert_eq!(
        discover(&previous(), &obs, &site, &history).unwrap().effect,
        SettingsEffect::Reset
    );
    assert!(
        eight.inputs(&site).is_err(),
        "mock metadata cannot qualify the actual bytes"
    );
    let newer = super::github::resolve(&site, &history, &eight.release.image.code).unwrap();
    assert_eq!(newer, eight.release.image);
    assert!(newer.settings_compatible);
    assert!(!eight.target_editable());
    assert!(!newer.supports_editor());
    let (hid, _) =
        crate::hid::HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
    assert!(hid.ak820_editing_ready());
    hid.test_set_update_source(newer.clone());
    assert!(hid.ak820_update_control());
    assert!(hid.ak820_image().is_none());
    assert!(!hid.ak820_editing_ready());
    assert!(!hid.ak820_saved_writes_allowed());
    assert!(!hid.ak820_os_indicator_available());
    hid.test_set_update_source(Source::current());
    assert!(!hid.ak820_editing_ready());
    let v11 = "v0.7.0-beta.11";
    site.add(v11, future_files(v11, Value::Null, false));
    let v10 = "v0.7.0-beta.10";
    site.add(v10, future_files(v10, Value::Null, true));
    let latest = discover(&installed, &obs, &site, &history).unwrap();
    assert_eq!(latest.target(), v11);
    assert_eq!(latest.effect, SettingsEffect::Unknown);
    assert_ne!(latest.id(), eight.id());
    assert_eq!(
        discover(&newer, &obs, &site, &history).unwrap().target(),
        v11
    );
    let stable = "v0.7.1";
    site.add(
        stable,
        future_files(stable, json!({"settings_backward_compatible":false}), true),
    );
    let stable_offer = discover(&installed, &obs, &site, &history).unwrap();
    assert_eq!(stable_offer.target(), stable);
    assert_eq!(stable_offer.effect, SettingsEffect::Reset);
    site.add(
        "v0.8.0-beta.1",
        future_files("v0.8.0-beta.1", Value::Null, false),
    );
    assert_eq!(
        discover(&stable_offer.release.image, &obs, &site, &history)
            .unwrap()
            .target(),
        "v0.8.0-beta.1"
    );
}

#[test]
fn explicit_conflicts_precede_even_a_valid_settings_transition() {
    let source = Source::current();
    let v = "v0.7.0-beta.8";
    for (policy, expected) in [
        (json!({"blocked_sources":[source.code]}), Issue::Conflict),
        (json!({"blocked_sources":[source.ihx]}), Issue::Conflict),
        (json!({"blocked_sources":[source.tag]}), Issue::Conflict),
        (json!({"minimum_configurator":"9.0.0"}), Issue::NewApp),
        (json!({"blocked_sources":["*"]}), Issue::Invalid),
        (json!({"unknown_policy": true}), Issue::Invalid),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let mut site = Site::new();
        site.add(v, future_files(v, policy, true));
        assert_eq!(
            discover(
                &source,
                &ReleaseObservation::default(),
                &site,
                &History(temp.path().into())
            )
            .unwrap_err(),
            expected
        );
    }
}

#[test]
fn changes_withdrawals_and_partial_listings_cannot_replace_the_displayed_release() {
    let temp = tempfile::tempdir().unwrap();
    let history = History(temp.path().into());
    let obs = ReleaseObservation::default();
    let v = "v0.7.0-beta.8";
    let mut site = Site::new();
    site.add(v, future_files(v, Value::Null, false));
    let offer = discover(&Source::current(), &obs, &site, &history).unwrap();
    let mut changed = Site::new();
    changed.add(
        v,
        future_files(v, json!({"settings_backward_compatible":false}), false),
    );
    assert_eq!(
        discover(&Source::current(), &obs, &changed, &history).unwrap_err(),
        Issue::Withdrawn
    );
    assert!(offer.check(&obs, &history).is_err());
    assert_eq!(
        discover(&Source::current(), &obs, &site, &history).unwrap_err(),
        Issue::Withdrawn
    );
    let mut incomplete = Site::new();
    incomplete.edit_index(|rows| {
        let row = rows[0].clone();
        for i in 1..20 {
            let mut r = row.clone();
            r["draft"] = json!(true);
            r["tag_name"] = json!(format!("v0.7.0-beta.{}", i + 20));
            rows.push(r)
        }
    });
    assert_eq!(
        discover(&previous(), &obs, &incomplete, &history).unwrap_err(),
        Issue::Incomplete
    );
    assert!(history.check(BASE_TAG, base_pin()).is_ok());
    incomplete.edit_index(|rows| {
        rows.truncate(1);
        rows[0]["assets"][0]["browser_download_url"] = json!("https://example.com/firmware.zip");
    });
    assert!(discover(&previous(), &obs, &incomplete, &history).is_err());
}

#[test]
#[ignore = "provide an offline GitHub release list in AK820_PUBLIC_RELEASES"]
fn published_release_api_replay_matches_embedded_main_and_native_assets() {
    let path = std::env::var_os("AK820_PUBLIC_RELEASES").unwrap();
    let mut site = Site::new();
    site.add(STABLE_TAG, stable_files());
    site.0.insert(INDEX.to_string(), std::fs::read(path).unwrap());
    let releases = super::github::releases(&site).unwrap();
    assert_eq!(releases[&version(BASE_TAG).unwrap()].pin().unwrap(), base_pin());
    assert_eq!(releases[&version(STABLE_TAG).unwrap()].pin().unwrap(), stable_pin());
    let temp = tempfile::tempdir().unwrap();
    let history = History(temp.path().into());
    for source in published_predecessors() {
        let offer = discover(&source, &ReleaseObservation::default(), &site, &history).unwrap();
        assert!(!offer.offline);
        assert_eq!(offer.target(), BASE_TAG);
        assert_eq!(offer.id(), bundled(&source, true).unwrap().id());
        assert_eq!(offer.effect, SettingsEffect::Reset);
        assert!(offer.target_editable());
        assert!(offer.target_update_source_supported());
        assert!(offer.inputs(&site).is_ok());
    }
    assert_eq!(
        discover(
            &Source::current(),
            &ReleaseObservation::default(),
            &site,
            &history
        )
        .unwrap_err(),
        Issue::Current
    );
}

#[test]
fn no_network_fallback_after_known_release_or_required_file_disappears_or_changes() {
    let obs = ReleaseObservation::default();
    let offline = Site(BTreeMap::new());
    for name in [CATALOG, CAPS, MATRIX, BUNDLE] {
        for removed in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let history = History(tmp.path().into());
            let mut site = Site::new();
            let previous_offer = discover(&previous(), &obs, &site, &history).unwrap();
            site.edit_index(|rows| {
                let assets = rows[0]["assets"].as_array_mut().unwrap();
                let index = assets.iter().position(|a| a["name"] == name).unwrap();
                if removed {
                    assets.remove(index);
                } else {
                    assets[index]["digest"] = json!(format!("sha256:{}", "f".repeat(64)));
                }
            });
            assert_eq!(
                discover(&previous(), &obs, &site, &history).unwrap_err(),
                Issue::Withdrawn
            );
            assert_eq!(
                discover(&Source::current(), &obs, &site, &history).unwrap_err(),
                Issue::Withdrawn
            );
            assert_eq!(
                previous_offer.check(&obs, &history).unwrap_err(),
                Issue::Withdrawn
            );
            let reopened = History(tmp.path().into());
            assert_eq!(
                discover(&previous(), &obs, &offline, &reopened).unwrap_err(),
                Issue::Withdrawn
            );
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Site(BTreeMap::new());
    site.add("v0.6.0-beta.5", base_files());
    assert_eq!(
        discover(&previous(), &obs, &site, &history).unwrap_err(),
        Issue::Withdrawn
    );
    assert_eq!(
        discover(&previous(), &obs, &offline, &history).unwrap_err(),
        Issue::Withdrawn
    );
}

#[test]
fn incomplete_first_publication_is_recoverable_without_weakening_known_pins() {
    let obs = ReleaseObservation::default();
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Site::new();
    let v = "v0.7.0-beta.8";
    let mut missing = future_files(v, Value::Null, false);
    missing.remove(BUNDLE);
    site.add(v, missing);
    assert_eq!(
        discover(&previous(), &obs, &site, &history).unwrap_err(),
        Issue::Incomplete
    );
    assert!(history.check_block(v).is_ok());
    let mut complete = Site::new();
    complete.add(v, future_files(v, Value::Null, false));
    let offer = discover(&previous(), &obs, &complete, &history).unwrap();
    assert_eq!(offer.target(), v);
    complete.edit_index(|rows| {
        let zip = rows[1]["assets"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|a| a["name"] == BUNDLE)
            .unwrap();
        zip["size"] = json!(7);
    });
    assert_eq!(
        discover(&previous(), &obs, &complete, &history).unwrap_err(),
        Issue::Withdrawn
    );
    assert_eq!(offer.check(&obs, &history).unwrap_err(), Issue::Withdrawn);
    let next = "v0.7.0-beta.9";
    complete.add(next, future_files(next, Value::Null, false));
    assert_eq!(
        discover(&previous(), &obs, &complete, &history)
            .unwrap()
            .target(),
        next
    );
}

#[test]
fn pages_drafts_duplicates_numeric_order_and_unavailable_index_are_distinct() {
    let obs = ReleaseObservation::default();
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Site::new();
    let v = "v0.7.0-beta.11";
    site.add(v, future_files(v, Value::Null, false));
    let mut second_page = Vec::new();
    site.edit_index(|rows| {
        second_page.push(rows.pop().unwrap());
        for i in 0..19 {
            let mut draft = rows[0].clone();
            draft["tag_name"] = json!(format!("v0.7.0-beta.{}", 100 + i));
            draft["draft"] = json!(true);
            rows.push(draft);
        }
    });
    assert_eq!(
        discover(&previous(), &obs, &site, &history).unwrap_err(),
        Issue::Incomplete
    );
    let url = INDEX.replace("page=1", "page=2");
    site.0
        .insert(url.clone(), serde_json::to_vec(&second_page).unwrap());
    assert_eq!(
        discover(&previous(), &obs, &site, &history)
            .unwrap()
            .target(),
        v
    );
    second_page.push(second_page[0].clone());
    site.0
        .insert(url, serde_json::to_vec(&second_page).unwrap());
    assert_eq!(
        discover(&previous(), &obs, &site, &history).unwrap_err(),
        Issue::Invalid
    );
    for bytes in [
        b"[]".as_slice(),
        b"[{".as_slice(),
        b"[{\"draft\":true,\"draft\":false}]".as_slice(),
    ] {
        site.0.insert(INDEX.into(), bytes.to_vec());
        assert_eq!(
            discover(&previous(), &obs, &site, &history).unwrap_err(),
            Issue::Invalid
        );
    }
    assert!(history.check_block(BASE_TAG).is_ok());
    assert!(history.check_block(v).is_ok());
}

#[test]
fn not_found_or_untrusted_redirect_is_not_an_offline_fallback_signal() {
    use super::github::request_issue;
    use crate::app::app_update::verified::RequestError;
    for status in [404, 410] {
        assert_eq!(
            request_issue(RequestError::Status(status)),
            Issue::Incomplete
        );
    }
    for status in [403, 429, 502, 503] {
        assert_eq!(request_issue(RequestError::Status(status)), Issue::Offline);
    }
    assert_eq!(request_issue(RequestError::Transport), Issue::Offline);
    assert_eq!(
        request_issue(RequestError::Invalid("untrusted redirect".into())),
        Issue::Invalid
    );
}

#[test]
fn short_pages_with_a_next_link_cannot_claim_current_or_withdrawal() {
    struct More(Site);
    impl Fetch for More {
        fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, Issue> {
            self.0.get(url, limit)
        }
        fn page(&self, url: &str) -> Result<(Vec<u8>, bool), Issue> {
            if url == INDEX {
                Ok((self.get(url, 4 * 1024 * 1024)?, true))
            } else {
                Ok((b"[]".to_vec(), false))
            }
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    assert_eq!(
        discover(
            &previous(),
            &ReleaseObservation::default(),
            &More(Site::new()),
            &history
        )
        .unwrap_err(),
        Issue::Incomplete
    );
    assert!(history.check_block(BASE_TAG).is_ok());
}

#[test]
fn malformed_or_negative_final_approval_never_unlocks_an_installation() {
    let v = "v0.7.0-beta.8";
    let obs = ReleaseObservation::default();
    for (name, path, value) in [
        (CATALOG, "/flashing_authorized", json!(false)),
        (CATALOG, "/release_approved", json!(false)),
        (MATRIX, "/profiles/0/installable", json!(false)),
        (CAPS, "/images/0/flashing_authorized", json!(false)),
        (CAPS, "/release_approved", json!(false)),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let history = History(tmp.path().into());
        let mut files = future_files(v, Value::Null, true);
        let mut data = parse_json(&files[name]).unwrap();
        *data.pointer_mut(path).unwrap() = value;
        let bytes = serde_json::to_vec(&data).unwrap();
        if name != CATALOG {
            let mut catalog = parse_json(&files[CATALOG]).unwrap();
            catalog["assets"][name] = json!({"size":bytes.len(),"sha256":sha256(&bytes)});
            files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
        }
        files.insert(name, bytes);
        let mut site = Site::new();
        site.add(v, files);
        assert_eq!(
            discover(&Source::current(), &obs, &site, &history).unwrap_err(),
            Issue::Withdrawn
        );
        assert_eq!(history.check_block(v), Err(Issue::Withdrawn));
    }
}

#[test]
fn all_published_qs_defaults_are_checked_apart_from_the_transfer_format() {
    use crate::ak820_storage as storage;

    let tag = "v0.7.0-beta.8";
    let files = future_files(tag, Value::Null, true);
    let mut caps = parse_json(&files[CAPS]).unwrap();
    let mut matrix = parse_json(&files[MATRIX]).unwrap();
    let mut catalog = parse_json(&files[CATALOG]).unwrap();
    let mut expected = storage::KeyboardSettings::factory().unwrap().record;
    let mut keys = Vec::new();
    for (name, id, prefix) in [
        ("qmk_settings", "qsid", 0xfe),
        ("ak820_settings", "selector", 0xfd),
    ] {
        let fields = &mut caps["images"][0]["module_storage"]["modules"][name]["fields"];
        for field in fields.as_array_mut().unwrap() {
            let key = storage::setting_key(prefix, field[id].as_u64().unwrap() as u16).unwrap();
            keys.push(key);
            let (lo, hi) = storage::SettingsRecord::bounds(key).unwrap();
            let value = if expected.get(key) == Ok(hi) { lo } else { hi };
            expected.set(key, value).unwrap();
            field["default"] = json!(value);
        }
    }
    assert_eq!(keys, &storage::SETTING_IDS[..storage::VIAL_COUNT + 2]);
    for module in ["qmk_settings", "ak820_settings", "ak820_header"] {
        let fields = caps["images"][0]["module_storage"]["modules"][module]["fields"]
            .as_array_mut()
            .unwrap();
        fields.reverse();
        fields[0]["name"] = json!("Renamed field");
        fields[1]["description"] = json!("Translated explanation");
    }
    matrix["profiles"][0]["settings_identity"]["leader_default"]["milliseconds"] =
        json!(expected.get(storage::LEADER_TIMEOUT).unwrap());
    let matrix = serde_json::to_vec(&matrix).unwrap();
    let caps = serde_json::to_vec(&caps).unwrap();
    for (name, bytes) in [(MATRIX, &matrix), (CAPS, &caps)] {
        catalog["assets"][name] = json!({"size":bytes.len(),"sha256":sha256(bytes)});
    }
    let catalog = serde_json::to_vec(&catalog).unwrap();
    let release = Published::verified(tag, &catalog, &matrix, &caps).unwrap();
    assert_eq!(release.image.defaults(), Ok(&expected));
    assert_eq!(
        release.effect(&Source::current()),
        Ok(SettingsEffect::Preserve)
    );
    assert!(!release.image.supports_editor());
}

#[test]
fn explicit_storage_limits_override_an_inconsistent_transfer_promise() {
    let v = "v0.7.0-beta.8";
    for (field, value, expected) in [
        (
            "/images/0/module_storage/migration/scope",
            json!("exact-current-image-only"),
            Ok(SettingsEffect::Reset),
        ),
        (
            "/images/0/module_storage/migration/accepted_source_schemas",
            json!([]),
            Ok(SettingsEffect::Reset),
        ),
        (
            "/images/0/module_storage/migration/accepted_source_schemas",
            json!("invalid"),
            Err(Issue::Invalid),
        ),
        (
            "/images/0/fixed_limits/layers",
            json!(5),
            Err(Issue::NewApp),
        ),
        (
            "/images/0/module_storage/modules/qmk_settings/record_offset",
            json!(1234),
            Err(Issue::NewApp),
        ),
        (
            "/images/0/direct/version",
            json!(2),
            Ok(SettingsEffect::UnsupportedTransfer),
        ),
        (
            "/images/0/module_storage/modules/qmk_settings/fields/1/default",
            json!(41),
            Ok(SettingsEffect::Preserve),
        ),
        (
            "/images/0/module_storage/modules/qmk_settings/fields/1/default",
            Value::Null,
            Err(Issue::Invalid),
        ),
        (
            "/images/0/module_storage/modules/qmk_settings/fields/1/default",
            json!(10_001),
            Err(Issue::Invalid),
        ),
        (
            "/images/0/module_storage/modules/qmk_settings/fields/1/offset",
            json!(1925),
            Err(Issue::NewApp),
        ),
        (
            "/images/0/module_storage/modules/qmk_settings/fields/1/qsid",
            json!(1),
            Err(Issue::NewApp),
        ),
        (
            "/images/0/module_storage/modules/ak820_settings/fields/1/default",
            json!(301),
            Err(Issue::Invalid),
        ),
        (
            "/images/0/module_storage/modules/ak820_header/fields/0/default",
            json!(2),
            Err(Issue::NewApp),
        ),
        (
            "/images/0/module_storage/modules/ak820_header/fields/0/selector",
            json!(25),
            Err(Issue::NewApp),
        ),
        (
            "/images/0/module_storage/modules/ak820_settings/fields/1/width_bytes",
            json!(1),
            Err(Issue::NewApp),
        ),
        (
            "/images/0/module_storage/modules/qmk_settings/fields/1/requires_conversion",
            json!(true),
            Err(Issue::NewApp),
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let mut files = future_files(v, json!({"settings_backward_compatible":true}), true);
        let mut caps = parse_json(&files[CAPS]).unwrap();
        let migration = &mut caps["images"][0]["module_storage"]["migration"];
        migration["scope"] = Value::Null;
        let (parent, property) = field.rsplit_once('/').unwrap();
        caps.pointer_mut(parent).unwrap()[property] = value;
        let bytes = serde_json::to_vec(&caps).unwrap();
        let mut catalog = parse_json(&files[CATALOG]).unwrap();
        catalog["assets"][CAPS] = json!({"size":bytes.len(),"sha256":sha256(&bytes)});
        files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
        files.insert(CAPS, bytes);
        let mut site = Site::new();
        site.add(v, files);
        let result = discover(
            &Source::current(),
            &ReleaseObservation::default(),
            &site,
            &History(tmp.path().into()),
        );
        assert_eq!(result.map(|o| o.effect), expected, "{field}");
    }
}

#[test]
fn readback_receipt_matches_only_the_installed_code_and_cannot_clear_a_withdrawal() {
    use super::discovery::Receipt;
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut observation = ReleaseObservation::default();
    let offer = test_successor(true);
    let target = &offer.release.image;
    let receipt = Receipt::from_verified(&offer).unwrap();
    assert!(Receipt::from_verified(&bundled(&previous(), true).unwrap()).is_none());
    assert_eq!(
        receipt.matches(&previous().code, &observation, &history),
        Ok(None)
    );
    assert_eq!(
        receipt.matches(&target.code, &observation, &history),
        Ok(Some(target.clone()))
    );
    observation.release = target.tag.clone();
    observation.catalog_sha256 = target.catalog.clone();
    observation.published = true;
    observation.blocked = true;
    assert_eq!(
        receipt.matches(&target.code, &observation, &history),
        Err(Issue::Withdrawn)
    );
    history.block(&target.tag).unwrap();
    assert_eq!(
        receipt.matches(&target.code, &ReleaseObservation::default(), &history),
        Err(Issue::Withdrawn)
    );
}

#[test]
fn cold_recognition_uses_one_catalog_read_and_honors_the_editor_minimum() {
    struct Counted(Site, std::cell::Cell<usize>);
    impl Fetch for Counted {
        fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, Issue> {
            if url.ends_with(CATALOG) {
                self.1.set(self.1.get() + 1);
            }
            self.0.get(url, limit)
        }
    }
    let tag = "v0.7.0-beta.8";
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Counted(Site::new(), std::cell::Cell::new(0));
    site.0.add(
        tag,
        future_files(tag, json!({"minimum_configurator":"200.0.0"}), true),
    );
    let image = super::github::resolve(&site, &history, &sha256(tag.as_bytes())).unwrap();
    assert_eq!(site.1.get(), 1);
    assert!(!image.settings_compatible);
    assert_eq!(image.tag, tag);
    assert_eq!(
        discover(
            &Source::current(),
            &ReleaseObservation::default(),
            &site,
            &history
        )
        .unwrap_err(),
        Issue::NewApp
    );
}

fn with_code(tag: &str, code: &str) -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = future_files(tag, Value::Null, true);
    let mut catalog = parse_json(&files[CATALOG]).unwrap();
    let mut matrix = parse_json(&files[MATRIX]).unwrap();
    catalog["flashing_authorized_images"][0]["code_sha256"] = json!(code);
    matrix["profiles"][0]["settings_identity"]["code_sha256"] = json!(code);
    let data = serde_json::to_vec(&matrix).unwrap();
    catalog["assets"][MATRIX] = json!({"size":data.len(),"sha256":sha256(&data)});
    files.insert(MATRIX, data);
    files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
    files
}

#[test]
fn the_same_code_under_two_tags_never_chooses_a_transfer_by_release_order() {
    let first = "v0.7.0-beta.8";
    let second = "v0.7.0-rc.1";
    let alias = sha256(first.as_bytes());
    let mut site = Site::new();
    site.add(second, with_code(second, &alias));
    site.add(first, future_files(first, Value::Null, true));
    for reverse in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let history = History(tmp.path().into());
        if reverse {
            site.edit_index(|rows| rows.reverse());
        }
        assert_eq!(
            super::github::resolve(&site, &history, &alias).unwrap_err(),
            Issue::Ambiguous
        );
        assert_eq!(history.check_code(&alias), Err(Issue::Ambiguous));
        let other = tempfile::tempdir().unwrap();
        let separate_history = History(other.path().into());
        assert_eq!(
            discover(
                &Source::current(),
                &ReleaseObservation::default(),
                &site,
                &separate_history
            )
            .unwrap_err(),
            Issue::Ambiguous
        );
        assert_eq!(separate_history.check_code(&alias), Err(Issue::Ambiguous));
    }
}

#[test]
fn alias_of_pinned_code_prevents_an_unsafe_source_or_target_even_after_losing_connectivity() {
    let alias = "v0.7.0-beta.9";
    for code in [previous().code, Source::current().code] {
        for skip in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let history = History(tmp.path().into());
            let obs = ReleaseObservation::default();
            let mut site = Site::new();
            site.add(alias, with_code(alias, &code));
            if skip {
                let v = "v0.7.0-rc.1";
                site.add(v, future_files(v, Value::Null, true));
            }
            let source = Source::pinned(&code).unwrap();
            assert_eq!(
                discover(&source, &obs, &site, &history).unwrap_err(),
                Issue::Ambiguous
            );
            assert_eq!(
                discover(&previous(), &obs, &Site(BTreeMap::new()), &history).unwrap_err(),
                Issue::Ambiguous
            );
        }
    }
}

#[test]
fn prereleases_follow_semver_and_require_the_same_public_permissions() {
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let obs = ReleaseObservation::default();
    let mut site = Site::new();
    for (tag, status) in [
        ("v0.7.1-beta.11", "beta"),
        ("v0.7.1-rc.1", "rc"),
        ("v0.7.1-rc.10", "prerelease"),
        ("v0.7.1", "stable"),
    ] {
        let mut files = future_files(tag, Value::Null, true);
        let mut catalog = parse_json(&files[CATALOG]).unwrap();
        catalog["status"] = json!(status);
        files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
        site.add(tag, files);
        let offer = discover(&Source::current(), &obs, &site, &history).unwrap();
        assert_eq!(offer.target(), tag);
    }
    let newer = "v0.8.0-rc.1";
    site.add(
        newer,
        future_files(newer, json!({"update_protocol":"new-wire-99"}), true),
    );
    assert_eq!(
        discover(&Source::current(), &obs, &site, &history).unwrap_err(),
        Issue::NewApp
    );
    for tag in [
        "v0.6.0-rc/1",
        "v0.6.0-rc.01",
        "v0.6.0-rc.1?raw=1",
        "../v0.6.0",
    ] {
        assert!(super::release_notes_url(tag).is_none());
    }
}

#[test]
fn a_new_source_without_a_declared_protocol_needs_matching_public_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Site::new();
    let tag = "v0.7.0-beta.8";
    let mut files = future_files(tag, Value::Null, true);
    let mut catalog = parse_json(&files[CATALOG]).unwrap();
    catalog.as_object_mut().unwrap().remove("update_policy");
    files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
    site.add(tag, files);
    let obs = ReleaseObservation::default();
    let offer = discover(&Source::current(), &obs, &site, &history).unwrap();
    assert!(!offer.target_update_source_supported());
    assert!(!offer.target_editable());
    let receipt = super::discovery::Receipt::from_verified(&offer).unwrap();
    assert_eq!(
        receipt.matches(&offer.release.image.code, &obs, &history),
        Err(Issue::NewApp)
    );
    // The test bundle contains the embedded policy, for a different IHX.
    assert_eq!(
        super::github::resolve(&site, &history, &sha256(tag.as_bytes())).unwrap_err(),
        Issue::Invalid
    );
}

#[test]
fn an_unrelated_incomplete_intermediate_does_not_prevent_a_direct_update() {
    let v8 = "v0.7.0-beta.8";
    let v9 = "v0.7.0-beta.9";
    for missing in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let history = History(tmp.path().into());
        let mut site = Site::new();
        let obs = ReleaseObservation::default();
        site.add(v8, future_files(v8, Value::Null, false));
        let old = discover(&Source::current(), &obs, &site, &history).unwrap();
        site.edit_index(|rows| {
            let assets = rows[1]["assets"].as_array_mut().unwrap();
            if missing {
                assets.clear();
            } else {
                for file in assets {
                    file["state"] = json!("starter");
                }
            }
        });
        site.add(v9, future_files(v9, Value::Null, true));
        let offer = discover(&Source::current(), &obs, &site, &history).unwrap();
        assert_eq!(offer.target(), v9);
        assert_eq!(offer.effect, SettingsEffect::Preserve);
        assert_eq!(old.check(&obs, &history), Err(Issue::Withdrawn));
        let found = super::github::resolve(&site, &history, &offer.release.image.code).unwrap();
        assert_eq!(found, offer.release.image);
    }
}

#[test]
fn cold_recognition_scans_each_complete_candidate_once_even_when_the_newest_does_not_match() {
    struct SingleRead(Site, std::cell::RefCell<std::collections::BTreeSet<String>>);
    impl Fetch for SingleRead {
        fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, Issue> {
            assert!(self.1.borrow_mut().insert(url.to_owned()));
            self.0.get(url, max)
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Site::new();
    for tag in ["v0.7.0-beta.8", "v0.7.0-beta.9", "v0.7.0-beta.10"] {
        site.add(tag, future_files(tag, Value::Null, false));
    }
    let site = SingleRead(site, Default::default());
    let tag = "v0.7.0-beta.9";
    let source = super::github::resolve(&site, &history, &sha256(tag.as_bytes())).unwrap();
    assert_eq!(source.tag, tag);
    assert_eq!(site.1.borrow().len(), 6); // index + three catalogs + two identity documents
}

#[test]
fn cannot_report_current_after_a_code_collision_or_ignore_an_unknown_protocol_alias() {
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let mut site = Site::new();
    let obs = ReleaseObservation::default();
    let source = Source::current();
    let tag = "v0.7.0-beta.8";
    let newer = "v0.7.0-beta.9";
    let mut files = with_code(tag, &source.code);
    let mut catalog = parse_json(&files[CATALOG]).unwrap();
    catalog["update_policy"]["update_protocol"] = json!("future");
    files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
    site.add(tag, files);
    site.add(newer, future_files(newer, Value::Null, true));
    assert_eq!(
        discover(&source, &obs, &site, &history).unwrap_err(),
        Issue::NewApp
    );
    let marked: Result<(), _> = history.reject_ambiguous(&source.code);
    assert_eq!(marked, Err(Issue::Ambiguous));
    assert_eq!(
        discover(&source, &obs, &Site::new(), &history).unwrap_err(),
        Issue::Ambiguous
    );
}

#[cfg(unix)]
#[test]
fn local_release_history_never_follows_a_symlink_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let link = tmp.path().join("link");
    let real = tmp.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let history = History(link);
    assert_eq!(history.check_code(&previous().code), Err(Issue::History));
    assert_eq!(history.check_block(BASE_TAG), Err(Issue::History));
    assert_eq!(
        history.reconcile(&super::github::releases(&Site::new()).unwrap()),
        Err(Issue::History)
    );
    assert_eq!(history.block(BASE_TAG), Err(Issue::History));
    assert_eq!(std::fs::read_dir(real).unwrap().count(), 0);
}

fn relabel(
    mut files: BTreeMap<&'static str, Vec<u8>>,
    tag: &str,
) -> BTreeMap<&'static str, Vec<u8>> {
    let mut catalog = parse_json(&files[CATALOG]).unwrap();
    catalog["tag"] = json!(tag);
    catalog["status"] = json!("stable");
    files.insert(CATALOG, serde_json::to_vec_pretty(&catalog).unwrap());
    files
}

#[test]
fn promoting_a_release_candidate_unchanged_never_rewrites_or_strands_that_keyboard() {
    let rc = "v0.7.1-rc.1";
    let stable = "v0.7.1";
    let next = "v0.7.2";
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let obs = ReleaseObservation::default();
    let mut site = Site::new();
    let files = future_files(rc, Value::Null, true);
    site.add(rc, files.clone());
    let installed = discover(&Source::current(), &obs, &site, &history)
        .unwrap()
        .release
        .image
        .clone();
    site.add(stable, relabel(files, stable));
    assert_eq!(
        discover(&installed, &obs, &site, &history).unwrap_err(),
        Issue::Current
    );
    let promoted = super::github::resolve(&site, &history, &installed.code).unwrap();
    assert_eq!(promoted.tag, stable);
    assert!(promoted.same_build(&installed));
    assert_ne!(promoted.catalog, installed.catalog);
    let from_older = discover(&Source::current(), &obs, &site, &history).unwrap();
    assert_eq!(from_older.target(), stable);
    assert_eq!(from_older.effect, SettingsEffect::Preserve);
    site.add(next, future_files(next, Value::Null, false));
    let before = discover(&installed, &obs, &site, &history).unwrap();
    let after = discover(&promoted, &obs, &site, &history).unwrap();
    assert_eq!(before.target(), next);
    assert_eq!(before.id(), after.id());
    assert!(history.check_code(&installed.code).is_ok());
}

#[test]
fn an_unchanged_publication_of_the_bundled_build_is_already_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let obs = ReleaseObservation::default();
    let mut site = Site::new();
    site.add("v0.7.1", relabel(base_files(), "v0.7.1"));
    assert_eq!(
        discover(&Source::current(), &obs, &site, &history).unwrap_err(),
        Issue::Current
    );
    let upgrade = discover(&previous(), &obs, &site, &history).unwrap();
    assert_eq!(upgrade.target(), "v0.7.1");
    assert!(upgrade.target_editable());
    assert_eq!(upgrade.effect, SettingsEffect::Reset);
    assert!(upgrade.inputs(&site).is_ok());
    site.add("v0.8.0", future_files("v0.8.0", Value::Null, true));
    let next = discover(&Source::current(), &obs, &site, &history).unwrap();
    assert_eq!(next.effect, SettingsEffect::Preserve);
}

#[test]
fn previous_stable_main_keeps_its_v4_boundary_without_settings_transfer() {
    let source = Source::stable_update_source();
    let catalog = parse_json(include_bytes!("../../assets/ak820/stable-release-catalog.json")).unwrap();
    let approved = &catalog["flashing_authorized_images"][0];
    assert_eq!(approved["code_sha256"], source.code);
    assert_eq!(approved["ihx_sha256"], source.ihx);
    assert_eq!(source.schema(), 0x082004);
    assert_eq!(crate::ak820_storage::nvm_start(source.schema()), Some(0xd700));
    assert!(!source.settings_compatible);
    assert!(source.defaults().is_err());
    assert!(!source.supports_editor());
    let known = Source::pinned(&source.code).unwrap();
    assert!(source.same_build(&known));
    assert_eq!(known, source);
    assert_eq!(bundled(&known, true).unwrap().effect, SettingsEffect::Reset);
}

#[test]
fn beta0701_predecessor_uses_the_archived_identity_without_editor_rights() {
    let bytes = include_bytes!("../../assets/ak820/beta0701-release-catalog.json");
    let catalog = parse_json(bytes).unwrap();
    let row = &catalog["flashing_authorized_images"][0];
    let old = Source::beta0701_update_source();
    assert_eq!(catalog["tag"], old.tag);
    assert_eq!(row["code_sha256"], old.code);
    assert_eq!(row["ihx_sha256"], old.ihx);
    assert_eq!(sha256(bytes), old.catalog);
    assert_eq!(old.schema(), 0x082004);
    assert!(!old.settings_compatible);
    assert!(old.defaults().is_err());
    assert!(!old.supports_editor());
    let pinned = Source::pinned(&old.code).unwrap();
    assert!(pinned.same_build(&old));
    if crate::ak820_current::PACKED_CODE_SHA256 == Some(old.code.as_str()) {
        assert_eq!(pinned, Source::current());
        assert!(pinned.supports_editor());
        assert!(pinned.defaults().is_ok());
    } else {
        assert_eq!(pinned, old);
        assert!(!pinned.supports_editor());
        assert_eq!(bundled(&pinned, true).unwrap().effect, SettingsEffect::Reset);
    }
}

#[test]
fn beta0701_predecessor_does_not_grant_transfer_or_hide_unknown_compatibility() {
    let source = Source::beta0701_update_source();
    let v = "v0.7.0-beta.8";
    for transfer in [false, true] {
        let mut files = future_files(v, Value::Null, transfer);
        if transfer {
            let mut matrix = parse_json(&files[MATRIX]).unwrap();
            matrix["settings_transitions"][0]["source"] = json!(source.ihx);
            let bytes = serde_json::to_vec(&matrix).unwrap();
            let mut catalog = parse_json(&files[CATALOG]).unwrap();
            catalog["assets"][MATRIX] = json!({"size":bytes.len(),"sha256":sha256(&bytes)});
            files.insert(MATRIX, bytes);
            files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
        }
        let temp = tempfile::tempdir().unwrap();
        let mut site = Site::new();
        site.add(v, files);
        let offer = discover(&source, &ReleaseObservation::default(), &site, &History(temp.path().into())).unwrap();
        let warning = if transfer { SettingsEffect::UnsupportedTransfer } else { SettingsEffect::Unknown };
        assert_eq!(offer.effect, warning);
        assert!(offer.inputs(&site).is_err(), "synthetic metadata does not verify the package");
    }
    for (policy, expected) in [
        (json!({"blocked_sources":[source.code]}), Issue::Conflict),
        (json!({"minimum_configurator":"9.0.0"}), Issue::NewApp),
        (json!({"blocked_sources":["*"]}), Issue::Invalid),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let mut site = Site::new();
        site.add(v, future_files(v, policy, false));
        assert_eq!(discover(&source, &ReleaseObservation::default(), &site, &History(temp.path().into())).unwrap_err(), expected);
    }
}

fn stable_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        (CATALOG, include_bytes!("../../assets/ak820/stable-release-catalog.json").to_vec()),
        (MATRIX, include_bytes!("../../assets/ak820/beta7-firmware-matrix.json").to_vec()),
        (CAPS, include_bytes!("../../assets/ak820/beta7-capability-catalog.json").to_vec()),
        (BUNDLE, include_bytes!("../../assets/ak820/beta7-firmware-bundle.zip").to_vec()),
    ])
}

#[test]
fn first_stable_release_and_beta7_share_a_reset_only_update_source() {
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let obs = ReleaseObservation::default();
    let current = Source::current();
    let old = Source::stable_update_source();
    history.remember_image(&old).unwrap();
    let mut site = Site::new();
    let stable = stable_files();
    site.add(STABLE_TAG, stable.clone());
    let releases = super::github::releases(&site).unwrap();
    let row = &releases[&version(STABLE_TAG).unwrap()];
    assert_eq!(row.pin().unwrap(), stable_pin());
    assert!(row.metadata(&site, &history).unwrap().image.same_build(&old));
    assert_eq!(discover(&current, &obs, &site, &history).unwrap_err(), Issue::Current);
    assert!(history.check_code(&old.code).is_ok());
    let upgrade = discover(&old, &obs, &site, &history).unwrap();
    assert_eq!(upgrade.target(), BASE_TAG);
    assert!(upgrade.target_editable());
    assert_eq!(upgrade.effect, SettingsEffect::Reset);
    assert!(upgrade.inputs(&site).is_ok());
    let next = "v0.8.0";
    site.add(next, future_files(next, Value::Null, true));
    let offer = discover(&current, &obs, &site, &history).unwrap();
    assert_eq!(offer.target(), next);
    assert_eq!(offer.effect, SettingsEffect::Preserve);

    // A changed stable catalog or replacement machine asset cannot inherit
    // the alias, even with no local history from the beta release.
    for field in [CATALOG, MATRIX, CAPS, BUNDLE] {
        let temp = tempfile::tempdir().unwrap();
        let other_history = History(temp.path().into());
        let mut changed_site = Site::new();
        let mut files = stable.clone();
        let value = files.get_mut(field).unwrap();
        value.push(b' ');
        changed_site.add(STABLE_TAG, files);
        let changed = super::github::releases(&changed_site).unwrap();
        let row = &changed[&version(STABLE_TAG).unwrap()];
        assert!(row.metadata(&changed_site, &other_history).is_err());
    }
}

#[test]
fn a_tag_specific_conflict_survives_relabeling_and_removal_of_the_original_tag() {
    let rc = "v0.7.1-rc.1";
    let stable = "v0.7.1";
    let next = "v0.8.0";
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let obs = ReleaseObservation::default();
    let mut site = Site::new();
    let files = future_files(rc, Value::Null, true);
    site.add(rc, files.clone());
    site.add(stable, relabel(files, stable));
    let image = super::github::resolve(&site, &history, &sha256(rc.as_bytes())).unwrap();
    assert_eq!(image.tag, stable);
    site.add(
        next,
        future_files(next, json!({"blocked_sources":[rc]}), false),
    );
    assert_eq!(
        discover(&image, &obs, &site, &history).unwrap_err(),
        Issue::Conflict
    );
    site.edit_index(|rows| rows.retain(|row| row["tag_name"] != rc));
    let reopened = History(tmp.path().into());
    assert_eq!(
        discover(&image, &obs, &site, &reopened).unwrap_err(),
        Issue::Conflict
    );
}

#[test]
fn remembered_code_cannot_be_reissued_with_changed_policy_even_after_withdrawal() {
    let rc = "v0.7.1-rc.1";
    let stable = "v0.7.1";
    let tmp = tempfile::tempdir().unwrap();
    let history = History(tmp.path().into());
    let obs = ReleaseObservation::default();
    let mut site = Site::new();
    site.add(rc, future_files(rc, Value::Null, true));
    let offer = discover(&Source::current(), &obs, &site, &history).unwrap();
    let mut replacement = Site::new();
    let changed = future_files(rc, json!({"settings_backward_compatible":false}), true);
    replacement.add(stable, relabel(changed, stable));
    assert_eq!(
        discover(&Source::current(), &obs, &replacement, &history).unwrap_err(),
        Issue::Ambiguous
    );
    assert_eq!(
        history.check_code(&offer.release.image.code),
        Err(Issue::Ambiguous)
    );
}

#[test]
fn a_conditional_or_duplicated_transfer_cannot_authorize_an_exact_copy() {
    let v = "v0.7.0-beta.8";
    for duplicate in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let history = History(tmp.path().into());
        let mut files = future_files(v, Value::Null, true);
        let mut matrix = parse_json(&files[MATRIX]).unwrap();
        let records = matrix["settings_transitions"].as_array_mut().unwrap();
        if duplicate {
            records.push(records[0].clone());
        }
        records[0]["requires_converter"] = json!("new-format");
        let bytes = serde_json::to_vec(&matrix).unwrap();
        let mut catalog = parse_json(&files[CATALOG]).unwrap();
        catalog["assets"][MATRIX] = json!({"size":bytes.len(),"sha256":sha256(&bytes)});
        files.insert(CATALOG, serde_json::to_vec(&catalog).unwrap());
        files.insert(MATRIX, bytes);
        let mut site = Site::new();
        site.add(v, files);
        let offer = discover(
            &Source::current(),
            &ReleaseObservation::default(),
            &site,
            &history,
        );
        if duplicate {
            assert_eq!(offer.unwrap_err(), Issue::Invalid);
        } else {
            assert_eq!(offer.unwrap().effect, SettingsEffect::UnsupportedTransfer);
        }
    }
}
