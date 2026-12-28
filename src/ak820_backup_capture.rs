//! Immutable complete capture bytes. Construction never grants restore permission.
use crate::ak820_settings_backup::{canonical, BackupResult, ImageIdentity};
use crate::app::ak820_profile::ProfileId;
use std::collections::BTreeMap;

/// Byte stability only: success does not establish firmware trust or ownership.
pub(crate) fn check_stability(
    rom: &[u8],
    repeated_nvm: &[u8],
    repeated_manifest: &[u8],
) -> BackupResult<()> {
    if rom.len() != 65536
        || repeated_nvm.len() != crate::ak820_storage::SIZE
        || repeated_manifest.len() != 64
    {
        return Err("Incomplete repeated capture".into());
    }
    if rom[crate::ak820_storage::RANGE] != *repeated_nvm {
        return Err("Settings changed during backup capture".into());
    }
    if rom[0xef80..0xefc0] != *repeated_manifest {
        return Err("Image changed during backup capture".into());
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub(crate) struct CapturedBackup {
    profile: ProfileId,
    image: crate::ak820::ImageContract,
    identity: ImageIdentity,
    rgb_matches_saved: bool,
    files: BTreeMap<String, Vec<u8>>,
}
impl CapturedBackup {
    /// Synthetic UI state only; no ROM validation or trust is represented.
    #[cfg(test)]
    pub(crate) fn untrusted_ui_fixture() -> Self {
        let profile = ProfileId::Main;
        let identity = ImageIdentity {
            ihx_sha256: "fixture".into(),
            code_sha256: "fixture".into(),
            definition_sha256: "fixture".into(),
            schema: 0,
        };
        let mut files = BTreeMap::new();
        files.insert("saved-nvm.bin".into(), vec![0; crate::ak820_storage::SIZE]);
        Self {
            profile,
            image: crate::ak820::ImageContract::Beta4(profile),
            rgb_matches_saved: true,
            identity,
            files,
        }
    }
    pub(crate) fn profile(&self) -> ProfileId {
        self.profile
    }
    pub(crate) fn image(&self) -> crate::ak820::ImageContract {
        self.image
    }
    pub(crate) fn identity(&self) -> &ImageIdentity {
        &self.identity
    }
    pub(crate) fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }
    pub(crate) fn rgb_matches_saved(&self) -> bool {
        self.rgb_matches_saved
    }
    pub(crate) fn nvm(&self) -> &[u8] {
        &self.files["saved-nvm.bin"]
    }
    pub(crate) fn from_rom(
        profile: ProfileId,
        rom: Vec<u8>,
        rgb_matches_saved: bool,
    ) -> BackupResult<Self> {
        let manifest = rom.get(0xef80..0xefc0).ok_or("Incomplete capture ROM")?;
        let parsed =
            crate::ak820::parse_manifest(manifest).map_err(|_| "Invalid capture manifest")?;
        let image = crate::ak820::contract_for_hash(
            parsed.schema,
            &crate::ak820_settings_backup::sha256(&rom[0x2800..crate::ak820_storage::START]),
        )
        .ok_or("Unknown exact capture image")?;
        if image.profile() != Some(profile) {
            return Err("Capture profile mismatch".into());
        }
        let exact = image
            .matrix_profile()
            .ok_or("Missing profile contract")?
            .settings_identity
            .as_ref()
            .ok_or("Image lacks qualified settings identity")?;
        let identity = ImageIdentity {
            ihx_sha256: exact.ihx_sha256.clone(),
            code_sha256: exact.code_sha256.clone(),
            definition_sha256: exact.definition_sha256.clone(),
            schema: exact.nvm_schema,
        };
        if rom.len() != 65536 {
            return Err("Incomplete capture ROM".into());
        }
        let nvm = rom[crate::ak820_storage::RANGE].to_vec();
        let settings = crate::ak820_settings_model::decode_trusted_rom_for_image(
            &rom, &nvm, &identity, image,
        )?;
        let mut files = BTreeMap::new();
        files.insert("settings.json".into(), canonical(&settings)?);
        files.insert("before-full-rom.bin".into(), rom);
        files.insert("saved-nvm.bin".into(), nvm);
        files.insert(".gitignore".into(), b"*\n".to_vec());
        // Values, device paths and packet contents are deliberately excluded.
        let log = serde_json::json!({"operation":"stable-read-only-capture","full_rom_bytes":65536,"repeated_nvm_bytes":10240,"manifest_rechecked":true,"live_getters_reconciled":true,"live_rgb_matches_saved":rgb_matches_saved,"scope":"durable settings; volatile RGB is not substituted"});
        let mut log = serde_json::to_vec(&log).map_err(|_| "Capture metadata encoding failed")?;
        log.push(b'\n');
        files.insert("read-log.jsonl".into(), log);
        Ok(Self {
            profile,
            image,
            identity,
            rgb_matches_saved,
            files,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_stability_checks_exact_ranges_without_granting_trust() {
        let rom = vec![0; 65536];
        let mut nvm = vec![0; crate::ak820_storage::SIZE];
        let mut manifest = vec![0; 64];
        assert!(check_stability(&rom, &nvm, &manifest).is_ok());
        nvm[crate::ak820_storage::SIZE - 1] = 1;
        assert!(check_stability(&rom, &nvm, &manifest).is_err());
        nvm[crate::ak820_storage::SIZE - 1] = 0;
        manifest[63] = 1;
        assert!(check_stability(&rom, &nvm, &manifest).is_err());
        assert!(check_stability(&rom[..65535], &nvm, &manifest).is_err());
        assert!(CapturedBackup::from_rom(ProfileId::Main, rom, false).is_err());
    }
    #[test]
    fn capture_rejects_incomplete_or_untrusted_rom() {
        assert!(CapturedBackup::from_rom(ProfileId::Main, vec![0; 100], false).is_err());
        // Synthetic zero bytes must never become a trusted positive archive.
        assert!(CapturedBackup::from_rom(ProfileId::Main, vec![0; 65536], false).is_err());
    }
}
