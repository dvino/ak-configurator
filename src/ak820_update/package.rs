// SPDX-License-Identifier: GPL-3.0-or-later
//! Extract only data needed by the local packer. Never invoke a downloaded
//! installer or script and never extract archive paths to the filesystem.
use super::catalog::{required, File};
use super::{Issue, Offer};
use crate::ak820_settings_backup::{parse_json, sha256};
use std::io::{Cursor, Read};

pub(crate) struct Inputs {
    pub(crate) ihx: String,
    pub(crate) map: String,
}

impl Inputs {
    pub(super) fn defaults(
        &self,
        image: &super::Source,
        symbols: &crate::ak820_image_pack::Symbols,
    ) -> Result<Vec<u8>, String> {
        use crate::{ak820_image_pack as pack, ak820_storage as storage};

        let declared = image.defaults()?;
        let nvm =
            pack::update_defaults(&self.ihx, symbols, declared.get(storage::LEADER_TIMEOUT)?)?;
        if nvm[storage::QS] != declared.encode() {
            return Err("Linked defaults differ from the release catalog".into());
        }
        Ok(nvm)
    }

    pub(super) fn read(offer: &Offer, bytes: &[u8]) -> Result<Self, Issue> {
        Self::verified(&offer.release, &offer.bundle, bytes)
    }

    pub(super) fn verified(
        release: &super::catalog::Published,
        file: &File,
        bytes: &[u8],
    ) -> Result<Self, Issue> {
        file.check(bytes)?;
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| Issue::Invalid)?;
        if zip.len() > 512
            || zip.has_duplicate_names()
            || zip.has_overlapping_entries().map_err(|_| Issue::Invalid)?
        {
            return Err(Issue::Invalid);
        }
        zip.validate_header_consistency()
            .map_err(|_| Issue::Invalid)?;
        let mut member = |path: &str| -> Result<Vec<u8>, Issue> {
            let name = format!("profiles/main/{path}");
            let record = required(&release.files, &name)?;
            let entry = zip.by_name(&name).map_err(|_| Issue::Invalid)?;
            let limit = if path == super::protocol::REPORT {
                3 * 1024 * 1024
            } else {
                1024 * 1024
            };
            if entry.size() != record.size
                || entry.size() > limit
                || !entry.is_file()
                || entry.name_raw() != name.as_bytes()
            {
                return Err(Issue::Invalid);
            }
            let mut data = Vec::new();
            entry
                .take(record.size + 1)
                .read_to_end(&mut data)
                .map_err(|_| Issue::Invalid)?;
            record.check(&data)?;
            Ok(data)
        };
        let approved = parse_json(&member("approved-release.json")?).map_err(|_| Issue::Invalid)?;
        let manifest = member("installer-release.json")?;
        if approved["format"] != "ak820-installer-approval-1"
            || approved["manifest_sha256"] != sha256(&manifest)
        {
            return Err(Issue::Invalid);
        }
        let installer = parse_json(&manifest).map_err(|_| Issue::Invalid)?;
        if installer["format"] != "ak820-installer-release-2" {
            return Err(Issue::NewApp);
        }
        if super::catalog::denied(&approved) || super::catalog::denied(&installer) {
            return Err(Issue::Withdrawn);
        }
        if installer["hardware"] != "AJAZZ AK820 wired / VS11K28A / 320F:505B"
            || installer["release"] != approved["release"]
            || !installer["release"].is_string()
            || installer["trial_only"] != false
            || !installer["install_modes"]
                .as_array()
                .is_some_and(|a| a.iter().any(|mode| mode == "permanent"))
        {
            return Err(Issue::Conflict);
        }
        let mut checked = |name| -> Result<Vec<u8>, Issue> {
            let data = member(name)?;
            let file: File = serde_json::from_value(installer["files"][name].clone())
                .map_err(|_| Issue::Invalid)?;
            file.check(&data)?;
            Ok(data)
        };
        if !release.protocol_declared() {
            let policy = checked("reviews/program-policy.json")?;
            let attestation = checked("reports/build-attestation.json")?;
            let report = checked(super::protocol::REPORT)?;
            super::protocol::check(
                &policy,
                &attestation,
                &report,
                &release.image.ihx,
                &release.map,
            )?;
        }
        let definition =
            parse_json(&checked("reference/vial.json")?).map_err(|_| Issue::Invalid)?;
        let mut canonical = serde_json::to_vec_pretty(&definition).map_err(|_| Issue::Invalid)?;
        canonical.push(b'\n');
        if sha256(&canonical) != release.definition {
            return Err(Issue::Invalid);
        }
        let ihx = checked("firmware/application.ihx")?;
        let map = checked("firmware/application.map")?;
        if sha256(&ihx) != release.image.ihx || sha256(&map) != release.map {
            return Err(Issue::Invalid);
        }
        Ok(Self {
            ihx: String::from_utf8(ihx).map_err(|_| Issue::Invalid)?,
            map: String::from_utf8(map).map_err(|_| Issue::Invalid)?,
        })
    }
}

/// A blank QS record uses the installed image's defaults. Freeze those
/// values in the outgoing payload even if the new image changes them.
fn transferred_settings(source: &super::Source, rom: &[u8]) -> Result<Vec<u8>, String> {
    use crate::{ak820_image_pack as pack, ak820_storage as storage};
    if !source.settings_compatible || rom.len() != 65536 {
        return Err("Incompatible keyboard settings".into());
    }
    let mut nvm = rom[storage::RANGE].to_vec();
    if crate::ak820_current::blank_settings(&nvm[storage::QS]) {
        if source.supports_editor() {
            nvm[storage::QS].copy_from_slice(&super::current_defaults()?[storage::QS]);
        } else {
            let code = &rom[pack::APP_START..storage::START];
            if sha256(code) != source.code {
                return Err("Installed image differs from the release".into());
            }
            let declared = source.defaults()?;
            let linked =
                pack::installed_settings_defaults(code, declared.get(storage::LEADER_TIMEOUT)?)?;
            if &linked != declared {
                return Err("Installed defaults differ from the release catalog".into());
            }
            nvm[storage::QS].copy_from_slice(&declared.encode());
        }
    }
    let rgb = crate::ak820_settings_backup::rgb_wire(&nvm[24..32], false)?;
    crate::ak820_settings_model::settings_from_nvm_for_contract(
        &nvm,
        &rgb,
        true,
        Some(crate::ak820::ImageContract::CurrentMain),
    )?;
    Ok(nvm)
}

impl Offer {
    pub(crate) fn prepare_bytes(
        &self,
        source: Vec<u8>,
        inputs: &Inputs,
    ) -> Result<crate::ak820_installer::PreparedImageBytes, String> {
        use crate::ak820_image_pack as pack;
        use crate::ak820_installer::PreparedImageBytes;
        let target = &self.release.image;
        if self.release.effect(&self.source) != Ok(self.effect)
            || sha256(inputs.ihx.as_bytes()) != target.ihx
            || sha256(inputs.map.as_bytes()) != self.release.map
        {
            return Err("The approved update changed".into());
        }
        pack::verify_update_source(&source, &self.source.code)?;
        let symbols = pack::read_symbols(&inputs.map)?;
        let defaults = inputs.defaults(target, &symbols)?;
        let nvm = if self.effect.reset() {
            defaults
        } else {
            transferred_settings(&self.source, &source)?
        };
        let payload = pack::pack_update(
            &source,
            &self.source.code,
            &inputs.ihx,
            &symbols,
            &nvm,
            &target.code,
        )?;
        if payload[crate::ak820_storage::START - pack::APP_START
            ..crate::ak820_storage::END - pack::APP_START]
            != nvm
        {
            return Err("Unexpected settings in prepared update".into());
        }
        let mut expected = source.clone();
        expected[pack::APP_START..pack::APP_END].copy_from_slice(&payload);
        Ok(PreparedImageBytes::Raw {
            source,
            payload,
            expected,
        })
    }

    pub(crate) fn validate_images(
        &self,
        images: &crate::ak820_installer::PreparedImageBytes,
    ) -> Result<(), String> {
        use crate::ak820_image_pack as pack;
        if self.release.effect(&self.source) != Ok(self.effect) {
            return Err("No matching directed update".into());
        }
        pack::verify_update_source(images.source(), &self.source.code)?;
        pack::verify_update_payload(images.payload(), &self.release.image.code)?;
        let expected = images.expected();
        if expected.len() != 65536
            || expected[..pack::APP_START] != images.source()[..pack::APP_START]
            || expected[pack::APP_END..] != images.source()[pack::APP_END..]
            || expected[pack::APP_START..pack::APP_END] != *images.payload()
            || (!self.effect.reset()
                && expected[crate::ak820_storage::RANGE]
                    != transferred_settings(&self.source, images.source())?)
        {
            return Err("Unexpected update boundaries or settings".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820_storage as storage;

    #[test]
    fn transfers_require_explicit_records_or_verified_source_defaults() {
        let current = super::super::Source::current();
        let mut later = current.clone();
        later.tag = "v0.6.1".into();
        later.code = "a".repeat(64);
        let mut settings = super::super::current_defaults().unwrap().to_vec();
        settings[3] = 4;
        settings[5] &= !4;
        let mut rom = vec![0; 65536];
        rom[storage::RANGE].copy_from_slice(&settings);
        for source in [&current, &later] {
            assert_eq!(transferred_settings(source, &rom).unwrap(), settings);
            assert!(transferred_settings(source, &rom[..70]).is_err());
            for offset in [3, storage::QS.start, storage::QS.end - 1] {
                let mut invalid = rom.clone();
                invalid[storage::START + offset] ^= 1;
                assert!(transferred_settings(source, &invalid).is_err());
            }
        }
        for fill in [0, 0xff] {
            let mut blank = rom.clone();
            blank[storage::RANGE][storage::QS].fill(fill);
            assert_eq!(transferred_settings(&current, &blank).unwrap(), settings);
            assert!(transferred_settings(&later, &blank).is_err());
        }
    }
}
