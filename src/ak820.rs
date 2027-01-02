//! Exact installed image recognition for the wired AK820.
//! Legacy identities are available only in the offline test suite.

pub const VID: u16 = 0x320F;
pub const PID: u16 = 0x505B;
#[cfg(any(feature = "mcp", test))]
pub const RAW_HID_USAGE_PAGE: u16 = 0xFF60;
#[cfg(any(feature = "mcp", test))]
pub const RAW_HID_USAGE: u16 = 0x0061;
pub const REPORT_SIZE: usize = 32;
pub const VIAL_UID: u64 = 0xD315B90190FF7004;
pub const MATRIX_MASK: [u8; 16] = [
    0x3F, 0x2F, 0x3F, 0x1F, 0x1F, 0x3F, 0x1F, 0x1F, 0x1F, 0x3F, 0x3F, 0x3F, 0x07, 0x3F, 0x3C, 0x2E,
];
#[cfg(test)]
pub const CODE_SHA256: &str = "01f0f7a979d8cfa8217b3bba333758ae3509cf7f3f8e35fbffb1ed034b808e5d";
#[cfg(test)]
pub const IHX_SHA256: &str = "d505d4f420f745dbd5e98a0e3638c8f3ae6d7719c8729dad274595b71b641f18";
const MAGIC: &[u8; 8] = b"AKV1PKG\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub schema: u32,
    pub permanent: bool,
    pub code_sha256: [u8; 32],
    pub initial_nvm_sha256: [u8; 16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifestError {
    Length,
    Magic,
    Version,
    Mode,
    Reserved,
    Schema,
}

/// Parse the 64-byte manifest at ROM address EF80. The trailing NVM digest is
/// retained as provenance only: it describes installation-time NVM and changes
/// after settings edits, so recognition deliberately does not compare it live.
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, ManifestError> {
    if bytes.len() != 64 {
        return Err(ManifestError::Length);
    }
    if &bytes[..8] != MAGIC {
        return Err(ManifestError::Magic);
    }
    if bytes[8] != 1 {
        return Err(ManifestError::Version);
    }
    if bytes[9] != 0 {
        return Err(ManifestError::Mode);
    }
    if bytes[10] != 0 || bytes[11] != 0 {
        return Err(ManifestError::Reserved);
    }
    let schema = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    if !matches!(
        schema,
        0x0008_2002 | 0x0008_2003 | crate::ak820_storage::SCHEMA
    ) {
        return Err(ManifestError::Schema);
    }
    Ok(Manifest {
        schema,
        permanent: true,
        code_sha256: bytes[16..48].try_into().unwrap(),
        initial_nvm_sha256: bytes[48..64].try_into().unwrap(),
    })
}

/// Exact image recognition requires independently extracted CODE bytes to
/// match both the manifest and the current image pin.
#[cfg(test)]
pub fn recognize_image(manifest: &[u8], computed_code_hash: &[u8; 32]) -> bool {
    identify_image(manifest, computed_code_hash).is_some()
}

/// One physical assignment. Visual keyboard indices never cross the HID boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AssignmentSlot {
    Key { row: u8, col: u8 },
    Encoder { index: u8, direction: u8 },
}

/// A verified image determines every later setting and protocol permission.
/// Catalog membership is not device verification: callers must first hash the
/// complete installed CODE range and compare it with the manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ImageContract {
    CurrentMain,
    #[cfg(test)]
    Alpha3,
    #[cfg(test)]
    Beta2(crate::app::ak820_profile::ProfileId),
    #[cfg(test)]
    Beta3(crate::app::ak820_profile::ProfileId),
    #[cfg(test)]
    Beta4(crate::app::ak820_profile::ProfileId),
    #[cfg(test)]
    Beta5(crate::app::ak820_profile::ProfileId),
}

impl ImageContract {
    pub(crate) fn matrix_profile(
        self,
    ) -> Option<&'static crate::app::ak820_profile::MatrixProfile> {
        #[cfg(test)]
        use crate::app::ak820_profile as beta;
        match self {
            Self::CurrentMain => Some(crate::ak820_current::matrix()),
            #[cfg(test)]
            Self::Alpha3 => None,
            #[cfg(test)]
            Self::Beta2(p) => Some(beta::previous_matrix_profile(p)),
            #[cfg(test)]
            Self::Beta3(p) => Some(beta::matrix_profile(p)),
            #[cfg(test)]
            Self::Beta4(p) => Some(beta::beta4_1_matrix_profile(p)),
            #[cfg(test)]
            Self::Beta5(p) => Some(
                beta::beta5_firmware_matrix()
                    .profiles
                    .iter()
                    .find(|r| r.profile == p)
                    .expect("beta.5 profile"),
            ),
        }
    }
    pub(crate) fn backup_authorized(self) -> bool {
        self == Self::CurrentMain && crate::ak820_update::bundled_identity().is_ok()
    }

    pub(crate) fn valid_combo_record(self, record: &[u8]) -> bool {
        if record.len() != 14 || record[..3] != [0xfe, 0x0d, 0x04] || record[3] >= 8 {
            return false;
        }
        let word = |i: usize| u16::from_le_bytes([record[4 + i * 2], record[5 + i * 2]]);
        self.valid_combo([word(0), word(1), word(2), word(3)], word(4))
    }
    pub(crate) fn valid_combo(self, keys: [u16; 4], output: u16) -> bool {
        if self == Self::CurrentMain {
            // Vial persists intermediate rows as each of four fields is edited.
            let unique = keys.iter().enumerate().all(|(i, &key)| {
                key == 0 || (crate::ak820_storage::combo_member(key) && !keys[..i].contains(&key))
            });
            return unique && crate::ak820_storage::generated_output(output);
        }
        valid_combo(keys, output)
            || (output == 0x7c73
                && self
                    .matrix_profile()
                    .and_then(|r| r.settings_identity.as_ref())
                    .is_some_and(|i| i.combo_actions.iter().any(|a| a == "caps-word-toggle"))
                && valid_combo(keys, 4))
    }
    /// Temporary VialRGB control is independent of permission to save.
    pub(crate) fn volatile_rgb(self) -> bool {
        self == Self::CurrentMain
            && self.direct_protocol() == Some(1)
            && self.has_feature("vialrgb-direct")
            && self.rgb_modes().contains(&1)
    }
    pub(crate) fn layer_status(self) -> bool {
        crate::ak820_current::ACTIVE_LAYER_STATUS && self.volatile_rgb()
    }
    pub(crate) fn direct_protocol(self) -> Option<u8> {
        self.matrix_profile()?
            .settings_identity
            .as_ref()?
            .direct_protocol
    }
    pub(crate) fn has_feature(self, feature: &str) -> bool {
        self.matrix_profile()
            .is_some_and(|r| r.capabilities.optional_modules.get(feature) == Some(&true))
    }
    pub(crate) fn schema(self) -> u32 {
        match self {
            #[cfg(test)]
            Self::Alpha3 => 0x082002,
            Self::CurrentMain => crate::ak820_storage::SCHEMA,
            #[cfg(test)]
            _ => 0x082003,
        }
    }

    pub(crate) fn profile(self) -> Option<crate::app::ak820_profile::ProfileId> {
        match self {
            Self::CurrentMain => Some(crate::app::ak820_profile::ProfileId::Main),
            #[cfg(test)]
            Self::Alpha3 => None,
            #[cfg(test)]
            Self::Beta2(profile)
            | Self::Beta3(profile)
            | Self::Beta4(profile)
            | Self::Beta5(profile) => Some(profile),
        }
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::CurrentMain => crate::ak820_current::RELEASE.into(),
            #[cfg(test)]
            Self::Alpha3 => "v0.6.0-alpha.3 / full".into(),
            #[cfg(test)]
            Self::Beta2(profile) => format!("v0.6.0-beta.2 / {}", profile.as_str()),
            #[cfg(test)]
            Self::Beta3(profile) => format!("v0.6.0-beta.3 / {}", profile.as_str()),
            #[cfg(test)]
            Self::Beta5(profile) => format!(
                "{} / {}",
                crate::app::ak820_profile::BETA5_RELEASE,
                profile.as_str()
            ),
            #[cfg(test)]
            Self::Beta4(profile) => format!(
                "{} / beta.4.1 (byte-identical) / {}",
                crate::app::ak820_profile::BETA4_RELEASE,
                profile.as_str()
            ),
        }
    }

    pub(crate) fn rgb_modes(self) -> &'static [u8] {
        match self {
            #[cfg(test)]
            Self::Alpha3 => CAPABILITIES.rgb_modes,
            _ => {
                let row = self.matrix_profile().unwrap();
                if row.capabilities.optional_modules.get("vialrgb-direct") == Some(&true) {
                    &[0, 1, 2, 6, 13, 14, 31]
                } else {
                    &[0, 2, 6, 13, 14, 31]
                }
            }
        }
    }

    /// All editor settings, including those outside the classic Vial form.
    pub(crate) fn qsid_ids(self) -> &'static [u16] {
        match self {
            Self::CurrentMain => crate::ak820_current::SETTING_IDS,
            #[cfg(test)]
            Self::Alpha3 => &[],
            #[cfg(test)]
            _ => {
                &self
                    .matrix_profile()
                    .unwrap()
                    .capabilities
                    .runtime_qmk_settings_ids
            }
        }
    }

    /// Internal IDs are resolved in both directions. Never reinterpret a
    /// rejected, out-of-range or unknown selector in another namespace.
    pub(crate) fn setting_address(self, key: u16) -> Option<(u8, u16)> {
        if self == Self::CurrentMain {
            return crate::ak820_storage::selector(key);
        }
        self.qsid_ids().contains(&key).then_some((0xfe, key))
    }

    pub(crate) fn setting_key(self, prefix: u8, id: u16) -> Option<u16> {
        if self == Self::CurrentMain {
            return crate::ak820_storage::setting_key(prefix, id);
        }
        (prefix == 0xfe && self.qsid_ids().contains(&id)).then_some(id)
    }

    pub(crate) fn setting_get(self, key: u16) -> Option<[u8; 4]> {
        let (prefix, id) = self.setting_address(key)?;
        let [lo, hi] = id.to_le_bytes();
        Some([prefix, 10, lo, hi])
    }

    /// The 32-byte transport zero-pads the two high bytes of the four-byte
    /// Magic field. The device accepts only ten bits of that field.
    pub(crate) fn setting_set(self, key: u16, value: u16) -> Option<[u8; 6]> {
        if self == Self::CurrentMain && !crate::ak820_storage::KeyboardSettings::valid(key, value) {
            return None;
        }
        let (prefix, id) = self.setting_address(key)?;
        let [lo, hi] = id.to_le_bytes();
        let [a, b] = value.to_le_bytes();
        Some([prefix, 11, lo, hi, a, b])
    }

    pub(crate) fn setting_value(self, key: u16, reply: &[u8; REPORT_SIZE]) -> Option<u16> {
        let (_, id) = self.setting_address(key)?;
        if reply[0] != 0 {
            return None;
        }
        let byte = if self == Self::CurrentMain {
            crate::ak820_storage::wire_width(key)? == 1
        } else {
            matches!(id, 1 | 3 | 22)
        };
        let value = if byte {
            u16::from(reply[1])
        } else {
            u16::from_le_bytes([reply[1], reply[2]])
        };
        if self == Self::CurrentMain {
            // The one-byte getter leaves the low wire ID at offset 2.
            if (byte && u16::from(reply[2]) != id)
                || reply[3..].iter().any(|&b| b != 0)
                || !crate::ak820_storage::KeyboardSettings::valid(key, value)
            {
                return None;
            }
        }
        Some(value)
    }

    /// FE09 uses an exclusive cursor, sixteen little-endian IDs per page
    /// and FF padding. Exact matching also rejects stale or reordered pages.
    pub(crate) fn settings_pages(self) -> impl Iterator<Item = ([u8; 4], [u8; 32])> {
        let ids = self.matrix_profile().map_or(&[][..], |row| {
            row.capabilities.runtime_qmk_settings_ids.as_slice()
        });
        (0..=ids.len() / 16).map(move |page| {
            let start = page * 16;
            let cursor = if start == 0 { 0 } else { ids[start - 1] };
            let [lo, hi] = cursor.to_le_bytes();
            let mut expected = [0xff; 32];
            for (dst, id) in expected.chunks_exact_mut(2).zip(&ids[start..]) {
                dst.copy_from_slice(&id.to_le_bytes());
            }
            ([0xfe, 9, lo, hi], expected)
        })
    }

    pub(crate) fn saved_rgb_mode(self, saved: u8) -> Option<u8> {
        let modes: &[(u8, u16)] = match self {
            #[cfg(test)]
            Self::Alpha3 => crate::ak820_current::SAVED_RGB_MODES,
            _ => {
                if self.has_feature("vialrgb-direct") {
                    crate::ak820_current::SAVED_RGB_MODES
                } else {
                    &[(1, 2), (2, 6), (3, 13), (4, 14), (5, 31)]
                }
            }
        };
        modes
            .iter()
            .find_map(|&(id, wire)| (id == saved).then_some(wire as u8))
    }

    pub(crate) fn dynamic_counts(self) -> (u8, u8, u8, u8, u8) {
        match self {
            #[cfg(test)]
            Self::Alpha3 => (0, 8, 0, 0, 1),
            _ => {
                let counts = &self.matrix_profile().unwrap().capabilities.dynamic_entries;
                (
                    counts.tap_dance,
                    counts.combos,
                    counts.key_overrides,
                    if self == Self::CurrentMain {
                        crate::ak820_storage::ALT_REPEAT_COUNT as u8
                    } else {
                        0
                    },
                    if self == Self::CurrentMain { 3 } else { 1 },
                )
            }
        }
    }

    pub(crate) fn supports_keycode(
        self,
        code: u16,
        source: crate::app::ak820_profile::KeycodeSource,
    ) -> bool {
        match self {
            #[cfg(test)]
            Self::Alpha3 => supports_keycode(code),
            _ => crate::app::ak820_profile::supports_keycode_for_row(
                self.matrix_profile().unwrap(),
                code,
                source,
            ),
        }
    }

    pub(crate) fn assignable(
        self,
        code: u16,
        source: crate::app::ak820_profile::KeycodeSource,
    ) -> bool {
        use crate::app::ak820_profile::KeycodeSource::*;
        // Zero is a valid empty key but terminates a macro slot on the wire.
        if code == 0 && matches!(source, Macro | MacroTap | MacroDown | MacroUp) {
            return false;
        }
        !(0x7C00..=0x7C03).contains(&code) && self.supports_keycode(code, source)
    }
}

pub(crate) fn contract_for_hash(schema: u32, code_hash: &str) -> Option<ImageContract> {
    (schema == crate::ak820_storage::SCHEMA
        && Some(code_hash) == crate::ak820_current::PACKED_CODE_SHA256)
        .then_some(ImageContract::CurrentMain)
}

pub(crate) fn identify_image(
    manifest: &[u8],
    computed_code_hash: &[u8; 32],
) -> Option<ImageContract> {
    let parsed = parse_manifest(manifest).ok()?;
    if !parsed.permanent || parsed.code_sha256 != *computed_code_hash {
        return None;
    }
    contract_for_hash(parsed.schema, &hex(computed_code_hash))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Device candidate identification only; these IDs do not establish firmware support.
pub fn is_candidate(vid: u16, pid: u16) -> bool {
    vid == VID && pid == PID
}
#[cfg(test)]
pub fn is_raw_hid_usage(page: u16, usage: u16) -> bool {
    page == RAW_HID_USAGE_PAGE && usage == RAW_HID_USAGE
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub layers: u8,
    pub rows: u8,
    pub columns: u8,
    pub physical_keys: u8,
    pub encoders: u8,
    pub macros: u8,
    pub macro_bytes: u16,
    pub combos: u8,
    pub tap_dances: u8,
    pub key_overrides: u8,
    pub alt_repeat: u8,
    pub via_protocol: u8,
    pub vial_protocol: u8,
    pub qmk_settings: bool,
    pub caps_word: bool,
    pub rgb_modes: &'static [u8],
    pub rgb_brightness_max: u8,
    pub rgb_leds: u8,
    pub per_led_persistent: bool,
}
#[cfg(test)]
pub const CAPABILITIES: Capabilities = Capabilities {
    layers: 6,
    rows: 16,
    columns: 8,
    physical_keys: 83,
    encoders: 1,
    macros: 16,
    macro_bytes: 8192,
    combos: 8,
    tap_dances: 0,
    key_overrides: 0,
    alt_repeat: 0,
    via_protocol: 9,
    vial_protocol: 6,
    qmk_settings: false,
    caps_word: true,
    rgb_modes: &[0, 1, 2, 6, 13, 14, 31],
    rgb_brightness_max: 160,
    rgb_leds: 82,
    per_led_persistent: false,
};

/// Firmware keycode semantics from the alpha.3 settings preservation allowlist.
/// This recognizes values that can safely round-trip.
/// The historical preservation helper's tap fallback comments are not used
/// here: only encoded keycodes present in the alpha.3 feature allowlist pass.
/// This does not imply every value is appropriate for a new assignment.
#[cfg(test)]
pub fn supports_keycode(code: u16) -> bool {
    let basic = |v: u16| v == 0 || v == 1 || (4..=0xC2).contains(&v) || (0xE0..=0xE7).contains(&v);
    if code < 256 {
        return basic(code);
    }
    if matches!(code, 0x7011..=0x7013) {
        return true;
    }
    if code < 0x4000 {
        return basic(code & 255);
    }
    if code < 0x5000 {
        return ((code >> 8) & 15) < 6 && basic(code & 255);
    }
    if code < 0x5200 {
        return ((code - 0x5000) >> 5) < 6;
    }
    if matches!(code & 0xFFE0, 0x5200 | 0x5220 | 0x5240 | 0x5260 | 0x52C0) {
        return (code & 31) < 6;
    }
    if (0x52A0..=0x52BF).contains(&code) {
        return true;
    }
    (0x7700..=0x770F).contains(&code)
        || (0x7820..=0x782A).contains(&code)
        || matches!(code, 0x7C1A | 0x7C1B | 0x7C1E)
        || matches!(
            code,
            0x7C00 | 0x7C01 | 0x7C02 | 0x7C03 | 0x7C16 | 0x7C73 | 0x7C77 | 0x7C78 | 0x7C79 | 0x7C7A
        )
}

/// Assignment policy excludes boot/reboot/debug/EEPROM actions pending an
/// explicit safe workflow, while `supports_keycode` preserves them on readback.
#[cfg(test)]
pub fn is_assignable_keycode(code: u16) -> bool {
    supports_keycode(code) && !(0x7C00..=0x7C03).contains(&code)
}

/// Check compact-combo semantics shared by the record parser and UI validator.
pub fn valid_combo(keys: [u16; 4], output: u16) -> bool {
    if keys == [0; 4] && output == 0 {
        return true;
    }
    let ordinary = |v: u16| (4..=0xA4).contains(&v);
    let basic_output = |v: u16| ordinary(v) || (0xE0..=0xE7).contains(&v);
    let combo_output = output < 0x2000 && basic_output(output & 0xFF);
    keys[2] == 0
        && keys[3] == 0
        && keys[0] != 0
        && keys[1] != 0
        && keys[0] != keys[1]
        && ordinary(keys[0])
        && ordinary(keys[1])
        && combo_output
}

/// FE0D04 + one index byte + four little-endian inputs + output keycode.
#[cfg(test)]
pub fn valid_combo_record(record: &[u8]) -> bool {
    if record.len() != 14 || record[..3] != [0xFE, 0x0D, 0x04] || record[3] >= 8 {
        return false;
    }
    let word = |i: usize| u16::from_le_bytes([record[4 + i * 2], record[5 + i * 2]]);
    valid_combo([word(0), word(1), word(2), word(3)], word(4))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn manifest() -> [u8; 64] {
        let mut b = [0; 64];
        b[..8].copy_from_slice(MAGIC);
        b[8] = 1;
        b[12..16].copy_from_slice(&crate::ak820_storage::SCHEMA.to_le_bytes());
        b[16..48].copy_from_slice(&decode(crate::ak820_current::PACKED_CODE_SHA256.unwrap()));
        b
    }
    fn decode(s: &str) -> Vec<u8> {
        s.as_bytes()
            .chunks(2)
            .map(|x| u8::from_str_radix(std::str::from_utf8(x).unwrap(), 16).unwrap())
            .collect()
    }
    #[test]
    fn rejects_every_historical_packed_identity_including_shared_schema() {
        use crate::app::ak820_profile as previous;
        for data in [
            previous::previous_firmware_matrix(),
            previous::firmware_matrix(),
            previous::beta4_firmware_matrix(),
            previous::beta4_1_firmware_matrix(),
            previous::beta5_firmware_matrix(),
        ] {
            for row in &data.profiles {
                let identity = row.settings_identity.as_ref().unwrap();
                let hash: [u8; 32] = decode(&identity.code_sha256).try_into().unwrap();
                let mut m = manifest();
                m[12..16].copy_from_slice(&identity.nvm_schema.to_le_bytes());
                m[16..48].copy_from_slice(&hash);
                assert_eq!(identify_image(&m, &hash), None);
            }
        }
        let old: [u8; 32] = decode(CODE_SHA256).try_into().unwrap();
        let mut m = manifest();
        m[12..16].copy_from_slice(&0x082002u32.to_le_bytes());
        m[16..48].copy_from_slice(&old);
        assert_eq!(identify_image(&m, &old), None);
    }
    #[test]
    fn image_pin_requires_manifest_and_code() {
        let m = manifest();
        let h: [u8; 32] = decode(crate::ak820_current::PACKED_CODE_SHA256.unwrap())
            .try_into()
            .unwrap();
        assert!(recognize_image(&m, &h));
        let mut altered = h;
        altered[0] ^= 1;
        assert!(!recognize_image(&m, &altered));
        let mut fake = m;
        fake[16] ^= 1;
        assert!(!recognize_image(&fake, &h));
    }
    #[test]
    fn manifest_rejects_trial_schema_and_reserved() {
        let mut m = manifest();
        m[9] = 1;
        assert_eq!(parse_manifest(&m), Err(ManifestError::Mode));
        m = manifest();
        m[12] = 1;
        assert_eq!(parse_manifest(&m), Err(ManifestError::Schema));
        m = manifest();
        m[10] = 1;
        assert_eq!(parse_manifest(&m), Err(ManifestError::Reserved));
    }
    #[test]
    fn keycode_edges_and_assignment_policy() {
        for c in [
            0, 1, 4, 0xC2, 0xE7, 0x7011, 0x1C04, 0x4204, 0x50A0, 0x5205, 0x52BF, 0x770F, 0x782A,
            0x7C03, 0x7C1A,
        ] {
            assert!(supports_keycode(c), "{c:04x}");
        }
        for c in [2, 3, 0xC3, 0x4604, 0x5206, 0x7710, 0x782B, 0x7C04] {
            assert!(!supports_keycode(c), "{c:04x}");
        }
        assert!(!is_assignable_keycode(0x7C03));
        assert!(is_assignable_keycode(0x04));
    }
    #[test]
    fn combo_record_bounds_and_output_modifiers() {
        assert!(valid_combo_record(&[
            0xFE, 0x0D, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ]));
        assert!(valid_combo_record(&[
            0xFE, 0x0D, 4, 0, 4, 0, 5, 0, 0, 0, 0, 0, 0xE0, 0
        ]));
        assert!(!valid_combo_record(&[
            0xFE, 0x0D, 4, 0, 4, 0, 4, 0, 0, 0, 0, 0, 5, 0
        ]));
        assert!(!valid_combo_record(&[
            0xFE, 0x0D, 4, 8, 4, 0, 5, 0, 0, 0, 0, 0, 5, 0
        ]));
    }
    #[test]
    fn usb_identity_and_rawhid_usage_are_separate() {
        assert!(is_candidate(VID, PID));
        assert!(is_raw_hid_usage(RAW_HID_USAGE_PAGE, RAW_HID_USAGE));
        assert!(!is_candidate(RAW_HID_USAGE_PAGE, RAW_HID_USAGE));
    }
    #[test]
    fn catalog_matches_contract_pins() {
        let c: serde_json::Value =
            serde_json::from_str(include_str!("../assets/ak820/catalog.json")).unwrap();
        let r = &c["devices"][0]["releases"][0];
        assert_eq!(r["code"]["sha256"], CODE_SHA256);
        assert_eq!(r["code"]["start"], 0x2800);
        assert_eq!(r["code"]["end_exclusive"], 0xC700);
        assert_eq!(r["manifest"]["offset"], 0xEF80);
        assert_eq!(c["devices"][0]["usb"]["vid"], VID);
        assert_eq!(c["devices"][0]["usb"]["pid"], PID);
    }
}
