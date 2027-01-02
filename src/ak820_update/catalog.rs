// SPDX-License-Identifier: GPL-3.0-or-later
//! Release identity and settings compatibility are independent decisions.
//! Input is either a pinned public release or a verified GitHub release asset.
use super::{Issue, SettingsEffect};
use crate::ak820_current as current;
use crate::ak820_settings_backup::{parse_json, sha256};
use crate::ak820_storage::{self as storage, SettingsRecord};
use semver::Version;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub(super) const UPDATE_PROTOCOL: &str = "ak820-wired-1";
pub(super) const BASE_TAG: &str = current::RELEASE;
// The first stable release republishes the exact beta.7 Main image with
// corrected public documentation. Admit only the independently pinned catalog
// as its alias, not arbitrary catalogs claiming the same packed CODE.
pub(super) const STABLE_TAG: &str = "v0.6.0";
pub(super) const STABLE_CATALOG: &str =
    "0f4fc4bb84f9e4964063a8280d398ac70d14cd6a312f149e8e26b05270f11db8";
const STABLE_CATALOG_BYTES: &[u8] =
    include_bytes!("../../assets/ak820/stable-release-catalog.json");
const STABLE_CODE: &str = "4e023a36d3497eef22a4be20c8324516212b5cd4ca625c29adad6341fe9e31dc";
const STABLE_IHX: &str = "f3e8c497a798fae2c953a73a880b589edf70401cd07cb5a23fcffa872cd32786";
const BETA6_CODE: &str = "2753259a729a92f0a47745a93c7b89cd356af16fb5ee0795889411f9a4a64c00";
const BETA6_IHX: &str = "6b21159c2c3fc88475eea40bc872bb8d1a8be7d94a9d5a1d6d3aef48eb7fc64a";
const BETA6_CATALOG: &str = "0e37842b92d6b09868824395505d824d652899e622e0acda6d604ae2477e9eef";
const BETA0701_TAG: &str = "v0.7.0-beta.1";
const BETA0701_CODE: &str = "653a3e11c7df702fe675c20e0b6f3240b8e215ceb5851f3fd543b6d719164f26";
const BETA0701_IHX: &str = "812c84353b2756f1739bf905368555fb204f5fa1821d396c11d1138e93cef82b";
const BETA0701_CATALOG: &str = "02eee4b30873dd2c1c76fcc095be21ba28d21c7b5a566a30cad77bbe3e7ce183";
const BETA0701_CATALOG_BYTES: &[u8] =
    include_bytes!("../../assets/ak820/beta0701-release-catalog.json");
const PREVIOUS: &str = "v0.6.0-beta.5";
pub(super) const BASE_CATALOG: &str =
    "02eee4b30873dd2c1c76fcc095be21ba28d21c7b5a566a30cad77bbe3e7ce183";
pub(super) const BASE_BUNDLE: &str =
    "da9150a6de84cd186689c645581443bfcea316eb1cbfc28e58328c0e3a250bcf";
const PREVIOUS_CATALOG: &str = "9a033d944db3282120df5b68c0c0c2a3c3a370d103e9482b95c66d673a43882d";
// Packed CODE and matching IHX of the ten published starting images.
// No profile names, old catalog parser or old editor enter the live path.
// The contract test checks this list against the archived release catalog.
const PREVIOUS_IMAGES: &[(&str, &str)] = &[
    (
        "cd11665942abb5dc01b3bdce0c73b1520c6e106a9cb8d754b891b12171e4f784",
        "3e5b53ff49e11e3bfd204289569cd9e77e55ae9e6bb05ed962dc843e9f3877b3",
    ),
    (
        "fca2b98b4b97f2ee2933801c97443f18512bb9f05eb7253c46c975f599368e65",
        "9b4c535c9e32e4fc70667e00da4f80056ab064b91cd55113635a1ea9e54e2069",
    ),
    (
        "0d4129766e093a2b4dfdc5250dff061298802b121de279360640bf5013962db6",
        "ed78426a8c0841c2ec26ba9a72dc676cb61b7a579fda066215118e850972d360",
    ),
    (
        "e4980f03c175624ea9cee327e6764f485dab7f86e2d0a5e3cc95e26fea6ad2b5",
        "8eea737bb62a956c293150125cc144cb637c1abe329f8915d1bf2ddf3a7cd65b",
    ),
    (
        "abd76ef2c00a94d95394faf46d2185a1de0262ccb23d35be2bf8186b22abc7f0",
        "644cf1e4bab800bad1d3119f9e37fd173b4518436700c4a038ecd27bf01407a1",
    ),
    (
        "c33269113e4dc92a765c4c46d426d7823c7acb308f6ed7a63d8f121cadc9f8a9",
        "97c4771741f22c894d3f8caa637249d2a356895e957222f4bfdfa59f530904f9",
    ),
    (
        "2e087ecf339e9953150ff0baf4b1189ba273fb6a1e8cbe966045075f9b0c564f",
        "bf44a5d1a3f74bb0ee14cd24dcbb20883340609fb8262eef048503b54a985a34",
    ),
    (
        "ce0db213906cad7d800d4e3580a51cc44ceab0d6423c340042366efe488d6f3d",
        "636bb6dc26e003c1110a6030130262cf5e3bd10cda42c7f8285cde4eee9ab760",
    ),
    (
        "e6a8bc1b28c89569f9c2c37e50d10a679ec91df275aba67fb66c1d322d2660d3",
        "78deedc044311631082ecccc9cc15622adbf7a200b219ca622515517b6987ca1",
    ),
    (
        "607ae7e7323f97d51f491a7967b94d8366e759279faa207f5379aaa5c3ae098d",
        "9dd18d0746c6e11a13efe8369cfb80d3683fc79f7524c3dae6de11cc1bf6a358",
    ),
];
pub(super) const MATRIX: &str = "firmware-matrix.json";
pub(super) const CAPS: &str = "capability-catalog.json";
pub(super) const CATALOG: &str = "release-catalog.json";
pub(super) const BUNDLE: &str = "firmware-bundle.zip";
pub(super) const SCHEMA: u32 = crate::ak820_storage::SCHEMA;

pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub(super) fn version(tag: &str) -> Option<Version> {
    if tag.len() > 64 {
        return None;
    }
    let v = Version::parse(tag.strip_prefix('v')?).ok()?;
    if !v.build.is_empty() || tag != format!("v{v}") {
        return None;
    }
    // beta, rc and other public prereleases share SemVer precedence. The
    // release status and per-image approvals are still checked separately.
    Some(v)
}

/// A source grants only update access. It never grants editor, saved-write,
/// restore, or Vial permissions to an old profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) tag: String,
    pub(crate) code: String,
    pub(crate) ihx: String,
    pub(crate) catalog: String,
    // Catalog identity excluding the publication label only. Asset pins,
    // installation policy, linked identity and transfer rules still count.
    pub(super) build: String,
    // A compatible record layout can permit transfer under a directed
    // release pair. It does not identify this app's editor or defaults.
    pub(crate) settings_compatible: bool,
    // All 28 QS values are bound to this release by the capability catalog.
    // Older reset-only sources do not have a v4 record.
    defaults: Option<SettingsRecord>,
}

#[cfg(test)]
pub(super) fn first_previous() -> Source {
    Source::pinned(PREVIOUS_IMAGES[0].0).expect("pinned update source")
}

fn build_id(bytes: &[u8]) -> Result<String, Issue> {
    // Preserve the original beta.7 canonical build ID and the existing local
    // history records. The stable catalog is byte-pinned, with only tag/status
    // and documentation asset records changed. No other change is normalized.
    let bytes = if sha256(bytes) == STABLE_CATALOG {
        include_bytes!("../../assets/ak820/beta7-release-catalog.json").as_slice()
    } else {
        bytes
    };
    let mut value = parse_json(bytes).map_err(|_| Issue::Invalid)?;
    let fields = value.as_object_mut().ok_or(Issue::Invalid)?;
    fields.remove("tag");
    fields.remove("status");
    Ok(sha256(
        &serde_json::to_vec(fields).map_err(|_| Issue::Invalid)?,
    ))
}

impl Source {
    pub(super) fn defaults(&self) -> Result<&SettingsRecord, String> {
        self.defaults
            .as_ref()
            .ok_or_else(|| "Missing verified settings defaults".into())
    }

    pub(crate) fn supports_editor(&self) -> bool {
        self == &Self::current()
    }

    pub(super) fn same_build(&self, other: &Self) -> bool {
        self.code == other.code && self.ihx == other.ihx && self.build == other.build
    }

    pub(crate) fn schema(&self) -> u32 {
        if Self::is_previous(&self.code) {
            crate::ak820_typed_storage::SCHEMA
        } else {
            SCHEMA
        }
    }

    // Only the two older releases have the shorter CODE region. Stable
    // 0.6.0 still needs the v4 boundary when it becomes update-only.
    pub(crate) fn is_previous(code: &str) -> bool {
        code == BETA6_CODE || PREVIOUS_IMAGES.iter().any(|(packed, _)| *packed == code)
    }

    /// Only for labeling a verified reset report. Keep this table internal.
    pub(super) fn beta5_index(&self) -> Option<usize> {
        PREVIOUS_IMAGES.iter().position(|(code, ihx)| self.code == *code && self.ihx == *ihx)
    }

    pub(super) fn stable_update_source() -> Self {
        static ID: OnceLock<String> = OnceLock::new();
        Self {
            tag: STABLE_TAG.into(),
            code: STABLE_CODE.into(),
            ihx: STABLE_IHX.into(),
            catalog: STABLE_CATALOG.into(),
            build: ID.get_or_init(|| {
                assert_eq!(sha256(STABLE_CATALOG_BYTES), STABLE_CATALOG);
                build_id(STABLE_CATALOG_BYTES).expect("pinned stable catalog")
            }).clone(),
            settings_compatible: false,
            defaults: None,
        }
    }

    pub(super) fn beta0701_update_source() -> Self {
        static ID: OnceLock<String> = OnceLock::new();
        Self {
            tag: BETA0701_TAG.into(),
            code: BETA0701_CODE.into(),
            ihx: BETA0701_IHX.into(),
            catalog: BETA0701_CATALOG.into(),
            build: ID.get_or_init(|| {
                assert_eq!(sha256(BETA0701_CATALOG_BYTES), BETA0701_CATALOG);
                build_id(BETA0701_CATALOG_BYTES).expect("pinned beta.1 catalog")
            }).clone(),
            settings_compatible: false,
            defaults: None,
        }
    }

    pub(crate) fn pinned(code: &str) -> Option<Self> {
        if Some(code) == current::PACKED_CODE_SHA256 {
            return Some(Self::current());
        }
        if code == BETA0701_CODE {
            return Some(Self::beta0701_update_source());
        }
        if code == STABLE_CODE {
            return Some(Self::stable_update_source());
        }
        if code == BETA6_CODE {
            return Some(Self {
                tag: "v0.6.0-beta.6".into(),
                code: code.into(),
                ihx: BETA6_IHX.into(),
                catalog: BETA6_CATALOG.into(),
                build: BETA6_CATALOG.into(),
                settings_compatible: false,
                defaults: None,
            });
        }
        let (_, ihx) = PREVIOUS_IMAGES.iter().find(|(packed, _)| *packed == code)?;
        Some(Self {
            tag: PREVIOUS.into(),
            code: code.into(),
            ihx: (*ihx).into(),
            catalog: PREVIOUS_CATALOG.into(),
            build: PREVIOUS_CATALOG.into(),
            settings_compatible: false,
            defaults: None,
        })
    }

    pub(crate) fn current() -> Self {
        static ID: OnceLock<String> = OnceLock::new();
        Self {
            tag: BASE_TAG.into(),
            code: current::PACKED_CODE_SHA256.expect("packed release").into(),
            ihx: current::IHX_SHA256.into(),
            catalog: BASE_CATALOG.into(),
            build: ID
                .get_or_init(|| {
                    build_id(current::CATALOG).expect("pinned release catalog")
                })
                .clone(),
            settings_compatible: true,
            defaults: Some(
                current::decode_settings(&[0; storage::QS_BYTES]).expect("pinned settings"),
            ),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(super) struct File {
    pub size: u64,
    pub sha256: String,
}
impl File {
    fn measured(bytes: &[u8]) -> Self {
        Self {
            size: bytes.len() as u64,
            sha256: sha256(bytes),
        }
    }
    pub fn check(&self, bytes: &[u8]) -> Result<(), Issue> {
        if self.size == 0 || bytes.len() as u64 != self.size || sha256(bytes) != self.sha256 {
            return Err(Issue::Invalid);
        }
        Ok(())
    }
}

/// The catalog covers the uncompressed members, but not the bundle itself.
/// Pin size and digest for all four release assets, always in the same order.
pub(super) fn release_pin(catalog: File, matrix: File, caps: File, bundle: File) -> String {
    let mut bytes = b"ak820-release-assets-1".to_vec();
    for file in [catalog, matrix, caps, bundle] {
        bytes.extend_from_slice(&file.size.to_be_bytes());
        bytes.extend_from_slice(file.sha256.as_bytes());
    }
    sha256(&bytes)
}

pub(super) fn base_pin() -> &'static str {
    static PIN: OnceLock<String> = OnceLock::new();
    PIN.get_or_init(|| {
        release_pin(
            File::measured(current::CATALOG),
            File::measured(current::MATRIX),
            File::measured(current::CAPABILITIES),
            File::measured(current::BUNDLE),
        )
    })
}

pub(super) fn stable_pin() -> &'static str {
    static PIN: OnceLock<String> = OnceLock::new();
    PIN.get_or_init(|| {
        assert_eq!(sha256(STABLE_CATALOG_BYTES), STABLE_CATALOG);
        release_pin(
            File::measured(STABLE_CATALOG_BYTES),
            File::measured(include_bytes!("../../assets/ak820/beta7-firmware-matrix.json")),
            File::measured(include_bytes!("../../assets/ak820/beta7-capability-catalog.json")),
            File::measured(include_bytes!("../../assets/ak820/beta7-firmware-bundle.zip")),
        )
    })
}

#[derive(Clone, Debug, Deserialize)]
struct Image {
    profile: String,
    ihx_sha256: String,
    code_sha256: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Policy {
    // Optional additive restrictions. The release-wide and per-image
    // approval bits are mandatory even in the absence of this extension.
    blocked_sources: Vec<String>,
    minimum_configurator: Option<String>,
    settings_backward_compatible: Option<bool>,
    update_protocol: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Catalog {
    format: String,
    tag: String,
    status: String,
    release_approved: bool,
    flashing_authorized: bool,
    #[serde(default)]
    revoked: bool,
    #[serde(default)]
    withdrawn: bool,
    #[serde(default)]
    update_policy: Policy,
    default_profile: String,
    installable_profiles: Vec<String>,
    catalog_profiles: Vec<String>,
    flashing_authorized_images: Vec<Image>,
    assets: BTreeMap<String, File>,
}

/// Final authorization records may explicitly disallow an otherwise
/// well-formed release. The intermediate compiler configuration is not one.
pub(super) fn denied(value: &Value) -> bool {
    value["revoked"] == true
        || value["withdrawn"] == true
        || value["release_approved"] == false
        || value["flashing_authorized"] == false
        || value["installable"] == false
        || matches!(
            value["status"].as_str(),
            Some("withdrawn" | "revoked" | "blocked")
        )
}

fn decode(bytes: &[u8], tag: &str) -> Result<Catalog, Issue> {
    let value = parse_json(bytes).map_err(|_| Issue::Invalid)?;
    if value["tag"] != tag || version(tag).is_none() {
        return Err(Issue::Invalid);
    }
    if denied(&value)
        || value["flashing_authorized_images"]
            .as_array()
            .is_some_and(|images| {
                images
                    .iter()
                    .any(|row| row["profile"] == "main" && denied(row))
            })
    {
        return Err(Issue::Withdrawn);
    }
    if !matches!(
        value["format"].as_str(),
        Some("ak820-beta-release-catalog-1" | "ak820-release-catalog-1")
    ) {
        return Err(Issue::NewApp);
    }
    let c: Catalog = serde_json::from_value(value).map_err(|_| Issue::Invalid)?;
    if c.update_policy
        .update_protocol
        .as_deref()
        .is_some_and(|abi| abi != UPDATE_PROTOCOL)
    {
        return Err(Issue::NewApp);
    }
    if c.revoked || c.withdrawn || !c.release_approved || !c.flashing_authorized {
        return Err(Issue::Withdrawn);
    }
    if c.tag != tag
        || c.format.is_empty()
        || !matches!(
            c.status.as_str(),
            "alpha" | "beta" | "rc" | "prerelease" | "stable" | "release"
        )
        || c.default_profile != "main"
        || c.assets.len() > 2048
        || c.flashing_authorized_images.len() > 64
    {
        return Err(Issue::Invalid);
    }
    if !c.installable_profiles.iter().any(|p| p == "main")
        || !c.catalog_profiles.iter().any(|p| p == "main")
    {
        return Err(Issue::Conflict);
    }
    for (i, row) in c.flashing_authorized_images.iter().enumerate() {
        if !digest(&row.ihx_sha256)
            || !digest(&row.code_sha256)
            || c.flashing_authorized_images[..i].iter().any(|prev| {
                prev.profile == row.profile
                    || prev.code_sha256 == row.code_sha256
                    || prev.ihx_sha256 == row.ihx_sha256
            })
        {
            return Err(Issue::Invalid);
        }
    }
    Ok(c)
}

#[derive(Debug, Clone)]
pub(super) struct Published {
    pub image: Source,
    pub files: BTreeMap<String, File>,
    pub map: String,
    pub definition: String,
    transfers: BTreeMap<String, bool>,
    policy: Policy,
    current_image_only: bool,
    needs_new_app: bool,
}

fn main_row<'a>(value: &'a Value, key: &str) -> Result<&'a Value, Issue> {
    let mut matched = value[key]
        .as_array()
        .ok_or(Issue::Invalid)?
        .iter()
        .filter(|item| item["profile"] == "main");
    let row = matched.next().ok_or(Issue::Conflict)?;
    if matched.next().is_some() {
        return Err(Issue::Invalid);
    }
    Ok(row)
}

pub(super) fn required<'a>(
    files: &'a BTreeMap<String, File>,
    name: &str,
) -> Result<&'a File, Issue> {
    files
        .get(name)
        .filter(|entry| digest(&entry.sha256) && entry.size > 0)
        .ok_or(Issue::Invalid)
}

fn reference_capabilities() -> &'static Value {
    static REFERENCE: OnceLock<Value> = OnceLock::new();
    REFERENCE.get_or_init(|| {
        let catalog = parse_json(current::CAPABILITIES).expect("pinned capability catalog");
        main_row(&catalog, "images")
            .expect("main capability row")
            .clone()
    })
}

// The reset path still writes structured defaults. It must know the storage
// geometry even if a newer editor is needed for additional runtime features.
fn supports_defaults(cap: &Value) -> bool {
    let reference = reference_capabilities();
    let storage = &cap["module_storage"];
    let known = &reference["module_storage"];
    ["format", "address_space", "schema"]
        .iter()
        .all(|&key| storage[key] == known[key])
        && [
            "layers",
            "encoders",
            "macro_bytes",
            "macros",
            "combos",
            "tap_dance",
            "key_overrides",
        ]
        .iter()
        .all(|&key| cap["fixed_limits"][key] == reference["fixed_limits"][key])
        && [
            "tap_dance",
            "key_overrides",
            "alt_repeat_keys",
            "qmk_settings",
            "ak820_settings",
        ]
        .iter()
        .all(|&module| {
            let item = &storage["modules"][module];
            let keys = &known["modules"][module];
            [
                "codec",
                "entry_bytes",
                "entry_offsets",
                "stored_entries",
                "record_offset",
                "record_version",
                "stored_record_bytes",
                "selector_offset",
                "selector_encoding",
            ]
            .iter()
            .all(|&key| item[key] == keys[key])
        })
}

// Match by wire namespace and selector. Reordering the field list or
// translating a label changes neither the storage format nor the defaults.
// Keep all other properties, including unknown restrictions, significant.
fn declared_defaults(modules: &mut Value, leader_ms: u16) -> Result<SettingsRecord, Issue> {
    let known = &reference_capabilities()["module_storage"]["modules"];
    let mut record =
        current::decode_settings(&[0; storage::QS_BYTES]).map_err(|_| Issue::Invalid)?;
    for (module, selector, prefix) in [
        ("qmk_settings", "qsid", 0xfe),
        ("ak820_settings", "selector", 0xfd),
        ("ak820_header", "selector", 0xfd),
    ] {
        let expected = known[module]["fields"].as_array().expect("pinned fields");
        let fields = modules
            .get_mut(module)
            .and_then(|m| m.get_mut("fields"))
            .and_then(Value::as_array_mut)
            .filter(|f| f.len() == expected.len())
            .ok_or(Issue::NewApp)?;
        // The pinned IDs are unique. Equal lengths plus complete coverage
        // reject both duplicate and missing selectors.
        for template in expected {
            let field = fields
                .iter_mut()
                .find(|f| f[selector] == template[selector])
                .ok_or(Issue::NewApp)?;
            let key = template[selector]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .and_then(|id| storage::setting_key(prefix, id))
                .ok_or(Issue::Invalid)?;
            // Header defaults come from the fixed v4 header packer.
            if !storage::HEADER_IDS.contains(&key) {
                let value = field["default"]
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or(Issue::Invalid)?;
                record.set(key, value).map_err(|_| Issue::Invalid)?;
                field["default"] = template["default"].clone();
            }
            let properties = field.as_object_mut().ok_or(Issue::Invalid)?;
            for text in ["name", "label", "description", "help"] {
                if properties.remove(text).is_some_and(|v| !v.is_string()) {
                    return Err(Issue::Invalid);
                }
            }
            field["name"] = template["name"].clone();
            if field != template {
                return Err(Issue::NewApp);
            }
        }
        // Compare the remaining transfer rules independently of field order.
        fields.clone_from(expected);
    }
    if record.get(storage::LEADER_TIMEOUT) != Ok(leader_ms) {
        return Err(Issue::Invalid);
    }
    Ok(record)
}

fn same_settings_contract(row: &Value, cap: &Value, modules: &Value) -> bool {
    static CONTRACT: OnceLock<Value> = OnceLock::new();
    let known = CONTRACT.get_or_init(|| {
        parse_json(current::DEFINITION)
            .expect("pinned editor contract")
    });
    let mut settings = row["settings_identity"].clone();
    settings["code_sha256"] = known["settings_identity"]["code_sha256"].clone();
    settings["ihx_sha256"] = known["settings_identity"]["ihx_sha256"].clone();
    // Independently checked against both catalogs and the linked marker.
    settings["leader_default"]["milliseconds"] =
        known["settings_identity"]["leader_default"]["milliseconds"].clone();
    let reference = reference_capabilities();
    settings == known["settings_identity"]
        && modules == &reference["module_storage"]["modules"]
        && cap["module_storage"]["limits"] == reference["module_storage"]["limits"]
        && cap["features"] == reference["features"]
        && [
            "available",
            "version",
            "capabilities",
            "encoding",
            "mapping",
            "count",
            "maximum_brightness",
            "upload_chunk",
            "read_chunk",
        ]
        .iter()
        .all(|&key| cap["direct"][key] == reference["direct"][key])
        && cap["fixed_limits"] == known["fixed_limits"]
        && row["capabilities"] == known["capabilities"]
        && row["optional_features"] == known["optional_features"]
        && cap["runtime_qmk_settings"] == known["capabilities"]["runtime_qmk_settings_ids"]
        && cap["runtime_ak820_settings"] == known["capabilities"]["runtime_ak820_settings_ids"]
}

impl Published {
    pub(super) fn verified(
        tag: &str,
        bytes: &[u8],
        matrix: &[u8],
        caps: &[u8],
    ) -> Result<Self, Issue> {
        let c = decode(bytes, tag)?;
        if (tag == BASE_TAG && sha256(bytes) != BASE_CATALOG)
            || (tag == STABLE_TAG && sha256(bytes) != STABLE_CATALOG)
        {
            return Err(Issue::Changed);
        }
        required(&c.assets, MATRIX)?.check(matrix)?;
        required(&c.assets, CAPS)?.check(caps)?;
        let candidate = c
            .flashing_authorized_images
            .iter()
            .find(|p| p.profile == "main")
            .ok_or(Issue::Conflict)?;
        let matrix = parse_json(matrix).map_err(|_| Issue::Invalid)?;
        let caps = parse_json(caps).map_err(|_| Issue::Invalid)?;
        if matrix["format"] != "ak820-firmware-matrix-1"
            || caps["format"] != "ak820-development-capability-catalog-1"
        {
            return Err(Issue::NewApp);
        }
        let row = main_row(&matrix, "profiles")?;
        let cap = main_row(&caps, "images")?;
        if [row, cap, &caps, &matrix].into_iter().any(denied) {
            return Err(Issue::Withdrawn);
        }
        if cap["model"] != "ajazz/ak820"
            || cap["project_verified"] != true
            || [row, cap, &caps]
                .iter()
                .any(|r| r["release_approved"] != true)
            || row["installable"] != true
            || cap["flashing_authorized"] != true
            || caps["flashing_authorized"] != true
        {
            return Err(Issue::Conflict);
        }
        let id = &row["identity"];
        let settings = &row["settings_identity"];
        if id["profile"] != "main"
            || id["ihx_sha256"] != candidate.ihx_sha256
            || cap["build_identity"] != *id
            || settings["profile"] != "main"
            || settings["code_sha256"] != candidate.code_sha256
            || settings["ihx_sha256"] != candidate.ihx_sha256
            || required(&c.assets, "profiles/main/firmware/application.ihx")?.sha256
                != candidate.ihx_sha256
            || required(&c.assets, "profiles/main/firmware/application.map")?.sha256
                != id["map_sha256"]
            || !settings["definition_sha256"].as_str().is_some_and(digest)
        {
            return Err(Issue::Invalid);
        }
        if !supports_defaults(cap)
            || id["nvm_schema"] != SCHEMA
            || settings["nvm_schema"] != SCHEMA
            || cap["settings_schema"] != SCHEMA
            || settings["settings_record_version"] != 4
            || settings["combos_version"] != 2
            || settings["leader_default"]["format"] != "ak820-leader-default-1"
        {
            return Err(Issue::NewApp);
        }
        let leader_ms = settings["leader_default"]["milliseconds"]
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .ok_or(Issue::Invalid)?;
        let mut modules = cap["module_storage"]["modules"].clone();
        let defaults = declared_defaults(&mut modules, leader_ms)?;
        let mut transfers = BTreeMap::new();
        if let Some(rows) = matrix.get("settings_transitions") {
            for pair in rows.as_array().ok_or(Issue::Invalid)? {
                let from = pair["source"]
                    .as_str()
                    .filter(|s| digest(s))
                    .ok_or(Issue::Invalid)?;
                let to = pair["target"]
                    .as_str()
                    .filter(|s| digest(s))
                    .ok_or(Issue::Invalid)?;
                // A v1 pair has no conditions. A qualified pair can require a
                // converter or a partial migration, never a blind byte copy.
                let unconditional = pair.as_object().is_some_and(|p| p.len() == 2);
                if to == candidate.ihx_sha256
                    && transfers.insert(from.to_owned(), unconditional).is_some()
                {
                    return Err(Issue::Invalid);
                }
            }
        }
        let migration = &cap["module_storage"]["migration"];
        let mut current_image_only = migration["scope"] == "exact-current-image-only";
        if let Some(schemas) = migration.get("accepted_source_schemas") {
            let schemas = schemas.as_array().ok_or(Issue::Invalid)?;
            if schemas.iter().any(|v| !v.is_u64()) {
                return Err(Issue::Invalid);
            }
            current_image_only |= !schemas.iter().any(|v| v == SCHEMA);
        }
        let needs_new_app = if let Some(min) = &c.update_policy.minimum_configurator {
            if min.len() > 64 {
                return Err(Issue::Invalid);
            }
            let required =
                Version::parse(min.strip_prefix('v').unwrap_or(min)).map_err(|_| Issue::Invalid)?;
            required > Version::parse(env!("CARGO_PKG_VERSION")).expect("app version")
        } else {
            false
        };
        let image = Source {
            tag: tag.to_owned(),
            code: candidate.code_sha256.clone(),
            ihx: candidate.ihx_sha256.clone(),
            catalog: sha256(bytes),
            build: build_id(bytes)?,
            settings_compatible: !needs_new_app && same_settings_contract(row, cap, &modules),
            defaults: Some(defaults),
        };
        if tag == BASE_TAG && image != Source::current() {
            return Err(Issue::Invalid);
        }
        if tag == STABLE_TAG
            && (!image.same_build(&Source::stable_update_source())
                || (current::PACKED_CODE_SHA256 == Some(STABLE_CODE) && !image.settings_compatible))
        {
            return Err(Issue::Invalid);
        }
        Ok(Self {
            image,
            files: c.assets,
            transfers,
            policy: c.update_policy,
            current_image_only,
            needs_new_app,
            map: id["map_sha256"].as_str().ok_or(Issue::Invalid)?.into(),
            definition: settings["definition_sha256"]
                .as_str()
                .ok_or(Issue::Invalid)?
                .into(),
        })
    }

    pub(super) fn blocked_tags(&self) -> impl Iterator<Item = &str> {
        self.policy
            .blocked_sources
            .iter()
            .map(String::as_str)
            .filter(|s| version(s).is_some())
    }

    pub(super) fn protocol_declared(&self) -> bool {
        self.policy.update_protocol.as_deref() == Some(UPDATE_PROTOCOL)
    }

    pub(super) fn bundled() -> Result<Self, Issue> {
        Self::verified(
            BASE_TAG,
            current::CATALOG,
            current::MATRIX,
            current::CAPABILITIES,
        )
    }

    /// The direction is reconstructed from the measured source and the *target*
    /// release. A path through intermediate versions is never a direct grant.
    pub(super) fn effect(&self, source: &Source) -> Result<SettingsEffect, Issue> {
        let v = version(&self.image.tag).ok_or(Issue::Invalid)?;
        if v <= version(&source.tag).ok_or(Issue::Invalid)? {
            return Err(Issue::Current);
        }
        if self.image.code == source.code {
            return Err(if self.image.same_build(source) {
                Issue::Current
            } else {
                Issue::Ambiguous
            });
        }
        if let Some(known) = Source::pinned(&self.image.code) {
            if !known.same_build(&self.image) {
                return Err(Issue::Changed);
            }
        }
        for blocked in &self.policy.blocked_sources {
            if !digest(blocked) && version(blocked).is_none() {
                return Err(Issue::Invalid);
            }
            if blocked == &source.code || blocked == &source.ihx || blocked == &source.tag {
                return Err(Issue::Conflict);
            }
        }
        if self.needs_new_app {
            return Err(Issue::NewApp);
        }
        if source.schema() != SCHEMA
            || self.current_image_only
            || self.policy.settings_backward_compatible == Some(false)
            // Only the pinned beta.1 → beta.2 pair has this explicit reset rule.
            // Newer catalogs must retain their own compatibility warnings.
            || (self.image.tag == "v0.7.0-beta.2"
                && self.image == Source::current()
                && source == &Source::beta0701_update_source())
        {
            return Ok(SettingsEffect::Reset);
        }
        if let Some(&unconditional) = self.transfers.get(&source.ihx) {
            if unconditional && source.settings_compatible && self.image.settings_compatible {
                return Ok(SettingsEffect::Preserve);
            }
            return Ok(SettingsEffect::UnsupportedTransfer);
        }
        Ok(SettingsEffect::Unknown)
    }
}

pub(super) fn validate_permissions(bytes: &[u8], tag: &str) -> Result<(), Issue> {
    decode(bytes, tag).map(|_| ())
}

/// A lookup hint only. The caller must fully verify any matching release.
/// A newer policy or wire protocol must not hide a second claim on an
/// existing CODE and let us assume that the old release is installed.
pub(super) fn claims(bytes: &[u8], tag: &str, codes: &[&str]) -> bool {
    let Ok(value) = parse_json(bytes) else {
        return false;
    };
    value["tag"] == tag
        && value["release_approved"] == true
        && value["flashing_authorized"] == true
        && value["flashing_authorized_images"]
            .as_array()
            .is_some_and(|images| {
                images.iter().any(|row| {
                    row["profile"] == "main"
                        && row["code_sha256"]
                            .as_str()
                            .is_some_and(|hash| codes.contains(&hash))
                })
            })
}
