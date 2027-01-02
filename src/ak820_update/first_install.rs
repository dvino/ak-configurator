// SPDX-License-Identifier: GPL-3.0-or-later
//! First installation builds the single bundled Main target from a verified
//! OEM capture. No file, restore manifest or external program can supply it.
use super::{catalog, history::History, Inputs, Issue, ReleaseObservation, Source};
use crate::{ak820_current as current, ak820_image_pack as pack, ak820_storage as storage};

pub(super) fn bundled() -> Result<(catalog::Published, Inputs), Issue> {
    let release = catalog::Published::bundled()?;
    if release.image != Source::current() || !release.protocol_declared() {
        return Err(Issue::Invalid);
    }
    let file = catalog::File {
        size: current::BUNDLE.len() as u64,
        sha256: catalog::BASE_BUNDLE.to_owned(),
    };
    let inputs = Inputs::verified(&release, &file, current::BUNDLE)?;
    Ok((release, inputs))
}

fn allowed(observation: &ReleaseObservation, history: &History) -> Result<(), Issue> {
    let release = catalog::Published::bundled()?;
    if release.image != Source::current() || !release.protocol_declared() {
        return Err(Issue::Invalid);
    }
    if observation.blocks(&release.image.tag, &release.image.catalog) {
        return Err(Issue::Withdrawn);
    }
    history.check_code(&release.image.code)?;
    history.check_blocked_names(&release.image, &release)?;
    history.check(&release.image.tag, catalog::base_pin())
}

/// Local records may veto the bundle. Neither history nor a remote tag can
/// enable another firmware image on the first-install path.
pub(crate) fn recheck() -> Result<(), Issue> {
    let observation = crate::app::read_release_observation()
        .map_err(|_| Issue::History)?
        .unwrap_or_default();
    allowed(&observation, &History::local()?)
}

pub(crate) struct Plan {
    original: Vec<u8>,
    expected: Vec<u8>,
}
impl Plan {
    pub(crate) fn prepare(original: Vec<u8>) -> Result<Self, String> {
        let (release, inputs) = bundled().map_err(|_| "Bundled image unavailable")?;
        let defaults = super::current_defaults()?;
        let symbols = pack::read_symbols(&inputs.map)?;
        let payload = pack::pack_first_install(&inputs.ihx, &symbols, &original, defaults)?;
        pack::verify_update_payload(payload.bytes(), &release.image.code)?;
        crate::ak820_loader::PayloadReports::new(payload.bytes())?;
        let mut expected = original.clone();
        expected[pack::APP_START..pack::APP_END].copy_from_slice(payload.bytes());
        if expected[storage::RANGE] != *defaults
            || expected[0x2830..0x2887] != original[0xe650..0xe6a7]
        {
            return Err("Unexpected factory settings or device routine".into());
        }
        pack::verify_update_source(&expected, &release.image.code)?;
        Ok(Self { original, expected })
    }

    #[cfg(test)]
    pub(crate) fn modeled(original: Vec<u8>, payload: &[u8]) -> Self {
        assert_eq!(original.len(), 65536);
        let mut expected = original.clone();
        expected[pack::APP_START..pack::APP_END].copy_from_slice(payload);
        Self { original, expected }
    }

    pub(crate) fn original(&self) -> &[u8] {
        &self.original
    }
    pub(crate) fn payload(&self) -> &[u8] {
        &self.expected[pack::APP_START..pack::APP_END]
    }
    pub(crate) fn verify_readback(&self, bytes: &[u8]) -> Result<(), String> {
        // Includes the complete marker page and both protected sections.
        if self.expected != bytes {
            return Err("Readback differs from the prepared image".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_bundled_first_install_rejects_bad_oem_and_revocations() {
        let (release, _) = bundled().unwrap();
        assert_eq!(release.image, Source::current());
        for len in [0, 0x27c4, 65535, 65536, 65537] {
            assert!(Plan::prepare(vec![0; len]).is_err());
        }
        let tmp = tempfile::tempdir().unwrap();
        let history = History(tmp.path().into());
        assert_eq!(allowed(&ReleaseObservation::default(), &history), Ok(()));
        history.block(catalog::BASE_TAG).unwrap();
        assert!(allowed(&ReleaseObservation::default(), &history).is_err());
    }
}
