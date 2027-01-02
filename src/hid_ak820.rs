//! AK820's checked settings path. The proxy owns transport; this parent-side
//! session serializes a setter with its storage check and exact readback.
use super::{padded_request, HidDevice, MSG_LEN};
use crate::ak820::ImageContract;
use crate::ak820_rgb_layers::LayerHints;
use crate::ak820_rgb_scheduler::Frame;
use crate::ak820_storage as storage;
use crate::app::ak820_profile::KeycodeSource;
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};

/// An ownership observation, valid only with the same live HID handle. It is
/// never serialized. Negotiated Direct v1 sessions retain the original RAM palette.
#[derive(Clone, Debug)]
pub(crate) struct Ak820RgbStream {
    mode: [u8; MSG_LEN],
    previous: Option<[u8; MSG_LEN]>,
    image: ImageContract,
    owner: std::sync::Arc<()>,
    direct_previous: Option<std::sync::Arc<crate::ak820_rgb::direct::Snapshot>>,
    direct_generation: Option<u32>,
    // Only the continuing editor stream can coalesce a verified repeat.
    displayed: Option<std::sync::Arc<DisplayedFrame>>,
}

#[derive(Debug)]
struct DisplayedFrame {
    rgb: Frame,
    frame_id: u16,
    layers: Option<u8>,
}

enum FrameSource<'a> {
    Explicit,
    Playback(Option<&'a LayerHints>),
}

impl FrameSource<'_> {
    fn hints(&self) -> Option<&LayerHints> {
        match self {
            Self::Playback(hints) => *hints,
            Self::Explicit => None,
        }
    }

    fn compose(&self, frame: Frame, layers: Option<u8>) -> Result<Frame> {
        match (self.hints(), layers) {
            (Some(hints), Some(mask)) => hints
                .overlay(mask, frame)
                .context("Invalid RGB layer frame"),
            (None, None) => Ok(frame),
            _ => bail!("Missing or unsolicited RGB layer status"),
        }
    }
}

impl Ak820RgbStream {
    pub(crate) fn displayed(&self) -> Option<(&Frame, Option<u8>)> {
        self.displayed.as_ref().map(|f| (&f.rgb, f.layers))
    }

    #[cfg(feature = "mcp")]
    pub(crate) fn mode_values(&self) -> [u8; 6] {
        self.mode[2..8].try_into().expect("fixed RGB mode")
    }
    pub(crate) fn can_restore_builtin(&self) -> bool {
        self.previous.is_some() || self.direct_previous.is_some()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Ak820RgbRestoreResult {
    Restored([u8; 6]),
    Unavailable,
    OwnershipLost,
    Cancelled,
}

#[derive(Debug)]
pub(crate) enum Ak820RgbStreamResult {
    Applied(Ak820RgbStream),
    Cancelled,
    OwnershipLost,
}

#[derive(Default)]
pub(super) struct Ak820Session {
    // Measured release identity and editor ABI are distinct. A recognized
    // update-only keyboard deliberately has no editor image or loaded state.
    source: Option<crate::ak820_update::Source>,
    image: Option<ImageContract>,
    loaded: bool,
    interrupted_macros: Option<std::sync::Arc<crate::ak820_restore_plan::RestorePlan>>,
    failure: Option<String>,
    rgb_owner: Option<std::sync::Arc<()>>,
    shared_frame_gap: bool,
}
impl Ak820Session {
    // When playback is stopped between frames, only this weakly scoped
    // ownership marker is left. A live frame or restore still has a clone.
    fn rgb_released(&self) -> bool {
        self.rgb_owner
            .as_ref()
            .is_none_or(|owner| std::sync::Arc::strong_count(owner) == 1)
    }

    fn permits_settings(&self) -> bool {
        self.image == Some(ImageContract::CurrentMain)
            && self
                .source
                .as_ref()
                .is_some_and(crate::ak820_current::desktop_vial)
    }
}

/// Only the current keyboard uses this exact key pair and 30-tick countdown.
/// Keep the generic Vial/RMK response formats out of the 0.7.0-beta.1 control path.
fn validate_unlock_reply(op: u8, reply: &[u8; MSG_LEN]) -> Result<()> {
    match op {
        5 => ensure!(
            matches!(&reply[..2], [0, 0] | [0, 1] | [1, 0])
                && reply[2..6] == [0, 0, 0, 5]
                && reply[6..].iter().all(|&b| b == 0xff),
            "Unexpected physical unlock state or key combination"
        ),
        6 | 8 => ensure!(
            *reply == padded_request(&[0xfe, op]),
            "Physical hold command rejected"
        ),
        7 => {
            crate::ak820_update::hold_ticks(reply).map_err(anyhow::Error::msg)?;
        }
        _ => bail!("Unexpected unlock command"),
    }
    Ok(())
}

// Restore and install already own the session lock. Use their exact
// transports without trying to acquire a second lock on the same state.
fn verify_lock_exchange(mut send: impl FnMut(&[u8]) -> Result<[u8; MSG_LEN]>) -> Result<()> {
    validate_unlock_reply(8, &send(&[0xfe, 8])?)?;
    let status = send(&[0xfe, 5])?;
    validate_unlock_reply(5, &status)?;
    ensure!(status[..2] == [0, 0], "AK820 lock was not confirmed");
    Ok(())
}

/// Internal GET for a previously validated matrix SET. VIA overwrites bytes
/// 4 and 5, so prefill its output with a different value when checking KC_NO.
/// Keep the public raw request whitelist and all unused bytes unchanged.
fn read_assignment_key(
    setter: &[u8; MSG_LEN],
    expected: [u8; 2],
    send: impl FnOnce(&[u8]) -> Result<[u8; MSG_LEN]>,
) -> Result<[u8; 2]> {
    let seed = if expected == [0, 0] { 0xff } else { 0 };
    let query = [4, setter[1], setter[2], setter[3], seed, seed];
    let actual = send(&query)?;
    ensure!(
        actual[..4] == query[..4] && actual[6..].iter().all(|&b| b == 0),
        "AK820 key readback address or padding mismatch"
    );
    ensure!(actual[4..6] != query[4..6], "AK820 key readback is an echo");
    Ok([actual[4], actual[5]])
}

/// Vial returns both directions in the first four bytes. A rejected
/// command can leave the layer and encoder number in the second binding.
fn read_assignment_encoder(
    setter: &[u8; MSG_LEN],
    send: impl FnOnce(&[u8]) -> Result<[u8; MSG_LEN]>,
) -> Result<[u8; 2]> {
    let query = [0xfe, 3, setter[2], setter[3]];
    let actual = send(&query)?;
    ensure!(
        actual[..4] != query && actual[4..].iter().all(|&b| b == 0),
        "AK820 encoder readback is malformed"
    );
    let at = usize::from(setter[4]) * 2;
    Ok([actual[at], actual[at + 1]])
}

fn storage_ready(response: &[u8; MSG_LEN]) -> Result<()> {
    ensure!(
        response[..4] == [0xFD, 1, 1, 0xA8],
        "AK820 storage status has an unknown format"
    );
    ensure!(
        response[4] == 0
            && response[6] == 0
            && response[7] == 0
            && response[10] == 0
            && response[18] == 0,
        "AK820 storage failed or is busy; stop and read the device again"
    );
    ensure!(
        response[5] <= 1
            && response[11] <= 1
            && response[17] <= 1
            && response[22..].iter().all(|&b| b == 0),
        "AK820 storage status is malformed"
    );
    Ok(())
}

/// Validate the complete Vial stream before any upload. Binary operands cannot
/// contain zero in this firmware; its terminators therefore remain unambiguous.
pub(crate) fn macro_stream_length(stream: &[u8]) -> Result<usize> {
    ensure!(
        (16..=storage::MACRO_BYTES).contains(&stream.len()),
        "AK820 macros need 16 terminators and at most 4096 bytes"
    );
    let (mut terminated, mut arguments, mut logical_end) = (0, 0, 0);
    for (offset, &value) in stream.iter().enumerate() {
        if terminated == 16 {
            ensure!(value == 0, "Data follows the last AK820 macro");
        } else if arguments == 3 {
            ensure!((1..=7).contains(&value), "Unsupported AK820 macro opcode");
            arguments = if value <= 3 { 1 } else { 2 };
        } else if arguments > 0 {
            ensure!(value != 0, "Zero byte in an AK820 macro operand");
            arguments -= 1;
        } else if value == 0 {
            terminated += 1;
            logical_end = offset + 1;
        } else if value == 1 {
            arguments = 3;
        } else {
            ensure!(value < 128, "AK820 macro text must be ASCII");
        }
    }
    ensure!(
        terminated == 16 && arguments == 0,
        "Incomplete AK820 macro stream"
    );
    Ok(logical_end)
}

/// The firmware's macro operands can encode the same actions as the keymap.
/// Apply the assignment policy to decoded operands before the first setter.
fn validate_macro_upload(stream: &[u8], image: ImageContract) -> Result<usize> {
    validate_macro_actions(stream, image, true)
}

fn validate_macro_actions(stream: &[u8], image: ImageContract, assignment: bool) -> Result<usize> {
    let length = macro_stream_length(stream)?;
    let mut offset = 0;
    while offset < length {
        if stream[offset] != 1 {
            offset += 1;
            continue;
        }
        let opcode = stream[offset + 1];
        let operands = if opcode <= 3 { 1 } else { 2 };
        if opcode != 4 {
            let mut keycode = stream[offset + 2] as u16;
            if operands == 2 {
                keycode = u16::from_le_bytes([stream[offset + 2], stream[offset + 3]]);
                if keycode > 0xFF00 {
                    keycode = (keycode & 255) << 8;
                }
            }
            let source = match opcode {
                1 | 5 => KeycodeSource::MacroTap,
                2 | 6 => KeycodeSource::MacroDown,
                _ => KeycodeSource::MacroUp,
            };
            ensure!(
                if assignment {
                    image.assignable(keycode, source)
                } else {
                    image.supports_keycode(keycode, source)
                },
                "Macro keycode {keycode:#06X} is unavailable in the AK820 editor; nothing was written"
            );
        }
        offset += 2 + operands;
    }
    Ok(length)
}

/// Whitelist the application's existing settings protocol. No reset, loader,
/// factory erase, unknown extensions or speculative QMK setters reach HID.
fn allowed_request(p: &[u8; MSG_LEN], image: Option<ImageContract>) -> Result<bool> {
    validate_request(p, image, image.is_some_and(saved_writes_authorized))
}
fn validate_request(p: &[u8; MSG_LEN], image: Option<ImageContract>, saved: bool) -> Result<bool> {
    let tail = |at: usize| p[at..].iter().all(|&b| b == 0);
    let be = |at| u16::from_be_bytes([p[at], p[at + 1]]) as usize;
    let matrix = || p[1] < 6 && p[2] < 16 && p[3] < 8;
    let (valid, write) = match p[0] {
        0x01 | 0x0C | 0x0D | 0x11 => (tail(1), false),
        0x02 => ((p[1] == 2 || p[1] == 3) && tail(2), false),
        0x03 => (p[1] == 2 && p[2..5] == [0, 0, 0] && tail(6), true),
        0x04 => (matrix() && tail(4), false),
        0x05 => (
            matrix()
                && tail(6)
                && crate::ak820::MATRIX_MASK[p[2] as usize] & (1 << p[3]) != 0
                && image.is_some_and(|i| i.assignable(be(4) as u16, KeycodeSource::Matrix)),
            true,
        ),
        0x07 => (
            p[1] == 0x41
                && tail(8)
                && image.is_some_and(|i| i.rgb_modes().contains(&p[2]))
                && p[3] == 0
                && p[7] <= 160,
            true,
        ),
        0x08 => (
            match p[1] {
                0x40 | 0x41 => tail(2),
                0x43 => tail(2) && image.is_some_and(|i| i.rgb_modes().contains(&1)),
                0x42 => tail(4),
                0x44 => {
                    p[2] < 82
                        && p[3] == 0
                        && tail(4)
                        && image.is_some_and(|i| i.rgb_modes().contains(&1))
                }
                _ => false,
            },
            false,
        ),
        0x09 => (tail(1), true),
        0x0E | 0x0F => {
            let n = p[3] as usize;
            (
                (1..=28).contains(&n)
                    && be(1) + n <= storage::MACRO_BYTES
                    && tail(if p[0] == 0x0E { 4 } else { 4 + n }),
                p[0] == 0x0F,
            )
        }
        0x12 => (
            (1..=28).contains(&p[3]) && be(1) + p[3] as usize <= 6 * 16 * 8 * 2 && tail(4),
            false,
        ),
        0xFD | 0xFE if matches!(p[1], 10 | 11) => {
            let id = u16::from_le_bytes([p[2], p[3]]);
            let key = image.and_then(|i| i.setting_key(p[0], id));
            if p[1] == 10 {
                (key.is_some() && tail(4), false)
            } else {
                let value = u16::from_le_bytes([p[4], p[5]]);
                let valid = image == Some(ImageContract::CurrentMain)
                    && tail(6)
                    && key
                        .and_then(|key| ImageContract::CurrentMain.setting_set(key, value))
                        .is_some_and(|request| request == p[..6]);
                (valid, true)
            }
        }
        0xFD => (
            match p[1] {
                0 => (1..=27).contains(&p[4]) && be(2) + p[4] as usize <= 65536 && tail(5),
                1 => tail(2),
                _ => false,
            },
            false,
        ),
        0xFE => match p[1] {
            0 | 1 | 5 => (tail(2), false),
            9 => (tail(4), false),
            2 => (p[4] == 0 && p[5] == 0 && tail(6), false),
            3 => (p[2] < 6 && p[3] == 0 && tail(4), false),
            4 => (
                p[2] < 6
                    && p[3] == 0
                    && p[4] <= 1
                    && tail(7)
                    && image.is_some_and(|i| i.assignable(be(5) as u16, KeycodeSource::Encoder)),
                true,
            ),
            // Unlock is available only as an explicit UI action; connection is
            // read-only and never starts, polls or cancels an unlock itself.
            6..=8 => (tail(2), true),
            13 => match p[2] {
                0 => (tail(3), false),
                3 => (p[3] < 8 && tail(4), false),
                4 => (
                    tail(14) && image.is_some_and(|i| i.valid_combo_record(&p[..14])),
                    true,
                ),
                7 | 8 => {
                    let count = image.map_or(0, |i| i.dynamic_counts().3);
                    let write = p[2] == 8;
                    let valid = if write {
                        tail(10) && storage::alt_repeat(&p[4..10]).is_ok()
                    } else {
                        tail(4)
                    };
                    (p[3] < count && valid, write)
                }
                1 | 5 => {
                    let count = image
                        .map(|i| {
                            if p[2] == 1 {
                                i.dynamic_counts().0
                            } else {
                                i.dynamic_counts().2
                            }
                        })
                        .unwrap_or(0);
                    (p[3] < count && tail(4), false)
                }
                2 | 6 => {
                    let count = image
                        .map(|i| {
                            if p[2] == 2 {
                                i.dynamic_counts().0
                            } else {
                                i.dynamic_counts().2
                            }
                        })
                        .unwrap_or(0);
                    let record_ok = if p[2] == 2 {
                        if image == Some(ImageContract::CurrentMain) {
                            crate::ak820_typed_storage::TapDance::decode_current(&p[4..14]).is_ok()
                        } else {
                            crate::ak820_typed_storage::TapDance::decode(&p[4..14]).is_ok()
                        }
                    } else {
                        if image == Some(ImageContract::CurrentMain) {
                            storage::key_override(&p[4..14]).is_ok()
                        } else {
                            crate::ak820_typed_storage::KeyOverride::decode(&p[4..14]).is_ok()
                        }
                    };
                    (p[3] < count && tail(14) && record_ok, true)
                }
                _ => (false, true),
            },
            _ => (false, true),
        },
        _ => (false, true),
    };
    ensure!(
        valid,
        "This command or value is unavailable in the verified AK820 image"
    );
    // Vial unlock transitions change session state, not saved settings.
    let session_control = p[0] == 0xFE && (6..=8).contains(&p[1]);
    let volatile_rgb = p[..2] == [7, 0x41] && image.is_some_and(ImageContract::volatile_rgb);
    ensure!(
        !write || session_control || volatile_rgb || saved,
        "The current AK820 session does not allow saved settings writes"
    );
    Ok(write)
}

fn saved_writes_authorized(image: ImageContract) -> bool {
    image == ImageContract::CurrentMain && crate::ak820_update::bundled_identity().is_ok()
}

fn typed_setter(p: &[u8; MSG_LEN]) -> bool {
    (matches!(p[0], 0xFD | 0xFE) && p[1] == 11)
        || (p[0] == 0xFE && p[1] == 13 && matches!(p[2], 2 | 4 | 6 | 8))
}

fn typed_candidate(p: &[u8; MSG_LEN], image: ImageContract, before: &[u8]) -> Result<Vec<u8>> {
    use crate::ak820_typed_storage::TapDance;
    ensure!(
        image == ImageContract::CurrentMain,
        "Only 0.7.0-beta.1 settings may be edited"
    );
    crate::ak820_settings_model::validate_nvm_structure(before, image.schema())
        .and_then(|layout| layout.validate_macros(before))
        .map_err(anyhow::Error::msg)?;
    storage::Entries::decode_nvm(before).map_err(anyhow::Error::msg)?;
    let mut qs = storage::KeyboardSettings::from_nvm(before).map_err(anyhow::Error::msg)?;
    let mut after = before.to_vec();
    match (p[1], p[2]) {
        (11, _) => {
            let id = image
                .setting_key(p[0], u16::from_le_bytes([p[2], p[3]]))
                .context("Unknown settings namespace")?;
            let value = u16::from_le_bytes([p[4], p[5]]);
            if qs.get(id).map_err(anyhow::Error::msg)? != value {
                qs.set(id, value).map_err(anyhow::Error::msg)?;
                qs.apply_to(id, &mut after).map_err(anyhow::Error::msg)?;
            }
        }
        (13, 2 | 6) => {
            let tap = p[2] == 2;
            let at = storage::slot_offset(tap, usize::from(p[3])).map_err(anyhow::Error::msg)?;
            let raw = if tap {
                TapDance::decode_current(&p[4..14]).and_then(|r| r.encode_current())
            } else {
                storage::key_override(&p[4..14])
            }
            .map_err(anyhow::Error::msg)?;
            after[at..at + 10].copy_from_slice(&raw);
        }
        (13, 4) => {
            ensure!(image.valid_combo_record(&p[..14]), "Invalid Combo entry");
            let at = 0x658 + 10 * usize::from(p[3]);
            after[at..at + 10].copy_from_slice(&p[4..14]);
        }
        (13, 8) => {
            let at = storage::alt_offset(usize::from(p[3])).map_err(anyhow::Error::msg)?;
            let raw = storage::alt_repeat(&p[4..10]).map_err(anyhow::Error::msg)?;
            after[at..at + 6].copy_from_slice(&raw);
        }
        _ => bail!("Unknown typed setting"),
    }
    Ok(after)
}

#[derive(Debug)]
struct CaptureCancelled;
impl std::fmt::Display for CaptureCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Backup capture cancelled")
    }
}
impl std::error::Error for CaptureCancelled {}
fn capture_check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(CaptureCancelled.into());
    }
    Ok(())
}

fn capture_identity(image: ImageContract) -> Result<crate::ak820_settings_backup::ImageIdentity> {
    let exact = image
        .matrix_profile()
        .context("Missing exact image profile")?
        .settings_identity
        .as_ref()
        .context("Image lacks qualified settings identity")?;
    Ok(crate::ak820_settings_backup::ImageIdentity {
        ihx_sha256: exact.ihx_sha256.clone(),
        code_sha256: exact.code_sha256.clone(),
        definition_sha256: exact.definition_sha256.clone(),
        schema: exact.nvm_schema,
    })
}

fn capture_decode_rom(image: ImageContract, rom: &[u8], nvm: &[u8]) -> Result<serde_json::Value> {
    let identity = capture_identity(image)?;
    crate::ak820_settings_model::decode_trusted_rom_for_image(rom, nvm, &identity, image)
        .map_err(anyhow::Error::msg)
}

// Private reconciliation seam: tests model getters without manufacturing a
// trusted full ROM. Production always validates the exact ROM first.
fn capture_reconcile_getters(
    profile: crate::app::ak820_profile::ProfileId,
    image: ImageContract,
    nvm: &[u8],
    settings: &serde_json::Value,
    send: &mut impl FnMut(&[u8]) -> Result<[u8; MSG_LEN]>,
) -> Result<bool> {
    let contract = image
        .matrix_profile()
        .context("Missing exact image profile")?;
    if image == ImageContract::CurrentMain {
        crate::ak820_settings_model::validate_nvm_structure(nvm, storage::SCHEMA)
            .map_err(anyhow::Error::msg)?;
        crate::ak820_current::decode_settings(&nvm[storage::QS]).map_err(anyhow::Error::msg)?;
    }
    for key in settings["keys"]
        .as_array()
        .context("Missing captured keys")?
    {
        let request = [
            4,
            key["layer"].as_u64().unwrap() as u8,
            key["row"].as_u64().unwrap() as u8,
            key["column"].as_u64().unwrap() as u8,
        ];
        let reply = send(&request)?;
        ensure!(
            reply[..4] == request
                && u16::from_be_bytes([reply[4], reply[5]]) as u64
                    == key["keycode"].as_u64().unwrap(),
            "Captured key getter differs"
        );
    }
    for layer in 0..6 {
        let reply = send(&[0xfe, 3, layer as u8, 0])?;
        ensure!(
            reply[..2] == nvm[0x642 + layer * 4..0x644 + layer * 4]
                && reply[2..4] == nvm[0x640 + layer * 4..0x642 + layer * 4],
            "Captured encoder getter differs"
        );
    }
    let layout = send(&[2, 2])?;
    ensure!(
        layout[..2] == [2, 2]
            && u32::from_be_bytes(layout[2..6].try_into().unwrap()) == nvm[40] as u32,
        "Captured layout getter differs"
    );
    let counts = send(&[0xfe, 13, 0])?;
    ensure!(
        counts[0] == contract.capabilities.dynamic_entries.tap_dance
            && counts[1] == contract.capabilities.dynamic_entries.combos
            && counts[2] == contract.capabilities.dynamic_entries.key_overrides,
        "Captured dynamic capability counts differ"
    );
    if image == ImageContract::CurrentMain {
        ensure!(
            counts[3] == image.dynamic_counts().3
                && counts[4..31] == [0; 27]
                && counts[31] == image.dynamic_counts().4,
            "Captured Alternate Repeat count or feature bits differ"
        );
    }
    for (request, expected) in image.settings_pages() {
        ensure!(
            send(&request)? == expected,
            "Captured QSID capabilities differ"
        );
    }
    let macro_count = send(&[0x0c])?;
    let macro_size = send(&[0x0d])?;
    ensure!(
        macro_count[1] == 16
            && macro_size[1..3]
                == (if image == ImageContract::CurrentMain {
                    storage::MACRO_BYTES as u16
                } else {
                    8192
                })
                .to_be_bytes(),
        "Captured macro capabilities differ"
    );
    let length = u16::from_le_bytes([nvm[0x7f1], nvm[0x7f2]]) as usize;
    for offset in (0..length).step_by(28) {
        let count = (length - offset).min(28);
        let request = [0x0e, (offset >> 8) as u8, offset as u8, count as u8];
        let reply = send(&request)?;
        ensure!(
            reply[..4] == request
                && reply[4..4 + count] == nvm[0x800 + offset..0x800 + offset + count],
            "Captured macro getter differs"
        );
    }
    let qs_values = &settings["extensions"]["qmk_settings"];
    for &id in image.qsid_ids() {
        let request = image
            .setting_get(id)
            .context("Unknown settings namespace")?;
        let reply = send(&request)?;
        let actual = image
            .setting_value(id, &reply)
            .context("Invalid settings reply")?;
        ensure!(
            qs_values[storage::storage_key(id)] == actual,
            "Captured QMK getter differs"
        );
    }
    for (op, kind, count, size) in [
        (
            1,
            "tap_dance",
            contract.capabilities.dynamic_entries.tap_dance,
            10,
        ),
        (
            5,
            "key_overrides",
            contract.capabilities.dynamic_entries.key_overrides,
            10,
        ),
        (7, "alt_repeat_keys", image.dynamic_counts().3, 6),
    ] {
        for index in 0..count {
            let reply = send(&[0xfe, 13, op, index])?;
            let hex: String = reply[1..1 + size]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            ensure!(
                reply[0] == 0
                    && reply[1 + size..].iter().all(|&b| b == 0)
                    && settings["extensions"][kind][index as usize] == hex,
                "Captured extension getter differs"
            );
        }
    }
    if let Some(entries) = settings["combos"]["entries_hex"].as_array() {
        for (index, entry) in entries.iter().enumerate() {
            let reply = send(&[0xfe, 13, 3, index as u8])?;
            let hex: String = reply[1..11].iter().map(|b| format!("{b:02x}")).collect();
            ensure!(
                reply[0] == 0 && Some(hex.as_str()) == entry.as_str(),
                "Captured Combo getter differs"
            );
        }
    }
    let rgb = send(&[8, 0x41])?;
    ensure!(
        rgb[..2] == [8, 0x41]
            && rgb[3] == 0
            && image.rgb_modes().contains(&rgb[2])
            && rgb[7] <= 160,
        "Captured live RGB is invalid"
    );
    let saved_rgb =
        crate::ak820_settings_backup::rgb_wire_for_profile(&nvm[24..32], false, profile)
            .map_err(anyhow::Error::msg)?;
    Ok(rgb[2..8] == saved_rgb)
}

impl HidDevice {
    /// One volatile FD02 exchange on the verified existing owner. This does
    /// not enter a saved-setting transaction or perform any NVM operation.
    pub(crate) fn ak820_os_indicator_set(
        &self,
        lease: impl Into<crate::ak820_os_indicator::Lease>,
    ) -> Result<()> {
        let lease = lease.into();
        let request = crate::ak820_os_indicator::request(lease);
        if let Some(session) = &self.read_only {
            return Err(session.refuse(&request));
        }
        let state = self.ak820.as_ref().context("Not an AK820 session")?;
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(
            state.loaded && state.failure.is_none(),
            "Read AK820 settings before OS indication"
        );
        let image = state
            .image
            .context("Exact image required for OS indication")?;
        ensure!(
            image == ImageContract::CurrentMain && image.has_feature("os-indicators"),
            "Image has no OS indicator module"
        );
        ensure!(
            !lease.tagged() || crate::ak820_current::CAPS_WORD_SYNC,
            "This AK820 image does not support Caps Word input synchronization"
        );
        let result = self.usb_send_traced(&request).and_then(|reply| {
            crate::ak820_os_indicator::validate_reply(lease, &reply).map_err(anyhow::Error::msg)
        });
        if let Err(error) = &result {
            state.failure = Some(format!("{error:#}"));
        }
        result
    }

    /// Capture on the existing owner only. No unlock, setter or retry is issued.
    pub(crate) fn ak820_capture_backup(
        &self,
        cancel: &AtomicBool,
        progress: &std::sync::atomic::AtomicU32,
    ) -> Result<crate::ak820_backup_capture::CapturedBackup> {
        progress.store(0, Ordering::Release);
        let state = self.ak820.as_ref().context("Not an AK820 session")?;
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(
            state.loaded && state.failure.is_none() && self.read_only.is_none(),
            "Read complete AK820 settings before backup"
        );
        let image = state.image.context("AK820 image is not verified")?;
        ensure!(
            state.permits_settings() && state.rgb_released() && image.backup_authorized(),
            "Backup is unavailable for this image"
        );
        let profile = image
            .profile()
            .context("Backup requires an exact supported image")?;
        let result = (|| {
            let mut packets = 0u32;
            let mut send = |request: &[u8]| -> Result<[u8; MSG_LEN]> {
                capture_check_cancel(cancel)?;
                // Only fixed read-only requests are constructed below. Keep the
                // session lock across the whole snapshot to exclude setters.
                let reply = match &self.read_only {
                    Some(session) => session.send(request, || self.usb_send_traced(request)),
                    None => self.usb_send_traced(request),
                }
                .context("Backup capture read failed")?;
                ensure!(
                    super::response_matches_command(request, &reply),
                    "Backup capture reply differs"
                );
                packets += 1;
                progress.store((packets * 99 / 4000).min(99), Ordering::Release);
                Ok(reply)
            };
            let initial_storage = send(&[0xfd, 1])?;
            storage_ready(&initial_storage)?;
            let protocol = send(&[1])?;
            ensure!(protocol[1..3] == [0, 9], "Backup VIA protocol differs");
            let uid = send(&[0xfe, 0])?;
            ensure!(
                u32::from_le_bytes(uid[..4].try_into().unwrap()) == 6
                    && u64::from_le_bytes(uid[4..12].try_into().unwrap()) == crate::ak820::VIAL_UID,
                "Backup Vial identity differs"
            );
            fn read(
                send: &mut impl FnMut(&[u8]) -> Result<[u8; MSG_LEN]>,
                start: usize,
                len: usize,
            ) -> Result<Vec<u8>> {
                let mut bytes = Vec::with_capacity(len);
                while bytes.len() < len {
                    let at = start + bytes.len();
                    let count = (len - bytes.len()).min(27);
                    let request = [0xfd, 0, (at >> 8) as u8, at as u8, count as u8];
                    let reply = send(&request)?;
                    ensure!(reply[..5] == request, "Backup ROM reply range differs");
                    bytes.extend_from_slice(&reply[5..5 + count]);
                }
                Ok(bytes)
            }
            let rom = read(&mut send, 0, 65536)?;
            let nvm = &rom[storage::RANGE];
            // Production decoder is mandatory before interpreting offsets or
            // accepting any live getter reconciliation.
            let settings = capture_decode_rom(image, &rom, nvm)
                .map_err(|_| anyhow::anyhow!("Captured ROM failed exact archive validation"))?;
            let rgb_matches_saved =
                capture_reconcile_getters(profile, image, nvm, &settings, &mut send)?;
            let repeated_nvm = read(&mut send, storage::START, storage::SIZE)?;
            let repeated_manifest = read(&mut send, 0xef80, 64)?;
            crate::ak820_backup_capture::check_stability(&rom, &repeated_nvm, &repeated_manifest)
                .map_err(anyhow::Error::msg)?;
            let final_storage = send(&[0xfd, 1])?;
            storage_ready(&final_storage)?;
            ensure!(
                final_storage == initial_storage,
                "Storage changed during backup capture"
            );
            capture_check_cancel(cancel)?;
            crate::ak820_backup_capture::CapturedBackup::from_rom(profile, rom, rgb_matches_saved)
                .map_err(|_| anyhow::anyhow!("Captured backup validation failed"))
        })();
        if let Err(error) = &result {
            if error.downcast_ref::<CaptureCancelled>().is_none() {
                state.failure = Some(format!("{error:#}"));
            }
        } else {
            progress.store(100, Ordering::Release);
        }
        result
    }

    pub(crate) fn ak820_validate_macro_snapshot(&self, data: &[u8]) -> Result<()> {
        let image = self.ak820_image().context("AK820 image is not verified")?;
        validate_macro_actions(data, image, false)?;
        Ok(())
    }

    /// Read the stored RAM palette without selecting Direct or enabling RGB.
    /// Exact catalog identity and runtime negotiation are both mandatory.
    #[cfg(test)]
    pub(crate) fn ak820_direct_snapshot(&self) -> Result<crate::ak820_rgb::direct::Snapshot> {
        self.ak820_direct_snapshot_with_cancel(&AtomicBool::new(false))
    }

    pub(crate) fn ak820_direct_snapshot_with_cancel(
        &self,
        cancel: &AtomicBool,
    ) -> Result<crate::ak820_rgb::direct::Snapshot> {
        let state = self.ak820.as_ref().context("Not an AK820 session")?;
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        let image = state.image.context("AK820 image is not verified")?;
        ensure!(
            image.volatile_rgb(),
            "This exact image has no Direct v1 palette getter"
        );
        ensure!(
            state.failure.is_none(),
            "Read AK820 settings again after the failed operation"
        );
        let result = crate::ak820_rgb::direct::snapshot(&mut |p: &[u8]| {
            crate::ak820_rgb::direct::check_cancel(cancel)?;
            self.usb_send_traced(p)
        });
        if let Err(error) = &result {
            if error
                .downcast_ref::<crate::ak820_rgb::direct::Cancelled>()
                .is_none()
            {
                state.failure = Some(format!("{error:#}"));
            }
        }
        result
    }

    /// Explicit separate RAM import. Uses a fresh generation and never selects
    /// Direct, enables lighting, saves EEPROM, retries or restores after failure.
    #[cfg(test)]
    pub(crate) fn ak820_restore_direct_palette(
        &self,
        palette: &crate::ak820_rgb::direct::Snapshot,
    ) -> Result<()> {
        self.ak820_restore_direct_palette_with_cancel(palette, &AtomicBool::new(false))
    }

    pub(crate) fn ak820_restore_direct_palette_with_cancel(
        &self,
        palette: &crate::ak820_rgb::direct::Snapshot,
        cancel: &AtomicBool,
    ) -> Result<()> {
        use crate::ak820_rgb::direct;
        ensure!(
            palette.hsv.iter().all(|c| c[2] <= 160),
            "Direct RAM brightness exceeds contract"
        );
        if let Some(read_only) = &self.read_only {
            return Err(read_only.refuse(&[7, 0x43]));
        }
        let state = self.ak820.as_ref().context("Not an AK820 session")?;
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(
            state.image.is_some_and(ImageContract::volatile_rgb),
            "This exact image does not authorize writes"
        );
        ensure!(
            state.image.is_some_and(|i| i.direct_protocol() == Some(1))
                && state.loaded
                && state.failure.is_none(),
            "Read an exact Direct v1 image before restoring its RAM palette"
        );
        state.rgb_owner = None;
        let result: Result<()> = (|| {
            let mut send = |p: &[u8]| {
                direct::check_cancel(cancel)?;
                self.usb_send_traced(p)
            };
            storage_ready(&send(&[0xfd, 1])?)?;
            let fresh = direct::snapshot(&mut send)?;
            direct::commit(
                &mut send,
                &palette.hsv,
                (fresh.generation as u16).wrapping_add(1).max(1),
                fresh.generation,
                cancel,
            )?;
            storage_ready(&send(&[0xfd, 1])?)?;
            Ok(())
        })();
        if let Err(error) = &result {
            if error.downcast_ref::<direct::Cancelled>().is_none() {
                state.failure = Some(format!("{error:#}"));
            }
        }
        result
    }

    /// Confirm the pinned matrix-to-LED mapping using read-only VialRGB metadata.
    pub(crate) fn ak820_validate_led_map(&self) -> Result<()> {
        use crate::ak820_rgb::{LED_COUNT, SLOT_MAP};
        let image = self.ak820_image().context("AK820 image is not verified")?;
        ensure!(
            image.profile().is_some() && image.rgb_modes().contains(&1),
            "This image has no Direct RGB contract"
        );
        let count = self.usb_send(&[8, 0x43])?;
        ensure!(
            count[..4] == [8, 0x43, LED_COUNT as u8, 0],
            "AK820 LED count differs from the image contract"
        );
        for (index, &slot) in SLOT_MAP.iter().enumerate() {
            let info = self.usb_send(&[8, 0x44, index as u8, 0])?;
            ensure!(
                info[..2] == [8, 0x44] && info[4..7] == [4, slot >> 3, slot & 7],
                "AK820 LED {index} mapping differs from the image contract"
            );
        }
        Ok(())
    }

    /// Explicit static palette apply under the single session owner. Exact
    /// Direct v1 images commit atomically with readback; legacy fastset images
    /// provide acknowledgements only.
    #[cfg(test)]
    pub(crate) fn ak820_apply_palette(
        &self,
        frame: &[[u8; 3]; crate::ak820_rgb::LED_COUNT],
    ) -> Result<()> {
        match self.ak820_stream_rgb_frame(frame, None, &AtomicBool::new(false))? {
            Ak820RgbStreamResult::Applied(_) => Ok(()),
            _ => bail!("AK820 palette was not applied"),
        }
    }

    /// Send one bounded frame through the existing session owner. Only an
    /// explicit start enters Direct. Later frames never select a mode, and
    /// yield when a physical lighting control changes it. Cancellation is
    /// checked between packets; already acknowledged RAM writes remain.
    pub(crate) fn ak820_stream_rgb_frame(
        &self,
        frame: &[[u8; 3]; crate::ak820_rgb::LED_COUNT],
        owned: Option<&Ak820RgbStream>,
        cancel: &AtomicBool,
    ) -> Result<Ak820RgbStreamResult> {
        self.send_ak820_rgb_frame(frame, owned, cancel, FrameSource::Explicit)
    }

    pub(crate) fn ak820_stream_playback_frame(
        &self,
        frame: &Frame,
        owned: Option<&Ak820RgbStream>,
        cancel: &AtomicBool,
        hints: Option<&LayerHints>,
    ) -> Result<Ak820RgbStreamResult> {
        self.send_ak820_rgb_frame(frame, owned, cancel, FrameSource::Playback(hints))
    }

    fn send_ak820_rgb_frame(
        &self,
        frame: &Frame,
        owned: Option<&Ak820RgbStream>,
        cancel: &AtomicBool,
        source: FrameSource<'_>,
    ) -> Result<Ak820RgbStreamResult> {
        crate::ak820_rgb::validate_frame(frame).map_err(anyhow::Error::msg)?;
        if let Some(read_only) = &self.read_only {
            return Err(read_only.refuse(&[7, 0x43]));
        }
        let state = self.ak820.as_ref().context("Not an AK820 session")?;
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        let image = state.image.context("AK820 image is not verified")?;
        ensure!(
            image.volatile_rgb(),
            "This exact image does not authorize writes"
        );
        ensure!(
            state.loaded && state.failure.is_none(),
            "Read complete AK820 settings before applying RGB"
        );
        let request_layers = source.hints().is_some();
        ensure!(
            !request_layers || image.layer_status(),
            "Layer status requires an approved image"
        );
        if owned.is_some_and(|stream| {
            stream.image != image
                || !state
                    .rgb_owner
                    .as_ref()
                    .is_some_and(|owner| std::sync::Arc::ptr_eq(owner, &stream.owner))
        }) {
            return Ok(Ak820RgbStreamResult::OwnershipLost);
        }
        let owner = owned
            .map(|stream| stream.owner.clone())
            .unwrap_or_else(|| std::sync::Arc::new(()));
        state.rgb_owner = Some(owner.clone());
        let result = (|| {
            if cancel.load(Ordering::Acquire) {
                return Ok(Ak820RgbStreamResult::Cancelled);
            }
            storage_ready(&self.usb_send_traced(&[0xFD, 1])?)?;
            let previous = self.usb_send_traced(&[8, 0x41])?;
            ensure!(
                previous[..2] == [8, 0x41]
                    && previous[3] == 0
                    && image.rgb_modes().contains(&previous[2])
                    && previous[7] <= 160,
                "AK820 current RGB mode is invalid"
            );
            if owned.is_some_and(|stream| previous[2..8] != stream.mode[2..8]) {
                return Ok(Ak820RgbStreamResult::OwnershipLost);
            }
            let mut direct_previous = owned.and_then(|stream| stream.direct_previous.clone());
            let direct_generation;
            let displayed;
            {
                use crate::ak820_rgb::direct;
                let mut send = |p: &[u8]| {
                    direct::check_cancel(cancel)?;
                    self.usb_send_traced(p)
                };
                let ready = if let Some(generation) = owned.and_then(|s| s.direct_generation) {
                    let Some(status) =
                        direct::wait_for_frame(&mut send, generation, cancel, request_layers)?
                    else {
                        return Ok(Ak820RgbStreamResult::OwnershipLost);
                    };
                    if status.flags & 4 != 0 || status.state == 6 {
                        return Ok(Ak820RgbStreamResult::OwnershipLost);
                    }
                    status
                } else {
                    let (captured, status) =
                        direct::snapshot_before_frame(&mut send, request_layers)?;
                    if status.flags & 4 != 0 || !matches!(status.state, 0 | 5 | 6) {
                        return Ok(Ak820RgbStreamResult::OwnershipLost);
                    }
                    direct_previous = Some(std::sync::Arc::new(captured));
                    status
                };
                direct::check_cancel(cancel)?;
                let rgb = source.compose(*frame, ready.active_layers)?;
                // Skip only a fully published, identical frame with the same
                // owner, generation, coverage, mode and frame id. Keep reading
                // status even if colors did not change so Fn remains responsive.
                let last = owned.and_then(|s| s.displayed.as_ref());
                let unchanged = matches!(source, FrameSource::Playback(_))
                    && ready.state == 5
                    && ready.coverage == 82
                    && ready.flags == 3
                    && last.is_some_and(|f| f.frame_id == ready.frame_id && f.rgb == rgb);
                let frame_id = if unchanged {
                    direct_generation = Some(ready.generation);
                    ready.frame_id
                } else {
                    let hsv = rgb.map(crate::ak820_rgb::rgb_to_hsv);
                    let frame_id = (ready.generation as u16).wrapping_add(1).max(1);
                    let accepted =
                        direct::commit(&mut send, &hsv, frame_id, ready.generation, cancel)?;
                    direct_generation = Some(accepted.generation);
                    frame_id
                };
                displayed = match source {
                    FrameSource::Explicit => None,
                    FrameSource::Playback(_) => Some(match last {
                        Some(last) if unchanged && last.layers == ready.active_layers => {
                            last.clone()
                        }
                        _ => std::sync::Arc::new(DisplayedFrame {
                            rgb,
                            frame_id,
                            layers: ready.active_layers,
                        }),
                    }),
                };
            }
            let mut mode = previous;
            mode[2] = 1;
            mode[8..].fill(0);
            if owned.is_none() {
                if cancel.load(Ordering::Acquire) {
                    return Ok(Ak820RgbStreamResult::Cancelled);
                }
                let mut setter = mode;
                setter[0] = 7;
                let reply = self.usb_send_traced(&setter)?;
                self.ak820_verify_write(&setter, &reply, image)?;
            } else {
                let current = self.usb_send_traced(&[8, 0x41])?;
                ensure!(
                    current[..2] == [8, 0x41]
                        && current[3] == 0
                        && image.rgb_modes().contains(&current[2])
                        && current[7] <= 160,
                    "AK820 current RGB mode is invalid"
                );
                if current[2..8] != mode[2..8] {
                    return Ok(Ak820RgbStreamResult::OwnershipLost);
                }
            }
            storage_ready(&self.usb_send_traced(&[0xFD, 1])?)?;
            let previous = owned
                .map(|stream| stream.previous)
                .unwrap_or_else(|| (previous[2] != 1).then_some(previous));
            Ok(Ak820RgbStreamResult::Applied(Ak820RgbStream {
                mode,
                previous,
                image,
                owner,
                direct_previous,
                direct_generation,
                displayed,
            }))
        })();
        let result = match result {
            Err(error)
                if error
                    .downcast_ref::<crate::ak820_rgb::direct::Cancelled>()
                    .is_some() =>
            {
                Ok(Ak820RgbStreamResult::Cancelled)
            }
            other => other,
        };
        if !matches!(&result, Ok(Ak820RgbStreamResult::Applied(_))) {
            state.rgb_owner = None;
        }
        if let Err(error) = &result {
            state.failure = Some(format!("{error:#}"));
        }
        result
    }

    /// Explicit, single-attempt volatile restore. Direct v1 restores the captured
    /// palette even when playback began in Direct. Failures are terminal.
    pub(crate) fn ak820_restore_rgb_stream(
        &self,
        stream: &Ak820RgbStream,
        cancel: &AtomicBool,
    ) -> Result<Ak820RgbRestoreResult> {
        use Ak820RgbRestoreResult::*;
        if self.read_only.is_some() {
            return Ok(OwnershipLost);
        }
        let Some(state) = &self.ak820 else {
            return Ok(OwnershipLost);
        };
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.image.is_some_and(ImageContract::volatile_rgb) {
            return Ok(OwnershipLost);
        }
        if !state.loaded
            || state.failure.is_some()
            || state.image != Some(stream.image)
            || !state
                .rgb_owner
                .as_ref()
                .is_some_and(|owner| std::sync::Arc::ptr_eq(owner, &stream.owner))
        {
            return Ok(OwnershipLost);
        }
        // Retire this observation before the first exchange, including when a
        // read, cancellation, ownership check or write fails.
        state.rgb_owner = None;
        if cancel.load(Ordering::Acquire) {
            return Ok(Cancelled);
        }
        let previous = stream
            .previous
            .or_else(|| stream.direct_previous.as_ref().map(|_| stream.mode));
        let Some(previous) = previous else {
            return Ok(Unavailable);
        };
        if !stream.image.rgb_modes().contains(&previous[2]) {
            return Ok(Unavailable);
        }
        let result = (|| {
            storage_ready(&self.usb_send_traced(&[0xFD, 1])?)?;
            if cancel.load(Ordering::Acquire) {
                return Ok(Cancelled);
            }
            let current = self.usb_send_traced(&[8, 0x41])?;
            ensure!(
                current[..2] == [8, 0x41]
                    && current[3] == 0
                    && stream.image.rgb_modes().contains(&current[2])
                    && current[7] <= 160,
                "AK820 current RGB mode is invalid"
            );
            if current[2..8] != stream.mode[2..8] || current[2] != 1 {
                return Ok(OwnershipLost);
            }
            if stream.image.direct_protocol() == Some(1) {
                use crate::ak820_rgb::direct;
                let mut send = |p: &[u8]| {
                    direct::check_cancel(cancel)?;
                    self.usb_send_traced(p)
                };
                let generation = stream
                    .direct_generation
                    .context("Missing Direct ownership generation")?;
                if !direct::wait_ready(&mut send, generation, cancel)? {
                    return Ok(OwnershipLost);
                }
                let captured = stream
                    .direct_previous
                    .as_ref()
                    .context("Missing original Direct palette")?;
                direct::commit(
                    &mut send,
                    &captured.hsv,
                    (generation as u16).wrapping_add(1).max(1),
                    generation,
                    cancel,
                )?;
                if previous[2] == 1 {
                    return Ok(Restored(previous[2..8].try_into().unwrap()));
                }
            }
            if cancel.load(Ordering::Acquire) {
                return Ok(Cancelled);
            }
            let mut setter = previous;
            setter[0] = 7;
            setter[8..].fill(0);
            let reply = self.usb_send_traced(&setter)?;
            self.ak820_verify_write(&setter, &reply, stream.image)?;
            storage_ready(&self.usb_send_traced(&[0xFD, 1])?)?;
            Ok(Restored(previous[2..8].try_into().unwrap()))
        })();
        let result = match result {
            Err(error)
                if error
                    .downcast_ref::<crate::ak820_rgb::direct::Cancelled>()
                    .is_some() =>
            {
                Ok(Cancelled)
            }
            other => other,
        };
        if let Err(error) = &result {
            state.failure = Some(format!("{error:#}"));
        }
        result
    }

    pub(super) fn ak820_set_macro_buffer(&self, data: &[u8]) -> Result<()> {
        let image = self.ak820_image().context("AK820 image is not verified")?;
        ensure!(
            self.ak820_saved_writes_allowed(),
            "This exact image does not authorize writes"
        );
        let logical = validate_macro_upload(data, image)?;
        // Only the complete logical stream is published. No padding can cause
        // a later chunk to be mistaken for a new upload after terminator 16.
        let data = &data[..logical];
        ensure!(
            self.get_unlock_status()?.0,
            "Unlock the AK820 before changing macros"
        );
        let result = (|| {
            for (index, chunk) in data.chunks(28).enumerate() {
                let offset = index * 28;
                let mut request = [0; crate::ak820::REPORT_SIZE];
                request[..4].copy_from_slice(&[
                    0x0F,
                    (offset >> 8) as u8,
                    offset as u8,
                    chunk.len() as u8,
                ]);
                request[4..4 + chunk.len()].copy_from_slice(chunk);
                self.usb_send(&request)?;
            }
            let actual = self.get_macro_buffer(storage::MACRO_BYTES as u16, 16)?;
            let actual_len = macro_stream_length(&actual)?;
            ensure!(
                actual[..actual_len] == *data,
                "AK820 macro readback differs; upload stopped"
            );
            self.ak820_storage_check()?;
            Ok(())
        })();
        if let Err(error) = &result {
            self.ak820_fail(error);
        }
        result
    }

    pub(crate) fn is_ak820_session(&self) -> bool {
        self.ak820.is_some()
    }

    pub(crate) fn ak820_image(&self) -> Option<ImageContract> {
        self.ak820
            .as_ref()
            .and_then(|state| state.lock().unwrap_or_else(|e| e.into_inner()).image)
    }

    pub(crate) fn ak820_update_source(&self) -> Option<crate::ak820_update::Source> {
        let session = self
            .ak820
            .as_ref()?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if session.failure.is_some() {
            return None;
        }
        session.source.clone()
    }

    pub(crate) fn ak820_update_control(&self) -> bool {
        self.read_only.is_none() && self.ak820_update_source().is_some()
    }

    pub(crate) fn ak820_install_snapshot(&self, cancel: &AtomicBool) -> Result<Vec<u8>> {
        ensure!(
            self.ak820_update_control() && !crate::isolated_runtime(),
            "Verified control session required"
        );
        let boundary = || capture_check_cancel(cancel);
        boundary()?;
        self.ak820_storage_check()?;
        let rom = self.ak820_read_rom_checked(0, 65536, boundary)?;
        boundary()?;
        self.ak820_storage_check()?;
        Ok(rom)
    }

    pub(crate) fn ak820_control_session(&self) -> bool {
        self.read_only.is_none() && self.ak820_editing_ready()
    }

    pub(crate) fn ak820_editing_ready(&self) -> bool {
        self.ak820.as_ref().is_some_and(|state| {
            let state = state.lock().unwrap_or_else(|e| e.into_inner());
            state.loaded && state.failure.is_none()
        })
    }

    pub(crate) fn ak820_os_indicator_available(&self) -> bool {
        self.read_only.is_none()
            && self.ak820.as_ref().is_some_and(|state| {
                let state = state.lock().unwrap_or_else(|e| e.into_inner());
                state.loaded
                    && state.failure.is_none()
                    && state.image.is_some_and(|image| {
                        image == ImageContract::CurrentMain && image.has_feature("os-indicators")
                    })
            })
    }

    /// Saved settings require a healthy owner and the exact desktop Vial contract.
    pub(crate) fn ak820_saved_writes_allowed(&self) -> bool {
        self.read_only.is_none()
            && self.ak820.as_ref().is_some_and(|state| {
                let state = state.lock().unwrap_or_else(|e| e.into_inner());
                state.loaded && state.failure.is_none() && state.permits_settings()
            })
    }

    pub(crate) fn ak820_failure(&self) -> Option<String> {
        self.ak820
            .as_ref()
            .and_then(|s| s.lock().unwrap_or_else(|e| e.into_inner()).failure.clone())
    }

    pub(crate) fn ak820_fail(&self, error: &anyhow::Error) {
        if let Some(state) = &self.ak820 {
            state.lock().unwrap_or_else(|e| e.into_inner()).failure = Some(format!("{error:#}"));
        }
    }

    /// FE08 is only an acknowledgement. A separate FE05 must confirm that
    /// the device is locked and no physical confirmation is pending.
    pub(crate) fn ak820_lock_verified(&self) -> Result<Vec<(u8, u8)>> {
        ensure!(
            self.ak820_image() == Some(ImageContract::CurrentMain) && self.ak820_control_session(),
            "A verified AK820 control session is required"
        );
        let result = (|| {
            self.lock()?;
            let (open, waiting, keys) = self.get_unlock_status_with_progress()?;
            ensure!(!open && !waiting, "AK820 lock was not confirmed");
            Ok(keys)
        })();
        if let Err(error) = &result {
            self.ak820_fail(error);
        }
        result
    }

    pub(crate) fn ak820_cancelled(error: &anyhow::Error) -> bool {
        error.is::<CaptureCancelled>()
    }

    pub(crate) fn ak820_storage_check(&self) -> Result<()> {
        let result = storage_ready(&self.usb_send(&[0xFD, 1])?);
        if let Err(error) = &result {
            self.ak820_fail(error);
        }
        result
    }

    #[cfg(feature = "mcp")]
    pub(crate) fn ak820_shared_frame_gap(&self, active: bool) {
        if let Some(state) = &self.ak820 {
            state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .shared_frame_gap = active;
        }
    }

    pub(crate) fn ak820_enable_settings(&self) -> Result<()> {
        let state = self.ak820.as_ref().context("Not an AK820 session")?;
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(
            state.image.is_some() && state.failure.is_none() && state.interrupted_macros.is_none(),
            "AK820 image is not verified or macros require recovery"
        );
        if !state.shared_frame_gap || !state.loaded {
            state.rgb_owner = None;
        }
        state.loaded = true;
        Ok(())
    }

    pub(crate) fn ak820_read_rom(&self, start: usize, length: usize) -> Result<Vec<u8>> {
        self.ak820_read_rom_checked(start, length, || Ok(()))
    }

    fn ak820_read_rom_checked(
        &self,
        start: usize,
        length: usize,
        boundary: impl Fn() -> Result<()>,
    ) -> Result<Vec<u8>> {
        ensure!(
            start <= 65536 && length <= 65536 - start,
            "Invalid AK820 ROM read range"
        );
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            boundary()?;
            let address = start + bytes.len();
            let count = (length - bytes.len()).min(27);
            let request = [0xFD, 0, (address >> 8) as u8, address as u8, count as u8];
            let reply = self.usb_send(&request)?;
            ensure!(
                reply[..5] == request,
                "AK820 ROM reply address or length differs"
            );
            bytes.extend_from_slice(&reply[5..5 + count]);
        }
        Ok(bytes)
    }

    pub(crate) fn verify_ak820_firmware(
        &self,
        progress: impl Fn(&str) -> Result<(), String>,
    ) -> Result<()> {
        ensure!(self.ak820.is_some(), "Not an AK820 connection");
        let source = self.ak820_identify_code(progress)?;
        // FD00 recognition precedes FD01; normal getters may flush an already
        // dirty firmware cache and are admitted only after a clean snapshot.
        self.ak820_storage_check()?;
        ensure!(
            self.get_protocol_version()? == 9,
            "Unknown AK820 VIA protocol"
        );
        ensure!(
            self.get_keyboard_id()? == (6, crate::ak820::VIAL_UID),
            "Unknown AK820 Vial identity"
        );
        self.ak820_storage_check()?;
        self.ak820_set_source(source);
        Ok(())
    }

    fn ak820_set_source(&self, source: crate::ak820_update::Source) {
        let mut state = self
            .ak820
            .as_ref()
            .unwrap()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let editable = source.supports_editor();
        if !editable || state.source.as_ref().is_some_and(|old| old != &source) {
            state.loaded = false;
            state.rgb_owner = None;
        }
        state.interrupted_macros = None;
        state.image = editable.then_some(ImageContract::CurrentMain);
        state.source = Some(source);
    }

    /// Shared exact CODE recognition for GUI loading and headless diagnostics.
    /// No normal VIA/Vial getters, settings or diagnostic guesses are sent here.
    fn ak820_identify_code(
        &self,
        progress: impl Fn(&str) -> Result<(), String>,
    ) -> Result<crate::ak820_update::Source> {
        let manifest = self.ak820_read_rom_checked(0xEF80, 64, || {
            progress("Reading AK820 manifest").map_err(anyhow::Error::msg)
        })?;
        let parsed = crate::ak820::parse_manifest(&manifest).map_err(|e| {
            anyhow::anyhow!("Unknown or trial AK820 firmware ({e:?}); settings remain read-only")
        })?;
        let expected: String = parsed
            .code_sha256
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        ensure!(
            matches!(
                parsed.schema,
                crate::ak820_typed_storage::SCHEMA | crate::ak820_storage::SCHEMA
            ),
            "Unsupported AK820 update format"
        );
        let source = crate::ak820_update::resolve_source(&expected).map_err(|issue| {
            anyhow::anyhow!("AK820 release check failed. {}", issue.message(false))
        })?;
        ensure!(
            parsed.schema == source.schema(),
            "AK820 image and settings schema differ"
        );
        let code_end =
            crate::ak820_storage::nvm_start(parsed.schema).context("Unknown storage layout")?;
        let mut hash = Sha256::new();
        for start in (0x2800..code_end).step_by(27 * 32) {
            let message = format!(
                "Checking AK820 firmware… {}%",
                (start - 0x2800) * 100 / (code_end - 0x2800)
            );
            hash.update(self.ak820_read_rom_checked(
                start,
                (code_end - start).min(27 * 32),
                || progress(&message).map_err(anyhow::Error::msg),
            )?);
        }
        let digest: [u8; 32] = hash.finalize().into();
        ensure!(
            parsed.code_sha256 == digest && expected == source.code,
            "AK820 CODE differs from the catalog or manifest; settings remain read-only"
        );
        Ok(source)
    }

    /// Read-only bootstrap. An unhealthy snapshot is returned for diagnosis,
    /// with no ordinary getters; the caller must keep that session stopped.
    #[cfg(any(feature = "mcp", test))]
    pub(crate) fn ak820_diagnostic_bootstrap(
        &self,
        cancel: &AtomicBool,
    ) -> Result<(
        crate::ak820_update::Source,
        crate::ak820_diagnostics::Status,
    )> {
        ensure!(self.ak820.is_some(), "Not an AK820 connection");
        ensure!(
            self.ak820_failure().is_none(),
            "AK820 diagnostic session is stopped"
        );
        let started = std::time::Instant::now();
        let boundary = || -> Result<(), String> {
            if cancel.load(Ordering::Acquire) {
                return Err("AK820 diagnostic operation cancelled".into());
            }
            if started.elapsed() > std::time::Duration::from_secs(120) {
                return Err("AK820 diagnostic identity deadline exceeded".into());
            }
            Ok(())
        };
        let result = (|| {
            let image = self.ak820_identify_code(|_| boundary())?;
            self.ak820_set_source(image.clone());
            boundary().map_err(anyhow::Error::msg)?;
            let status = self.ak820_diagnostic_status()?;
            if status.ensure_ready().is_err() {
                return Ok((image, status));
            }
            boundary().map_err(anyhow::Error::msg)?;
            ensure!(
                self.get_protocol_version()? == 9,
                "Unknown AK820 VIA protocol"
            );
            boundary().map_err(anyhow::Error::msg)?;
            // Recheck before each ordinary group; a dirty status must never be
            // consumed by a getter that can enter the firmware NVM batching.
            let status = self.ak820_diagnostic_status()?;
            if status.ensure_ready().is_err() {
                return Ok((image, status));
            }
            ensure!(
                self.get_keyboard_id()? == (6, crate::ak820::VIAL_UID),
                "Unknown AK820 Vial identity"
            );
            boundary().map_err(anyhow::Error::msg)?;
            Ok((image, self.ak820_diagnostic_status()?))
        })();
        if let Err(error) = &result {
            self.ak820_fail(error);
        }
        result
    }

    #[cfg(any(feature = "mcp", test))]
    pub(crate) fn ak820_diagnostic_status(&self) -> Result<crate::ak820_diagnostics::Status> {
        ensure!(
            self.ak820_update_source().is_some()
                || matches!(self.ak820_image(), Some(ImageContract::CurrentMain)),
            "FD01 diagnostics require an exact image with a reviewed contract"
        );
        ensure!(
            self.ak820_failure().is_none(),
            "AK820 diagnostic session is stopped"
        );
        let result = self
            .usb_send(&[0xfd, 1])
            .and_then(|reply| crate::ak820_diagnostics::Status::decode(&reply));
        if let Err(error) = &result {
            self.ak820_fail(error);
        }
        result
    }

    fn rgb_packet(mode: u16, speed: u8, hue: u8, saturation: u8, brightness: u8) -> [u8; MSG_LEN] {
        let mut p = [0; MSG_LEN];
        p[..2].copy_from_slice(&[7, 0x41]);
        p[2..4].copy_from_slice(&mode.to_le_bytes());
        p[4..8].copy_from_slice(&[speed, hue, saturation, brightness]);
        p
    }

    pub(crate) fn ak820_validate_rgb_image(
        image: ImageContract,
        mode: u16,
        speed: u8,
        hue: u8,
        saturation: u8,
        brightness: u8,
        save: bool,
    ) -> Result<()> {
        ensure!(
            allowed_request(
                &Self::rgb_packet(mode, speed, hue, saturation, brightness),
                Some(image)
            )?,
            "RGB SET is not admitted"
        );
        if save {
            ensure!(
                allowed_request(&padded_request(&[9]), Some(image))?,
                "RGB SAVE is not admitted"
            );
        }
        Ok(())
    }

    pub(crate) fn ak820_prevalidate_rgb(
        &self,
        mode: u16,
        speed: u8,
        hue: u8,
        saturation: u8,
        brightness: u8,
        save: bool,
    ) -> Result<()> {
        ensure!(
            self.read_only.is_none(),
            "Read-only HID session refused RGB write"
        );
        let state = self
            .ak820
            .as_ref()
            .context("AK820 identity is not verified")?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ensure!(state.failure.is_none(), "AK820 operation stopped");
        ensure!(
            state.loaded,
            "AK820 settings remain read-only until the complete device state is read"
        );
        let image = state.image.context("AK820 image is not verified")?;
        let allowed = state.permits_settings();
        validate_request(
            &Self::rgb_packet(mode, speed, hue, saturation, brightness),
            Some(image),
            allowed,
        )?;
        if save {
            validate_request(&padded_request(&[9]), Some(image), allowed)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ak820_set_rgb_guarded(
        &self,
        mode: u16,
        speed: u8,
        hue: u8,
        saturation: u8,
        brightness: u8,
        save: bool,
        cancel: &AtomicBool,
    ) -> Result<()> {
        self.ak820_prevalidate_rgb(mode, speed, hue, saturation, brightness, save)?;
        let packet = Self::rgb_packet(mode, speed, hue, saturation, brightness);
        let send = |data: &[u8]| match &self.read_only {
            Some(session) => session.send(data, || self.ak820_send_cancellable(data, Some(cancel))),
            None => self.ak820_send_cancellable(data, Some(cancel)),
        };
        send(&packet)?;
        if save {
            send(&[9])?;
        }
        Ok(())
    }

    pub(super) fn ak820_send_or_passthrough(&self, data: &[u8]) -> Result<[u8; MSG_LEN]> {
        self.ak820_send_cancellable(data, None)
    }

    /// Undo and redo submit both values to the same serialized transport.
    /// Always verify the addressed source after the storage check, adjacent
    /// to the setter. The normal setter still verifies the full readback.
    pub(crate) fn ak820_replace_assignment(
        &self,
        layer: u8,
        slot: crate::ak820::AssignmentSlot,
        expected: u16,
        replacement: u16,
        cancel: &AtomicBool,
    ) -> Result<()> {
        use crate::ak820::AssignmentSlot;
        ensure!(
            self.ak820_saved_writes_allowed(),
            "AK820 history requires a verified writable keyboard"
        );
        ensure!(expected != replacement, "Empty AK820 assignment change");
        self.validate_vial_magic_keycode(replacement)?;
        let [hi, lo] = replacement.to_be_bytes();
        let data = match slot {
            AssignmentSlot::Key { row, col } => [5, layer, row, col, hi, lo, 0],
            AssignmentSlot::Encoder { index, direction } => {
                [0xfe, 4, layer, index, direction, hi, lo]
            }
        };
        self.ak820_checked_send(&data, Some(cancel), Some(expected))?;
        Ok(())
    }

    fn ak820_send_cancellable(
        &self,
        data: &[u8],
        cancel: Option<&AtomicBool>,
    ) -> Result<[u8; MSG_LEN]> {
        self.ak820_checked_send(data, cancel, None)
    }

    fn ak820_checked_send(
        &self,
        data: &[u8],
        cancel: Option<&AtomicBool>,
        expected_assignment: Option<u16>,
    ) -> Result<[u8; MSG_LEN]> {
        let Some(state) = &self.ak820 else {
            ensure!(
                expected_assignment.is_none(),
                "History requires an AK820 session"
            );
            return self.usb_send_traced(data);
        };
        ensure!(
            !data.is_empty() && data.len() <= MSG_LEN,
            "Malformed AK820 HID request"
        );
        let p = padded_request(data);
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(reason) = &state.failure {
            bail!("AK820 operation stopped: {reason}. Select Read settings again before editing");
        }
        let write = validate_request(&p, state.image, state.permits_settings())?;
        if expected_assignment.is_some() {
            ensure!(
                state.image == Some(ImageContract::CurrentMain)
                    && self.read_only.is_none()
                    && write
                    && matches!((p[0], p[1]), (5, _) | (0xfe, 4)),
                "Invalid AK820 assignment history request"
            );
        }
        if write {
            // Only already validated, non-lighting requests may run in a frame gap.
            if state.shared_frame_gap {
                ensure!(
                    matches!(p[0], 0x03 | 0x05 | 0x0F | 0xFD | 0xFE),
                    "Lighting is active"
                );
            } else {
                state.rgb_owner = None;
            }
            ensure!(
                state.image.is_some() && state.loaded,
                "AK820 settings remain read-only until the complete device state is read"
            );
        }
        let send = |data: &[u8]| {
            ensure!(
                !cancel.is_some_and(|flag| flag.load(Ordering::Acquire)),
                "AK820 operation cancelled; state may be uncertain"
            );
            self.usb_send_traced(data)
        };
        let operation = (|| {
            let unlock = p[0] == 0xFE && (6..=8).contains(&p[1]);
            if write && !unlock {
                storage_ready(&send(&[0xFD, 1])?)?;
            }
            let expected_nvm = if write && typed_setter(&p) {
                let image = state.image.context("AK820 image is not verified")?;
                let before = self.ak820_read_rom_traced(storage::START, storage::SIZE)?;
                let candidate = typed_candidate(&p, image, &before)?;
                // FD24 also applies the saved default to RAM after a temporary
                // DF switch. The device skips the page write for an equal mask.
                let apply_layer = p[..4] == [0xfd, 11, 24, 0];
                if candidate == before && !apply_layer {
                    // An unchanged effective value must not materialize blank
                    // default storage or wear flash. No setter was sent.
                    let mut unchanged = p;
                    unchanged[0] = 0;
                    return Ok(unchanged);
                }
                Some(candidate)
            } else {
                None
            };
            if let Some(expected) = expected_assignment {
                let current = if p[0] == 5 {
                    read_assignment_key(&p, expected.to_be_bytes(), send)?
                } else {
                    read_assignment_encoder(&p, send)?
                };
                ensure!(
                    current == expected.to_be_bytes(),
                    "AK820 assignment changed since the edit"
                );
            }
            let reply = send(data)?;
            if !super::response_matches_command(data, &reply) {
                bail!("AK820 reply does not match the request");
            }
            if state.image == Some(ImageContract::CurrentMain)
                && p[0] == 0xfe
                && (5..=8).contains(&p[1])
            {
                validate_unlock_reply(p[1], &reply)?;
            }
            if write {
                self.ak820_verify_write_cancellable(&p, &reply, state.image.unwrap(), cancel)?;
                if !unlock {
                    storage_ready(&send(&[0xFD, 1])?)?;
                }
                if let Some(expected) = expected_nvm {
                    let actual = self.ak820_read_rom_traced(storage::START, storage::SIZE)?;
                    ensure!(
                        actual == expected,
                        "AK820 full NVM readback differs after module setting; operation stopped"
                    );
                }
            }
            ensure!(
                !cancel.is_some_and(|flag| flag.load(Ordering::Acquire)),
                "AK820 operation cancelled; state may be uncertain"
            );
            Ok(reply)
        })();
        if let Err(error) = &operation {
            state.failure = Some(format!("{error:#}"));
        }
        operation
    }

    /// Internal ROM reader used while the session lock is held. It cannot
    /// recurse through usb_send or perform a mutation.
    fn ak820_read_rom_traced(&self, start: usize, length: usize) -> Result<Vec<u8>> {
        ensure!(
            start <= 65536 && length <= 65536 - start,
            "Invalid ROM range"
        );
        let mut data = Vec::with_capacity(length);
        while data.len() < length {
            let at = start + data.len();
            let count = (length - data.len()).min(27);
            let request = [0xFD, 0, (at >> 8) as u8, at as u8, count as u8];
            let reply = self.usb_send_traced(&request)?;
            ensure!(reply[..5] == request, "AK820 ROM reply range differs");
            data.extend_from_slice(&reply[5..5 + count]);
        }
        Ok(data)
    }

    fn ak820_verify_write(
        &self,
        p: &[u8; MSG_LEN],
        reply: &[u8; MSG_LEN],
        image: ImageContract,
    ) -> Result<()> {
        self.ak820_verify_write_cancellable(p, reply, image, None)
    }

    fn ak820_verify_write_cancellable(
        &self,
        p: &[u8; MSG_LEN],
        reply: &[u8; MSG_LEN],
        image: ImageContract,
        cancel: Option<&AtomicBool>,
    ) -> Result<()> {
        let send = |data: &[u8]| {
            ensure!(
                !cancel.is_some_and(|flag| flag.load(Ordering::Acquire)),
                "AK820 operation cancelled; state may be uncertain"
            );
            self.usb_send_traced(data)
        };
        match (p[0], p[1]) {
            (0x03, 2) => {
                ensure!(reply == p, "AK820 layout setter was rejected");
                let actual = self.usb_send_traced(&[2, 2])?;
                ensure!(
                    actual[..6] == [2, 2, p[2], p[3], p[4], p[5]],
                    "AK820 layout readback differs"
                );
            }
            (0x05, _) => {
                ensure!(reply == p, "AK820 key setter was rejected");
                let expected = [p[4], p[5]];
                ensure!(
                    read_assignment_key(p, expected, send)? == expected,
                    "AK820 key readback differs"
                );
            }
            (0xFE, 4) => {
                ensure!(reply == p, "AK820 encoder setter was rejected");
                ensure!(
                    read_assignment_encoder(p, send)? == p[5..7],
                    "AK820 encoder readback differs"
                );
            }
            (0xFD | 0xFE, 11) => {
                ensure!(
                    reply[0] == 0 && reply[1..] == p[1..],
                    "AK820 setting was rejected"
                );
                let id = image
                    .setting_key(p[0], u16::from_le_bytes([p[2], p[3]]))
                    .context("Unknown settings namespace")?;
                let request = image
                    .setting_get(id)
                    .context("Unknown settings namespace")?;
                let actual = send(&request)?;
                ensure!(
                    image.setting_value(id, &actual) == Some(u16::from_le_bytes([p[4], p[5]])),
                    "AK820 QMK setting readback differs"
                );
            }
            (0xFE, 13) => {
                ensure!(
                    reply[0] == 0 && reply[1..] == p[1..],
                    "AK820 dynamic entry setter was rejected"
                );
                let actual = self.usb_send_traced(&[0xFE, 13, p[2] - 1, p[3]])?;
                ensure!(
                    actual[0] == 0
                        && actual[1..11] == p[4..14]
                        && actual[11..].iter().all(|&b| b == 0),
                    "AK820 dynamic entry readback differs"
                );
            }
            (0x07, 0x41) => {
                ensure!(reply == p, "AK820 RGB setter was rejected");
                let actual = send(&[8, 0x41])?;
                ensure!(
                    actual[..2] == [8, 0x41] && actual[2..8] == p[2..8],
                    "AK820 RGB readback differs"
                );
            }
            (0x09, _) => {
                ensure!(reply == p, "AK820 RGB save was rejected");
                let actual = send(&[8, 0x41])?;
                ensure!(actual[..2] == [8, 0x41], "AK820 RGB readback reply differs");
                let saved = send(&[0xFD, 0, 0xD7, 0x18, 8])?;
                ensure!(
                    saved[..5] == [0xFD, 0, 0xD7, 0x18, 8],
                    "AK820 saved RGB reply differs"
                );
                let raw = &saved[5..13];
                ensure!(
                    raw[0] & 3 <= 1 && raw[3] <= 160,
                    "AK820 saved RGB configuration is invalid"
                );
                let selected = image
                    .saved_rgb_mode(raw[0] >> 2)
                    .context("AK820 saved RGB mode is invalid")?;
                let effective = if raw[0] & 3 == 0 { 0 } else { selected };
                ensure!(
                    actual[..8] == [8, 0x41, effective, 0, raw[4], raw[1], raw[2], raw[3]],
                    "AK820 saved RGB settings differ from the current state"
                );
            }
            (0x0F, _) => ensure!(reply == p, "AK820 macro setter was rejected"),
            (0xFE, 6..=8) => {}
            _ => bail!("Unverified AK820 setter"),
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn test_ak820_device(ready: bool) -> (Self, super::TestHidRecorder) {
        let (mut hid, recorder) = Self::test_device();
        hid.ak820 = Some(Box::new(std::sync::Mutex::new(Ak820Session {
            source: None,
            image: ready.then_some(ImageContract::Alpha3),
            loaded: ready,
            interrupted_macros: None,
            failure: None,
            rgb_owner: None,
            shared_frame_gap: false,
        })));
        (hid, recorder)
    }

    #[cfg(all(test, feature = "mcp"))]
    pub(crate) fn test_read_only_ak820_device() -> (Self, super::TestHidRecorder) {
        let (mut hid, recorder) = Self::test_ak820_device(false);
        hid.read_only = Some(super::ReadOnlyHidSession::default());
        (hid, recorder)
    }

    #[cfg(test)]
    pub(crate) fn test_scripted_settings_transport() -> (Self, super::TestHidRecorder) {
        Self::test_loaded_ak820_image(ImageContract::CurrentMain)
    }

    #[cfg(test)]
    pub(crate) fn test_verified_ak820_device() -> (Self, super::TestHidRecorder) {
        let (hid, recorder) = Self::test_ak820_device(false);
        hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(ImageContract::Alpha3);
        (hid, recorder)
    }

    #[cfg(test)]
    pub(crate) fn test_beta2_ak820_device(
        profile: crate::app::ak820_profile::ProfileId,
        ready: bool,
    ) -> (Self, super::TestHidRecorder) {
        let (hid, recorder) = Self::test_ak820_device(ready);
        hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(ImageContract::Beta2(profile));
        (hid, recorder)
    }

    #[cfg(test)]
    pub(crate) fn test_preverified_ak820_image(
        image: ImageContract,
    ) -> (Self, super::TestHidRecorder) {
        let (hid, recorder) = Self::test_ak820_device(false);
        hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(image);
        (hid, recorder)
    }

    #[cfg(test)]
    pub(crate) fn test_set_update_source(&self, source: crate::ak820_update::Source) {
        self.ak820_set_source(source);
    }

    #[cfg(test)]
    pub(crate) fn test_loaded_ak820_image(image: ImageContract) -> (Self, super::TestHidRecorder) {
        let (hid, recorder) = Self::test_ak820_device(true);
        hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(image);
        if image == ImageContract::CurrentMain {
            hid.ak820_set_source(crate::ak820_update::Source::current());
        }
        (hid, recorder)
    }

    #[cfg(test)]
    pub(crate) fn test_beta3_ak820_device(
        profile: crate::app::ak820_profile::ProfileId,
        ready: bool,
    ) -> (Self, super::TestHidRecorder) {
        let (hid, recorder) = Self::test_ak820_device(ready);
        hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(ImageContract::Beta3(profile));
        (hid, recorder)
    }
}

#[cfg(test)]
#[path = "hid_ak820_tests.rs"]
mod transaction_tests;
#[cfg(test)]
pub(crate) use transaction_tests::exercise_update_connection;

#[cfg(test)]
mod settings_write_policy_tests {
    use super::*;

    #[test]
    fn update_waits_for_rgb_token_but_a_stopped_scene_cannot_permanently_block_it() {
        let (hid, log) = HidDevice::test_ak820_device(true);
        let mut state = hid.ak820.as_ref().unwrap().lock().unwrap();
        assert!(state.rgb_released());
        let owner = std::sync::Arc::new(());
        state.rgb_owner = Some(owner.clone());
        assert!(!state.rgb_released());
        drop(owner);
        assert!(state.rgb_released());
        assert!(log.requests().is_empty());
    }

    #[test]
    fn beta5_stale_rgb_restore_never_sends_packets() {
        let (hid, log) = HidDevice::test_ak820_device(true);
        let owner = std::sync::Arc::new(());
        let image = ImageContract::Beta5(crate::app::ak820_profile::ProfileId::Main);
        {
            let mut state = hid.ak820.as_ref().unwrap().lock().unwrap();
            state.image = Some(image);
            state.rgb_owner = Some(owner.clone());
        }
        let stream = Ak820RgbStream {
            mode: [0; MSG_LEN],
            previous: Some([0; MSG_LEN]),
            image,
            owner,
            direct_previous: None,
            direct_generation: None,
            displayed: None,
        };
        assert_eq!(
            hid.ak820_restore_rgb_stream(&stream, &AtomicBool::new(false))
                .unwrap(),
            Ak820RgbRestoreResult::OwnershipLost
        );
        assert!(log.requests().is_empty());
    }

    #[test]
    fn current_v4_routes_settings_by_namespace_before_device_io() {
        let current = Some(ImageContract::CurrentMain);
        for id in 0u8..=28 {
            for prefix in [0xFD, 0xFE] {
                let valid = matches!(
                    (prefix, id),
                    (0xFD, 22..=25) | (0xFE, 1..=7 | 9..=27)
                );
                let read = padded_request(&[prefix, 10, id, 0]);
                let write = padded_request(&[prefix, 11, id, 0, 1]);
                assert_eq!(
                    allowed_request(&read, current).ok(),
                    valid.then_some(false),
                    "get {prefix:x} {id}"
                );
                assert_eq!(allowed_request(&write, current).ok(), valid.then_some(true));
                assert!(validate_request(&write, current, false).is_err());
                assert_eq!(
                    validate_request(&write, current, true).ok(),
                    valid.then_some(true),
                    "model {prefix:x} {id}"
                );
                assert!(allowed_request(&read, None).is_err());
                for at in [3, 4, 31] {
                    let mut bad = read;
                    bad[at] = 1;
                    assert!(allowed_request(&bad, current).is_err());
                }
            }
        }
        for raw in [
            [0xfd, 11, 22, 0, 2, 0],
            [0xfd, 11, 22, 0, 0, 1],
            [0xfd, 11, 23, 0, 0, 0],
            [0xfe, 11, 3, 0, 128, 0],
            [0xfe, 11, 6, 0, 0x61, 0xea],
        ] {
            assert!(validate_request(&padded_request(&raw), current, true).is_err());
        }
    }

    #[test]
    fn beta4_release_metadata_never_authorizes_hid_writes() {
        let image = ImageContract::Beta4(crate::app::ak820_profile::ProfileId::Main);
        for packet in [
            [0xFE, 11, 1, 0, 2, 0], // persisted setting write
            [0x05, 0, 0, 0, 0, 4],  // keymap write
        ] {
            let mut request = [0; MSG_LEN];
            request[..packet.len()].copy_from_slice(&packet);
            assert!(allowed_request(&request, Some(image)).is_err());
        }
        let mut read = [0; MSG_LEN];
        read[..4].copy_from_slice(&[0xFE, 10, 22, 0]);
        assert!(!allowed_request(&read, Some(image)).unwrap());
    }

    #[test]
    fn beta5_write_requests_are_blocked_for_every_profile() {
        for row in &crate::app::ak820_profile::beta5_firmware_matrix().profiles {
            let image = ImageContract::Beta5(row.profile);
            for packet in [[0xFE, 11, 1, 0, 2, 0], [0x05, 0, 0, 0, 0, 4]] {
                let mut request = [0; MSG_LEN];
                request[..packet.len()].copy_from_slice(&packet);
                assert!(allowed_request(&request, Some(image)).is_err());
            }
        }
    }
}

#[cfg(test)]
mod os_indicator_tests {
    use super::*;
    use crate::ak820_os_indicator::Mode;
    use crate::app::ak820_profile::ProfileId;

    #[test]
    fn beta5_transient_commands_do_not_authorize_saved_writes() {
        let profiles = &crate::app::ak820_profile::beta5_firmware_matrix().profiles;
        assert_eq!(profiles.len(), 10);
        for row in profiles {
            let (hid, log) = HidDevice::test_ak820_device(true);
            let image = ImageContract::Beta5(row.profile);
            hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(image);
            assert!(!hid.ak820_saved_writes_allowed());
            log.respond_by(|p| {
                let mut reply = [0; MSG_LEN];
                if p[0] == 0xfd {
                    reply[..10].copy_from_slice(&[0xfd, 2, 1, 0, p[4], 0xa8, 0xb8, 0x0b, 0, 0x10]);
                }
                Some(Ok(reply))
            });
            hid.unlock_start().unwrap();
            hid.unlock_poll_guarded(|| Ok(())).unwrap();
            hid.lock().unwrap();
            if image == ImageContract::CurrentMain && image.has_feature("os-indicators") {
                hid.ak820_os_indicator_set(Mode::On).unwrap();
            } else {
                assert!(hid.ak820_os_indicator_set(Mode::On).is_err());
            }
            assert!(hid.set_keycode(0, 0, 0, 4).is_err());
            let requests = log.requests();
            assert_eq!(
                requests.len(),
                3 + usize::from(
                    image == ImageContract::CurrentMain && image.has_feature("os-indicators")
                )
            );
            assert_eq!(&requests[0][..2], &[0xfe, 6]);
            assert_eq!(&requests[1][..2], &[0xfe, 7]);
            assert_eq!(&requests[2][..2], &[0xfe, 8]);
        }
    }

    #[test]
    fn transient_commands_require_healthy_verified_owner() {
        for variant in 0..4 {
            let (mut hid, log) = HidDevice::test_ak820_device(true);
            {
                let mut state = hid.ak820.as_ref().unwrap().lock().unwrap();
                state.image = Some(ImageContract::Beta5(ProfileId::Main));
                match variant {
                    0 => state.image = None,
                    1 => state.loaded = false,
                    2 => state.failure = Some("failed".into()),
                    _ => {}
                }
            }
            if variant == 3 {
                hid.read_only = Some(super::super::ReadOnlyHidSession::default());
            }
            assert!(hid.unlock_start().is_err());
            assert!(hid.ak820_os_indicator_set(Mode::On).is_err());
            assert!(!hid.ak820_saved_writes_allowed());
            assert!(log.requests().is_empty());
        }
    }

    #[test]
    fn fd02_has_one_exchange_and_never_touches_nvm() {
        let (hid, log) =
            HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        log.respond_by(|p| {
            let mut reply = [0; 32];
            reply[..10].copy_from_slice(&[0xfd, 2, 1, 0, p[4], 0xa8, 0xb8, 0x0b, 0, 0x10]);
            Some(Ok(reply))
        });
        for mode in [Mode::Off, Mode::On, Mode::Breathing, Mode::Normal] {
            hid.ak820_os_indicator_set(mode).unwrap();
        }
        let requests = log.requests();
        assert_eq!(requests.len(), 4);
        assert!(requests.iter().all(|p| p[..4] == [0xfd, 2, 1, 1]));
        assert!(hid.ak820_editing_ready());
    }

    #[test]
    fn fd02_language_only_requires_the_reviewed_image_and_never_uses_saved_settings() {
        let settings = crate::ak820_os_indicator::Settings {
            sync_caps_word: true,
            ..Default::default()
        };
        let en = settings.test_lease(Some("en"));
        let ru = settings.test_lease(Some("ru"));
        let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
        log.respond_by(|p| {
            let mut reply = [0; 32];
            reply[..10].copy_from_slice(&[0xfd, 2, 2, 0, p[4], 0xa8, 0xb8, 0x0b, 0, 0x10]);
            Some(Ok(reply))
        });
        if crate::ak820_current::CAPS_WORD_SYNC {
            for lease in [en, ru, ru.release()] {
                hid.ak820_os_indicator_set(lease).unwrap();
            }
            let sent = log.requests();
            assert_eq!(sent.len(), 3);
            for (p, value) in sent.iter().zip([4, 8, 0]) {
                assert_eq!(&p[..6], &[0xfd, 2, 2, 1, value, 0xa8]);
                assert!(p[6..].iter().all(|&b| b == 0));
            }
        } else {
            assert!(hid.ak820_os_indicator_set(ru).is_err());
            assert!(log.requests().is_empty());
        }
        assert!(hid.ak820_editing_ready());
        for row in &crate::app::ak820_profile::beta5_firmware_matrix().profiles {
            let (old, log) = HidDevice::test_loaded_ak820_image(ImageContract::Beta5(row.profile));
            assert!(old.ak820_os_indicator_set(ru).is_err());
            assert!(log.requests().is_empty());
        }
    }

    #[test]
    fn fd02_bad_reply_latches_without_retry_or_next_refresh() {
        let (hid, log) =
            HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        log.respond_by(|_| Some(Ok([0; 32])));
        assert!(hid.ak820_os_indicator_set(Mode::On).is_err());
        assert!(hid.ak820_os_indicator_set(Mode::Normal).is_err());
        assert_eq!(log.requests().len(), 1);
        assert!(!hid.ak820_editing_ready());
    }

    #[test]
    fn fd02_requires_full_load_and_refuses_read_only_without_packets() {
        let (mut hid, log) = HidDevice::test_beta2_ak820_device(ProfileId::Main, false);
        assert!(hid.ak820_os_indicator_set(Mode::On).is_err());
        assert!(log.requests().is_empty());
        hid.ak820.as_ref().unwrap().lock().unwrap().loaded = true;
        hid.read_only = Some(super::super::ReadOnlyHidSession::default());
        assert!(hid.ak820_os_indicator_set(Mode::On).is_err());
        assert!(log.requests().is_empty());
    }
}

#[cfg(test)]
#[path = "hid_ak820_beta2_tests.rs"]
mod beta2_transaction_tests;
#[cfg(test)]
pub(crate) use beta2_transaction_tests::qsid_transaction;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_unlock_rejects_bad_keys_counters_and_acknowledgements_until_reread() {
        let mut locked = [0xff; MSG_LEN];
        locked[..6].copy_from_slice(&[0, 0, 0, 0, 0, 5]);
        for (op, valid) in [
            (5, locked),
            (6, padded_request(&[0xfe, 6])),
            (7, padded_request(&[0, 1, 30])),
            (7, padded_request(&[1, 0, 0])),
            (8, padded_request(&[0xfe, 8])),
        ] {
            let request = [0xfe, op];
            let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
            log.respond_by(move |_| Some(Ok(valid)));
            assert_eq!(hid.usb_send(&request).unwrap(), valid);
            for offset in [2, 5, 31] {
                let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
                let mut bad = valid;
                bad[offset] ^= 0x80;
                log.respond_by(move |_| Some(Ok(bad)));
                assert!(hid.usb_send(&request).is_err());
                assert!(hid.usb_send(&request).is_err());
                assert_eq!(log.requests().len(), 1);
            }
        }
    }

    fn ready() -> [u8; 32] {
        let mut r = [0; 32];
        r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]);
        r
    }

    #[test]
    fn capture_decoder_uses_exact_release_and_rejects_untrusted_rom() {
        let rom = vec![0; 65536];
        let nvm = &rom[storage::RANGE];
        for row in crate::app::ak820_profile::profiles() {
            for image in [
                ImageContract::Beta2(row.profile),
                ImageContract::Beta3(row.profile),
                ImageContract::Beta4(row.profile),
                ImageContract::Beta5(row.profile),
            ] {
                let error = capture_decode_rom(image, &rom, nvm)
                    .unwrap_err()
                    .to_string();
                assert!(
                    error.contains("Unknown settings image"),
                    "{image:?}: {error}"
                );
                assert!(capture_decode_rom(image, &rom[..100], nvm).is_err());
            }
        }
        assert!(capture_decode_rom(ImageContract::Alpha3, &rom, nvm).is_err());
        assert!(capture_decode_rom(ImageContract::CurrentMain, &rom, nvm)
            .unwrap_err()
            .to_string()
            .contains("protected"));
    }

    #[test]
    fn macros_reject_incomplete_oversized_and_binary_zero_operands() {
        assert_eq!(macro_stream_length(&[0; 16]).unwrap(), 16);
        assert!(macro_stream_length(&[0; 15]).is_err());
        assert!(macro_stream_length(&[0; 8193]).is_err());
        let mut bytes = vec![1, 5, 0, 4];
        bytes.extend([0; 16]);
        assert!(macro_stream_length(&bytes).is_err());
        bytes[2] = 1;
        assert!(macro_stream_length(&bytes).is_ok());
    }

    #[test]
    fn unknown_session_cannot_write_or_share_host_output() {
        let (hid, log) = HidDevice::test_ak820_device(false);
        assert!(hid.set_keycode(0, 0, 0, 4).is_err());
        assert!(hid.write_output_report(&[0xAF]).is_err());
        assert!(hid.shared_output().is_none());
        assert!(log.requests().is_empty());
    }

    #[test]
    fn verified_image_stays_read_only_until_settings_are_loaded() {
        let (hid, log) = HidDevice::test_verified_ak820_device();
        assert!(!hid.ak820_editing_ready());
        assert!(hid.set_keycode(0, 0, 0, 4).is_err());
        assert!(log.requests().is_empty());
        hid.ak820_enable_settings().unwrap();
        assert!(hid.ak820_editing_ready());
    }

    #[test]
    fn mismatch_latches_and_never_retries_or_writes_next_key() {
        let (hid, log) = HidDevice::test_scripted_settings_transport();
        log.respond_by(|p| {
            Some(Ok(if p[0] == 0xFD {
                ready()
            } else if p[0] == 4 {
                let mut r = *p;
                r[5] = 5;
                r
            } else {
                *p
            }))
        });
        assert!(hid.set_keycode(0, 0, 0, 4).is_err());
        let before = log.requests().len();
        assert!(hid.set_keycode(0, 0, 1, 5).is_err());
        assert_eq!(log.requests().len(), before);
        assert_eq!(log.requests().iter().filter(|p| p[0] == 5).count(), 1);
        assert_eq!(log.requests().iter().filter(|p| p[0] == 4).count(), 1);
    }

    #[test]
    fn failed_storage_blocks_the_first_setter() {
        let (hid, log) = HidDevice::test_scripted_settings_transport();
        let mut failed = ready();
        failed[4] = 1;
        log.respond_by(move |_| Some(Ok(failed)));
        assert!(hid.set_encoder(0, 0, 1, 4).is_err());
        assert_eq!(log.requests().len(), 1);
        assert_eq!(log.requests()[0][..2], [0xFD, 1]);
    }

    #[test]
    fn unsupported_commands_never_reach_transport() {
        let (hid, log) = HidDevice::test_ak820_device(true);
        for p in [
            &[0x0B][..],
            &[0x0A],
            &[0xFE, 0x0B, 1],
            &[0x03, 1],
            &[0xFE, 4, 6, 0, 0, 0, 4],
        ] {
            assert!(hid.usb_send(p).is_err());
        }
        assert!(log.requests().is_empty());
    }

    #[test]
    fn every_ak820_request_has_one_transport_attempt() {
        for p in [
            &[0x05][..],
            &[0x0F],
            &[0x07],
            &[0x09],
            &[0xFE, 4],
            &[0xFD, 0],
            &[0x11],
        ] {
            assert_eq!(
                super::super::usb_send_max_attempts(super::super::HidTransport::Ak820Usb, p),
                1
            );
        }
    }
}

#[cfg(test)]
#[path = "hid_ak820_backup_tests.rs"]
pub(crate) mod backup_tests;

#[cfg(all(test, feature = "mcp", target_os = "linux"))]
#[path = "hid_ak820_factory_tests.rs"]
pub(crate) mod factory_tests;

#[path = "ak820_restore_executor.rs"]
mod restore_executor;

#[path = "hid_ak820_install.rs"]
mod install;
pub(crate) use install::oem;
#[cfg(test)]
pub(crate) use install::exercise_install_wire;
#[cfg(any(not(test), unix))]
pub(crate) use install::usb_port;
#[cfg(not(test))]
pub(crate) use install::InstallUsb;
#[cfg(any(not(test), feature = "mcp"))]
pub(crate) use install::WireCommand;
