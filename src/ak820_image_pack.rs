// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline image model adapted from dvino/ak820 at
//! bef20f89d3da01d770767919bc7c8fc3c3a1a808, util/pack_ak820.py
//! (firmware repository GPL-3.0-or-later), plus ak820_tool.py and the
//! tools/installer image policy. Preserves source constants and instruction bytes.
//!
//! Packing provides no transport, file IO, ownership assertion or installation
//! authorization. The native installer separately checks local recovery ownership,
//! release admission, a fresh source capture and the complete transaction.
//! A pinned OEM digest identifies a revision, never its physical owner. Public
//! beta2 compressed defaults follow the pinned release packer contract.
use crate::ak820_settings_backup::{sha256, BackupResult};
use crate::ak820_settings_model::validate_nvm;
#[cfg(test)]
use crate::app::ak820_profile::ProfileId;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[cfg(test)]
pub(crate) const SOURCE_REVISION: &str = "bef20f89d3da01d770767919bc7c8fc3c3a1a808";
pub(crate) const APP_START: usize = 0x2800;
pub(crate) const APP_END: usize = 0xefc0;
const CODE_START: usize = 0x3027;
const CODE_END: usize = crate::ak820_storage::START;
const LOW_START: usize = 0x28a0;
const LOW_END: usize = 0x3000;
const NVM_END: usize = 0xef00;
const MANIFEST: usize = 0xef80;
const PROTECTED_SHA: &str = "9c4d481c14fe26b58f0f3eee81e84f45f118e06d755fd051da8d1cea5d78eb33";
const FACTORY_SHA: &str = "431db5e715957be1b158e122a2ee95034dcb248c091b3e423e50c6a139983595";
const PATCHED_SHA: &str = "92ddc3c33a23a216e360ee137c08309336c8a95250bd5523f44cfbafab9d8a72";
type Code = BTreeMap<usize, u8>;
pub(crate) type Symbols = BTreeMap<String, usize>;
/// SDCC CODE symbols from the exact, independently pinned release map.
pub(crate) fn read_symbols(text: &str) -> BackupResult<Symbols> {
    let mut symbols = Symbols::new();
    for line in text.lines().filter(|line| line.starts_with("C:")) {
        let mut words = line[2..].split_whitespace();
        let (Some(address), Some(name)) = (words.next(), words.next()) else {
            continue;
        };
        if address.len() != 8 || !address.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let value = usize::from_str_radix(address, 16).map_err(|_| "Invalid map address")?;
        // SDCC's printed map truncates long function names; two unrelated
        // unused functions can therefore share the displayed name. Only the
        // exact symbols consumed by this packer must be unique.
        let required = matches!(
            name,
            "_keymaps"
                | "_encoder_map"
                | "_ak820_leader_default_marker"
                | "_ak820_settings_default_record"
                | "_ak820_default_classes"
                | "_ak820_default_offsets"
                | "_ak820_default_payload"
                | "__sdcc_gsinit_startup"
                | "_USB_DeviceInterrupt"
                | "_ak820_timer_irq"
                | "_ak820_led_irq"
                | "__mcs51_genXINIT"
                | "s_XINIT"
                | "s_XISEG"
                | "l_XINIT"
                | "s_XSEG"
                | "l_XSEG"
                | "l_PSEG"
                | "l_XISEG"
                | "s_GSINIT3"
                | "l_GSINIT3"
        );
        if symbols
            .insert(name.to_owned(), value)
            .is_some_and(|old| required && old != value)
        {
            return Err("Conflicting linked symbols".into());
        }
    }
    need(!symbols.is_empty(), "Missing linked symbols")?;
    Ok(symbols)
}

/// The two compiled default layers, in SDCC little-endian uint16_t order.
/// Mirrors pack_ak820.factory_keymaps, including canonical compressed records.
pub(crate) fn factory_keymaps(data: &Code, symbols: &Symbols) -> BackupResult<Vec<u8>> {
    let names = [
        "_ak820_default_classes",
        "_ak820_default_offsets",
        "_ak820_default_payload",
    ];
    let present = names.map(|name| symbols.contains_key(name));
    if let Some(&address) = symbols.get("_keymaps") {
        need(
            !present.iter().any(|v| *v),
            "Ambiguous compiled default keymaps",
        )?;
        return bytes(data, address, 512);
    }
    need(
        present.iter().all(|v| *v),
        "Missing compressed default keymap tables",
    )?;
    let start = names.map(|name| symbols[name]);
    let classes = bytes(data, start[0], 64)?;
    let offsets = bytes(data, start[1], 32)?;
    let mut cursor = 0usize;
    let mut output = Vec::with_capacity(512);
    for row in 0..32 {
        need(
            offsets[row] as usize == cursor,
            "Non-contiguous default keymap payload",
        )?;
        for col in 0..8 {
            let kind = (classes[row * 2 + col / 4] >> ((col % 4) * 2)) & 3;
            let value = if kind < 2 {
                kind as u16
            } else {
                let raw = bytes(
                    data,
                    start[2]
                        .checked_add(cursor)
                        .ok_or("Default table overflow")?,
                    kind as usize - 1,
                )?;
                let value = if kind == 2 {
                    raw[0] as u16
                } else {
                    u16::from_le_bytes([raw[0], raw[1]])
                };
                need(
                    value >= if kind == 2 { 2 } else { 256 },
                    "Non-canonical default keymap encoding",
                )?;
                cursor += kind as usize - 1;
                value
            };
            output.extend_from_slice(&value.to_le_bytes());
        }
    }
    need(cursor <= 255, "Default keymap payload exceeds byte offsets")?;
    let ranges = [(start[0], 64), (start[1], 32), (start[2], cursor)];
    for (index, &(a, length)) in ranges.iter().enumerate() {
        let end = a.checked_add(length).ok_or("Default table overflow")?;
        for &(b, count) in &ranges[index + 1..] {
            let other_end = b.checked_add(count).ok_or("Default table overflow")?;
            need(
                length == 0 || count == 0 || a.max(b) >= end.min(other_end),
                "Overlapping default keymap tables",
            )?;
        }
    }
    Ok(output)
}

/// Explicit factory settings for the selected compiled image. These are public
/// defaults, never a migration of the user's current settings or OEM macros.
pub(crate) fn default_nvm(ihx: &str, symbols: &Symbols) -> BackupResult<Vec<u8>> {
    let mut nvm = crate::ak820_storage::fresh_settings();
    populate_factory_layout(&mut nvm, ihx, symbols)?;
    validate_nvm(&nvm, crate::ak820_storage::SCHEMA)?;
    Ok(nvm)
}

/// Archived packer vectors predate both the header flags and the new Tap
/// Dance offsets. Start from their own blank layout, never a resized v4 image.
#[cfg(test)]
pub(crate) fn archived_default_nvm(ihx: &str, symbols: &Symbols) -> BackupResult<Vec<u8>> {
    let mut nvm = vec![0; 0x2800];
    nvm[3] = 1;
    nvm[37..40].copy_from_slice(&[3, 0x20, 8]);
    populate_factory_layout(&mut nvm, ihx, symbols)?;
    for pair in nvm[0x640..0x648].as_chunks_mut::<4>().0 {
        pair.rotate_left(2);
    }
    validate_nvm(&nvm, crate::ak820_typed_storage::SCHEMA)?;
    Ok(nvm)
}

fn populate_factory_layout(nvm: &mut [u8], ihx: &str, symbols: &Symbols) -> BackupResult<()> {
    let data = read_ihex(ihx)?;
    let keys = factory_keymaps(&data, symbols)?;
    let encoders = bytes(&data, symbol(symbols, "_encoder_map")?, 8)?;
    nvm[..2].copy_from_slice(&[0xe6, 0xfe]);
    nvm[24..32].copy_from_slice(&[5, 0, 255, 80, 96, 255, 0, 0]);
    for key in nvm[0x40..0x658].as_chunks_mut::<2>().0 {
        key.copy_from_slice(&[0, 1]);
    }
    for (target, value) in nvm[0x40..0x240]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(keys.as_chunks::<2>().0.iter())
    {
        target.copy_from_slice(&[value[1], value[0]]);
    }
    // QMK's ENCODER_CCW_CW macro emits {CW, CCW}, the same order as
    // dynamic_keymap_encoder_to_eeprom_address. Only the endianness changes.
    for (target, value) in nvm[0x640..0x648]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(encoders.as_chunks::<2>().0)
    {
        target.copy_from_slice(&[value[1], value[0]]);
    }
    nvm[0x7f1..0x7f3].copy_from_slice(&16u16.to_le_bytes());
    Ok(())
}
fn need(ok: bool, message: &str) -> BackupResult<()> {
    if ok {
        Ok(())
    } else {
        Err(message.into())
    }
}
fn unhex(text: &str) -> BackupResult<Vec<u8>> {
    need(
        text.is_ascii() && text.len().is_multiple_of(2),
        "Malformed hexadecimal data",
    )?;
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| {
            let digit = |v: u8| {
                (v as char)
                    .to_digit(16)
                    .ok_or_else(|| "Malformed hexadecimal digit".to_string())
            };
            Ok((digit(p[0])? * 16 + digit(p[1])?) as u8)
        })
        .collect()
}
/// Exact duplicate bytes are allowed; conflicting overlaps fail. Only data,
/// EOF, segment-address and linear-address records are supported by the source.
/// Python bytes.fromhex ASCII whitespace is accepted between complete bytes.
pub(crate) fn read_ihex(text: &str) -> BackupResult<Code> {
    let (mut data, mut base, mut eof) = (Code::new(), 0usize, false);
    // Path.read_text performs universal newline decoding, then Python's
    // splitlines also recognizes these Unicode/ASCII record separators.
    let normalized = text.replace("\r\n", "\n");
    for line in normalized.split_terminator([
        '\n', '\r', '\u{000b}', '\u{000c}', '\u{001c}', '\u{001d}', '\u{001e}', '\u{0085}',
        '\u{2028}', '\u{2029}',
    ]) {
        need(
            !eof && line.starts_with(':'),
            "Malformed HEX or record after EOF",
        )?;
        let mut r = Vec::new();
        // bytes.fromhex permits ASCII whitespace between complete byte pairs,
        // never between the two nibbles. Non-ASCII whitespace remains invalid.
        for word in line[1..].split(|c: char| c.is_ascii_whitespace()) {
            r.extend(unhex(word)?);
        }
        need(
            r.len() >= 5
                && r.len() == r[0] as usize + 5
                && r.iter().fold(0u8, |s, v| s.wrapping_add(*v)) == 0,
            "HEX checksum/length mismatch",
        )?;
        let n = r[0] as usize;
        let addr = u16::from_be_bytes([r[1], r[2]]) as usize;
        match r[3] {
            0 => {
                for (i, &value) in r[4..4 + n].iter().enumerate() {
                    let a = base + addr + i;
                    need(
                        (CODE_START..CODE_END).contains(&a) || (LOW_START..LOW_END).contains(&a),
                        "Code outside application window",
                    )?;
                    need(
                        data.get(&a).is_none_or(|&v| v == value),
                        "Conflicting HEX records",
                    )?;
                    data.insert(a, value);
                }
            }
            1 if n == 0 && addr == 0 => eof = true,
            kind @ (2 | 4) if n == 2 && addr == 0 => {
                base =
                    (u16::from_be_bytes([r[4], r[5]]) as usize) << if kind == 2 { 4 } else { 16 };
            }
            _ => return Err("Unexpected HEX record".into()),
        }
    }
    need(
        eof && data.contains_key(&CODE_START),
        "Incomplete linked application",
    )?;
    Ok(data)
}
fn bytes(data: &Code, start: usize, len: usize) -> BackupResult<Vec<u8>> {
    let end = start.checked_add(len).ok_or("Linked data range overflow")?;
    (start..end)
        .map(|a| {
            data.get(&a)
                .copied()
                .ok_or_else(|| "Missing compiled constant data".into())
        })
        .collect()
}
fn symbol(symbols: &Symbols, name: &str) -> BackupResult<usize> {
    symbols
        .get(name)
        .copied()
        .ok_or_else(|| format!("Missing linked symbol {name}"))
}
fn ljmp(address: usize) -> BackupResult<Vec<u8>> {
    let address = u16::try_from(address).map_err(|_| "Jump target outside CODE address space")?;
    Ok(vec![2, (address >> 8) as u8, address as u8])
}
fn validate_startup(data: &Code, s: &Symbols) -> BackupResult<()> {
    let source = symbol(s, "s_XINIT")?;
    let destination = symbol(s, "s_XISEG")?;
    let length = symbol(s, "l_XINIT")?;
    let xseg = symbol(s, "s_XSEG")?;
    let xlen = symbol(s, "l_XSEG")?;
    need(
        symbol(s, "l_PSEG")? == 0
            && length == symbol(s, "l_XISEG")?
            && matches!(xseg, 0x400 | 0x440)
            && xseg.checked_add(xlen) == Some(destination)
            && destination
                .checked_add(length)
                .is_some_and(|end| end <= 0x1000)
            && source <= 0xffff,
        "Unsupported startup XRAM/PSEG layout",
    )?;
    let mut expected = vec![
        0x79,
        length as u8,
        0xe9,
        0x44,
        (length >> 8) as u8,
        0x60,
        0x25,
        0x7a,
        ((length + 255) >> 8) as u8,
        0x7b,
        source as u8,
        0x7c,
        (source >> 8) as u8,
        0x7d,
        destination as u8,
        0x7e,
        (destination >> 8) as u8,
    ];
    expected.extend(unhex(
        "8b828c83e493ffa3ab82ac838d828e83eff0a3ad82ae83d9e7dae5",
    )?);
    let entry = symbol(s, "__mcs51_genXINIT")?;
    need(
        entry == symbol(s, "s_GSINIT3")?
            && symbol(s, "l_GSINIT3")? == expected.len()
            && bytes(data, entry, expected.len())? == expected,
        "Unsupported XINIT: expected linked AK820 single-DPTR CRT",
    )
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NativeVariant {
    Factory,
    Patched,
}
/// Immutable revision checks from validate_native; not ownership proof.
pub(crate) fn validate_factory_hardware(rom: &[u8]) -> BackupResult<NativeVariant> {
    need(rom.len() == 65536, "Incorrect ROM image size")?;
    let mut protected = rom[..0x27c0].to_vec();
    protected.extend_from_slice(&rom[APP_END..]);
    need(
        sha256(&protected) == PROTECTED_SHA,
        "OEM protected loader/tail differs",
    )?;
    let mut factory = rom[APP_START..0xa000].to_vec();
    factory.extend_from_slice(&rom[0xd200..APP_END]);
    let mut patched = rom[APP_START..0xa000].to_vec();
    patched.extend_from_slice(&rom[0xd380..APP_END]);
    let variant = if sha256(&factory) == FACTORY_SHA {
        NativeVariant::Factory
    } else if sha256(&patched) == PATCHED_SHA {
        NativeVariant::Patched
    } else {
        return Err("Unsupported complete OEM application variant".into());
    };
    need(
        rom[0x27c0..0x27c4] == [0xaa, 0x55, 0x33, 0xcc],
        "OEM boot marker missing",
    )?;
    Ok(variant)
}

/// Legacy migration has an extra profile prerequisite. A fresh installation
/// replaces all OEM settings and does not read or interpret that profile.
pub(crate) fn validate_native_revision(rom: &[u8]) -> BackupResult<NativeVariant> {
    let variant = validate_factory_hardware(rom)?;
    need(rom[0xa040] == 0, "Select native profile 0 before migration")?;
    Ok(variant)
}

/// Called only by the bundled reset-only first-install planner.
pub(crate) fn pack_first_install(ihx: &str, symbols: &Symbols, stock: &[u8], defaults: &[u8])
    -> BackupResult<OfflineCandidate> {
    validate_factory_hardware(stock)?;
    pack_with_routine(ihx, symbols, stock, &stock[0xe650..0xe6a7],
        defaults, EntryMode::Permanent, crate::ak820::ImageContract::CurrentMain)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryMode {
    Permanent,
    Trial,
}
/// An offline candidate has no ownership or hardware qualification capability.
#[derive(Debug)]
pub(crate) struct OfflineCandidate {
    // Mode is encoded in the validated payload, not duplicated as mutable
    // metadata that could disagree with the image being prepared.
    payload: Vec<u8>,
}
impl OfflineCandidate {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.payload
    }
}
/// Explicit NVM input is required; no implicit OEM settings migration/defaulting.
/// Unknown catalog identities and unqualified profiles fail closed. Trial CODE
/// differs from permanent CODE, so a permanent-only catalog rejects trial output.
#[cfg(test)]
pub(crate) fn pack_candidate(
    ihx: &str,
    symbols: &Symbols,
    stock: &[u8],
    nvm: &[u8],
    mode: EntryMode,
    profile: ProfileId,
) -> BackupResult<OfflineCandidate> {
    pack_candidate_for_image(
        ihx,
        symbols,
        stock,
        nvm,
        mode,
        crate::ak820::ImageContract::Beta3(profile),
    )
}
pub(crate) fn pack_candidate_for_image(
    ihx: &str,
    symbols: &Symbols,
    stock: &[u8],
    nvm: &[u8],
    mode: EntryMode,
    image: crate::ak820::ImageContract,
) -> BackupResult<OfflineCandidate> {
    image.profile().ok_or("Image has no profile")?;
    let exact = image
        .matrix_profile()
        .ok_or("Image lacks a pinned profile matrix")?
        .settings_identity
        .as_ref()
        .ok_or("Profile lacks qualified packed identity")?;
    need(
        sha256(ihx.as_bytes()) == exact.ihx_sha256,
        "Linked input differs from catalog",
    )?;
    validate_native_revision(stock)?;
    pack_with_routine(
        ihx,
        symbols,
        stock,
        &stock[0xe650..0xe6a7],
        nvm,
        mode,
        image,
    )
}

/// A classified project capture supplies its embedded routine, not an OEM ROM.
pub(crate) fn pack_candidate_from_project_for_image(
    ihx: &str,
    symbols: &Symbols,
    source: &[u8],
    nvm: &[u8],
    mode: EntryMode,
    image: crate::ak820::ImageContract,
) -> BackupResult<OfflineCandidate> {
    if !matches!(
        crate::ak820_installer::classify_snapshot(source)?,
        crate::ak820_installer::SnapshotKind::Project(_)
    ) {
        return Err("A classified project source is required".into());
    }
    pack_with_routine(
        ihx,
        symbols,
        source,
        &source[0x2830..0x2887],
        nvm,
        mode,
        image,
    )
}

/// The wired protocol supports permanent AKV1 packages with known storage layouts.
/// Reading the source header is separate from interpreting its user settings.
/// An incompatible source is never decoded as the new editor profile.
pub(crate) fn verify_update_source(rom: &[u8], code: &str) -> BackupResult<()> {
    need(rom.len() == 65536, "Incomplete keyboard snapshot")?;
    let mut protected = Sha256::new();
    protected.update(&rom[..0x27c0]);
    protected.update(&rom[APP_END..]);
    need(
        format!("{:x}", protected.finalize()) == PROTECTED_SHA
            && rom[0x27c0..0x27c4] == [0xaa, 0x55, 0x33, 0xcc],
        "Different USB hardware or permanent boot marker",
    )?;
    let manifest = crate::ak820::parse_manifest(&rom[MANIFEST..APP_END])
        .map_err(|_| "Invalid permanent application manifest")?;
    let source_end =
        crate::ak820_storage::nvm_start(manifest.schema).ok_or("Unknown storage layout")?;
    let expected_schema = if crate::ak820_update::Source::is_previous(code) {
        crate::ak820_typed_storage::SCHEMA
    } else {
        crate::ak820_storage::SCHEMA
    };
    let measured = Sha256::digest(&rom[APP_START..source_end]);
    need(
        manifest.schema == expected_schema
            && manifest.code_sha256[..] == measured[..]
            && format!("{measured:x}") == code,
        "Installed image differs from the release",
    )?;
    need(
        rom[0xef40..MANIFEST].iter().all(|&b| b == 0),
        "Pending storage journal",
    )?;
    let nvm = &rom[source_end..NVM_END];
    crate::ak820_settings_model::validate_nvm_structure(nvm, manifest.schema)?
        .validate_macros(nvm)?;
    Ok(())
}

/// Use the target image's defaults, including values that may change without
/// changing the v4 storage layout. Earlier maps keep the 50-byte table local.
fn linked_settings_defaults(
    code: &Code,
    symbols: &Symbols,
    leader_ms: u16,
) -> BackupResult<crate::ak820_storage::SettingsRecord> {
    use crate::ak820_storage::QS_BYTES;
    let address = if let Some(&address) = symbols.get("_ak820_settings_default_record") {
        address
    } else {
        let header = b"QS\x04\x2d\xff";
        let mut matches = code.iter().filter_map(|(&start, &value)| {
            (value == header[0]
                && header
                    .iter()
                    .enumerate()
                    .all(|(i, b)| code.get(&(start + i)) == Some(b)))
            .then_some(start)
        });
        let start = matches.next().ok_or("Missing linked settings defaults")?;
        need(
            matches.next().is_none(),
            "Ambiguous linked settings defaults",
        )?;
        start
    };
    decode_linked_settings(bytes(code, address, QS_BYTES - 2)?, leader_ms)
}

/// A later installed v4 image can have implicit settings without being
/// editable by this app. Read only the CODE window authenticated by the
/// caller, never the settings area, protected data or the target program.
/// There is no installed MAP. Both linked signatures must be unambiguous.
pub(crate) fn installed_settings_defaults(
    code: &[u8],
    leader_ms: u16,
) -> BackupResult<crate::ak820_storage::SettingsRecord> {
    use crate::ak820_storage::QS_BYTES;
    need(
        code.len() == CODE_END - APP_START,
        "Unexpected installed CODE size",
    )?;
    let unique = |signature: &[u8]| -> BackupResult<usize> {
        let mut matches = code
            .windows(signature.len())
            .enumerate()
            .filter_map(|(i, v)| (v == signature).then_some(i));
        let offset = matches.next().ok_or("Missing installed settings data")?;
        need(
            matches.next().is_none(),
            "Ambiguous installed settings data",
        )?;
        Ok(offset)
    };
    let marker = unique(b"AKL\x01")?;
    let table = unique(b"QS\x04\x2d\xff")?;
    let end = table + QS_BYTES - 2;
    need(
        end <= code.len()
            && (end <= marker || marker + 6 <= table)
            && code.get(marker + 4..marker + 6) == Some(leader_ms.to_le_bytes().as_slice()),
        "Invalid installed settings table or Leader default",
    )?;
    decode_linked_settings(code[table..end].to_vec(), leader_ms)
}

fn decode_linked_settings(
    mut defaults: Vec<u8>,
    leader_ms: u16,
) -> BackupResult<crate::ak820_storage::SettingsRecord> {
    use crate::ak820_storage::SettingsRecord;
    need(
        defaults[20..22] == [0, 0],
        "Unexpected linked Leader placeholder",
    )?;
    defaults[20..22].copy_from_slice(&leader_ms.to_le_bytes());
    let checksum = crate::ak820_typed_storage::crc(&defaults);
    defaults.extend_from_slice(&checksum.to_le_bytes());
    SettingsRecord::decode(&defaults)
}

/// Materialize the linked keymap and encoders. A blank keymap is not a usable
/// factory layout. The v4 Leader delay must agree with the linked marker.
pub(crate) fn update_defaults(
    ihx: &str,
    symbols: &Symbols,
    leader_ms: u16,
) -> BackupResult<Vec<u8>> {
    let code = read_ihex(ihx)?;
    let marker = symbol(symbols, "_ak820_leader_default_marker")?;
    let data = bytes(&code, marker, 6)?;
    need(
        &data[..4] == b"AKL\x01"
            && data[4..] == leader_ms.to_le_bytes()
            && symbols.iter().all(|(name, addr)| {
                name == "_ak820_leader_default_marker" || !(marker..marker + 6).contains(addr)
            }),
        "Leader default differs from the linked image",
    )?;
    let mut nvm = default_nvm(ihx, symbols)?;
    let settings = linked_settings_defaults(&code, symbols, leader_ms)?;
    nvm[crate::ak820_storage::QS].copy_from_slice(&settings.encode());
    validate_nvm_for_image(&nvm, crate::ak820::ImageContract::CurrentMain)?;
    Ok(nvm)
}

pub(crate) fn pack_update(
    source: &[u8],
    from_code: &str,
    ihx: &str,
    symbols: &Symbols,
    nvm: &[u8],
    target_code: &str,
) -> BackupResult<Vec<u8>> {
    verify_update_source(source, from_code)?;
    let data = read_ihex(ihx)?;
    let payload = pack_core(
        &data,
        symbols,
        source,
        &source[0x2830..0x2887],
        nvm,
        EntryMode::Permanent,
        crate::ak820_storage::SCHEMA,
    )?;
    verify_update_payload(&payload, target_code)?;
    Ok(payload)
}

pub(crate) fn verify_update_payload(payload: &[u8], code: &str) -> BackupResult<()> {
    use crate::ak820_storage as storage;
    let mode = verify_payload_for_image(
        payload,
        crate::ak820_storage::SCHEMA,
        Some(crate::ak820::ImageContract::CurrentMain),
    )?;
    // Installed devices may still rely on implicit defaults. Every newly
    // prepared image must carry an explicit, checksummed v4 record.
    let nvm = &payload[storage::START - APP_START..storage::END - APP_START];
    storage::SettingsRecord::decode(&nvm[storage::QS])?;
    need(
        mode == EntryMode::Permanent
            && payload[MANIFEST - APP_START + 10..MANIFEST - APP_START + 12] == [0, 0]
            && sha256(&payload[..CODE_END - APP_START]) == code,
        "Permanent packed CODE differs from the exact published image",
    )
}

fn pack_with_routine(
    ihx: &str,
    symbols: &Symbols,
    source: &[u8],
    routine: &[u8],
    nvm: &[u8],
    mode: EntryMode,
    image: crate::ak820::ImageContract,
) -> BackupResult<OfflineCandidate> {
    image.profile().ok_or("Image has no profile")?;
    let exact = image
        .matrix_profile()
        .ok_or("Image lacks a pinned profile matrix")?
        .settings_identity
        .as_ref()
        .ok_or("Profile lacks qualified packed identity")?;
    need(
        sha256(ihx.as_bytes()) == exact.ihx_sha256,
        "Linked input differs from catalog",
    )?;
    validate_nvm_for_image(nvm, image)?;
    let data = read_ihex(ihx)?;
    let payload = pack_core(&data, symbols, source, routine, nvm, mode, exact.nvm_schema)?;
    validate_catalog_payload_for_image(&payload, image)?;
    Ok(OfflineCandidate { payload })
}
/// Structural verification is separate from catalog approval. A self-consistent
/// manifest and checksum never suffice to qualify a custom image.
#[cfg(test)]
pub(crate) fn validate_catalog_payload(
    payload: &[u8],
    profile: ProfileId,
) -> BackupResult<EntryMode> {
    validate_catalog_payload_for_image(payload, crate::ak820::ImageContract::Beta3(profile))
}
/// Identify only a complete permanent package. The file name and the
/// profile selected in the editor do not establish its version.
pub(crate) fn identify_catalog_payload(
    payload: &[u8],
) -> BackupResult<crate::ak820::ImageContract> {
    need(payload.len() == APP_END - APP_START, "Wrong payload size")?;
    let hash: [u8; 32] = Sha256::digest(&payload[..CODE_END - APP_START]).into();
    let image = crate::ak820::identify_image(&payload[MANIFEST - APP_START..], &hash)
        .ok_or("Unknown permanent application image")?;
    validate_catalog_payload_for_image(payload, image)?;
    Ok(image)
}

pub(crate) fn validate_catalog_payload_for_image(
    payload: &[u8],
    image: crate::ak820::ImageContract,
) -> BackupResult<EntryMode> {
    let exact = image
        .matrix_profile()
        .ok_or("Image lacks a pinned profile matrix")?
        .settings_identity
        .as_ref()
        .ok_or("Profile lacks qualified packed identity")?;
    let mode = verify_payload_for_image(payload, exact.nvm_schema, Some(image))?;
    need(
        payload[MANIFEST - APP_START + 10..MANIFEST - APP_START + 12] == [0, 0],
        "Catalog manifest reserved bytes differ",
    )?;
    need(
        mode == EntryMode::Permanent
            && sha256(
                &payload[..crate::ak820_storage::nvm_start(exact.nvm_schema)
                    .ok_or("Unknown storage layout")?
                    - APP_START],
            ) == exact.code_sha256,
        "Payload differs from catalog permanent packed CODE policy",
    )?;
    Ok(mode)
}
fn validate_nvm_for_image(nvm: &[u8], image: crate::ak820::ImageContract) -> BackupResult<()> {
    let exact = image
        .matrix_profile()
        .and_then(|row| row.settings_identity.as_ref())
        .ok_or("Image lacks qualified packed identity")?;
    if image == crate::ak820::ImageContract::CurrentMain {
        validate_nvm(nvm, exact.nvm_schema)?;
        return Ok(());
    }
    #[cfg(test)]
    if matches!(
        image,
        crate::ak820::ImageContract::Beta4(_) | crate::ak820::ImageContract::Beta5(_)
    ) {
        let layout = crate::ak820_settings_model::validate_nvm_structure(nvm, exact.nvm_schema)?;
        layout.validate_macros(nvm)?;
        crate::ak820_typed_storage::NonQsExtensions::decode_nvm(nvm)?;
        let format = crate::ak820_settings_model::exact_qs_format(image)?;
        crate::ak820_qs_versioned_offline::SettingsRecord::decode_for_formats(
            &nvm[0x6a8..0x6c0],
            format,
            format,
        )?;
    } else {
        validate_nvm(nvm, exact.nvm_schema)?;
    }
    Ok(())
}

#[cfg(test)]
fn verify_payload(payload: &[u8], schema: u32) -> BackupResult<EntryMode> {
    verify_payload_for_image(payload, schema, None)
}

fn verify_payload_for_image(
    payload: &[u8],
    schema: u32,
    image: Option<crate::ak820::ImageContract>,
) -> BackupResult<EntryMode> {
    let code_end = crate::ak820_storage::nvm_start(schema).ok_or("Unknown storage layout")?;
    need(
        payload.len() == APP_END - APP_START,
        "Wrong update image length; full ROM forbidden",
    )?;
    let m = &payload[MANIFEST - APP_START..];
    need(
        &m[..8] == b"AKV1PKG\0"
            && m[8] == 1
            && m[9] <= 1
            && u32::from_le_bytes(m[12..16].try_into().unwrap()) == schema,
        "Unknown application manifest",
    )?;
    need(
        Sha256::digest(&payload[..code_end - APP_START])[..] == m[16..48],
        "Application checksum mismatch",
    )?;
    let nvm = &payload[code_end - APP_START..NVM_END - APP_START];
    need(
        Sha256::digest(nvm)[..16] == m[48..64],
        "Initial configuration checksum mismatch",
    )?;
    need(
        payload[NVM_END - APP_START..MANIFEST - APP_START]
            .iter()
            .all(|&v| v == 0),
        "Journal must be empty",
    )?;
    if let Some(image) = image {
        validate_nvm_for_image(nvm, image)?;
    } else {
        validate_nvm(nvm, schema)?;
    }
    Ok(if m[9] == 1 {
        EntryMode::Trial
    } else {
        EntryMode::Permanent
    })
}
/// Private deterministic core. Production callers must check OEM revision and
/// catalog before returning bytes. Synthetic tests alone may enter this core.
fn pack_core(
    data: &Code,
    s: &Symbols,
    stock: &[u8],
    routine: &[u8],
    nvm: &[u8],
    mode: EntryMode,
    schema: u32,
) -> BackupResult<Vec<u8>> {
    let code_end = crate::ak820_storage::nvm_start(schema).ok_or("Unknown storage layout")?;
    need(
        stock.len() == 65536 && routine.len() == 0x57 && nvm.len() == NVM_END - code_end,
        "Incorrect settings/reference size",
    )?;
    for name in [
        "__sdcc_gsinit_startup",
        "_USB_DeviceInterrupt",
        "_ak820_timer_irq",
        "_ak820_led_irq",
        "_encoder_map",
    ] {
        need(
            data.contains_key(&symbol(s, name)?),
            "Missing reachable linked symbol",
        )?;
    }
    if let Some(&address) = s.get("_keymaps") {
        need(
            data.contains_key(&address),
            "Missing reachable linked keymaps",
        )?;
        need(
            ![
                "_ak820_default_classes",
                "_ak820_default_offsets",
                "_ak820_default_payload",
            ]
            .iter()
            .any(|name| s.contains_key(*name)),
            "Ambiguous compiled default keymaps",
        )?;
    } else {
        factory_keymaps(data, s)?;
    }
    need(
        bytes(data, CODE_START, 3)? == ljmp(symbol(s, "__sdcc_gsinit_startup")?)?,
        "Unexpected SDCC CRT entry",
    )?;
    validate_startup(data, s)?;
    let mut full = stock.to_vec();
    full[APP_START..APP_END].fill(0);
    full[0x2830..0x2887].copy_from_slice(routine);
    let mut entry = unhex("75a80075e80075d00075812053a2fa75a15575a1aa53b1fde4f5a1")?;
    match mode {
        EntryMode::Trial => {
            entry.extend(unhex("7fc07e27122830")?);
            entry.extend(ljmp(0x2888)?);
        }
        EntryMode::Permanent => entry.extend(ljmp(CODE_START)?),
    }
    let mut check = unhex("9027c07f40e4937006a3dff9")?;
    check.extend(ljmp(CODE_START)?);
    check.extend([0x80, 0xfe]);
    need(
        APP_START + entry.len() <= 0x2830 && 0x2888 + check.len() <= LOW_START,
        "Startup helpers overlap",
    )?;
    full[APP_START..APP_START + entry.len()].copy_from_slice(&entry);
    full[0x2888..0x2888 + check.len()].copy_from_slice(&check);
    for ordinal in 0..13 {
        full[0x3000 + ordinal * 3..0x3003 + ordinal * 3].copy_from_slice(&[0x22, 0, 0]);
    }
    for (ordinal, name) in [
        (1, "_ak820_timer_irq"),
        (7, "_USB_DeviceInterrupt"),
        (10, "_ak820_led_irq"),
    ] {
        full[0x3000 + ordinal * 3..0x3003 + ordinal * 3].copy_from_slice(&ljmp(symbol(s, name)?)?);
    }
    for (&address, &value) in data {
        need(
            (CODE_START..code_end).contains(&address) || (LOW_START..LOW_END).contains(&address),
            "Code outside application window",
        )?;
        full[address] = value;
    }
    full[code_end..NVM_END].copy_from_slice(nvm);
    let code_hash = Sha256::digest(&full[APP_START..code_end]);
    let config_hash = Sha256::digest(nvm);
    let mut manifest = b"AKV1PKG\0".to_vec();
    manifest.extend([1, u8::from(mode == EntryMode::Trial), 0, 0]);
    manifest.extend(schema.to_le_bytes());
    manifest.extend_from_slice(&code_hash);
    manifest.extend_from_slice(&config_hash[..16]);
    full[MANIFEST..APP_END].copy_from_slice(&manifest);
    need(
        full[..APP_START] == stock[..APP_START] && full[APP_END..] == stock[APP_END..],
        "Protected ROM changed",
    )?;
    Ok(full[APP_START..APP_END].to_vec())
}

#[test]
#[ignore = "requires the isolated 0.7.0-beta.1 build and models from scripts/test_ak820_private_model.py"]
fn private_current_packer_agrees_with_reference() {
    use crate::ak820::ImageContract::CurrentMain;
    let read = |key| {
        std::fs::read(std::env::var_os(key).expect("missing isolated model input"))
            .expect("unreadable isolated model input")
    };
    let payload = read("AK820_BETA7_PERMANENT_PATH");
    let model = read("AK820_BETA7_MODEL_ROM");
    let native = read("AK820_BETA7_NATIVE");
    // Model the exact local bundle without a backup, including a nonzero
    // profile and unknown bytes in the protected marker page.
    for profile in [0, 1, 0xff] {
        let mut stock = native.clone();
        stock[0xa040] = profile;
        stock[0x27c4] ^= 0x5a;
        assert_eq!(validate_native_revision(&stock).is_ok(),profile==0);
        let plan = crate::ak820_update::first_install::Plan::prepare(stock.clone()).unwrap();
        assert!(plan.original()==stock);
        let mut expected = stock.clone();
        expected[APP_START..APP_END].copy_from_slice(plan.payload());
        assert!(plan.verify_readback(&expected).is_ok());
        for offset in [0,0x27c0,0x27c4,0x27ff,APP_START,CODE_END,APP_END-1,APP_END,65535] {
            expected[offset]^=1;
            assert!(plan.verify_readback(&expected).is_err());
            expected[offset]^=1;
        }
        for offset in [0,0x27c0,APP_START,0xe650,APP_END,65535] {
            stock[offset]^=1;
            assert!(validate_factory_hardware(&stock).is_err());
            stock[offset]^=1;
        }
    }
    let ihx = String::from_utf8(read("AK820_BETA7_IHX")).expect("IHX text");
    let map = String::from_utf8(read("AK820_BETA7_MAP")).expect("map text");
    assert_eq!(
        sha256(map.as_bytes()),
        crate::ak820_current::matrix().identity.map_sha256
    );
    let symbols = read_symbols(&map).expect("map symbols");
    let defaults = default_nvm(&ihx, &symbols).unwrap();
    let example = crate::app::ak820_local_project_template().unwrap().layout;
    for layer in 0..6 {
        for (index, key) in example.keys.iter().enumerate() {
            let slot = layer * 128 + usize::from(key.row) * 8 + usize::from(key.col);
            let at = 0x40 + slot * 2;
            assert_eq!(
                example.layers[layer][index].vial_keycode().to_be_bytes(),
                defaults[at..at + 2]
            );
        }
        for (index, encoder) in example.encoders.iter().enumerate() {
            let at = 0x640 + 4 * layer + 2 * (1 - usize::from(encoder.direction));
            assert_eq!(
                example.encoder_layers[layer][index].to_be_bytes(),
                defaults[at..at + 2]
            );
        }
    }
    assert_eq!(identify_catalog_payload(&payload).unwrap(), CurrentMain);
    let nvm = &payload[CODE_END - APP_START..NVM_END - APP_START];
    let packed =
        pack_candidate_for_image(&ihx, &symbols, &native, nvm, EntryMode::Permanent, CurrentMain)
            .expect("pack native model");
    assert!(
        packed.bytes() == payload,
        "native package differs from reference"
    );
    let rebuilt = pack_candidate_from_project_for_image(
        &ihx,
        &symbols,
        &model,
        nvm,
        EntryMode::Permanent,
        CurrentMain,
    )
    .expect("repack project model");
    assert!(
        rebuilt.bytes() == payload,
        "repacked model differs from reference"
    );
    // Match a self-consistent manifest with invalid persisted settings.
    for offset in [0x780 + 2, 0x780 + 50] {
        let mut bad = payload.clone();
        bad[CODE_END - APP_START + offset] ^= 1;
        let digest = Sha256::digest(&bad[CODE_END - APP_START..NVM_END - APP_START]);
        bad[MANIFEST - APP_START + 48..].copy_from_slice(&digest[..16]);
        assert!(identify_catalog_payload(&bad).is_err());
    }
    assert!(
        pack_candidate_for_image(&ihx, &symbols, &native, nvm, EntryMode::Trial, CurrentMain).is_err()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicit_future_settings_require_one_complete_table_and_matching_leader() {
        use crate::ak820_storage::{LEADER_TIMEOUT, QS_BYTES};
        let mut code = vec![0xff; CODE_END - APP_START];
        let mut row = crate::ak820_current::decode_settings(&[0; QS_BYTES])
            .unwrap()
            .encode();
        row[6..8].copy_from_slice(&41u16.to_le_bytes());
        row[20..22].fill(0);
        let table = CODE_START - APP_START;
        let marker = table + QS_BYTES - 2;
        code[table..marker].copy_from_slice(&row[..QS_BYTES - 2]);
        let read = |bytes: &[u8]| installed_settings_defaults(bytes, 375);
        assert!(read(&code).is_err());
        code[marker..marker + 4].copy_from_slice(b"AKL\x01");
        code[marker + 4..marker + 6].copy_from_slice(&375u16.to_le_bytes());
        let verified = read(&code).unwrap();
        assert_eq!(verified.get(2), Ok(41));
        assert_eq!(verified.get(LEADER_TIMEOUT), Ok(375));
        assert!(installed_settings_defaults(&code, 300).is_err());
        assert!(read(&code[1..]).is_err());
        for offset in [table, table + 20, table + 31, marker, marker + 5] {
            let mut bad = code.clone();
            bad[offset] ^= 1;
            assert!(read(&bad).is_err());
        }
        for signature in [&code[table..table + 5], &code[marker..marker + 4]] {
            let mut bad = code.clone();
            let at = bad.len() - signature.len();
            bad[at..].copy_from_slice(signature);
            assert!(read(&bad).is_err());
            bad[if signature.len() == 5 { table } else { marker }] = 0;
            assert!(read(&bad).is_err());
        }
    }

    #[test]
    fn linked_settings_come_from_the_target_even_when_its_schema_is_unchanged() {
        use crate::ak820_storage::{LEADER_TIMEOUT, QS_BYTES};
        let mut row = crate::ak820_current::decode_settings(&[0; QS_BYTES])
            .unwrap()
            .encode();
        row[20..22].fill(0);
        // Change Mouse Keys Delay in a future, otherwise equivalent, release.
        row[32..34].copy_from_slice(&119u16.to_le_bytes());
        let addr = CODE_START + 64;
        let mut code: Code = row[..50]
            .iter()
            .copied()
            .enumerate()
            .map(|(i, b)| (addr + i, b))
            .collect();
        let mut symbols = Symbols::new();
        let read = |code: &Code, symbols: &Symbols| linked_settings_defaults(code, symbols, 375);
        let settings = read(&code, &symbols).unwrap();
        assert_eq!(settings.get(9), Ok(119));
        assert_eq!(settings.get(LEADER_TIMEOUT), Ok(375));
        let other = addr + 100;
        code.extend(
            row[..50]
                .iter()
                .copied()
                .enumerate()
                .map(|(i, b)| (other + i, b)),
        );
        assert!(read(&code, &symbols).is_err());
        symbols.insert("_ak820_settings_default_record".into(), addr);
        assert_eq!(read(&code, &symbols).unwrap(), settings);
        code.insert(addr + 20, 1);
        assert!(read(&code, &symbols).is_err());
        code.insert(addr + 20, 0);
        code.insert(addr + 31, 1);
        assert!(read(&code, &symbols).is_err());
        code.remove(&(addr + 31));
        assert!(read(&code, &symbols).is_err());
        assert!(read(&Code::new(), &Symbols::new()).is_err());
    }

    #[test]
    fn local_package_rejects_wrong_lengths_and_unrecognized_code_before_selecting_a_profile() {
        let expected = APP_END - APP_START;
        for len in [0, expected - 1, expected, expected + 1, 65_536] {
            assert!(identify_catalog_payload(&vec![0; len]).is_err());
        }
        assert!(identify_catalog_payload(&vec![0xff; expected]).is_err());
    }

    #[test]
    fn beta4_image_nvm_accepts_persisted_v2_without_weakening_checks() {
        let image = crate::ak820::ImageContract::Beta4(ProfileId::Main);
        let mut nvm = crate::ak820_release::defaults_for_image(image).unwrap();
        // Official Python V2 default, independently pinned including CRC.
        nvm[0x6a8..0x6c0].copy_from_slice(&[
            0x51, 0x53, 0x02, 0x0f, 0x7f, 0x00, 0x28, 0x00, 0xc8, 0x00, 0x00, 0x00, 0x50, 0x00,
            0xaf, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x8e, 0x61,
        ]);
        assert!(validate_nvm_for_image(&nvm, image).is_ok());
        assert!(validate_nvm(&nvm, 0x082003).is_err());
        let mut bad = nvm.clone();
        bad[0x6a8 + 22] ^= 1;
        assert!(validate_nvm_for_image(&bad, image).is_err());
        let mut bad = nvm.clone();
        bad[0x7f0] = 1;
        assert!(validate_nvm_for_image(&bad, image).is_err());
        let mut bad = nvm;
        bad[37] ^= 1;
        assert!(validate_nvm_for_image(&bad, image).is_err());
    }

    #[test]
    fn beta5_image_nvm_accepts_official_v2_defaults_and_rejects_corruption() {
        for row in &crate::app::ak820_profile::beta5_firmware_matrix().profiles {
            let image = crate::ak820::ImageContract::Beta5(row.profile);
            let nvm = crate::ak820_release::defaults_for_image(image).unwrap();
            validate_nvm_for_image(&nvm, image).unwrap();
            let mut bad = nvm.clone();
            bad[0x6a8 + 22] ^= 1;
            assert!(validate_nvm_for_image(&bad, image).is_err());
            let mut bad = nvm;
            bad[37] = 2;
            assert!(validate_nvm_for_image(&bad, image).is_err());
        }
    }

    #[test]
    fn reference_preparation_rejects_malformed_candidate_bytes() {
        use crate::ak820_install_plan::{
            InputOrigin, MetadataFreshness, PreparationContext, PreparedInstall, ReleaseSelection,
            SettingsChoice,
        };
        // Historical metadata must exist to exercise payload checks, not an earlier refusal.
        // Its presence and these private malformed candidates never establish admission.
        assert!(crate::app::ak820_profile::matrix_profile(ProfileId::Main)
            .settings_identity
            .is_some());
        let source = vec![0; 65536];
        for (length, error) in [
            (0, "Wrong update image length; full ROM forbidden"),
            (0xc7bf, "Wrong update image length; full ROM forbidden"),
            (0xc7c1, "Wrong update image length; full ROM forbidden"),
            (0xc7c0, "Unknown application manifest"),
        ] {
            let candidate = OfflineCandidate {
                payload: vec![0; length],
            };
            let result = PreparedInstall::firmware(
                &candidate,
                ProfileId::Main,
                InputOrigin::Local,
                ReleaseSelection {
                    version: "fixture-only".into(),
                    metadata_sha256: "a".repeat(64),
                    freshness: MetadataFreshness::Known {
                        checked_at: 1,
                        expires_at: 100,
                    },
                    prerelease: false,
                    prerelease_opt_in: false,
                    revoked_images: vec![],
                },
                SettingsChoice::Defaults,
                PreparationContext {
                    source: &source,
                    fresh_backup: &source,
                    generation: 7,
                    now: 10,
                },
            );
            assert_eq!(result.unwrap_err(), error, "length {length}");
        }
    }

    #[test]
    fn printed_map_allows_unused_truncated_names_but_rejects_ambiguous_inputs() {
        let text = "C: 00003027 _encoder_map\nC: 00004000 _truncated_unused_function_name\nC: 00004004 _truncated_unused_function_name\n";
        assert_eq!(read_symbols(text).unwrap()["_encoder_map"], 0x3027);
        assert!(read_symbols(&format!("{text}C: 00005000 _encoder_map\n")).is_err());
        assert!(read_symbols(
            "C: 00003027 _ak820_default_classes\nC: 00004000 _ak820_default_classes\n"
        )
        .is_err());
    }
    fn record(address: u16, kind: u8, raw: &[u8]) -> String {
        let mut r = vec![raw.len() as u8, (address >> 8) as u8, address as u8, kind];
        r.extend(raw);
        r.push(0u8.wrapping_sub(r.iter().fold(0u8, |a, v| a.wrapping_add(*v))));
        format!(
            ":{}",
            r.iter().map(|v| format!("{v:02X}")).collect::<String>()
        )
    }
    fn hex(records: &[String]) -> String {
        records.join("\n")
    }
    fn fixture() -> (Code, Symbols, Vec<u8>, Vec<u8>) {
        let mut s: Symbols = [
            ("__sdcc_gsinit_startup", 0x3100),
            ("_USB_DeviceInterrupt", 0x3200),
            ("_ak820_timer_irq", 0x3210),
            ("_ak820_led_irq", 0x3220),
            ("_keymaps", 0x3300),
            ("_encoder_map", 0x3500),
            ("__mcs51_genXINIT", 0x3100),
            ("s_GSINIT3", 0x3100),
            ("s_XINIT", 0x3600),
            ("l_XINIT", 3),
            ("s_XISEG", 0x410),
            ("l_XISEG", 3),
            ("s_XSEG", 0x400),
            ("l_XSEG", 0x10),
            ("l_PSEG", 0),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v))
        .collect();
        let startup = unhex("7903e9440060257a017b007c367d107e048b828c83e493ffa3ab82ac838d828e83eff0a3ad82ae83d9e7dae5").unwrap();
        s.insert("l_GSINIT3".into(), startup.len());
        let mut data: Code = [(0x3027, 2), (0x3028, 0x31), (0x3029, 0)]
            .into_iter()
            .collect();
        for (i, v) in startup.into_iter().enumerate() {
            data.insert(0x3100 + i, v);
        }
        for a in [0x3200, 0x3210, 0x3220, 0x3300, 0x3500] {
            data.insert(a, 0x22);
        }
        let stock = (0..65536).map(|i| ((i * 17 + 3) % 256) as u8).collect();
        let mut nvm = vec![0; 0x2800];
        nvm[..2].copy_from_slice(&[0xe6, 0xfe]);
        nvm[37..40].copy_from_slice(&[2, 0x20, 8]);
        for p in nvm[0x40..0x658].as_chunks_mut::<2>().0 {
            p.copy_from_slice(&[0, 1]);
        }
        nvm[0x7f1..0x7f3].copy_from_slice(&16u16.to_le_bytes());
        (data, s, stock, nvm)
    }
    #[test]
    fn synthetic_python_core_parity() {
        // Oracle: pinned pack_ak820.pack with this public synthetic fixture;
        // validate_native replaced ONLY in reference test process because this
        // fixture is intentionally not OEM. Startup/NVM checks remain enabled.
        // Hash equality covers every output byte, including zero gaps/manifest.
        let (data, s, stock, nvm) = fixture();
        assert!(validate_native_revision(&stock).is_err());
        for (mode, digest) in [
            (
                EntryMode::Permanent,
                "8db1589e4c8311087ff2ceea2e0e39600d47ed420ba7b066174211c1a918508a",
            ),
            (
                EntryMode::Trial,
                "c2a3cebf0006ca8bb6ff81e8a0eb0889ca9e010ba9b2493ce87a94a625b8a088",
            ),
        ] {
            let payload = pack_core(
                &data,
                &s,
                &stock,
                &stock[0xe650..0xe6a7],
                &nvm,
                mode,
                0x082002,
            )
            .unwrap();
            assert_eq!(sha256(&payload), digest);
            assert_eq!(verify_payload(&payload, 0x082002).unwrap(), mode);
            assert!(validate_catalog_payload(&payload, ProfileId::Main).is_err());
            assert_eq!(
                &payload[0x2830 - APP_START..0x2887 - APP_START],
                &stock[0xe650..0xe6a7]
            );
        }
    }
    #[test]
    fn project_path_rejects_unclassified_sources_and_core_uses_explicit_routine() {
        let (data, symbols, stock, nvm) = fixture();
        let routine = [0x5a; 0x57];
        let payload = pack_core(
            &data,
            &symbols,
            &stock,
            &routine,
            &nvm,
            EntryMode::Permanent,
            0x082002,
        )
        .unwrap();
        assert_eq!(&payload[0x30..0x87], &routine);
        assert!(pack_core(
            &data,
            &symbols,
            &stock,
            &routine[..86],
            &nvm,
            EntryMode::Permanent,
            0x082002
        )
        .is_err());
        for source in [&stock[..], &stock[..100]] {
            assert!(pack_candidate_from_project_for_image(
                "",
                &symbols,
                source,
                &nvm,
                EntryMode::Permanent,
                crate::ak820::ImageContract::Beta3(ProfileId::Main)
            )
            .is_err());
        }
    }
    #[test]
    fn startup_accepts_only_beta2_xram_starts() {
        // Synthetic startup only; no OEM bytes or packed release proof involved.
        for start in [0x400, 0x440] {
            let (mut data, mut symbols, _, _) = fixture();
            symbols.insert("s_XSEG".into(), start);
            symbols.insert("l_XSEG".into(), 0xa00 - start);
            symbols.insert("s_XISEG".into(), 0xa00);
            // Relocated startup operands: destination low/high bytes.
            data.insert(0x3100 + 14, 0x00);
            data.insert(0x3100 + 16, 0x0a);
            assert!(validate_startup(&data, &symbols).is_ok());
        }
        for start in [0x3c0, 0x420, 0x1000] {
            let (data, mut symbols, _, _) = fixture();
            symbols.insert("s_XSEG".into(), start);
            symbols.insert("l_XSEG".into(), 0xa00usize.saturating_sub(start));
            symbols.insert("s_XISEG".into(), 0xa00);
            assert!(validate_startup(&data, &symbols).is_err());
        }
    }
    #[test]
    fn hex_record_separators_match_python_splitlines() {
        let data = record(CODE_START as u16, 0, &[2, 0x31, 0]);
        let eof = record(0, 1, &[]);
        let expected = read_ihex(&format!("{data}\n{eof}\n")).unwrap();
        for separator in [
            "\r", "\r\n", "\u{000b}", "\u{000c}", "\u{001c}", "\u{001d}", "\u{001e}", "\u{0085}",
            "\u{2028}", "\u{2029}",
        ] {
            assert_eq!(
                read_ihex(&format!("{data}{separator}{eof}{separator}")).unwrap(),
                expected
            );
        }
        // A separator inside a record is a new malformed record, not byte whitespace.
        for separator in ["\u{000b}", "\u{000c}", "\r"] {
            assert!(
                read_ihex(&format!("{}{separator}{}\n{eof}\n", &data[..3], &data[3..])).is_err()
            );
        }
    }
    #[test]
    fn hex_negative_cases_and_identical_overlap() {
        let valid = record(0x3027, 0, &[2, 0x31, 0]);
        let eof = record(0, 1, &[]);
        assert!(read_ihex(&hex(&[valid.clone(), valid.clone(), eof.clone()])).is_ok());
        for records in [
            vec![valid.clone()],
            vec![eof.clone()],
            vec![valid.clone(), eof.clone(), valid.clone()],
            vec![valid.clone(), record(0x3028, 0, &[9]), eof.clone()],
            vec![record(0x3026, 0, &[0]), valid.clone(), eof.clone()],
            vec![record(0xd6ff, 0, &[0, 0]), valid.clone(), eof.clone()],
            vec![record(0x2fff, 0, &[0, 0]), valid.clone(), eof.clone()],
            vec![record(0, 4, &[0, 1]), valid.clone(), eof.clone()],
            vec![valid.clone(), record(1, 1, &[])],
            vec![valid.clone(), record(0, 3, &[0, 0, 0, 0]), eof.clone()],
            vec![valid.clone(), String::new(), eof.clone()],
            vec![":0330270002310060".into(), eof.clone()],
            vec![":ZZ".into(), eof.clone()],
        ] {
            assert!(read_ihex(&hex(&records)).is_err(), "{records:?}");
        }
        for kind in [2, 4] {
            assert!(read_ihex(&hex(&[
                record(0, kind, &[0, 0]),
                valid.clone(),
                eof.clone()
            ]))
            .is_ok());
        }
    }
    #[test]
    fn faults_stop_before_output() {
        let (mut d, mut s, stock, nvm) = fixture();
        s.insert("l_PSEG".into(), 1);
        assert!(pack_core(
            &d,
            &s,
            &stock,
            &stock[0xe650..0xe6a7],
            &nvm,
            EntryMode::Permanent,
            0x082002
        )
        .is_err());
        s.insert("l_PSEG".into(), 0);
        d.insert(0x3100, 0);
        assert!(pack_core(
            &d,
            &s,
            &stock,
            &stock[0xe650..0xe6a7],
            &nvm,
            EntryMode::Permanent,
            0x082002
        )
        .is_err());
        let (d, s, stock, nvm) = fixture();
        let good = pack_core(
            &d,
            &s,
            &stock,
            &stock[0xe650..0xe6a7],
            &nvm,
            EntryMode::Permanent,
            0x082002,
        )
        .unwrap();
        for offset in [
            0,
            0x9f00,
            0xc700 - APP_START,
            0xef00 - APP_START,
            0xef80 - APP_START,
            0xefb0 - APP_START,
        ] {
            let mut bad = good.clone();
            bad[offset] ^= 1;
            assert!(verify_payload(&bad, 0x082002).is_err());
        }
        assert!(verify_payload(&stock, 0x082002).is_err());
        assert!(
            pack_candidate("", &s, &stock, &nvm, EntryMode::Permanent, ProfileId::Game).is_err()
        );
    }
}
