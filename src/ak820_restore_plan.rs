// SPDX-License-Identifier: GPL-2.0-or-later
//! Offline restore planning from pinned settings_backup.py/settings_workflow.py.
//! No transport or execution API. A successful plan grants no write permission.
use crate::ak820_settings_backup::{
    canonical, macro_chunks, rgb_wire, rgb_wire_for_profile, sha256, transition_allowed,
    translate_rgb, BackupResult, ImageIdentity, ValidatedArchive,
};
use crate::ak820_settings_model::{settings_from_nvm, validate_nvm};
use crate::ak820_storage as storage;
use crate::ak820_typed_storage::{slot_offset, Extensions, QmkSettings, SCHEMA};
#[cfg(test)]
use crate::app::ak820_profile::matrix_profile;
use crate::app::ak820_profile::{KeycodeSource, ProfileId};
use serde_json::{json, Value};

/// The same set of affected sections is shown in the desktop confirmation
/// and returned by MCP. No key assignments or macro contents leave the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SettingsSection {
    Keys,
    Encoder,
    Layout,
    Macros,
    Combos,
    Settings,
    TapDance,
    KeyOverrides,
    AltRepeat,
    Lighting,
    LightingPreview,
}

/// The executor checks these requirements again before a live operation.
/// Owned values are exposed only by shared reference, including on every setter.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RestorePrecondition {
    InterruptedMacroUpload,
    FactoryDefaults {
        sha256: String,
    },
    PinnedSource {
        archive_manifest_sha256: String,
        identity: ImageIdentity,
        nvm: Vec<u8>,
    },
    SelectedTarget {
        profile: ProfileId,
        identity: ImageIdentity,
        nvm: Vec<u8>,
    },
    RevalidateSourceBeforeFirstSetter,
    FreshPhysicalUnlockAfterPlanning {
        reject_preexisting_unlock: bool,
    },
    FreshUnlockedStatusBeforeEachSetter,
    MatchingAckAndReadbackBeforeNextSetter,
    StopOnTimeoutStorageFaultDisconnectOrMismatch,
    DiscoveredComboCount {
        expected: usize,
    },
    QueriedActiveQsid {
        expected: Vec<u16>,
    },
    FinalGetterReconciliation,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ReadExpectation {
    Getter {
        command: &'static str,
        arguments: Value,
        expected: Value,
    },
    NvmRange {
        offset: usize,
        expected: Vec<u8>,
    },
    FullNvm(Vec<u8>),
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RestoreStep {
    command: &'static str,
    arguments: Value,
    expectations: Vec<ReadExpectation>,
    preconditions: Vec<RestorePrecondition>,
}
impl RestoreStep {
    #[cfg(test)]
    pub(crate) fn preconditions(&self) -> &[RestorePrecondition] {
        &self.preconditions
    }
    pub(crate) fn command(&self) -> &'static str {
        self.command
    }
    pub(crate) fn arguments(&self) -> &Value {
        &self.arguments
    }
    pub(crate) fn expectations(&self) -> &[ReadExpectation] {
        &self.expectations
    }
}
/// Owned snapshots and steps have read-only accessors. Each setter requires a
/// matching ACK and a fresh unlocked status before it. Any failure must stop;
/// no retries, reset, rollback, command replay or physical I/O are modeled here.
#[derive(Debug)]
pub(crate) struct RestorePlan {
    source: ImageIdentity,
    target: ImageIdentity,
    before: Vec<u8>,
    expected: Vec<u8>,
    steps: Vec<RestoreStep>,
    preconditions: Vec<RestorePrecondition>,
    final_getters: Value,
    final_extensions: Option<Extensions>,
}
impl RestorePlan {
    /// Synthetic UI binding only; this is not a validated or executable plan.
    #[cfg(test)]
    pub(crate) fn untrusted_ui_fixture() -> Self {
        let snapshot = crate::ak820_backup_capture::CapturedBackup::untrusted_ui_fixture();
        Self {
            source: snapshot.identity().clone(),
            target: snapshot.identity().clone(),
            before: snapshot.nvm().to_vec(),
            expected: snapshot.nvm().to_vec(),
            steps: vec![],
            preconditions: vec![],
            final_getters: json!({}),
            final_extensions: None,
        }
    }
    #[cfg(test)]
    pub(crate) fn preconditions(&self) -> &[RestorePrecondition] {
        &self.preconditions
    }
    /// Re-query all supported settings, including unchanged fields, at completion.
    pub(crate) fn final_getters(&self) -> &Value {
        &self.final_getters
    }
    #[cfg(test)]
    pub(crate) fn final_extensions(&self) -> Option<&Extensions> {
        self.final_extensions.as_ref()
    }

    pub(crate) fn source(&self) -> &ImageIdentity {
        &self.source
    }
    pub(crate) fn target(&self) -> &ImageIdentity {
        &self.target
    }
    pub(crate) fn before_nvm(&self) -> &[u8] {
        &self.before
    }
    pub(crate) fn expected_nvm(&self) -> &[u8] {
        &self.expected
    }
    pub(crate) fn changed_sections(&self) -> Vec<SettingsSection> {
        use SettingsSection::*;
        let mut sections = Vec::new();
        let saves_rgb = self.steps.iter().any(|s| s.command == "save_rgb");
        for step in &self.steps {
            let section = match step.command {
                "set_key" => Keys,
                "set_encoder" => Encoder,
                "set_layout_options" => Layout,
                "reset_macros" | "upload_macro_chunk" => Macros,
                "set_combo" => Combos,
                "set_extension" if step.arguments[0] == "tap_dance" => TapDance,
                "set_extension" if step.arguments[0] == "key_overrides" => KeyOverrides,
                "set_extension" if step.arguments[0] == "alt_repeat_keys" => AltRepeat,
                "set_rgb_mode" if !saves_rgb => LightingPreview,
                "set_rgb_mode" | "save_rgb" => Lighting,
                "reset_keymap" => {
                    sections.extend([Keys, Encoder, Combos, TapDance, KeyOverrides, AltRepeat]);
                    Settings
                }
                _ => Settings,
            };
            if !sections.contains(&section) {
                sections.push(section);
            }
        }
        sections
    }
    pub(crate) fn steps(&self) -> &[RestoreStep] {
        &self.steps
    }
    pub(crate) fn final_readback(&self) -> ReadExpectation {
        ReadExpectation::FullNvm(self.expected.clone())
    }
    #[cfg(test)]
    pub(crate) fn requires_fresh_physical_unlock(&self) -> bool {
        true
    }
}
fn require(ok: bool, message: &str) -> BackupResult<()> {
    if ok {
        Ok(())
    } else {
        Err(message.into())
    }
}
fn hex_bytes(value: &Value) -> BackupResult<Vec<u8>> {
    let s = value.as_str().ok_or("Expected hexadecimal string")?;
    require(s.len() % 2 == 0 && s.is_ascii(), "Invalid hexadecimal data")?;
    (0..s.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| "Invalid hexadecimal data".into())
        })
        .collect()
}
fn target_contract(
    profile: ProfileId,
    id: &ImageIdentity,
) -> BackupResult<&'static crate::app::ak820_profile::MatrixProfile> {
    let image = crate::ak820::contract_for_hash(id.schema, &id.code_sha256)
        .ok_or("Unknown exact target image")?;
    require(
        image == crate::ak820::ImageContract::CurrentMain && profile == ProfileId::Main,
        "Expected the current AK820 image",
    )?;
    let row = image
        .matrix_profile()
        .ok_or("Target lacks profile settings contract")?;
    let exact = row
        .settings_identity
        .as_ref()
        .ok_or("Target lacks settings identity")?;
    require(
        row.profile == profile
            && exact.ihx_sha256 == id.ihx_sha256
            && exact.definition_sha256 == id.definition_sha256,
        "Target differs from exact profile identity",
    )?;
    Ok(row)
}
fn source_rgb(raw: &[u8], selected: bool, profile: Option<ProfileId>) -> BackupResult<[u8; 6]> {
    match profile {
        Some(p) => rgb_wire_for_profile(raw, selected, p),
        None => rgb_wire(raw, selected),
    }
}
/// Only the exact current source and target can be modeled offline. Creating
/// this value grants neither archive nor device access.
/// The source NVM is bound again to the archive manifest and derived settings.
/// Target identity/read stability must be independently verified before execution.
pub(crate) fn plan_restore(
    archive: &ValidatedArchive,
    source_nvm: &[u8],
    target_profile: ProfileId,
    target_identity: &ImageIdentity,
    target_nvm: &[u8],
) -> BackupResult<RestorePlan> {
    target_contract(target_profile, target_identity)?;
    require(
        archive.source == *target_identity,
        "Settings must match the current build exactly",
    )?;
    plan_with_registry(
        archive,
        source_nvm,
        (Some(ProfileId::Main), true),
        target_profile,
        target_identity,
        target_nvm,
        (std::slice::from_ref(target_identity), &[]),
    )
}

/// The device can be previewing a different mode even when its persisted
/// lighting already matches the requested data. Both UI and MCP use this path.
pub(crate) fn plan_for_capture(
    target: &crate::ak820_backup_capture::CapturedBackup,
    source: Option<&crate::ak820_backup_files::LoadedBackup>,
) -> BackupResult<RestorePlan> {
    let plan = match source {
        Some(file) => plan_restore(
            file.archive(),
            file.nvm(),
            target.profile(),
            target.identity(),
            target.nvm(),
        )?,
        None => plan_factory_reset(target.profile(), target.identity(), target.nvm())?,
    };
    plan.with_lighting_preview(!target.rgb_matches_saved())
}

fn current_settings(nvm: &[u8]) -> BackupResult<Value> {
    use crate::ak820::ImageContract::CurrentMain;
    crate::ak820_settings_model::validate_nvm_structure(nvm, storage::SCHEMA)?;
    crate::ak820_settings_model::settings_from_nvm_for_contract(
        nvm,
        &rgb_wire(&nvm[24..32], false)?,
        true,
        Some(CurrentMain),
    )
}

fn current_extensions(plan: &mut RestorePlan, source: &[u8]) -> BackupResult<()> {
    let desired = storage::KeyboardSettings::from_nvm(source)?;
    let mut current = storage::KeyboardSettings::from_nvm(&plan.before)?;
    for &id in crate::ak820::ImageContract::CurrentMain.qsid_ids() {
        let value = desired.get(id)?;
        if current.get(id)? != value {
            current.set(id, value)?;
            let (offset, bytes) = current.patch(id, &plan.expected)?;
            plan.persist(
                "set_setting",
                json!([id, value]),
                offset,
                &bytes,
                Some(("get_setting", json!([id]), json!(value))),
            );
        }
    }
    require(current == desired, "Unexposed settings differ")?;
    let extensions = storage::Entries::decode_nvm(source)?;
    for i in 0..8 {
        for (kind, at, data) in [
            (
                "tap_dance",
                storage::slot_offset(true, i)?,
                extensions.tap_dance[i].as_slice(),
            ),
            (
                "key_overrides",
                storage::slot_offset(false, i)?,
                extensions.key_overrides[i].as_slice(),
            ),
            (
                "alt_repeat_keys",
                storage::alt_offset(i)?,
                extensions.alt_repeat_keys[i].as_slice(),
            ),
        ] {
            plan.persist(
                "set_extension",
                json!([kind, i, data]),
                at,
                data,
                Some(("get_extension", json!([kind, i]), json!(data))),
            );
        }
    }
    Ok(())
}

fn reset_macros(plan: &mut RestorePlan, before: &[u8]) {
    if before[0x7f0..0x7f3] != [0, 16, 0] || before[0x800..0x810] != [0; 16] {
        // VIA 10 publishes sixteen empty macros. It leaves inaccessible
        // storage past the sixteenth terminator alone.
        let mut cleared = before[0x7f0..0x810].to_vec();
        cleared[..3].copy_from_slice(&[0, 16, 0]);
        cleared[16..].fill(0);
        plan.persist(
            "reset_macros",
            json!([]),
            0x7f0,
            &cleared,
            Some(("macros", json!([]), json!(vec![0u8; storage::MACRO_BYTES]))),
        );
    }
}

/// Only the durable busy marker from a stopped macro transfer admits this
/// operation. The old length must be plausible, but its bytes may be a mix
/// of old and new data. They are never decoded as a restorable macro set.
pub(crate) fn plan_interrupted_macros(
    target: &ImageIdentity,
    before: &[u8],
) -> BackupResult<RestorePlan> {
    let row = target_contract(ProfileId::Main, target)?;
    crate::ak820_settings_model::validate_nvm_structure(before, storage::SCHEMA)?;
    let length = u16::from_le_bytes([before[0x7f1], before[0x7f2]]);
    require(
        before[0x7f0] == 1 && (16..=storage::MACRO_BYTES).contains(&usize::from(length)),
        "No interrupted macro upload with a valid previous length",
    )?;
    let mut plan = initial_plan(
        target,
        target,
        ProfileId::Main,
        before,
        row,
        RestorePrecondition::InterruptedMacroUpload,
    );
    reset_macros(&mut plan, before);
    plan.final_getters = current_settings(&plan.expected)?;
    crate::ak820_settings_model::apply_image_limitations(&mut plan.final_getters, target);
    Ok(plan)
}

/// VIA 06 resets all six layers, encoders, Combo, the v4 settings and
/// dynamic entries. Macros, layout options and lighting have separate commands.
pub(crate) fn plan_factory_reset(
    profile: ProfileId,
    target: &ImageIdentity,
    before: &[u8],
) -> BackupResult<RestorePlan> {
    let row = target_contract(profile, target)?;
    current_settings(before)?;
    let defaults = crate::ak820_update::current_defaults()?;
    let mut plan = initial_plan(
        target,
        target,
        profile,
        before,
        row,
        RestorePrecondition::FactoryDefaults {
            sha256: sha256(defaults),
        },
    );
    let mut core = before.to_vec();
    core[0x40..0x658].copy_from_slice(&defaults[0x40..0x658]);
    // VIA 06 resets the primary layer and One Shot, retaining unrelated flags.
    let reset = storage::KeyboardSettings::from_nvm(defaults)?;
    for key in storage::HEADER_IDS {
        reset.apply_to(key, &mut core)?;
    }
    let user_qs = crate::ak820_current::decode_settings(&before[storage::QS])?;
    if user_qs != crate::ak820_current::decode_settings(&defaults[storage::QS])? {
        core[storage::QS].copy_from_slice(&defaults[storage::QS]);
    }
    core[storage::ALT_REPEAT].fill(0);
    for i in 0..8 {
        let c = 0x658 + 10 * i;
        let td = storage::slot_offset(true, i)?;
        let ko = storage::slot_offset(false, i)?;
        core[c..c + 10].fill(0);
        core[td..td + 10].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 200, 0]);
        core[ko..ko + 10].fill(0);
    }
    // VIA 06 also clears temporary layers, reapplies the saved base layer
    // and resets session controls such as Auto Shift. NVM alone cannot tell
    // whether those controls are already at their factory values.
    plan.expected = core;
    plan.steps.push(RestoreStep {
        preconditions: plan.preconditions.clone(),
        command: "reset_keymap",
        arguments: json!([]),
        expectations: vec![plan.final_readback()],
    });
    reset_macros(&mut plan, before);
    plan.persist(
        "set_layout_options",
        json!([defaults[40]]),
        40,
        &defaults[40..41],
        Some(("get_layout_options", json!([]), json!(defaults[40]))),
    );
    let mut rgb = before[24..32].to_vec();
    rgb[..5].copy_from_slice(&defaults[24..29]);
    plan.restore_rgb(&rgb, rgb_wire(&rgb, true)?, rgb_wire(&rgb, false)?);
    plan.final_getters = current_settings(&plan.expected)?;
    crate::ak820_settings_model::apply_image_limitations(&mut plan.final_getters, target);
    Ok(plan)
}

fn initial_plan(
    source: &ImageIdentity,
    target: &ImageIdentity,
    target_profile: ProfileId,
    before: &[u8],
    target_row: &crate::app::ak820_profile::MatrixProfile,
    origin: RestorePrecondition,
) -> RestorePlan {
    let mut plan = RestorePlan {
        source: source.clone(),
        target: target.clone(),
        before: before.to_vec(),
        expected: before.to_vec(),
        steps: Vec::new(),
        preconditions: vec![
            origin,
            RestorePrecondition::SelectedTarget {
                profile: target_profile,
                identity: target.clone(),
                nvm: before.to_vec(),
            },
            RestorePrecondition::RevalidateSourceBeforeFirstSetter,
            RestorePrecondition::FreshPhysicalUnlockAfterPlanning {
                reject_preexisting_unlock: true,
            },
            RestorePrecondition::FreshUnlockedStatusBeforeEachSetter,
            RestorePrecondition::MatchingAckAndReadbackBeforeNextSetter,
            RestorePrecondition::StopOnTimeoutStorageFaultDisconnectOrMismatch,
            RestorePrecondition::QueriedActiveQsid {
                expected: target_row.capabilities.runtime_qmk_settings_ids.clone(),
            },
            RestorePrecondition::FinalGetterReconciliation,
        ],
        final_getters: Value::Null,
        final_extensions: None,
    };
    if target_row.capabilities.dynamic_entries.combos > 0 {
        plan.preconditions
            .push(RestorePrecondition::DiscoveredComboCount { expected: 8 });
    }
    plan
}

// Private registry injection exists for pure synthetic tests only. No caller can
// replace the production trusted registry or bypass catalog admission.
fn plan_with_registry(
    archive: &ValidatedArchive,
    source_nvm: &[u8],
    (source_profile, source_combo): (Option<ProfileId>, bool),
    target_profile: ProfileId,
    target: &ImageIdentity,
    before: &[u8],
    (trusted, pairs): (&[ImageIdentity], &[(String, String)]),
) -> BackupResult<RestorePlan> {
    let contract = target_contract(target_profile, target);
    let current = contract.is_ok();
    #[cfg(test)]
    let target_row = contract.unwrap_or_else(|_| matrix_profile(target_profile));
    #[cfg(not(test))]
    let target_row = contract?;
    require(
        transition_allowed(&archive.source, target, pairs, trusted),
        "Unknown image or unsupported settings transition",
    )?;
    require(
        matches!(archive.source.schema, 0x082002 | SCHEMA | storage::SCHEMA)
            && matches!(target.schema, 0x082002 | SCHEMA | storage::SCHEMA),
        "Schema01 migration semantic gate is unavailable",
    )?;
    if current {
        current_settings(before)?;
    } else {
        validate_nvm(source_nvm, archive.source.schema)?;
        validate_nvm(before, target.schema)?;
    }
    require(
        archive.manifest["files"]["saved-nvm.bin"]["sha256"] == sha256(source_nvm)
            && archive.manifest["files"]["saved-nvm.bin"]["size"] == source_nvm.len(),
        "Source NVM differs from validated archive",
    )?;
    let target_combo = target_row.capabilities.dynamic_entries.combos > 0;
    let mut settings = if current {
        current_settings(source_nvm)?
    } else {
        settings_from_nvm(
            source_nvm,
            &source_rgb(&source_nvm[24..32], false, source_profile)?,
            source_combo,
        )?
    };
    crate::ak820_settings_model::apply_image_limitations(&mut settings, &archive.source);
    require(
        canonical(&settings)? == canonical(&archive.settings)?,
        "Source settings differ from validated archive",
    )?;
    let mut blockers = Vec::new();
    // Only the two documented setters can change bytes in the header.
    // Reproduce their exact effects so adjacent flags still block a lossy restore.
    let mut writable = before.to_vec();
    if current {
        let desired = storage::KeyboardSettings::from_nvm(source_nvm)?;
        for key in storage::HEADER_IDS {
            desired.apply_to(key, &mut writable)?;
        }
    }
    for (start, end) in [(2, 24), (32, 37)] {
        if source_nvm[start..end] != writable[start..end] {
            blockers.push(format!(
                "Core NVM {start}..{} has no restore setter",
                end - 1
            ));
        }
    }
    let translated_rgb = if current {
        source_nvm[24..32]
            .try_into()
            .map_err(|_| "Invalid RGB settings")?
    } else {
        translate_rgb(&source_nvm[24..32], source_profile, target_profile)?
    };
    let rgb = translated_rgb.as_slice();
    let modes = |selected| {
        if current {
            rgb_wire(rgb, selected)
        } else {
            rgb_wire_for_profile(rgb, selected, target_profile)
        }
    };
    let selected = modes(true)?;
    let effective = modes(false)?;
    if !current && selected[0] == 1 {
        blockers.push("No Direct palette contract for this older format".into());
    }
    // Only the saved RGB mode is restored. The live Direct RAM palette
    // is never read from a settings archive or written by this operation.
    if rgb[5..8] != before[29..32] || rgb[6..8] != [0, 0] {
        blockers.push("RGB flags/padding have no setter".into());
    }
    for (name, source) in [
        ("keys", KeycodeSource::Matrix),
        ("encoders", KeycodeSource::Encoder),
    ] {
        for item in settings[name].as_array().ok_or("Missing assignments")? {
            let code = item["keycode"].as_u64().ok_or("Invalid keycode")? as u16;
            if !crate::app::ak820_profile::supports_keycode_for_row(target_row, code, source) {
                blockers.push(format!("Unsupported {name} keycode {code:#06x}"));
            }
        }
    }
    let stream = hex_bytes(&settings["macros"]["data_hex"])?;
    let chunks = match macro_chunks(&stream) {
        Ok(v) => v,
        Err(e) => {
            blockers.push(e);
            Vec::new()
        }
    };
    for commands in settings["macros"]["commands"]
        .as_array()
        .ok_or("Missing macro commands")?
    {
        for command in commands.as_array().ok_or("Invalid macro commands")? {
            let name = command["command"].as_str().unwrap_or("");
            let source = match name {
                "tap" | "tap16" => KeycodeSource::MacroTap,
                "down" | "down16" => KeycodeSource::MacroDown,
                "up" | "up16" => KeycodeSource::MacroUp,
                _ => continue,
            };
            let operands = hex_bytes(&command["operands_hex"])?;
            let mut code = if operands.len() == 1 {
                operands[0] as u16
            } else {
                u16::from_le_bytes([operands[0], operands[1]])
            };
            if operands.len() == 2 && code > 0xff00 {
                code = (code & 255) << 8;
            }
            if !crate::app::ak820_profile::supports_keycode_for_row(target_row, code, source) {
                blockers.push(format!("Unsupported macro {name} keycode {code:#06x}"));
            }
        }
    }
    let typed = if target.schema == SCHEMA && !current {
        let old = Extensions::decode_nvm(before)?;
        let wanted = if archive.source.schema == SCHEMA {
            Extensions::decode_nvm(source_nvm)?
        } else {
            require(
                old.settings == QmkSettings::default()
                    && old.tap_dance.iter().all(|v| *v == Default::default())
                    && old.key_overrides.iter().all(|v| *v == Default::default()),
                "Legacy backup cannot overwrite nondefault target extensions",
            )?;
            old.clone()
        };
        // Reject inaccessible fields before creating any setter plan.
        wanted.apply_to_nvm_for_contract(before, target_row)?;
        Some(wanted)
    } else {
        None
    };
    if source_combo
        && !target_row
            .settings_identity
            .as_ref()
            .is_some_and(|i| i.combo_actions.iter().any(|a| a == "caps-word-toggle"))
    {
        for entry in settings["combos"]["entries_hex"]
            .as_array()
            .ok_or("Missing Combo records")?
        {
            let data = hex_bytes(entry)?;
            if u16::from_le_bytes([data[8], data[9]]) == 0x7c73 {
                blockers.push("Target lacks Combo Caps Word action".into());
            }
        }
    }
    if source_combo && !target_combo {
        blockers.push("Target has no Combo setters".into());
    }
    if !source_combo && target_combo {
        let target_settings = settings_from_nvm(
            before,
            &rgb_wire_for_profile(&before[24..32], false, target_profile)?,
            true,
        )?;
        require(
            target_settings["combos"]["entries_hex"]
                .as_array()
                .ok_or("Missing Combos")?
                .iter()
                .all(|v| v.as_str() == Some("00000000000000000000")),
            "Legacy backup must preserve existing nonempty Combos",
        )?;
    }
    require(
        blockers.is_empty(),
        &format!(
            "Restore preflight blocked before any setter:\n{}",
            blockers.join("\n")
        ),
    )?;
    let mut plan = initial_plan(
        &archive.source,
        target,
        target_profile,
        before,
        target_row,
        RestorePrecondition::PinnedSource {
            archive_manifest_sha256: archive.manifest_sha256.clone(),
            identity: archive.source.clone(),
            nvm: source_nvm.to_vec(),
        },
    );
    for item in settings["keys"].as_array().unwrap() {
        let layer = item["layer"].as_u64().unwrap() as usize;
        let row = item["row"].as_u64().unwrap() as usize;
        let col = item["column"].as_u64().unwrap() as usize;
        let value = item["keycode"].as_u64().unwrap() as u16;
        plan.persist(
            "set_key",
            json!([layer, row, col, value]),
            0x40 + layer * 256 + row * 16 + col * 2,
            &value.to_be_bytes(),
            Some(("get_key", json!([layer, row, col]), json!(value))),
        );
    }
    for item in settings["encoders"].as_array().unwrap() {
        let layer = item["layer"].as_u64().unwrap() as usize;
        let direction = item["direction"].as_u64().unwrap() as usize;
        let value = item["keycode"].as_u64().unwrap() as u16;
        plan.persist(
            "set_encoder",
            json!([layer, direction, value]),
            0x640 + layer * 4 + (1 - direction) * 2,
            &value.to_be_bytes(),
            Some(("get_encoder", json!([layer, direction]), json!(value))),
        );
    }
    plan.persist(
        "set_layout_options",
        json!([source_nvm[40]]),
        40,
        &source_nvm[40..41],
        Some(("get_layout_options", json!([]), json!(source_nvm[40]))),
    );
    if plan.expected[0x800..0x800 + stream.len()] != stream
        || plan.expected[0x7f1..0x7f3] != (stream.len() as u16).to_le_bytes()
    {
        // beta2 ak820_macro_write durably sets busy before the first chunk;
        // length remains unchanged until publication of terminator sixteen.
        let mut intermediate = plan.expected.clone();
        for (offset, data) in chunks {
            intermediate[0x7f0] = 1;
            intermediate[0x800 + offset..0x800 + offset + data.len()].copy_from_slice(&data);
            let mut expectations = vec![ReadExpectation::NvmRange {
                offset: 0x800 + offset,
                expected: data.clone(),
            }];
            if offset + data.len() < stream.len() {
                expectations.push(ReadExpectation::FullNvm(intermediate.clone()));
            }
            plan.steps.push(RestoreStep {
                preconditions: plan.preconditions.clone(),
                command: "upload_macro_chunk",
                arguments: json!([offset, data]),
                expectations,
            });
        }
        plan.expected[0x800..0x800 + stream.len()].copy_from_slice(&stream);
        plan.expected[0x7f0] = 0;
        plan.expected[0x7f1..0x7f3].copy_from_slice(&(stream.len() as u16).to_le_bytes());
        let mut published = stream.clone();
        published.resize(plan.expected.len() - 0x800, 0);
        let step = plan.steps.last_mut().unwrap();
        step.expectations.push(ReadExpectation::Getter {
            command: "macros",
            arguments: json!([]),
            expected: json!(published),
        });
        step.expectations
            .push(ReadExpectation::FullNvm(plan.expected.clone()));
    }
    plan.restore_rgb(rgb, selected, effective);
    if source_combo {
        for (i, value) in settings["combos"]["entries_hex"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let data = hex_bytes(value)?;
            if data.iter().all(|&byte| byte == 0)
                && plan.expected[0x658 + i * 10..0x662 + i * 10]
                    .iter()
                    .all(|&byte| byte == 0)
            {
                continue;
            }
            let mut stored = data.clone();
            if !current {
                stored[4..8].copy_from_slice(&[0x20, 8, 1, 0]);
            }
            plan.persist(
                "set_combo",
                json!([i, data]),
                0x658 + i * 10,
                &stored,
                Some(("get_combo", json!([i]), json!(data))),
            );
        }
    }
    if let Some(wanted) = typed {
        let capabilities = &target_row.capabilities;
        let mut current = Extensions::decode_nvm(&plan.expected)?;
        for &id in &capabilities.runtime_qmk_settings_ids {
            let value = wanted.settings.get(id)?;
            if current.settings.get(id)? != value {
                current.settings.set(id, value)?;
                plan.persist(
                    "set_setting",
                    json!([id, value]),
                    0x6a8,
                    &current.settings.encode(),
                    Some(("get_setting", json!([id]), json!(value))),
                );
            }
        }
        for td in [true, false] {
            if (if td {
                capabilities.dynamic_entries.tap_dance
            } else {
                capabilities.dynamic_entries.key_overrides
            }) == 0
            {
                continue;
            }
            for i in 0..8 {
                let data = if td {
                    wanted.tap_dance[i].encode()?
                } else {
                    wanted.key_overrides[i].encode()?
                };
                let kind = if td { "tap_dance" } else { "key_overrides" };
                plan.persist(
                    "set_extension",
                    json!([kind, i, data.as_slice()]),
                    slot_offset(td, i)?,
                    &data,
                    Some(("get_extension", json!([kind, i]), json!(data.as_slice()))),
                );
            }
        }
        require(
            Extensions::decode_nvm(&plan.expected)? == wanted,
            "Unexposed extension state differs",
        )?;
    }
    if current {
        current_extensions(&mut plan, source_nvm)?;
        plan.final_getters = current_settings(&plan.expected)?;
        crate::ak820_settings_model::apply_image_limitations(&mut plan.final_getters, target);
        return Ok(plan);
    }
    validate_nvm(&plan.expected, target.schema)?;
    plan.final_getters = settings_from_nvm(
        &plan.expected,
        &rgb_wire_for_profile(&plan.expected[24..32], false, target_profile)?,
        target_combo,
    )?;
    plan.final_extensions = if target.schema == SCHEMA {
        Some(Extensions::decode_nvm(&plan.expected)?)
    } else {
        None
    };
    Ok(plan)
}
impl RestorePlan {
    pub(crate) fn applies_rgb(&self) -> bool {
        self.steps.iter().any(|s| s.command == "set_rgb_mode")
    }

    pub(crate) fn with_lighting_preview(mut self, active: bool) -> BackupResult<Self> {
        if active && !self.applies_rgb() {
            let rgb = &self.expected[24..32];
            self.select_rgb(rgb[0] & 3 == 0, rgb_wire(rgb, true)?, rgb_wire(rgb, false)?);
        }
        Ok(self)
    }

    fn restore_rgb(&mut self, rgb: &[u8], selected: [u8; 6], effective: [u8; 6]) {
        if self.expected[24..32] != *rgb {
            self.select_rgb(rgb[0] & 3 == 0, selected, effective);
            self.persist("save_rgb", json!([]), 24, rgb, None);
        }
    }

    fn select_rgb(&mut self, disabled: bool, selected: [u8; 6], effective: [u8; 6]) {
        self.steps.push(RestoreStep {
            preconditions: self.preconditions.clone(),
            command: "set_rgb_mode",
            arguments: json!(selected),
            expectations: vec![ReadExpectation::Getter {
                command: "rgb_mode",
                arguments: json!([]),
                expected: json!(selected),
            }],
        });
        if disabled {
            self.steps.push(RestoreStep {
                preconditions: self.preconditions.clone(),
                command: "set_rgb_mode",
                arguments: json!(effective),
                expectations: vec![ReadExpectation::Getter {
                    command: "rgb_mode",
                    arguments: json!([]),
                    expected: json!(effective),
                }],
            });
        }
    }
    fn persist(
        &mut self,
        command: &'static str,
        arguments: Value,
        offset: usize,
        data: &[u8],
        getter: Option<(&'static str, Value, Value)>,
    ) {
        if self.expected[offset..offset + data.len()] == *data {
            return;
        }
        self.expected[offset..offset + data.len()].copy_from_slice(data);
        let mut expectations = Vec::new();
        if let Some((command, arguments, expected)) = getter {
            expectations.push(ReadExpectation::Getter {
                command,
                arguments,
                expected,
            });
        }
        expectations.push(self.final_readback());
        self.steps.push(RestoreStep {
            preconditions: self.preconditions.clone(),
            command,
            arguments,
            expectations,
        });
    }
}
/// Test/reference-only catalog-bound offline migration; never a device operation.
/// Schema01 remains unsupported: its semantic migration gate is unavailable.
#[cfg(test)]
fn migrate_with_registry(
    source: &[u8],
    from: &ImageIdentity,
    to: &ImageIdentity,
    trusted: &[ImageIdentity],
    pairs: &[(String, String)],
) -> BackupResult<Vec<u8>> {
    require(
        from.schema == 0x082002
            && to.schema == SCHEMA
            && transition_allowed(from, to, pairs, trusted),
        "Unreviewed exact schema02 -> schema03 migration",
    )?;
    validate_nvm(source, from.schema)?;
    let mut candidate = source.to_vec();
    candidate[0x6a8..0x7f0].fill(0);
    candidate[37..40].copy_from_slice(&SCHEMA.to_le_bytes()[..3]);
    candidate[0x6a8..0x6c0].copy_from_slice(&QmkSettings::default().encode());
    validate_nvm(&candidate, SCHEMA)?;
    Ok(candidate)
}
#[cfg(test)]
pub(crate) use tests::current_archive as test_current_archive;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unapproved_images_cannot_create_a_reset_or_migration() {
        use crate::ak820::ImageContract::*;
        let raw = current_nvm();
        for row in crate::app::ak820_profile::profiles() {
            let p = row.profile;
            for image in [Beta2(p), Beta3(p), Beta4(p), Beta5(p)] {
                let id = id_for(image);
                assert!(target_contract(p, &id).is_err());
                assert!(plan_factory_reset(p, &id, &raw).is_err());
                let mut a = current_archive(&raw);
                a.source = id;
                assert!(plan_restore(&a, &raw, ProfileId::Main, &id_for(CurrentMain), &raw).is_err());
            }
        }
        let mut unknown = id_for(CurrentMain);
        unknown.code_sha256 = "ee".repeat(32);
        assert!(plan_factory_reset(ProfileId::Main, &unknown, &raw).is_err());
    }

    #[test]
    fn interrupted_upload_requires_one_busy_marker_and_otherwise_healthy_storage() {
        let identity = id_for(crate::ak820::ImageContract::CurrentMain);
        let mut raw = crate::ak820_update::current_defaults().unwrap().to_vec();
        let check = |bytes: &[u8]| plan_interrupted_macros(&identity, bytes);
        assert!(check(&raw).is_err());
        raw[0x7f0] = 1;
        raw[0x800..0x81c].fill(0xff);
        let plan = check(&raw).unwrap();
        assert_eq!(plan.steps().len(), 1);
        assert_eq!(plan.steps()[0].command(), "reset_macros");
        assert_eq!(plan.changed_sections(), [SettingsSection::Macros]);
        assert_eq!(plan.expected_nvm()[0x810..], raw[0x810..]);
        assert_eq!(plan.expected_nvm()[..0x7f0], raw[..0x7f0]);
        for (index, bad) in [
            (0, 0),
            (37, 0),
            (0x7f0, 2),
            (0x7f0, 255),
            (0x7f1, 15),
            (0x7f2, 17),
            (storage::QS.start, 0),
        ] {
            let mut damaged = raw.clone();
            damaged[index] = bad;
            assert!(check(&damaged).is_err(), "accepted invalid byte at {index:x}");
        }
        assert!(check(&raw[..0x7f0]).is_err());
    }

    #[test]
    fn current_factory_defaults_reset_all_sections_and_keep_unused_neighbors() {
        let id = id_for(crate::ak820::ImageContract::CurrentMain);
        let defaults = crate::ak820_update::current_defaults().unwrap();
        let initial = plan_factory_reset(ProfileId::Main, &id, defaults).unwrap();
        assert_eq!(initial.steps().len(), 1);
        assert_eq!(initial.steps()[0].command(), "reset_keymap");
        assert_eq!(
            initial.steps()[0].expectations(),
            &[initial.final_readback()]
        );
        let preview = initial.with_lighting_preview(true).unwrap();
        assert_eq!(preview.steps().len(), 2);
        assert_eq!(preview.steps()[1].command(), "set_rgb_mode");
        assert_eq!(preview.before_nvm(), preview.expected_nvm());
        let mut raw = defaults.to_vec();
        raw[0x40..0x42].copy_from_slice(&5_u16.to_be_bytes());
        raw[0x640..0x642].copy_from_slice(&4_u16.to_be_bytes());
        raw[0x7f1] = 17;
        raw[0x800] = b'a';
        raw[0x82b] = 0x77;
        raw[40] = 1;
        raw[27] = 50;
        let result = plan_factory_reset(ProfileId::Main, &id, &raw).unwrap();
        assert_eq!(
            result
                .steps()
                .iter()
                .map(|s| s.command())
                .collect::<Vec<_>>(),
            [
                "reset_keymap",
                "reset_macros",
                "set_layout_options",
                "set_rgb_mode",
                "save_rgb"
            ]
        );
        let restored = result.expected_nvm();
        assert!(restored[0x40..0x658] == defaults[0x40..0x658]);
        assert_eq!(&restored[0x7f0..0x7f3], &[0, 16, 0]);
        assert_eq!(&restored[0x800..0x810], &[0; 16]);
        assert_eq!(restored[0x82b], 0x77);
        assert_eq!(&restored[24..32], &defaults[24..32]);
        assert_eq!(restored[40], defaults[40]);
        let again = plan_factory_reset(ProfileId::Main, &id, restored).unwrap();
        assert_eq!(again.steps().len(), 1);
        assert_eq!(again.steps()[0].command(), "reset_keymap");
        assert_eq!(again.expected_nvm(), restored);
        for fill in [0, 0xff] {
            let mut blank = restored.to_vec();
            blank[storage::QS].fill(fill);
            let plan = plan_factory_reset(ProfileId::Main, &id, &blank).unwrap();
            assert_eq!(plan.expected_nvm(), blank);
            assert_eq!(plan.steps().len(), 1);
        }
    }
    fn id_for(image: crate::ak820::ImageContract) -> ImageIdentity {
        let row = image
            .matrix_profile()
            .unwrap()
            .settings_identity
            .as_ref()
            .unwrap();
        ImageIdentity {
            ihx_sha256: row.ihx_sha256.clone(),
            code_sha256: row.code_sha256.clone(),
            definition_sha256: row.definition_sha256.clone(),
            schema: row.nvm_schema,
        }
    }
    fn current_nvm() -> Vec<u8> {
        let mut bytes = nvm(storage::SCHEMA);
        bytes[3] = 1;
        bytes[5] = 0x14;
        let qs = crate::ak820_current::decode_settings(&[0xff; 52]).unwrap();
        bytes[storage::QS].copy_from_slice(&qs.encode());
        bytes
    }
    pub(crate) fn current_archive(raw: &[u8]) -> ValidatedArchive {
        let source = id_for(crate::ak820::ImageContract::CurrentMain);
        let mut settings = current_settings(raw).unwrap();
        crate::ak820_settings_model::apply_image_limitations(&mut settings, &source);
        ValidatedArchive {
            source,
            settings,
            manifest_sha256: "synthetic".into(),
            manifest: json!({"files":{"saved-nvm.bin":{"sha256":sha256(raw),"size":raw.len()}}}),
        }
    }
    fn image(tag: char, schema: u32) -> ImageIdentity {
        ImageIdentity {
            ihx_sha256: tag.to_string().repeat(64),
            code_sha256: tag.to_string().repeat(64),
            definition_sha256: "d".repeat(64),
            schema,
        }
    }
    fn nvm(schema: u32) -> Vec<u8> {
        let mut raw = vec![
            0;
            if schema == storage::SCHEMA {
                storage::SIZE
            } else {
                0x2800
            }
        ];
        raw[..2].copy_from_slice(&[0xe6, 0xfe]);
        raw[37..40].copy_from_slice(&schema.to_le_bytes()[..3]);
        raw[24] = 5;
        raw[27] = 80;
        raw[0x7f1] = 16;
        if schema == storage::SCHEMA {
            return raw;
        }
        for i in 0..8 {
            raw[0x658 + i * 10 + 4..0x658 + i * 10 + 8].copy_from_slice(&[0x20, 8, 1, 0]);
        }
        if schema == SCHEMA {
            raw[0x6a8..0x6c0].copy_from_slice(&QmkSettings::default().encode());
        }
        raw
    }
    fn archive(raw: &[u8], source: ImageIdentity, profile: ProfileId) -> ValidatedArchive {
        let mut archive = ValidatedArchive {
            manifest_sha256: "synthetic".into(),
            manifest: json!({"files":{"saved-nvm.bin":{"sha256":sha256(raw),"size":raw.len()}}}),
            settings: settings_from_nvm(
                raw,
                &(if source.schema == SCHEMA {
                    rgb_wire_for_profile(&raw[24..32], false, profile)
                } else {
                    rgb_wire(&raw[24..32], false)
                })
                .unwrap(),
                matrix_profile(profile).capabilities.dynamic_entries.combos > 0,
            )
            .unwrap(),
            source,
        };
        crate::ak820_settings_model::apply_image_limitations(
            &mut archive.settings,
            &archive.source,
        );
        archive
    }
    fn plan(raw: &[u8], target: &[u8]) -> BackupResult<RestorePlan> {
        let image = image('a', 0x082002);
        let a = archive(raw, image.clone(), ProfileId::Main);
        plan_with_registry(
            &a,
            raw,
            (None, true),
            ProfileId::Main,
            &image,
            target,
            (std::slice::from_ref(&image), &[]),
        )
    }
    #[test]
    fn current_v4_model_preserves_direction_and_neighbors_with_all_extensions() {
        let mut before = current_nvm();
        before[0x6c0] = 77;
        let mut raw = before.clone();
        let mut settings = crate::ak820_current::decode_settings(&raw[storage::QS]).unwrap();
        settings.set(3, 29).unwrap();
        settings.set(storage::CAPS_WORD_LANGUAGE, 0).unwrap();
        settings.set(storage::LEADER_TIMEOUT, 512).unwrap();
        raw[storage::QS].copy_from_slice(&settings.encode());
        raw[0x640..0x644].copy_from_slice(&[0, 4, 0, 5]);
        let at = storage::slot_offset(true, 7).unwrap();
        raw[at..at + 10].copy_from_slice(
            &crate::ak820_typed_storage::TapDance {
                outputs: [4, 0, 0, 0],
                term: 230,
            }
            .encode()
            .unwrap(),
        );
        let source = current_archive(&raw);
        let model = plan_restore(&source, &raw, ProfileId::Main, &source.source, &before).unwrap();
        let directions: Vec<_> = model
            .steps
            .iter()
            .filter(|s| s.command == "set_encoder")
            .map(|s| s.arguments.clone())
            .collect();
        assert_eq!(directions, vec![json!([0, 0, 5]), json!([0, 1, 4])]);
        assert_eq!(model.expected_nvm(), raw);
        assert!(model
            .steps
            .iter()
            .any(|s| s.arguments == json!([storage::LEADER_TIMEOUT, 512])));
        assert_eq!(model.final_getters(), &source.settings);
        assert!(plan_restore(&source, &raw, ProfileId::Game, &source.source, &before).is_err());
    }
    #[test]
    fn header_restore_only_changes_primary_layer_and_one_shot() {
        let mut before = current_nvm();
        before[5] |= 0x82;
        let mut raw = before.clone();
        raw[3] = 32;
        raw[5] &= !4;
        let archive = current_archive(&raw);
        let restore =
            |data: &[u8]| plan_restore(&archive, &raw, ProfileId::Main, &archive.source, data);
        let model = restore(&before).unwrap();
        assert_eq!(model.expected_nvm(), raw);
        assert_eq!(model.steps.len(), 2);
        assert_eq!(
            model.steps[0].arguments,
            json!([storage::DEFAULT_LAYER_MASK, 32])
        );
        assert_eq!(
            model.steps[1].arguments,
            json!([storage::ONE_SHOT_ENABLED, 0])
        );
        for bit in [1, 2, 8, 16, 32, 64, 128] {
            let mut other = before.clone();
            other[5] ^= bit;
            assert!(restore(&other).unwrap_err().contains("no restore setter"));
        }
    }
    #[test]
    fn current_model_rejects_old_qs_and_does_not_materialize_unchanged_blank_settings() {
        let mut before = current_nvm();
        let mut raw = before.clone();
        let archive = current_archive(&raw);
        for b in [0x00, 0xff] {
            before[storage::QS].fill(b);
            let plan =
                plan_restore(&archive, &raw, ProfileId::Main, &archive.source, &before).unwrap();
            assert!(plan.steps().is_empty());
            assert_eq!(plan.expected_nvm(), before);
        }
        raw[storage::QS.start..storage::QS.start + 24]
            .copy_from_slice(&QmkSettings::default().encode());
        assert!(current_settings(&raw).is_err());
        assert!(plan_restore(&archive, &raw, ProfileId::Main, &archive.source, &raw).is_err());
    }
    #[test]
    fn current_direct_palette_is_separate_and_reactive_is_mode_six() {
        let before = current_nvm();
        for saved in [5, 6] {
            let mut raw = before.clone();
            raw[24] = (saved << 2) | 1;
            let source = current_archive(&raw);
            let plan =
                plan_restore(&source, &raw, ProfileId::Main, &source.source, &before).unwrap();
            assert_eq!(plan.expected_nvm(), raw);
            assert_eq!(
                plan.steps().iter().map(|s| s.command()).collect::<Vec<_>>(),
                ["set_rgb_mode", "save_rgb"]
            );
        }
    }
    #[test]
    fn read_only_restore_refuses_before_transport_and_callbacks() {
        let before = nvm(0x082002);
        let mut saved = before.clone();
        saved[0x40..0x42].copy_from_slice(&4u16.to_be_bytes());
        let restore = plan(&saved, &before).unwrap();
        assert!(!restore.steps().is_empty());
        let (hid, recorder) = crate::hid::HidDevice::test_read_only_device(Default::default());
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let progress = std::sync::atomic::AtomicU32::new(0);
        let error = hid
            .ak820_restore_backup(
                &restore,
                &cancelled,
                &progress,
                &Default::default(),
                || panic!("read-only restore must not reopen a source"),
                |_| panic!("read-only restore must not create a backup"),
            )
            .unwrap_err();
        assert!(error.to_string().contains("read-only"));
        assert!(recorder.requests().is_empty());
    }

    #[test]
    fn no_op_and_key_plan_preserve_unaddressable_neighbors() {
        let before = nvm(0x082002);
        assert!(plan(&before, &before).unwrap().steps().is_empty());
        let mut saved = before.clone();
        saved[0x40..0x42].copy_from_slice(&4u16.to_be_bytes());
        let p = plan(&saved, &before).unwrap();
        assert!(p.preconditions().contains(
            &RestorePrecondition::FreshPhysicalUnlockAfterPlanning {
                reject_preexisting_unlock: true
            }
        ));
        assert!(p
            .preconditions()
            .contains(&RestorePrecondition::DiscoveredComboCount { expected: 8 }));
        assert!(p
            .preconditions()
            .contains(&RestorePrecondition::QueriedActiveQsid {
                expected: matrix_profile(ProfileId::Main)
                    .capabilities
                    .runtime_qmk_settings_ids
                    .clone()
            }));
        assert!(p
            .preconditions()
            .contains(&RestorePrecondition::PinnedSource {
                archive_manifest_sha256: "synthetic".into(),
                identity: image('a', 0x082002),
                nvm: saved.clone()
            }));
        assert!(p
            .preconditions()
            .contains(&RestorePrecondition::SelectedTarget {
                profile: ProfileId::Main,
                identity: image('a', 0x082002),
                nvm: before.clone()
            }));
        for requirement in [
            RestorePrecondition::RevalidateSourceBeforeFirstSetter,
            RestorePrecondition::FreshUnlockedStatusBeforeEachSetter,
            RestorePrecondition::MatchingAckAndReadbackBeforeNextSetter,
            RestorePrecondition::StopOnTimeoutStorageFaultDisconnectOrMismatch,
            RestorePrecondition::FinalGetterReconciliation,
        ] {
            assert!(p.preconditions().contains(&requirement));
        }
        assert!(p
            .steps()
            .iter()
            .all(|step| step.preconditions() == p.preconditions()));
        assert_eq!(
            p.final_getters(),
            &archive(&saved, image('a', 0x082002), ProfileId::Main).settings
        );
        assert!(p.final_extensions().is_none());
        assert_eq!(p.steps().len(), 1);
        assert_eq!(p.steps()[0].command(), "set_key");
        assert_eq!(p.expected_nvm(), saved);
        assert_eq!(p.before_nvm(), before);
        assert!(matches!(
            &p.steps()[0].expectations()[0],
            ReadExpectation::Getter {
                command: "get_key",
                ..
            }
        ));
        assert!(matches!(&p.steps()[0].expectations()[1],ReadExpectation::FullNvm(v) if v==&saved));
        let ReadExpectation::FullNvm(mut owned_snapshot) = p.final_readback() else {
            panic!("final readback must retain the full NVM snapshot");
        };
        assert_eq!(owned_snapshot, saved);
        owned_snapshot.fill(0xFF);
        assert_ne!(owned_snapshot, saved);
        assert_eq!(p.expected_nvm(), saved);
        assert_eq!(p.before_nvm(), before);
        assert!(matches!(&p.steps()[0].expectations()[1],ReadExpectation::FullNvm(v) if v==&saved));
    }
    #[test]
    fn core_direct_palette_and_macro_padding_block_before_planning() {
        let before = nvm(0x082002);
        let mut saved = before.clone();
        saved[3] = 1;
        assert!(plan(&saved, &before)
            .unwrap_err()
            .contains("no restore setter"));
        let mut saved = before.clone();
        saved[24] = 21;
        assert!(plan(&saved, &before).unwrap_err().contains("palette"));
        let mut saved = before.clone();
        saved[0x7f1] = 44;
        assert!(plan(&saved, &before).unwrap_err().contains("padding"));
    }
    #[test]
    fn macro_chunks_publish_only_at_end_and_preserve_unused_tail() {
        let before = nvm(0x082002);
        let mut saved = before.clone();
        // First macro text plus 16 terminators; final chunk owns terminator 16.
        saved[0x800..0x81e].fill(b'x');
        saved[0x81e..0x82e].fill(0);
        saved[0x7f1] = 46;
        let p = plan(&saved, &before).unwrap();
        assert!(p
            .steps()
            .iter()
            .all(|step| step.preconditions() == p.preconditions()));
        assert!(p
            .preconditions()
            .contains(&RestorePrecondition::FinalGetterReconciliation));
        assert_eq!(p.steps().len(), 2);
        assert_eq!(p.steps()[0].command(), "upload_macro_chunk");
        assert_eq!(p.steps()[0].expectations().len(), 2);
        assert!(matches!(
            p.steps()[1].expectations().last(),
            Some(ReadExpectation::FullNvm(_))
        ));
        assert_eq!(p.expected_nvm(), saved);
    }
    #[test]
    fn nonmatrix_processors_in_macro_and_encoder_are_rejected() {
        let before = nvm(0x082002);
        let mut saved = before.clone();
        saved[0x640..0x642].copy_from_slice(&0x5700u16.to_be_bytes());
        assert!(plan(&saved, &before)
            .unwrap_err()
            .contains("Unsupported encoders"));
        let mut saved = before.clone();
        saved[0x800..0x804].copy_from_slice(&[1, 5, 0x53, 0x7c]);
        saved[0x7f1] = 20;
        assert!(plan(&saved, &before)
            .unwrap_err()
            .contains("Unsupported macro"));
    }
    #[test]
    fn exact_transition_and_archive_binding_fail_closed() {
        let raw = nvm(0x082002);
        let a = image('a', 0x082002);
        let b = image('b', 0x082002);
        let archive = archive(&raw, a.clone(), ProfileId::Main);
        assert!(plan_with_registry(
            &archive,
            &raw,
            (None, true),
            ProfileId::Main,
            &b,
            &raw,
            (&[a.clone(), b.clone()], &[])
        )
        .is_err());
        assert!(plan_with_registry(
            &archive,
            &raw,
            (None, true),
            ProfileId::Main,
            &b,
            &raw,
            (
                &[a.clone(), b.clone()],
                &[(a.ihx_sha256.clone(), b.ihx_sha256.clone())]
            )
        )
        .is_ok());
        let mut altered = raw.clone();
        altered[0x3f] = 1;
        assert!(plan_with_registry(
            &archive,
            &altered,
            (None, true),
            ProfileId::Main,
            &a,
            &raw,
            (std::slice::from_ref(&a), &[])
        )
        .unwrap_err()
        .contains("archive"));
        assert!(plan_with_registry(
            &archive,
            &raw,
            (None, true),
            ProfileId::Main,
            &a,
            &raw,
            (&[a.clone(), a.clone()], &[])
        )
        .is_err());
    }
    #[test]
    fn schema_migration_is_exact_and_preserves_combos_macro_and_core() {
        let mut raw = nvm(0x082002);
        raw[0x6a8..0x7f0].fill(0x95);
        raw[0x123] = 0xab;
        let a = image('a', 0x082002);
        let b = image('b', SCHEMA);
        let pairs = vec![(a.ihx_sha256.clone(), b.ihx_sha256.clone())];
        assert!(migrate_with_registry(&raw, &a, &b, &[a.clone(), b.clone()], &[]).is_err());
        let migrated =
            migrate_with_registry(&raw, &a, &b, &[a.clone(), b.clone()], &pairs).unwrap();
        assert_eq!(&migrated[..37], &raw[..37]);
        assert_eq!(&migrated[40..0x6a8], &raw[40..0x6a8]);
        assert_eq!(&migrated[0x7f0..], &raw[0x7f0..]);
        assert_eq!(
            Extensions::decode_nvm(&migrated).unwrap().settings,
            QmkSettings::default()
        );
        assert!(!transition_allowed(
            &b,
            &a,
            &[(b.ihx_sha256.clone(), a.ihx_sha256.clone())],
            &[a.clone(), b.clone()]
        ));
    }
    #[test]
    fn inaccessible_typed_fields_reject_and_default_blanks_remain_byte_exact() {
        let before = nvm(SCHEMA);
        let id = image('a', SCHEMA);
        let archive = archive(&before, id.clone(), ProfileId::Code);
        let p = plan_with_registry(
            &archive,
            &before,
            (Some(ProfileId::Code), true),
            ProfileId::Code,
            &id,
            &before,
            (std::slice::from_ref(&id), &[]),
        )
        .unwrap();
        assert!(p.steps().is_empty());
        assert_eq!(
            p.final_extensions(),
            Some(&Extensions::decode_nvm(&before).unwrap())
        );
        assert!(p
            .preconditions()
            .contains(&RestorePrecondition::QueriedActiveQsid {
                expected: matrix_profile(ProfileId::Code)
                    .capabilities
                    .runtime_qmk_settings_ids
                    .clone()
            }));
        let mut source = before.clone();
        let mut extensions = Extensions::decode_nvm(&source).unwrap();
        extensions.settings.set(4, 321).unwrap();
        source[0x6a8..0x6c0].copy_from_slice(&extensions.settings.encode());
        let changed = super::tests::archive(&source, id.clone(), ProfileId::Code);
        assert!(plan_with_registry(
            &changed,
            &source,
            (Some(ProfileId::Code), true),
            ProfileId::Code,
            &id,
            &before,
            (std::slice::from_ref(&id), &[])
        )
        .unwrap_err()
        .contains("Inactive QMK"));
        let mut blank = before.clone();
        blank[0x6a8..0x6c0].fill(255);
        let p = plan_with_registry(
            &archive,
            &before,
            (Some(ProfileId::Code), true),
            ProfileId::Code,
            &id,
            &blank,
            (std::slice::from_ref(&id), &[]),
        )
        .unwrap();
        assert_eq!(p.expected_nvm(), blank);
    }
}
