// SPDX-License-Identifier: GPL-2.0-or-later
//! Wired AK820 schema 04. Offsets are relative to the beginning of settings
//! memory. The older layout is an update source, never an editor fallback.
use crate::ak820_typed_storage::{crc, TapDance};
use std::ops::Range;

pub(crate) const SCHEMA: u32 = 0x082004;
pub(crate) const START: usize = 0xd700;
pub(crate) const END: usize = 0xef00;
pub(crate) const RANGE: Range<usize> = START..END;
pub(crate) const SIZE: usize = END - START;
pub(crate) const MACRO_BYTES: usize = SIZE - 0x800;
pub(crate) const QS_BYTES: usize = 52;
pub(crate) const QS: Range<usize> = 0x780..0x780 + QS_BYTES;
pub(crate) const ALT_REPEAT_COUNT: usize = 8;
pub(crate) const ALT_REPEAT_SIZE: usize = 6;
pub(crate) const ALT_REPEAT: Range<usize> = 0x7c0..0x7f0;

pub(crate) fn nvm_start(schema: u32) -> Option<usize> {
    match schema {
        SCHEMA => Some(START),
        0x082002 | 0x082003 => Some(0xc700),
        _ => None,
    }
}

/// Internal editor keys only. Public data always carries the actual selector
/// plus its namespace. Neither a wire ID nor an MCP argument may encode a prefix.
pub(crate) const CAPS_WORD_LANGUAGE: u16 = 0xfd16;
pub(crate) const LEADER_TIMEOUT: u16 = 0xfd17;
pub(crate) const DEFAULT_LAYER_MASK: u16 = 0xfd18;
pub(crate) const ONE_SHOT_ENABLED: u16 = 0xfd19;
pub(crate) const VIAL_COUNT: usize = 26;
const QS_COUNT: usize = VIAL_COUNT + 2;
pub(crate) const HEADER_IDS: [u16; 2] = [DEFAULT_LAYER_MASK, ONE_SHOT_ENABLED];
pub(crate) const SETTING_IDS: &[u16] = &[
    1,
    2,
    3,
    4,
    5,
    6,
    7,
    9,
    10,
    11,
    12,
    13,
    14,
    15,
    16,
    17,
    18,
    19,
    20,
    21,
    22,
    23,
    24,
    25,
    26,
    27,
    CAPS_WORD_LANGUAGE,
    LEADER_TIMEOUT,
    DEFAULT_LAYER_MASK,
    ONE_SHOT_ENABLED,
];

pub(crate) fn selector(key: u16) -> Option<(u8, u16)> {
    match key {
        CAPS_WORD_LANGUAGE => Some((0xfd, 22)),
        LEADER_TIMEOUT => Some((0xfd, 23)),
        DEFAULT_LAYER_MASK => Some((0xfd, 24)),
        ONE_SHOT_ENABLED => Some((0xfd, 25)),
        1..=7 | 9..=27 => Some((0xfe, key)),
        _ => None,
    }
}

pub(crate) fn setting_key(prefix: u8, id: u16) -> Option<u16> {
    match (prefix, id) {
        (0xfd, 22) => Some(CAPS_WORD_LANGUAGE),
        (0xfd, 23) => Some(LEADER_TIMEOUT),
        (0xfd, 24) => Some(DEFAULT_LAYER_MASK),
        (0xfd, 25) => Some(ONE_SHOT_ENABLED),
        (0xfe, 1..=7 | 9..=27) => Some(id),
        _ => None,
    }
}

pub(crate) fn storage_key(key: u16) -> String {
    match key {
        CAPS_WORD_LANGUAGE => "ak820_22".into(),
        LEADER_TIMEOUT => "ak820_23".into(),
        DEFAULT_LAYER_MASK => "ak820_24".into(),
        ONE_SHOT_ENABLED => "ak820_25".into(),
        _ => key.to_string(),
    }
}

pub(crate) fn namespace(key: u16) -> &'static str {
    match key {
        CAPS_WORD_LANGUAGE | LEADER_TIMEOUT | DEFAULT_LAYER_MASK | ONE_SHOT_ENABLED => "ak820",
        _ => "vial",
    }
}

#[derive(Clone, Copy)]
enum Field {
    Byte(usize, u16),
    Word(usize, u16),
    Flag(u8),
}

fn field(key: u16) -> Option<Field> {
    use Field::*;
    Some(match key {
        1 => Byte(5, 15),
        2 => Word(6, 10_000),
        3 => Byte(16, 127),
        4 => Word(14, 1_000),
        5 => Byte(22, 50),
        6 => Word(18, 60_000),
        7 => Word(8, 10_000),
        9..=17 => Word(
            32 + 2 * usize::from(key - 9),
            if matches!(key, 9 | 10 | 14 | 15) {
                10_000
            } else {
                1_000
            },
        ),
        18 => Word(10, 1_000),
        19 => Word(12, 1_000),
        20 => Byte(23, 100),
        21 => Word(29, 1023),
        22..=24 => Flag(1 << (key - 22)),
        25 => Word(25, 10_000),
        26 => Flag(8),
        27 => Word(27, 10_000),
        CAPS_WORD_LANGUAGE => Byte(17, 1),
        LEADER_TIMEOUT => Word(20, 1_000),
        _ => return None,
    })
}

pub(crate) fn wire_width(key: u16) -> Option<usize> {
    if HEADER_IDS.contains(&key) {
        return Some(1);
    }
    Some(match field(key)? {
        Field::Byte(..) | Field::Flag(_) => 1,
        Field::Word(..) if key == 21 => 4,
        Field::Word(..) => 2,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettingsRecord([u8; QS_BYTES]);

impl SettingsRecord {
    pub(crate) fn bounds(key: u16) -> Option<(u16, u16)> {
        let max = match field(key)? {
            Field::Byte(_, max) | Field::Word(_, max) => max,
            Field::Flag(_) => 1,
        };
        Some((u16::from(key == LEADER_TIMEOUT), max))
    }

    pub(crate) fn decode(raw: &[u8]) -> Result<Self, String> {
        let record = Self(
            raw.try_into()
                .map_err(|_| "Invalid settings record length")?,
        );
        if &raw[..5] != b"QS\x04\x2d\xff"
            || raw[24] & !15 != 0
            || raw[31] != 0
            || crc(&raw[..50]).to_le_bytes() != raw[50..]
        {
            return Err("Invalid settings header, reserved bytes or CRC".into());
        }
        for &key in &SETTING_IDS[..QS_COUNT] {
            Self::validate(key, record.get(key)?)?;
        }
        Ok(record)
    }

    fn validate(key: u16, value: u16) -> Result<(), String> {
        let (min, max) = Self::bounds(key).ok_or("Unknown setting")?;
        if !(min..=max).contains(&value) {
            return Err("Settings value out of range".into());
        }
        Ok(())
    }

    pub(crate) fn get(&self, key: u16) -> Result<u16, String> {
        Ok(match field(key).ok_or("Unknown setting")? {
            Field::Byte(at, _) => u16::from(self.0[at]),
            Field::Word(at, _) => u16::from_le_bytes([self.0[at], self.0[at + 1]]),
            Field::Flag(mask) => u16::from(self.0[24] & mask != 0),
        })
    }

    pub(crate) fn set(&mut self, key: u16, value: u16) -> Result<(), String> {
        Self::validate(key, value)?;
        match field(key).ok_or("Unknown setting")? {
            Field::Byte(at, _) => self.0[at] = value as u8,
            Field::Word(at, _) => self.0[at..at + 2].copy_from_slice(&value.to_le_bytes()),
            Field::Flag(mask) if value == 0 => self.0[24] &= !mask,
            Field::Flag(mask) => self.0[24] |= mask,
        }
        let checksum = crc(&self.0[..50]);
        self.0[50..].copy_from_slice(&checksum.to_le_bytes());
        Ok(())
    }

    pub(crate) fn encode(&self) -> [u8; QS_BYTES] {
        self.0
    }
}

/// The two header selectors are outside the CRC-protected QMK record.
/// Wire values use a one-hot mask for the saved default layer. UI indices
/// and the transient layer selected by DF must not replace the saved mask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyboardSettings {
    pub(crate) record: SettingsRecord,
    layer_mask: u8,
    one_shot: bool,
}

impl KeyboardSettings {
    pub(crate) fn factory() -> Result<Self, String> {
        Self::new(
            crate::ak820_current::decode_settings(&[0; QS_BYTES])?,
            1,
            true,
        )
    }

    pub(crate) fn new(
        record: SettingsRecord,
        layer_mask: u8,
        one_shot: bool,
    ) -> Result<Self, String> {
        if !Self::valid(DEFAULT_LAYER_MASK, layer_mask.into()) {
            return Err("Invalid default layer mask".into());
        }
        Ok(Self {
            record,
            layer_mask,
            one_shot,
        })
    }

    pub(crate) fn from_nvm(nvm: &[u8]) -> Result<Self, String> {
        if nvm.len() != SIZE {
            return Err("Incomplete keyboard settings".into());
        }
        Self::new(
            crate::ak820_current::decode_settings(&nvm[QS])?,
            nvm[3],
            nvm[5] & 4 != 0,
        )
    }

    pub(crate) fn bounds(key: u16) -> Option<(u16, u16)> {
        match key {
            DEFAULT_LAYER_MASK => Some((1, 32)),
            ONE_SHOT_ENABLED => Some((0, 1)),
            _ => SettingsRecord::bounds(key),
        }
    }

    pub(crate) fn valid(key: u16, value: u16) -> bool {
        Self::bounds(key).is_some_and(|(lo, hi)| (lo..=hi).contains(&value))
            && (key != DEFAULT_LAYER_MASK || value.is_power_of_two())
    }

    pub(crate) fn get(&self, key: u16) -> Result<u16, String> {
        match key {
            DEFAULT_LAYER_MASK => Ok(self.layer_mask.into()),
            ONE_SHOT_ENABLED => Ok(self.one_shot.into()),
            _ => self.record.get(key),
        }
    }

    pub(crate) fn set(&mut self, key: u16, value: u16) -> Result<(), String> {
        if !Self::valid(key, value) {
            return Err("Invalid keyboard setting".into());
        }
        match key {
            DEFAULT_LAYER_MASK => self.layer_mask = value as u8,
            ONE_SHOT_ENABLED => self.one_shot = value != 0,
            _ => return self.record.set(key, value),
        }
        Ok(())
    }

    /// Compute the exact NVM effects of one successful setter. In particular,
    /// switching One Shot must preserve all seven neighboring bits.
    pub(crate) fn patch(&self, key: u16, before: &[u8]) -> Result<(usize, Vec<u8>), String> {
        if before.len() != SIZE {
            return Err("Incomplete keyboard settings".into());
        }
        match key {
            DEFAULT_LAYER_MASK => Ok((3, vec![self.layer_mask])),
            ONE_SHOT_ENABLED => Ok((5, vec![(before[5] & !4) | (u8::from(self.one_shot) << 2)])),
            _ if field(key).is_some() => Ok((QS.start, self.record.encode().to_vec())),
            _ => Err("Unknown setting".into()),
        }
    }

    pub(crate) fn apply_to(&self, key: u16, target: &mut [u8]) -> Result<(), String> {
        let (offset, bytes) = self.patch(key, target)?;
        target[offset..offset + bytes.len()].copy_from_slice(&bytes);
        Ok(())
    }
}

/// Public factory bytes shared by the demo and the release packer.
pub(crate) fn fresh_settings() -> Vec<u8> {
    let mut nvm = vec![0; SIZE];
    nvm[3] = 1;
    nvm[5] = 0x14;
    nvm[37..40].copy_from_slice(&SCHEMA.to_le_bytes()[..3]);
    for slot in 0..8 {
        let term = slot_offset(true, slot).expect("known Tap Dance slot") + 8;
        nvm[term..term + 2].copy_from_slice(&200u16.to_le_bytes());
    }
    nvm
}

pub(crate) fn slot_offset(tap_dance: bool, index: usize) -> Result<usize, String> {
    if index >= 8 {
        return Err("Invalid extension index".into());
    }
    Ok((if tap_dance { 0x6c4 } else { 0x718 }) + 10 * index)
}

pub(crate) fn alt_offset(index: usize) -> Result<usize, String> {
    if index >= ALT_REPEAT_COUNT {
        return Err("Invalid Alternate Repeat index".into());
    }
    Ok(ALT_REPEAT.start + ALT_REPEAT_SIZE * index)
}

pub(crate) fn combo_member(code: u16) -> bool {
    if crate::ak820_current::EXPANDED_ACTIONS {
        crate::ak820_next::combo_member(code)
    } else {
        (4..=0xa4).contains(&code)
    }
}

/// Outputs run by both Tap Dance and Combo, with no second physical key.
pub(crate) fn generated_output(code: u16) -> bool {
    if crate::ak820_current::EXPANDED_ACTIONS {
        return crate::ak820_next::generated_output(code);
    }
    matches!(code,0|0xa8..=0xc2|0xcd..=0xdf|0x7c73|0x5000..=0x50bf)
        || (code < 0x2000 && matches!(code&0xff,4..=0xa4|0xe0..=0xe7))
        || ((0x5200..=0x527f).contains(&code) && (code & 31) < 6)
}

pub(crate) fn alt_code(code: u16) -> bool {
    if crate::ak820_current::EXPANDED_ACTIONS {
        return crate::ak820_next::alt_code(code);
    }
    code == 0 || (code < 0x5000 && (4..=0xa4).contains(&(code & 255)))
}

pub(crate) fn override_output(code: u16) -> bool {
    if crate::ak820_current::EXPANDED_ACTIONS {
        return crate::ak820_next::override_output(code);
    }
    code < 0x2000 && alt_code(code)
}

pub(crate) fn alt_repeat(raw: &[u8]) -> Result<[u8; 6], String> {
    let bytes: [u8; 6] = raw
        .try_into()
        .map_err(|_| "Invalid Alternate Repeat size")?;
    if bytes[5] & 0xf0 != 0
        || !bytes[..4]
            .as_chunks::<2>()
            .0
            .iter()
            .all(|pair| alt_code(u16::from_le_bytes(*pair)))
    {
        return Err("Invalid Alternate Repeat entry".into());
    }
    Ok(bytes)
}

/// Vial saves an entire row on each field edit. A partial override is valid
/// storage even when its trigger, layer mask or activation is still empty.
pub(crate) fn key_override(raw: &[u8]) -> Result<[u8; 10], String> {
    let bytes: [u8; 10] = raw.try_into().map_err(|_| "Invalid Key Override size")?;
    let key = u16::from_le_bytes([bytes[0], bytes[1]]);
    let output = u16::from_le_bytes([bytes[2], bytes[3]]);
    if !(key == 0 || (4..=0xa4).contains(&key))
        || !override_output(output)
        || bytes[9] & 0x40 != 0
    {
        return Err("Invalid Key Override entry".into());
    }
    Ok(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entries {
    pub(crate) tap_dance: [[u8; 10]; 8],
    pub(crate) key_overrides: [[u8; 10]; 8],
    pub(crate) alt_repeat_keys: [[u8; 6]; 8],
}

impl Entries {
    pub(crate) fn decode_nvm(nvm: &[u8]) -> Result<Self, String> {
        if nvm.len() != SIZE || nvm[37..40] != SCHEMA.to_le_bytes()[..3] {
            return Err("Extension NVM size or schema differs".into());
        }
        let mut result = Self {
            tap_dance: [[0; 10]; 8],
            key_overrides: [[0; 10]; 8],
            alt_repeat_keys: [[0; 6]; 8],
        };
        for index in 0..8 {
            let at = slot_offset(true, index)?;
            result.tap_dance[index] =
                TapDance::decode_current(&nvm[at..at + 10])?.encode_current()?;
            let at = slot_offset(false, index)?;
            result.key_overrides[index] = key_override(&nvm[at..at + 10])?;
            let at = alt_offset(index)?;
            result.alt_repeat_keys[index] = alt_repeat(&nvm[at..at + 6])?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // From ak820_extension_settings.settings_record(version=4, default_leader=300).
    const VECTOR: [u8; 52] = [
        81, 83, 4, 45, 255, 0, 40, 0, 200, 0, 0, 0, 80, 0, 175, 0, 0, 1, 136, 19, 44, 1, 5, 5, 0,
        200, 0, 0, 0, 0, 0, 0, 10, 0, 20, 0, 8, 0, 10, 0, 30, 0, 10, 0, 80, 0, 8, 0, 40, 0, 232,
        163,
    ];

    #[test]
    fn every_v4_selector_has_its_own_address_and_storage() {
        let defaults =
            KeyboardSettings::new(SettingsRecord::decode(&VECTOR).unwrap(), 1, true).unwrap();
        assert_eq!(defaults.get(6).unwrap(), 5000);
        assert_eq!(defaults.get(22).unwrap(), 0);
        assert_eq!(defaults.get(23).unwrap(), 0);
        assert_eq!(defaults.get(CAPS_WORD_LANGUAGE).unwrap(), 1);
        assert_eq!(defaults.get(LEADER_TIMEOUT).unwrap(), 300);
        for &key in SETTING_IDS {
            let (prefix, id) = selector(key).unwrap();
            assert_eq!(setting_key(prefix, id), Some(key));
            assert_eq!(setting_key(prefix ^ 3, id).is_some(), matches!(id, 22..=25));
            assert_ne!(setting_key(0xfe, CAPS_WORD_LANGUAGE), Some(key));
            let (low, high) = KeyboardSettings::bounds(key).unwrap();
            for value in [low, high] {
                let mut record = defaults.clone();
                record.set(key, value).unwrap();
                let mut nvm = vec![0; SIZE];
                nvm[3] = 1;
                nvm[5] = 0xff;
                nvm[QS].copy_from_slice(&VECTOR);
                record.apply_to(key, &mut nvm).unwrap();
                assert_eq!(KeyboardSettings::from_nvm(&nvm).unwrap(), record);
                assert_eq!(nvm[5] & !4, 0xfb);
                if HEADER_IDS.contains(&key) {
                    assert_eq!(nvm[QS], VECTOR);
                }
                assert_eq!(record.get(key), Ok(value));
                for &other in SETTING_IDS {
                    if key != other {
                        assert_eq!(record.get(other), defaults.get(other));
                    }
                }
                let before = record.clone();
                assert!(record.set(key, high + 1).is_err());
                if low != 0 {
                    assert!(record.set(key, 0).is_err());
                }
                assert_eq!(record, before);
            }
        }
        assert_eq!(wire_width(21), Some(4));
        for key in [0, 8, 28, 0xfe16, u16::MAX] {
            assert_eq!(selector(key), None);
            assert!(defaults.get(key).is_err());
        }
    }

    #[test]
    fn v4_rejects_resealed_invalid_fields_and_any_single_bit_corruption() {
        for pos in 0..52 {
            for bit in 0..8 {
                let mut raw = VECTOR;
                raw[pos] ^= 1 << bit;
                assert!(SettingsRecord::decode(&raw).is_err());
            }
        }
        for (offset, bad) in [
            (2, 3),
            (5, 16),
            (22, 51),
            (23, 101),
            (24, 16),
            (30, 4),
            (31, 1),
            (39, 4),
            (49, 4),
        ] {
            let mut raw = VECTOR;
            raw[offset] = bad;
            let checksum = crc(&raw[..50]).to_le_bytes();
            raw[50..].copy_from_slice(&checksum);
            assert!(SettingsRecord::decode(&raw).is_err());
        }
        assert!(SettingsRecord::decode(&VECTOR[..24]).is_err());
    }

    #[test]
    fn v4_dynamic_rows_match_the_storage_boundaries_and_partial_editor_states() {
        let mut nvm = vec![0; SIZE];
        nvm[37..40].copy_from_slice(&SCHEMA.to_le_bytes()[..3]);
        assert_eq!(slot_offset(true, 6), Ok(0x700));
        assert_eq!(slot_offset(false, 4), Ok(0x740));
        assert_eq!(alt_offset(7), Ok(0x7ea));
        assert!(alt_offset(8).is_err());
        assert!(slot_offset(false, 8).is_err());
        nvm[0x718..0x722].copy_from_slice(&[0, 0, 4, 1, 255, 255, 0, 0, 0, 0]);
        nvm[0x7ea..0x7f0].copy_from_slice(&[4, 0, 0xa4, 0x4f, 255, 15]);
        let rows = Entries::decode_nvm(&nvm).unwrap();
        assert_eq!(rows.alt_repeat_keys[7], [4, 0, 0xa4, 0x4f, 255, 15]);
        for (at, bad) in [
            (0x718, 3),
            (0x71b, 32),
            (0x721, 64),
            (0x7ea, 1),
            (0x7ec, 0xa5),
            (0x7ed, 0x50),
            (0x7ef, 16),
        ] {
            let mut broken = nvm.clone();
            broken[at] = bad;
            assert!(Entries::decode_nvm(&broken).is_err());
        }
    }
}
