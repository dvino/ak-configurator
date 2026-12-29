// SPDX-License-Identifier: GPL-3.0-or-later
//! Local records can only restrict an offer. No executable input is read here.
//! Pins for each release and packed program, plus restrictive name records.
//! GUI and MCP need no shared read-modify-write of the preferences file.
use super::{catalog, Issue, Source};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub(super) struct History(pub PathBuf);

impl History {
    pub fn local() -> Result<Self, Issue> {
        let path = crate::config_dir()
            .ok_or(Issue::History)?
            .join(crate::APP_ID)
            .join("keyboard-releases");
        Ok(Self(path))
    }

    fn path(&self, tag: &str, suffix: &str) -> Result<PathBuf, Issue> {
        catalog::version(tag).ok_or(Issue::Invalid)?;
        Ok(self.0.join(format!("{tag}.{suffix}")))
    }

    fn check_directory(&self) -> Result<(), Issue> {
        match fs::symlink_metadata(&self.0) {
            Ok(m) if m.is_dir() => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(Issue::History),
        }
    }

    fn save_once(&self, path: &Path, data: &[u8]) -> Result<(), Issue> {
        fs::create_dir_all(&self.0).map_err(|_| Issue::History)?;
        if !fs::symlink_metadata(&self.0).is_ok_and(|m| m.is_dir()) {
            return Err(Issue::History);
        }
        // Existing records never need a second write. Callers independently
        // check pin contents, including after a concurrent first write.
        match fs::symlink_metadata(path) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(Issue::History),
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.0).map_err(|_| Issue::History)?;
        file.write_all(data)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| Issue::History)?;
        match file.persist_noclobber(path) {
            Ok(_) => Ok(()),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(_) => Err(Issue::History),
        }
    }

    // A conflicting claim on a packed program outlives a lost connection.
    pub fn check_code(&self, code: &str) -> Result<(), Issue> {
        if !catalog::digest(code) {
            return Err(Issue::Invalid);
        }
        self.check_directory()?;
        match fs::symlink_metadata(self.0.join(format!("{code}.ambiguous"))) {
            Ok(_) => Err(Issue::Ambiguous),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Issue::History),
        }
    }

    pub fn reject_ambiguous<T>(&self, code: &str) -> Result<T, Issue> {
        if !catalog::digest(code) {
            return Err(Issue::Invalid);
        }
        self.save_once(
            &self.0.join(format!("{code}.ambiguous")),
            b"multiple release identities\n",
        )?;
        Err(Issue::Ambiguous)
    }

    pub fn block(&self, tag: &str) -> Result<(), Issue> {
        self.save_once(&self.path(tag, "blocked")?, b"withdrawn or changed\n")
    }

    pub fn check_block(&self, tag: &str) -> Result<(), Issue> {
        self.check_directory()?;
        match fs::symlink_metadata(self.path(tag, "blocked")?) {
            Ok(_) => Err(Issue::Withdrawn),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Issue::History),
        }
    }

    pub fn check(&self, tag: &str, hash: &str) -> Result<(), Issue> {
        if !catalog::digest(hash) {
            return Err(Issue::Invalid);
        }
        self.check_block(tag)?;
        if (tag == catalog::BASE_TAG && hash != catalog::base_pin())
            || (tag == catalog::STABLE_TAG && hash != catalog::stable_pin())
        {
            return Err(Issue::Changed);
        }
        Self::compare(&self.path(tag, "sha256")?, hash)
    }

    fn compare(pin: &Path, hash: &str) -> Result<(), Issue> {
        let Some(data) = Self::read_file(pin, 64)? else {
            return Ok(());
        };
        let bytes = std::str::from_utf8(&data).map_err(|_| Issue::History)?;
        if !catalog::digest(bytes) {
            return Err(Issue::History);
        }
        if bytes != hash {
            return Err(Issue::Changed);
        }
        Ok(())
    }

    pub(super) fn read_file(pin: &Path, size: u64) -> Result<Option<Vec<u8>>, Issue> {
        match fs::symlink_metadata(pin) {
            Ok(m) if m.is_file() && m.len() == size => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            _ => return Err(Issue::History),
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x0020_0000);
        }
        let mut bytes = Vec::new();
        let file = options.open(pin).map_err(|_| Issue::History)?;
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == size)
        {
            return Err(Issue::History);
        }
        file.take(size.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|_| Issue::History)?;
        if bytes.len() as u64 != size {
            return Err(Issue::History);
        }
        Ok(Some(bytes))
    }

    /// Identical RC and stable publications do not need a rewrite. A new
    /// claim with different linked bytes, metadata or restrictions cannot
    /// silently take over a known CODE, even if the old tag has disappeared.
    pub fn remember_image(&self, image: &Source) -> Result<(), Issue> {
        self.check_code(&image.code)?;
        if Source::pinned(&image.code).is_some_and(|p| !p.same_build(image)) {
            return self.reject_ambiguous(&image.code);
        }
        let file = self.0.join(format!("{}.build", image.code));
        self.save_once(&file, image.build.as_bytes())?;
        match Self::compare(&file, &image.build) {
            Err(Issue::Changed) => return self.reject_ambiguous(&image.code),
            result => result?,
        }
        self.save_once(
            &self.name_record(&image.tag, &image.code)?,
            b"published name\n",
        )
    }

    fn name_record(&self, tag: &str, code: &str) -> Result<PathBuf, Issue> {
        catalog::version(tag).ok_or(Issue::Invalid)?;
        if !catalog::digest(code) {
            return Err(Issue::Invalid);
        }
        let key = crate::ak820_settings_backup::sha256(format!("{tag}|{code}").as_bytes());
        Ok(self.0.join(format!("{key}.name")))
    }

    /// A tag-specific conflict applies even under another label. Local
    /// records can veto a transfer but can never establish eligibility.
    pub fn check_blocked_names(
        &self,
        source: &Source,
        target: &catalog::Published,
    ) -> Result<(), Issue> {
        self.check_directory()?;
        for tag in target.blocked_tags() {
            if tag == source.tag || Source::pinned(&source.code).is_some_and(|p| p.tag == tag) {
                return Err(Issue::Conflict);
            }
            match fs::symlink_metadata(self.name_record(tag, &source.code)?) {
                Ok(_) => return Err(Issue::Conflict),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(Issue::History),
            }
        }
        Ok(())
    }

    pub fn remember(&self, tag: &str, hash: &str) -> Result<(), Issue> {
        let evidence = self.check(tag, hash).and_then(|_| {
            self.save_once(&self.path(tag, "sha256")?, hash.as_bytes())?;
            self.check(tag, hash)
        });
        if evidence == Err(Issue::Changed) {
            self.block(tag)?;
        }
        evidence
    }

    /// Input must be a complete successful release listing. A failed page,
    /// rate limit or unavailable network must never be treated as a withdrawal.
    pub fn reconcile(
        &self,
        listed: &std::collections::BTreeMap<semver::Version, super::github::Release>,
    ) -> Result<(), Issue> {
        self.check_directory()?;
        let mut known = vec![catalog::BASE_TAG.to_owned()];
        match fs::read_dir(&self.0) {
            Ok(entries) => {
                for entry in entries {
                    let name = entry.map_err(|_| Issue::History)?.file_name();
                    if let Some(tag) = name
                        .to_str()
                        .and_then(|s| s.strip_suffix(".sha256"))
                        .filter(|t| catalog::version(t).is_some())
                    {
                        known.push(tag.to_owned());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(Issue::History),
        }
        known.sort_unstable();
        known.dedup();
        for tag in known {
            let Some(release) = listed.get(&catalog::version(&tag).ok_or(Issue::Invalid)?) else {
                self.block(&tag)?;
                continue;
            };
            // A formerly complete release that lost or changed even one
            // required asset cannot be revived by losing the network later.
            match release.pin().and_then(|pin| self.check(&tag, &pin)) {
                Ok(()) | Err(Issue::Withdrawn) => {}
                Err(Issue::History) => return Err(Issue::History),
                Err(_) => self.block(&tag)?,
            }
        }
        Ok(())
    }
}
