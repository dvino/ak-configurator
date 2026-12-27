// SPDX-License-Identifier: GPL-3.0-or-later
//! Cache only public catalog bytes. The expected size and SHA-256 must come
//! from a fresh release index on every lookup, including in the helper.
//! 256 slots of up to 64 KiB. Collisions and I/O failures cost one download.
use super::{catalog::File, history::History, Issue};
use std::io::Write;
use std::path::Path;

pub(super) fn catalog(
    dir: Option<&Path>,
    file: &File,
    download: impl FnOnce() -> Result<Vec<u8>, Issue>,
) -> Result<Vec<u8>, Issue> {
    let dir = dir.filter(|path| {
        file.size <= 64 * 1024
            && super::catalog::digest(&file.sha256)
            && std::fs::create_dir_all(path).is_ok()
            && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
    });
    let slot = dir.map(|path| path.join(format!("{}.json", &file.sha256[..2])));
    if let Some(path) = &slot {
        if let Ok(Some(bytes)) = History::read_file(path, file.size) {
            if file.check(&bytes).is_ok() {
                return Ok(bytes);
            }
        }
    }
    let bytes = download()?;
    file.check(&bytes)?;
    if let (Some(dir), Some(path)) = (dir, slot) {
        if let Ok(mut temp) = tempfile::NamedTempFile::new_in(dir) {
            if temp.write_all(&bytes).is_ok() {
                // Atomic replacement also avoids following a slot symlink.
                let _ = temp.persist(path);
            }
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ak820_settings_backup::sha256;
    #[test]
    fn only_a_complete_digest_match_against_the_current_index_avoids_a_download() {
        let temp = tempfile::tempdir().unwrap();
        let dir = Some(temp.path());
        let published = b"catalog";
        let file = File {
            size: published.len() as u64,
            sha256: sha256(published),
        };
        let fetch = || Ok(published.to_vec());
        assert_eq!(catalog(dir, &file, fetch).unwrap(), published);
        assert!(catalog(dir, &file, || panic!("duplicate download")).is_ok());
        let path = temp.path().join(format!("{}.json", &file.sha256[..2]));
        for corrupt in ["replace", "short", "oversize catalog"] {
            std::fs::write(&path, corrupt).unwrap();
            assert_eq!(
                catalog(dir, &file, || Err(Issue::Offline)),
                Err(Issue::Offline)
            );
            assert_eq!(
                catalog(dir, &file, || Ok(b"invalid".to_vec())),
                Err(Issue::Invalid)
            );
            assert_eq!(catalog(dir, &file, fetch).unwrap(), published);
        }
        let mut other = file.clone();
        other.sha256.replace_range(
            2..4,
            if &file.sha256[2..4] == "00" {
                "01"
            } else {
                "00"
            },
        );
        assert_eq!(
            catalog(dir, &other, || Err(Issue::Offline)),
            Err(Issue::Offline)
        );
        assert_eq!(catalog(Some(&path), &file, fetch).unwrap(), published);
        let big = vec![1; 65537];
        let large = File {
            size: big.len() as u64,
            sha256: sha256(&big),
        };
        assert_eq!(catalog(dir, &large, || Ok(big.clone())).unwrap(), big);
        assert_eq!(
            catalog(dir, &large, || Err(Issue::Offline)),
            Err(Issue::Offline)
        );
    }
}
