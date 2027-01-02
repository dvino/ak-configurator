//! Bounded local directory I/O for the firmware settings backup format.
//!
//! Layout and publication order are adapted from `tools/installer/settings_backup.py`
//! at firmware revision `bef20f89d3da01d770767919bc7c8fc3c3a1a808`. This module
//! handles local bytes only: it does not capture a device or perform HID I/O.
use crate::ak820_settings_backup::{
    canonical, parse_json, sha256, BackupResult, ImageIdentity, ValidatedArchive, FILES, FORMAT_V3,
};
use crate::ak820_settings_model::{
    profile_image_for_identity, validate_image_archive, validate_profile_archive,
};
use crate::app::ak820_profile::ProfileId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[cfg(all(test, target_os = "linux"))]
use std::fs;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

const MANIFEST: &str = "manifest.json";
const MANIFEST_LIMIT: usize = 65_536;
const ENTRY_COUNT: usize = FILES.len() + 1;
const HISTORY_ENTRY_LIMIT: usize = 1024;

type BackupDirectoryContents = (Vec<u8>, BTreeMap<String, Vec<u8>>);

/// A fully validated immutable backup. The underlying archive and file bytes
/// are shared by clones and cannot be modified through this API.
#[derive(Clone)]
pub(crate) struct LoadedBackup {
    archive: Arc<ValidatedArchive>,
    manifest_raw: Arc<Vec<u8>>,
    files: Arc<BTreeMap<String, Vec<u8>>>,
    source_profile: Option<ProfileId>,
}
impl LoadedBackup {
    /// Synthetic UI state only; this bypasses validation and proves no ROM trust.
    #[cfg(test)]
    pub(crate) fn untrusted_ui_fixture() -> Self {
        let snapshot = crate::ak820_backup_capture::CapturedBackup::untrusted_ui_fixture();
        let archive = ValidatedArchive {
            manifest_sha256: "fixture".into(),
            manifest: json!({"created_utc":"fixture"}),
            settings: json!({}),
            source: snapshot.identity().clone(),
        };
        Self {
            archive: Arc::new(archive),
            manifest_raw: Arc::new(b"{}".to_vec()),
            files: Arc::new(snapshot.files().clone()),
            source_profile: Some(ProfileId::Main),
        }
    }
    pub(crate) fn archive(&self) -> &ValidatedArchive {
        &self.archive
    }
    pub(crate) fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }
    pub(crate) fn source_profile(&self) -> Option<ProfileId> {
        self.source_profile
    }
    pub(crate) fn nvm(&self) -> &[u8] {
        &self.files["saved-nvm.bin"]
    }
    pub(crate) fn manifest_raw(&self) -> &[u8] {
        &self.manifest_raw
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BackupHistoryEntry {
    pub(crate) name: String,
    pub(crate) path: std::path::PathBuf,
    pub(crate) created_utc: String,
    /// Only fully validated settings archives have an addressable ID.
    /// Memory copies are listed by date and reason only.
    pub(crate) settings_id: Option<String>,
    pub(crate) interrupted_macros: bool,
}
#[derive(Clone, Debug)]
pub(crate) struct BackupHistory {
    pub(crate) entries: Vec<BackupHistoryEntry>,
    pub(crate) invalid_skipped: usize,
}

fn invalid() -> String {
    "Invalid or inaccessible backup directory".into()
}

fn allowed_name(name: &std::ffi::OsStr) -> bool {
    name == MANIFEST || FILES.iter().any(|(entry, _)| name == *entry)
}

#[cfg(target_os = "windows")]
#[path = "ak820_backup_windows.rs"]
mod windows;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod anchored {
    use super::*;
    use std::ffi::{CStr, CString, OsStr, OsString};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Component;

    // macOS mode bits do not remove inherited extended ACL grants. Strip
    // ACLs through the owned descriptor, then verify the empty ACL before any
    // private bytes are written. Parent ACLs are checked without modifying them.
    #[cfg(target_os = "macos")]
    mod privacy {
        use super::*;
        use std::ffi::c_void;
        extern "C" {
            fn acl_init(count: i32) -> *mut c_void;
            fn acl_free(value: *mut c_void) -> i32;
            fn acl_get_fd_np(fd: i32, kind: i32) -> *mut c_void;
            fn acl_set_fd_np(fd: i32, acl: *mut c_void, kind: i32) -> i32;
            fn acl_valid(acl: *mut c_void) -> i32;
            fn acl_get_entry(acl: *mut c_void, entry: i32, out: *mut *mut c_void) -> i32;
        }
        struct Acl(*mut c_void);
        impl Drop for Acl {
            fn drop(&mut self) {
                unsafe {
                    acl_free(self.0);
                }
            }
        }
        pub(super) fn empty(file: &File) -> BackupResult<()> {
            let acl = unsafe { acl_get_fd_np(file.as_raw_fd(), 0x100) };
            if acl.is_null() {
                return if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
                    Ok(())
                } else {
                    Err(invalid())
                };
            }
            let acl = Acl(acl);
            if unsafe { acl_valid(acl.0) } != 0 {
                return Err(invalid());
            }
            let mut entry = std::ptr::null_mut();
            if unsafe { acl_get_entry(acl.0, 0, &mut entry) } == 0 {
                return Err("Backup paths with extended ACL grants are unsupported".into());
            }
            if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINVAL) {
                return Err(invalid());
            }
            Ok(())
        }
        pub(super) fn strip(file: &File) -> BackupResult<()> {
            let acl = Acl(unsafe { acl_init(0) });
            if acl.0.is_null() || unsafe { acl_set_fd_np(file.as_raw_fd(), acl.0, 0x100) } != 0 {
                return Err(invalid());
            }
            empty(file)
        }
        #[cfg(test)]
        mod tests {
            use super::*;
            #[test]
            fn inherited_acl_grants_are_removed_before_private_writes() {
                let temp = tempfile::tempdir().unwrap();
                let path = temp.path().join("empty-private-member");
                let file = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .unwrap();
                let status = std::process::Command::new("/bin/chmod")
                    .args(["+a", "everyone allow read,write"])
                    .arg(&path)
                    .status()
                    .unwrap();
                assert!(status.success());
                assert!(empty(&file).is_err());
                strip(&file).unwrap();
                empty(&file).unwrap();
                assert_eq!(file.metadata().unwrap().len(), 0);
            }
        }
    }
    fn name(value: &OsStr) -> BackupResult<CString> {
        CString::new(value.as_bytes()).map_err(|_| invalid())
    }
    pub(super) fn open_at(dir: &File, entry: &OsStr, flags: i32, mode: u32) -> BackupResult<File> {
        let entry = name(entry)?;
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                entry.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
                // openat is variadic: Darwin mode_t is u16 and must undergo
                // C's integer promotion before crossing the ABI boundary.
                mode as libc::c_uint,
            )
        };
        if fd < 0 {
            Err(invalid())
        } else {
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    }
    pub(super) fn directory(path: &Path) -> BackupResult<File> {
        // Traverse every component from an already opened root/cwd. Never follow
        // a symlink in an ancestor, and never re-resolve an anchored directory.
        let mut dir =
            File::open(if path.is_absolute() { "/" } else { "." }).map_err(|_| invalid())?;
        for component in path.components() {
            match component {
                Component::RootDir | Component::CurDir => {}
                Component::Normal(part) => {
                    dir = open_at(&dir, part, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
                }
                _ => return Err(invalid()),
            }
        }
        Ok(dir)
    }
    pub(super) fn regular(dir: &File, entry: &str, maximum: usize) -> BackupResult<Vec<u8>> {
        // NONBLOCK prevents a swapped FIFO from hanging before fstat rejects it.
        let file = open_at(dir, OsStr::new(entry), libc::O_RDONLY, 0)?;
        let metadata = file.metadata().map_err(|_| invalid())?;
        if !metadata.is_file() || metadata.len() > maximum as u64 {
            return Err(invalid());
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(maximum as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid())?;
        if bytes.len() > maximum || bytes.len() as u64 != metadata.len() {
            return Err(invalid());
        }
        Ok(bytes)
    }
    pub(super) fn read(dir: &File) -> BackupResult<BackupDirectoryContents> {
        // A distinct open description resets the directory offset on each read.
        let scan = open_at(dir, OsStr::new("."), libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
        use std::os::fd::IntoRawFd;
        let fd = scan.into_raw_fd();
        let stream = unsafe { libc::fdopendir(fd) };
        if stream.is_null() {
            unsafe {
                libc::close(fd);
            }
            return Err(invalid());
        }
        struct Stream(*mut libc::DIR);
        impl Drop for Stream {
            fn drop(&mut self) {
                unsafe {
                    libc::closedir(self.0);
                }
            }
        }
        let stream = Stream(stream);
        let mut names = std::collections::BTreeSet::new();
        loop {
            // readdir signals both EOF and failure with null; preserve failures.
            #[cfg(target_os = "linux")]
            let errno = unsafe { libc::__errno_location() };
            #[cfg(target_os = "macos")]
            let errno = unsafe { libc::__error() };
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            unsafe {
                *errno = 0;
            }
            let item = unsafe { libc::readdir(stream.0) };
            if item.is_null() {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if unsafe { *errno } != 0 {
                    return Err(invalid());
                }
                break;
            }
            let raw = unsafe { CStr::from_ptr((*item).d_name.as_ptr()) }.to_bytes();
            if raw == b"." || raw == b".." {
                continue;
            }
            let entry = OsStr::from_bytes(raw);
            if !allowed_name(entry) || !names.insert(raw.to_vec()) || names.len() > ENTRY_COUNT {
                return Err(invalid());
            }
        }
        if names.len() != ENTRY_COUNT {
            return Err(invalid());
        }
        let manifest = regular(dir, MANIFEST, MANIFEST_LIMIT)?;
        let mut files = BTreeMap::new();
        for (entry, maximum) in FILES {
            files.insert(entry.to_owned(), regular(dir, entry, maximum)?);
        }
        if regular(dir, MANIFEST, MANIFEST_LIMIT)? != manifest {
            return Err("Backup manifest changed during read".into());
        }
        Ok((manifest, files))
    }
    pub(super) fn children(dir: &File) -> BackupResult<Vec<(OsString, bool)>> {
        let scan = open_at(dir, OsStr::new("."), libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
        use std::os::fd::IntoRawFd;
        let fd = scan.into_raw_fd();
        let stream = unsafe { libc::fdopendir(fd) };
        if stream.is_null() {
            unsafe {
                libc::close(fd);
            }
            return Err(invalid());
        }
        struct Stream(*mut libc::DIR);
        impl Drop for Stream {
            fn drop(&mut self) {
                unsafe {
                    libc::closedir(self.0);
                }
            }
        }
        let stream = Stream(stream);
        let mut out = Vec::new();
        loop {
            #[cfg(target_os = "linux")]
            let errno = unsafe { libc::__errno_location() };
            #[cfg(target_os = "macos")]
            let errno = unsafe { libc::__error() };
            unsafe {
                *errno = 0;
            }
            let item = unsafe { libc::readdir(stream.0) };
            if item.is_null() {
                if unsafe { *errno } != 0 {
                    return Err(invalid());
                }
                break;
            }
            let raw = unsafe { CStr::from_ptr((*item).d_name.as_ptr()) }.to_bytes();
            if raw == b"." || raw == b".." {
                continue;
            }
            if out.len() >= HISTORY_ENTRY_LIMIT {
                return Err("Backup history contains too many entries".into());
            }
            let name = OsStr::from_bytes(raw).to_os_string();
            let is_dir = open_at(dir, &name, libc::O_RDONLY | libc::O_DIRECTORY, 0).is_ok();
            out.push((name, is_dir));
        }
        Ok(out)
    }
    pub(super) struct Stage {
        pub parent: File,
        pub dir: File,
        pub name: CString,
        published: bool,
    }
    impl Stage {
        pub(super) fn new(parent: File) -> BackupResult<Self> {
            use std::os::unix::fs::MetadataExt;
            use std::sync::atomic::{AtomicU64, Ordering};
            // A directory writable by another user could substitute the stage
            // name before publication. Require an owner-controlled parent.
            #[cfg(target_os = "macos")]
            privacy::empty(&parent)?;
            let metadata = parent.metadata().map_err(|_| invalid())?;
            if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o022 != 0 {
                return Err("Backup destination parent must be owned by the current user and not writable by group or others".into());
            }
            static NEXT: AtomicU64 = AtomicU64::new(0);
            for _ in 0..128 {
                let entry = CString::new(format!(
                    ".ak820-pending-{}-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|_| invalid())?
                        .as_nanos(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ))
                .unwrap();
                if unsafe { libc::mkdirat(parent.as_raw_fd(), entry.as_ptr(), 0o700) } != 0 {
                    continue;
                }
                // Install cleanup immediately: a restrictive umask can make the
                // newly created directory impossible to open even for its owner.
                struct Pending<'a> {
                    parent: &'a File,
                    name: &'a CStr,
                    armed: bool,
                }
                impl Drop for Pending<'_> {
                    fn drop(&mut self) {
                        if self.armed {
                            unsafe {
                                libc::unlinkat(
                                    self.parent.as_raw_fd(),
                                    self.name.as_ptr(),
                                    libc::AT_REMOVEDIR,
                                );
                            }
                        }
                    }
                }
                let mut pending = Pending {
                    parent: &parent,
                    name: &entry,
                    armed: true,
                };
                let dir = open_at(
                    &parent,
                    OsStr::from_bytes(entry.to_bytes()),
                    libc::O_RDONLY | libc::O_DIRECTORY,
                    0,
                ).map_err(|_| "Backup staging directory cannot be opened; restrictive owner-bit umasks are unsupported".to_owned())?;
                // Explicitly set permissions even under unusual process umasks.
                if unsafe { libc::fchmod(dir.as_raw_fd(), 0o700) } != 0 {
                    return Err(invalid());
                }
                #[cfg(target_os = "macos")]
                privacy::strip(&dir)?;
                pending.armed = false;
                drop(pending);
                return Ok(Self {
                    parent,
                    dir,
                    name: entry,
                    published: false,
                });
            }
            Err(invalid())
        }
        pub(super) fn write(&self, entry: &str, bytes: &[u8]) -> BackupResult<()> {
            let mut file = open_at(
                &self.dir,
                OsStr::new(entry),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
                0o600,
            )?;
            // Creation permissions are filtered by umask. Normalize through the
            // already-open exclusive file handle before writing private bytes.
            if unsafe { libc::fchmod(file.as_raw_fd(), 0o600) } != 0 {
                return Err(invalid());
            }
            #[cfg(target_os = "macos")]
            privacy::strip(&file)?;
            file.write_all(bytes).map_err(|_| invalid())?;
            file.sync_all().map_err(|_| invalid())
        }
        pub(super) fn publish_member(&self, target: &OsStr) -> BackupResult<()> {
            let source = name(OsStr::new(MANIFEST))?;
            let target = name(target)?;
            // linkat creates the destination only if absent, including dangling links.
            if unsafe { libc::linkat(self.dir.as_raw_fd(), source.as_ptr(),
                self.parent.as_raw_fd(), target.as_ptr(), 0) } != 0 {
                return Err(invalid());
            }
            Ok(())
        }
        pub(super) fn publish(&mut self, target: &OsStr) -> BackupResult<()> {
            let target = name(target)?;
            #[cfg(target_os = "linux")]
            let result = unsafe {
                libc::syscall(
                    libc::SYS_renameat2,
                    self.parent.as_raw_fd(),
                    self.name.as_ptr(),
                    self.parent.as_raw_fd(),
                    target.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            #[cfg(target_os = "macos")]
            let result = unsafe {
                libc::renameatx_np(
                    self.parent.as_raw_fd(),
                    self.name.as_ptr(),
                    self.parent.as_raw_fd(),
                    target.as_ptr(),
                    libc::RENAME_EXCL,
                )
            };
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            let result = -1;
            if result != 0 {
                return Err(invalid());
            }
            self.published = true;
            Ok(())
        }
    }
    impl Drop for Stage {
        fn drop(&mut self) {
            if self.published {
                return;
            }
            for entry in std::iter::once(MANIFEST).chain(FILES.iter().map(|(entry, _)| *entry)) {
                if let Ok(entry) = CString::new(entry) {
                    unsafe {
                        libc::unlinkat(self.dir.as_raw_fd(), entry.as_ptr(), 0);
                    }
                }
            }
            unsafe {
                libc::unlinkat(
                    self.parent.as_raw_fd(),
                    self.name.as_ptr(),
                    libc::AT_REMOVEDIR,
                );
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn read_directory(path: &Path) -> BackupResult<BackupDirectoryContents> {
    anchored::read(&anchored::directory(path)?)
}
#[cfg(target_os = "windows")]
fn read_directory(path: &Path) -> BackupResult<BackupDirectoryContents> {
    windows::read(&windows::directory(path)?)
}
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn read_directory(_path: &Path) -> BackupResult<BackupDirectoryContents> {
    Err("Backup directory I/O is unsupported on this platform: anchored no-follow handles are unavailable".into())
}

/// Read and validate an exact firmware-compatible backup directory.
/// All file names and lengths are bounded before allocation; errors omit paths
/// and file contents because ROM and macro bytes are private.
#[cfg(all(test, target_os = "linux"))]
pub fn read_validated_archive(path: &Path, profile: ProfileId) -> BackupResult<ValidatedArchive> {
    let (manifest, files) = read_directory(path)?;
    validate_profile_archive(&manifest, &files, profile, None)
        .map_err(|_| "Backup validation failed".to_owned())
}

#[cfg(test)]
const PROFILES: [ProfileId; 10] = [
    ProfileId::Main,
    ProfileId::Game,
    ProfileId::Mmo,
    ProfileId::Typing,
    ProfileId::Code,
    ProfileId::Pointer,
    ProfileId::Onehand,
    ProfileId::Creative,
    ProfileId::Shortcuts,
    ProfileId::Multios,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BackupInspectionError {
    Image,
    Version,
    Policy,
    Invalid,
    Io,
    Changed,
}

impl BackupInspectionError {
    fn message(self) -> &'static str {
        match self {
            Self::Image => "Unsupported backup image",
            Self::Version => "Unsupported backup version or schema",
            Self::Policy => "Backup is denied by image policy",
            Self::Invalid => "Backup validation failed",
            Self::Io => "Invalid or inaccessible backup directory",
            Self::Changed => "Backup manifest changed",
        }
    }
}

/// Reopen and fully validate an archive for the current image.
/// The optional digest pins the manifest across catalog listing and use.
pub(crate) fn read_backup_auto(
    path: &Path,
    expected_manifest: Option<&str>,
) -> BackupResult<LoadedBackup> {
    read_backup_inspection(path, expected_manifest).map_err(|e| e.message().to_owned())
}

/// Preflight denials are unverified claims; success requires the trusted validator.
pub(crate) fn read_backup_inspection(
    path: &Path,
    expected_manifest: Option<&str>,
) -> Result<LoadedBackup, BackupInspectionError> {
    let (raw, files) = read_directory(path).map_err(|_| BackupInspectionError::Io)?;
    inspect_loaded_bytes(raw, files, expected_manifest)
}

fn validate_loaded_bytes(
    raw: Vec<u8>,
    files: BTreeMap<String, Vec<u8>>,
    expected_manifest: Option<&str>,
) -> BackupResult<LoadedBackup> {
    inspect_loaded_bytes(raw, files, expected_manifest).map_err(|e| e.message().to_owned())
}

fn inspect_loaded_bytes(
    raw: Vec<u8>,
    files: BTreeMap<String, Vec<u8>>,
    expected_manifest: Option<&str>,
) -> Result<LoadedBackup, BackupInspectionError> {
    use BackupInspectionError as E;
    if expected_manifest.is_some_and(|expected| expected != sha256(&raw)) {
        return Err(E::Changed);
    }
    if raw.len() > MANIFEST_LIMIT {
        return Err(E::Invalid);
    }
    let manifest = parse_json(&raw).map_err(|_| E::Invalid)?;
    let fields = manifest.as_object().ok_or(E::Invalid)?;
    let text_field = |key: &str| fields.get(key).and_then(Value::as_str).ok_or(E::Invalid);
    let schema = fields
        .get("nvm_schema")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or(E::Invalid)?;
    let format = text_field("format")?;
    let ihx = text_field("source_ihx_sha256")?;
    let code = text_field("code_sha256")?;
    let definition = text_field("definition_sha256")?;
    if schema != crate::ak820_storage::SCHEMA || format != FORMAT_V3 {
        return Err(E::Version);
    }
    let identity = ImageIdentity {
        ihx_sha256: ihx.into(),
        code_sha256: code.into(),
        definition_sha256: definition.into(),
        schema,
    };
    let image = profile_image_for_identity(ProfileId::Main, &identity).ok_or(E::Image)?;
    if !image.backup_authorized() {
        return Err(E::Policy);
    }
    let archive =
        validate_image_archive(&raw, &files, image, expected_manifest).map_err(|_| E::Invalid)?;
    let source_profile = Some(ProfileId::Main);
    Ok(LoadedBackup {
        archive: Arc::new(archive),
        manifest_raw: Arc::new(raw),
        files: Arc::new(files),
        source_profile,
    })
}

const UPDATE_COPY: &str = "ak820-install-safety-1";
const MACRO_COPY: &str = "ak820-macro-safety-1";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InstallReceipt {
    format: String,
    created_utc: String,
    rom_file: String,
    rom_bytes: usize,
    rom_sha256: String,
    recovery_provenance: Option<crate::ak820_install_executor::RecoveryProvenance>,
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn checked_snapshot(
    dir: &File,
    manifest: &[u8],
    receipt: &InstallReceipt,
) -> BackupResult<Vec<u8>> {
    #[cfg(target_os = "windows")]
    use windows as anchored;
    if !(receipt.format == UPDATE_COPY
        || (receipt.format == MACRO_COPY && receipt.recovery_provenance.is_none()))
        || receipt.rom_file != "before-full-rom.bin"
        || receipt.rom_bytes != 65536
        || chrono::DateTime::parse_from_rfc3339(&receipt.created_utc).is_err()
    {
        return Err("Invalid installation snapshot format".into());
    }
    let rom = anchored::regular(dir, "before-full-rom.bin", 65536)?;
    if rom.len() != 65536
        || sha256(&rom) != receipt.rom_sha256
        || anchored::regular(dir, MANIFEST, MANIFEST_LIMIT)? != manifest
    {
        return Err("Installation snapshot changed since its capture".into());
    }
    Ok(rom)
}

/// This check can show a date, never confer OEM recovery trust. The trusted
/// manifest pins in read_install_recovery are independent of the history.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn history_entry(
    dir: &File,
    root: &Path,
    name: &std::ffi::OsStr,
) -> BackupResult<BackupHistoryEntry> {
    #[cfg(target_os = "windows")]
    use windows as anchored;
    let manifest = anchored::regular(dir, MANIFEST, MANIFEST_LIMIT)?;
    let (created_utc, settings_id, interrupted_macros) =
        if let Ok(receipt) = serde_json::from_slice::<InstallReceipt>(&manifest) {
            if receipt.recovery_provenance.is_some() {
                return Err(invalid());
            }
            checked_snapshot(dir, &manifest, &receipt)?;
            (receipt.created_utc, None, receipt.format == MACRO_COPY)
        } else {
            let (raw, files) = anchored::read(dir)?;
            if raw != manifest {
                return Err(invalid());
            }
            let loaded = validate_loaded_bytes(raw, files, None)?;
            let archive = loaded.archive();
            let date = archive.manifest["created_utc"]
                .as_str()
                .ok_or_else(invalid)?;
            (
                date.to_owned(),
                Some(archive.manifest_sha256.clone()),
                false,
            )
        };
    Ok(BackupHistoryEntry {
        name: name.to_string_lossy().into_owned(),
        path: root.join(name),
        created_utc,
        settings_id,
        interrupted_macros,
    })
}

/// Scan immediate child directories only. Each entry passes validation for
/// its format. A full memory snapshot is never a settings archive.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn scan_backup_history(root: &Path) -> BackupResult<BackupHistory> {
    let root_dir = anchored::directory(root)?;
    scan_open_history(root, &root_dir)
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn scan_open_history(root: &Path, root_dir: &File) -> BackupResult<BackupHistory> {
    let children = anchored::children(root_dir)?;
    let mut entries = Vec::new();
    let mut invalid_skipped = 0usize;
    for (name, is_dir) in children {
        if !is_dir {
            continue;
        }
        match anchored::open_at(root_dir, &name, libc::O_RDONLY | libc::O_DIRECTORY, 0)
            .and_then(|child| history_entry(&child, root, &name))
        {
            Ok(entry) => entries.push(entry),
            Err(_) => invalid_skipped += 1,
        }
    }
    Ok(BackupHistory {
        entries,
        invalid_skipped,
    })
}
#[cfg(target_os = "windows")]
pub(crate) fn scan_backup_history(root: &Path) -> BackupResult<BackupHistory> {
    windows::history(root)
}
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub(crate) fn scan_backup_history(_root: &Path) -> BackupResult<BackupHistory> {
    Err("Backup directory I/O is unsupported on this platform: anchored no-follow handles are unavailable".into())
}

fn make_manifest(profile: ProfileId, files: &BTreeMap<String, Vec<u8>>) -> BackupResult<Vec<u8>> {
    let rom = files
        .get("before-full-rom.bin")
        .ok_or("Missing capture ROM")?;
    let parsed =
        crate::ak820::parse_manifest(rom.get(0xef80..0xefc0).ok_or("Incomplete capture ROM")?)
            .map_err(|_| "Invalid capture manifest")?;
    let image = crate::ak820::contract_for_hash(
        parsed.schema,
        &sha256(&rom[0x2800..crate::ak820_storage::START]),
    )
    .ok_or("Unknown exact capture image")?;
    if !image.backup_authorized() {
        return Err("Backup is unavailable for this image".into());
    }
    if image.profile() != Some(profile) {
        return Err("Capture profile mismatch".into());
    }
    let identity = image
        .matrix_profile()
        .ok_or("Missing image profile")?
        .settings_identity
        .as_ref()
        .ok_or_else(|| "Profile has no qualified settings identity".to_owned())?;
    let schema = identity.nvm_schema;
    let records: serde_json::Map<String, Value> = files
        .iter()
        .map(|(name, bytes)| {
            (
                name.clone(),
                json!({"size": bytes.len(), "sha256": sha256(bytes)}),
            )
        })
        .collect();
    let mut manifest = json!({
        "format": FORMAT_V3,
        "created_utc": chrono::Utc::now().to_rfc3339(),
        "device": {"vid": 0x320f, "pid": 0x505b, "vial_uid": "0470ff9001b915d3"},
        "definition_sha256": identity.definition_sha256,
        "nvm_schema": schema,
        "source_build_id": schema,
        "source_ihx_sha256": identity.ihx_sha256,
        "code_sha256": identity.code_sha256,
        "counts": {"layers": 6, "physical_keys": 83, "assignments": 498,
            "encoder_assignments": 12, "macros": 16, "macro_capacity": crate::ak820_storage::MACRO_BYTES},
        "scope": "saved supported settings and exposed RGB values; not all current RAM",
        "files": records,
    });
    manifest["metadata"] = crate::ak820_settings_backup::versioned_metadata(
        image,
        files.get("saved-nvm.bin").ok_or("Missing saved NVM")?,
    )?;
    canonical(&manifest)
}

/// Validate a capture in memory for a compatible firmware settings migration.
pub(crate) fn validate_captured(
    capture: &crate::ak820_backup_capture::CapturedBackup,
) -> BackupResult<ValidatedArchive> {
    let manifest = make_manifest(capture.profile(), capture.files())?;
    validate_image_archive(&manifest, capture.files(), capture.image(), None)
}

/// Encode the exact native manifest and files in a private, versioned payload.
#[cfg(feature = "mcp")]
pub(crate) fn encode_private_capture(
    capture: &crate::ak820_backup_capture::CapturedBackup,
) -> BackupResult<(Vec<u8>, ValidatedArchive)> {
    use base64::Engine as _;
    let manifest = make_manifest(capture.profile(), capture.files())?;
    let archive = validate_image_archive(&manifest, capture.files(), capture.image(), None)?;
    let files: serde_json::Map<String, Value> = capture
        .files()
        .iter()
        .map(|(name, data)| {
            (
                name.clone(),
                Value::String(base64::engine::general_purpose::STANDARD.encode(data)),
            )
        })
        .collect();
    let payload = canonical(
        &json!({"format":"ak820.mcp.backup-payload/v1", "manifest":base64::engine::general_purpose::STANDARD.encode(manifest), "files":files}),
    )?;
    Ok((payload, archive))
}

#[cfg(feature = "mcp")]
#[allow(dead_code)]
pub(crate) fn decode_private_capture(
    payload: &[u8],
    image: crate::ak820::ImageContract,
) -> BackupResult<ValidatedArchive> {
    let loaded = decode_private_loaded_capture(payload, image)?;
    let archive = loaded.archive();
    Ok(ValidatedArchive {
        manifest_sha256: archive.manifest_sha256.clone(),
        manifest: archive.manifest.clone(),
        settings: archive.settings.clone(),
        source: archive.source.clone(),
    })
}

#[cfg(feature = "mcp")]
pub(crate) fn decode_private_loaded_capture(
    payload: &[u8],
    image: crate::ak820::ImageContract,
) -> BackupResult<LoadedBackup> {
    use base64::Engine as _;
    if payload.len() > 16 * 1024 * 1024 {
        return Err("Oversized private backup".into());
    }
    let value = crate::ak820_settings_backup::parse_json(payload)?;
    let root = value.as_object().ok_or("Invalid private backup")?;
    if root.len() != 3 || value["format"] != "ak820.mcp.backup-payload/v1" {
        return Err("Unknown private backup format".into());
    }
    let decode = |v: &Value| -> BackupResult<Vec<u8>> {
        base64::engine::general_purpose::STANDARD
            .decode(v.as_str().ok_or("Invalid private backup bytes")?)
            .map_err(|_| "Invalid private backup encoding".into())
    };
    let manifest = decode(&value["manifest"])?;
    let entries = value["files"]
        .as_object()
        .ok_or("Invalid private backup files")?;
    if entries.len() != crate::ak820_settings_backup::FILES.len() {
        return Err("Invalid private backup file count".into());
    }
    let mut files = BTreeMap::new();
    for (name, max) in crate::ak820_settings_backup::FILES {
        let bytes = decode(entries.get(name).ok_or("Missing private backup file")?)?;
        if bytes.len() > max {
            return Err("Oversized private backup file".into());
        }
        files.insert(name.to_owned(), bytes);
    }
    let archive = validate_image_archive(&manifest, &files, image, None)?;
    Ok(LoadedBackup {
        archive: Arc::new(archive),
        manifest_raw: Arc::new(manifest),
        files: Arc::new(files),
        source_profile: image.profile(),
    })
}

#[cfg(all(test, feature = "mcp"))]
#[test]
fn mcp_backup_private_container_rejects_unknown_and_duplicate_schema() {
    let image = crate::ak820::ImageContract::Beta5(ProfileId::Main);
    for payload in [
        br#"{"format":"unknown","manifest":"","files":{}}"#.as_slice(),
        br#"{"format":"ak820.mcp.backup-payload/v1","format":"other","manifest":"","files":{}}"#
            .as_slice(),
        br#"{"format":"ak820.mcp.backup-payload/v1","manifest":"","files":{},"extra":true}"#
            .as_slice(),
    ] {
        assert!(decode_private_capture(payload, image).is_err());
    }
}

#[cfg(all(test, feature = "mcp"))]
#[test]
#[ignore = "requires the isolated, synthetic 0.7.0-beta.1 ROM model in AK820_BETA7_MODEL_ROM"]
fn private_current_model_roundtrips_native_and_mcp_archives() {
    use crate::ak820::ImageContract;
    use crate::ak820_backup_capture::CapturedBackup;
    use crate::ak820_installer::{classify_snapshot, SnapshotKind};
    let path = std::env::var_os("AK820_BETA7_MODEL_ROM").expect("private model path required");
    let rom = std::fs::read(path).expect("cannot read isolated ROM model");
    assert_eq!(rom.len(), 65536);
    assert_eq!(
        classify_snapshot(&rom).unwrap(),
        SnapshotKind::Project(ImageContract::CurrentMain)
    );
    let capture = CapturedBackup::from_rom(ProfileId::Main, rom.clone(), true)
        .expect("exact 0.7.0-beta.1 model must decode offline");
    assert_eq!(capture.image(), ImageContract::CurrentMain);
    assert_eq!(
        capture.identity().definition_sha256,
        crate::ak820_current::matrix()
            .settings_identity
            .as_ref()
            .unwrap()
            .definition_sha256
    );
    assert!(capture.nvm() == &rom[crate::ak820_storage::RANGE]);
    assert!(capture.image().backup_authorized());
    let archive = validate_captured(&capture).unwrap();
    let (payload, exported) = encode_private_capture(&capture).unwrap();
    let imported = decode_private_loaded_capture(&payload, capture.image()).unwrap();
    assert!(imported.files() == capture.files());
    assert!(imported.archive().settings == archive.settings);
    assert_eq!(imported.archive().manifest_sha256, exported.manifest_sha256);
    let temp = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = temp.path().canonicalize().unwrap().join("backup");
    let saved = publish_validated_archive(&path, capture.profile(), capture.files()).unwrap();
    let opened = read_backup_auto(&path, Some(&saved.manifest_sha256)).unwrap();
    assert!(opened.files() == capture.files());
    let restore = crate::ak820_restore_plan::plan_restore(
        opened.archive(),
        capture.nvm(),
        capture.profile(),
        capture.identity(),
        capture.nvm(),
    )
    .unwrap();
    assert!(restore.steps().is_empty());
    assert!(restore.expected_nvm() == capture.nvm());
    let _reset = crate::ak820_restore_plan::plan_factory_reset(
        capture.profile(),
        capture.identity(),
        capture.nvm(),
    )
    .unwrap();
    for off in [
        0x100,
        0x27c1,
        0x2800,
        0x6800,
        crate::ak820_storage::START + crate::ak820_storage::QS.start + 2,
        0xef42,
        0xef80,
        0xef90,
        0xf000,
    ] {
        let mut bad = rom.clone();
        bad[off] ^= 1;
        assert!(
            classify_snapshot(&bad).is_err(),
            "unexpected acceptance at offset {off:x}"
        );
        assert!(CapturedBackup::from_rom(ProfileId::Main, bad, true).is_err());
    }
}

/// Durable complete ROM safety copy for installation, including OEM sources.
/// This separate format is never misrepresented as a restorable settings archive.
#[derive(Clone, Debug)]
pub(crate) struct InstallSnapshotReceipt {
    // The durable manifest always contains this digest. Only regression tests
    // also need it returned separately from the manifest identity.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) rom_sha256: String,
    pub(crate) manifest_sha256: String,
}
pub(crate) fn publish_install_snapshot(
    path: &Path,
    rom: &[u8],
    provenance: Option<&crate::ak820_install_executor::RecoveryProvenance>,
) -> BackupResult<InstallSnapshotReceipt> {
    publish_memory_snapshot(path, rom, provenance, UPDATE_COPY)
}

/// Keep every interrupted byte without labelling the result as a usable
/// settings archive. It cannot provide any OEM recovery provenance.
pub(crate) fn publish_interrupted_macros(path: &Path, rom: &[u8]) -> BackupResult<()> {
    if rom.len() != 65536 || rom[crate::ak820_storage::START + 0x7f0] != 1 {
        return Err("Missing interrupted macro upload".into());
    }
    publish_memory_snapshot(path, rom, None, MACRO_COPY)?;
    Ok(())
}

fn publish_memory_snapshot(
    path: &Path,
    rom: &[u8],
    provenance: Option<&crate::ak820_install_executor::RecoveryProvenance>,
    format: &str,
) -> BackupResult<InstallSnapshotReceipt> {
    if rom.len() != 65536 {
        return Err("Installation safety snapshot must contain the complete ROM".into());
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = path;
        return Err("Private installation snapshots are unavailable on this platform".into());
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        #[cfg(target_os = "windows")]
        use windows as anchored;
        let digest = sha256(rom);
        let manifest = canonical(
            &json!({"format":format, "created_utc":chrono::Utc::now().to_rfc3339(), "rom_file":"before-full-rom.bin", "rom_bytes":65536,"rom_sha256":digest,"recovery_provenance":provenance}),
        )?;
        let target = path.file_name().ok_or_else(invalid)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut stage = anchored::Stage::new(anchored::directory(parent)?)?;
        stage.write("before-full-rom.bin", rom)?;
        stage.write(MANIFEST, &manifest)?;
        stage.write(".gitignore", b"*\n")?;
        if anchored::regular(&stage.dir, "before-full-rom.bin", 65536)? != rom
            || anchored::regular(&stage.dir, MANIFEST, MANIFEST_LIMIT)? != manifest
        {
            return Err("Installation safety snapshot reread differs".into());
        }
        #[cfg(not(target_os = "windows"))]
        stage.dir.sync_all().map_err(|_| invalid())?;
        stage.publish(target)?;
        #[cfg(not(target_os = "windows"))]
        stage.parent.sync_all().map_err(|_| invalid())?;
        if format == MACRO_COPY {
            let committed = anchored::directory(path)?;
            if anchored::regular(&committed, "before-full-rom.bin", 65536)? != rom
                || anchored::regular(&committed, MANIFEST, MANIFEST_LIMIT)? != manifest
            {
                return Err("Published macro snapshot reread differs".into());
            }
        }
        Ok(InstallSnapshotReceipt {
            #[cfg(all(test, target_os = "linux"))]
            rom_sha256: digest,
            manifest_sha256: sha256(&manifest),
        })
    }
}

/// Publish user-selected private bytes once, without replacing an existing entry.
pub(crate) fn publish_private_file(path: &Path, bytes: &[u8]) -> BackupResult<()> {
    if !path.is_absolute() || bytes.len() > 2 * 1024 * 1024 {
        return Err(invalid());
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, bytes);
        Err("Private file export is unavailable on this platform".into())
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        #[cfg(target_os = "windows")]
        use windows as anchored;
        let target = path.file_name().ok_or_else(invalid)?;
        let parent = path.parent().ok_or_else(invalid)?;
        let stage = anchored::Stage::new(anchored::directory(parent)?)?;
        stage.write(MANIFEST, bytes)?;
        if anchored::regular(&stage.dir, MANIFEST, 2 * 1024 * 1024)? != bytes {
            return Err("Private file export reread differs".into());
        }
        #[cfg(not(target_os = "windows"))]
        stage.dir.sync_all().map_err(|_| invalid())?;
        #[cfg(not(target_os = "windows"))]
        let parent = stage.parent.try_clone().map_err(|_| invalid())?;
        stage.publish_member(target)?;
        drop(stage);
        #[cfg(not(target_os = "windows"))]
        parent.sync_all().map_err(|_| invalid())?;
        Ok(())
    }
}

#[cfg(all(test,any(target_os="linux",target_os="macos",target_os="windows")))]
#[test]
fn private_export_to_a_new_local_filename_never_replaces_or_follows_ancestors() {
    use std::fs;
    let temp=tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir,fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path=dir.join("Проводная AK820 1.bin");
    let bytes=vec![0x51;65536];
    publish_private_file(&path,&bytes).unwrap();
    assert!(publish_private_file(&path,b"do not replace").is_err());
    assert_eq!(fs::read(path).unwrap(),bytes);
    assert_eq!(fs::read_dir(&dir).unwrap().count(),1);
    let link=dir.join("redirect");
    #[cfg(unix)]
    let symlink=std::os::unix::fs::symlink(&dir,&link);
    #[cfg(windows)]
    let symlink=std::os::windows::fs::symlink_dir(&dir,&link);
    if symlink.is_ok(){
        assert!(publish_private_file(&link.join("file.json"),b"synthetic").is_err());
        assert!(!dir.join("file.json").exists());
    }
    #[cfg(windows)] {
        for name in [r"\\server\share\file.json",r"\\?\UNC\server\share\file.json"] {
            assert!(publish_private_file(Path::new(name),b"synthetic").is_err());
        }
    }
}

/// Only a first-capture manifest remembered by this installation of the app may
/// supply OEM ownership evidence. A self-authored/imported receipt cannot add
/// itself to that registry, even if its public hashes are internally consistent.
pub(crate) fn read_install_recovery(
    path: &Path,
    trusted_manifest_pins: &std::collections::BTreeSet<String>,
) -> BackupResult<(Vec<u8>, crate::ak820_install_executor::RecoveryProvenance)> {
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, trusted_manifest_pins);
        Err("Private installation snapshots are unavailable on this platform".into())
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        #[cfg(target_os = "windows")]
        use windows as anchored;
        let dir = anchored::directory(path)?;
        let manifest = anchored::regular(&dir, MANIFEST, MANIFEST_LIMIT)?;
        if !trusted_manifest_pins.contains(&sha256(&manifest)) {
            return Err(
                "OEM snapshot was not recorded by this application; ownership is unproven".into(),
            );
        }
        let receipt: InstallReceipt = serde_json::from_slice(&manifest)
            .map_err(|_| "Invalid installation snapshot manifest")?;
        if receipt.format != UPDATE_COPY {
            return Err("This snapshot is not an installation copy".into());
        }
        let rom = checked_snapshot(&dir, &manifest, &receipt)?;
        Ok((
            rom,
            receipt
                .recovery_provenance
                .ok_or("Snapshot has no supported per-device ownership evidence")?,
        ))
    }
}

/// Remove only an explicitly selected, currently valid settings archive with
/// the exact manifest shown in the UI. No recursive deletion is performed.
pub(crate) fn delete_validated_archive(path: &Path, expected_manifest: &str) -> BackupResult<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::MetadataExt;
        let name = path.file_name().ok_or_else(invalid)?;
        let parent_path = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = anchored::directory(parent_path)?;
        let parent_meta = parent.metadata().map_err(|_| invalid())?;
        if parent_meta.uid() != unsafe { libc::geteuid() } || parent_meta.mode() & 0o022 != 0 {
            return Err("Backup deletion requires an owner-controlled parent".into());
        }
        let dir = anchored::open_at(&parent, name, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
        let original = dir.metadata().map_err(|_| invalid())?;
        let (manifest, files) = anchored::read(&dir)?;
        validate_loaded_bytes(manifest.clone(), files.clone(), Some(expected_manifest))?;
        for (entry, bytes) in &files {
            if anchored::regular(&dir, entry, bytes.len())? != *bytes {
                return Err("Backup changed before deletion".into());
            }
        }
        if anchored::regular(&dir, MANIFEST, MANIFEST_LIMIT)? != manifest {
            return Err("Backup changed before deletion".into());
        }
        for entry in FILES
            .iter()
            .map(|(entry, _)| *entry)
            .chain(std::iter::once(MANIFEST))
        {
            let entry = std::ffi::CString::new(entry).map_err(|_| invalid())?;
            if unsafe { libc::unlinkat(dir.as_raw_fd(), entry.as_ptr(), 0) } != 0 {
                return Err("Backup deletion stopped; inspect the remaining folder".into());
            }
        }
        let current = anchored::open_at(&parent, name, libc::O_RDONLY | libc::O_DIRECTORY, 0)?
            .metadata()
            .map_err(|_| invalid())?;
        if current.dev() != original.dev() || current.ino() != original.ino() {
            return Err("Backup folder identity changed during deletion".into());
        }
        let name = std::ffi::CString::new(name.as_bytes()).map_err(|_| invalid())?;
        if unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) } != 0 {
            return Err("Backup files were removed but the folder could not be removed".into());
        }
        parent.sync_all().map_err(|_| invalid())?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        windows::delete_validated(path, expected_manifest)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, expected_manifest);
        Err("Backup deletion is unavailable on this platform".into())
    }
}

fn check_map(files: &BTreeMap<String, Vec<u8>>) -> BackupResult<()> {
    if files.len() != FILES.len() {
        return Err("Unexpected backup files".into());
    }
    for (name, limit) in FILES {
        let data = files.get(name).ok_or("Missing backup file")?;
        if data.len() > limit {
            return Err("Oversized backup file".into());
        }
    }
    Ok(())
}

/// Publish only a complete, catalog-validated map to a previously absent path.
/// The entire directory appears in one no-replace rename; failures clean the
/// private staging directory and leave an existing destination untouched.
pub fn publish_validated_archive(
    path: &Path,
    profile: ProfileId,
    files: &BTreeMap<String, Vec<u8>>,
) -> BackupResult<ValidatedArchive> {
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (path, profile, files);
        Err("Backup directory I/O is unsupported on this platform: anchored no-follow handles are unavailable".into())
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        #[cfg(target_os = "windows")]
        use windows as anchored;
        check_map(files)?;
        let manifest = make_manifest(profile, files)?;
        validate_profile_archive(&manifest, files, profile, None)
            .map_err(|_| "Backup validation failed".to_owned())?;
        let target = path.file_name().ok_or_else(invalid)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        // The destination parent must exist; creating ancestor paths would require
        // a separate anchored creation contract.
        let mut stage = anchored::Stage::new(anchored::directory(parent)?)?;
        for (entry, bytes) in files {
            stage.write(entry, bytes)?;
        }
        stage.write(MANIFEST, &manifest)?;
        let (stored_manifest, stored_files) = anchored::read(&stage.dir)?;
        let verified = validate_profile_archive(&stored_manifest, &stored_files, profile, None)
            .map_err(|_| "Backup validation failed".to_owned())?;
        #[cfg(not(target_os = "windows"))]
        stage.dir.sync_all().map_err(|_| invalid())?;
        stage.publish(target)?;
        #[cfg(not(target_os = "windows"))]
        stage.parent.sync_all().map_err(|_| invalid())?;
        Ok(verified)
    }
}

#[cfg(test)]
mod inspection_tests {
    use super::*;

    #[test]
    fn ak820_backup_inspection_legacy_denials_are_bounded() {
        use crate::ak820::ImageContract;
        let identity = ImageContract::CurrentMain
            .matrix_profile()
            .unwrap()
            .settings_identity
            .as_ref()
            .unwrap();
        let mut files = BTreeMap::new();
        files.insert("settings.json".to_owned(), b"{}\n".to_vec());
        files.insert("before-full-rom.bin".to_owned(), vec![0; 65536]);
        files.insert(
            "saved-nvm.bin".to_owned(),
            vec![0; crate::ak820_storage::SIZE],
        );
        files.insert("read-log.jsonl".to_owned(), Vec::new());
        files.insert(".gitignore".to_owned(), b"*\n".to_vec());
        let records: serde_json::Map<String, Value> = files
            .iter()
            .map(|(k, v)| (k.clone(), json!({"size": v.len(), "sha256": sha256(v)})))
            .collect();
        let manifest = json!({"format":FORMAT_V3,"created_utc":"2026-10-25T09:00:00+00:00",
            "scope":"saved supported settings and exposed RGB values; not all current RAM",
            "device":{"vid":0x320f,"pid":0x505b,"vial_uid":"0470ff9001b915d3"},
            "definition_sha256":identity.definition_sha256,"nvm_schema":identity.nvm_schema,
            "source_build_id":identity.nvm_schema,"source_ihx_sha256":identity.ihx_sha256,
            "code_sha256":identity.code_sha256,"counts":{"layers":6,"physical_keys":83,
            "assignments":498,"encoder_assignments":12,"macros":16,"macro_capacity":crate::ak820_storage::MACRO_BYTES},"files":records});
        let dir = tempfile::tempdir().unwrap();
        // The reader rejects symlink ancestors. Resolve the owned fixture path
        // so platforms with a symlinked temporary root exercise manifest checks.
        #[cfg(unix)]
        let path = std::fs::canonicalize(dir.path()).unwrap();
        #[cfg(not(unix))]
        let path = dir.path().to_owned();
        for (name, bytes) in &files {
            std::fs::write(path.join(name), bytes).unwrap();
        }
        let check = |raw: &[u8], expected| {
            std::fs::write(path.join(MANIFEST), raw).unwrap();
            match read_backup_inspection(&path, None) {
                Err(actual) => assert_eq!(actual, expected),
                Ok(_) => panic!("backup inspection unexpectedly succeeded; expected {expected:?}"),
            }
        };
        let raw = canonical(&manifest).unwrap();
        check(&raw, BackupInspectionError::Invalid); // A matching manifest cannot authenticate a fabricated ROM.
        let mut changed = manifest.clone();
        changed["code_sha256"] = json!("00".repeat(32));
        check(&canonical(&changed).unwrap(), BackupInspectionError::Image);
        let beta5 = ImageContract::Beta5(ProfileId::Main)
            .matrix_profile()
            .unwrap()
            .settings_identity
            .as_ref()
            .unwrap();
        changed = manifest.clone();
        changed["source_ihx_sha256"] = json!(beta5.ihx_sha256);
        changed["code_sha256"] = json!(beta5.code_sha256);
        changed["definition_sha256"] = json!(beta5.definition_sha256);
        changed["nvm_schema"] = json!(beta5.nvm_schema);
        check(
            &canonical(&changed).unwrap(),
            BackupInspectionError::Version,
        );
        for (field, value) in [
            ("format", json!("ak820-settings-backup-99")),
            ("format", json!(crate::ak820_settings_backup::FORMAT)),
            ("nvm_schema", json!(0x082099)),
        ] {
            changed = manifest.clone();
            changed[field] = value;
            check(
                &canonical(&changed).unwrap(),
                BackupInspectionError::Version,
            );
        }
        check(b"{", BackupInspectionError::Invalid);
        check(
            br#"{"format":"ak820-settings-backup-2","format":"x"}"#,
            BackupInspectionError::Invalid,
        );
        changed = manifest.clone();
        changed["files"]["settings.json"]["sha256"] = json!("00".repeat(32));
        check(
            &canonical(&changed).unwrap(),
            BackupInspectionError::Invalid,
        );
        std::fs::write(path.join(MANIFEST), &raw).unwrap();
        assert!(matches!(
            read_backup_inspection(&path, Some(&"00".repeat(32))),
            Err(BackupInspectionError::Changed)
        ));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    // A group-writable parent is rejected even when the process inherits umask 0002.
    fn private_parent() -> tempfile::TempDir {
        let temp = tempfile::tempdir().unwrap();
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        temp
    }

    #[test]
    fn private_file_export_is_bounded_private_and_never_replaces() {
        let temp = private_parent();
        let target = temp.path().join("export.json");
        let bytes = b"synthetic export";
        publish_private_file(&target, bytes).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(publish_private_file(&target, b"replacement").is_err());
        assert_eq!(fs::read(&target).unwrap(), bytes);
        let link = temp.path().join("link");
        symlink("missing", &link).unwrap();
        assert!(publish_private_file(&link, bytes).is_err());
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(publish_private_file(Path::new("relative"), bytes).is_err());
        assert!(publish_private_file(&temp.path().join("large"), &vec![0; 2 * 1024 * 1024 + 1]).is_err());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
    }

    #[test]
    fn installation_snapshots_are_private_verified_and_never_replace_or_mint_ownership() {
        let temp = private_parent();
        let path = temp.path().join("snapshot");
        let rom = vec![0x55; 65536]; // public synthetic filesystem bytes, not an accepted device image
        let receipt = publish_install_snapshot(&path, &rom, None).unwrap();
        assert_eq!(receipt.rom_sha256, sha256(&rom));
        assert_eq!(fs::read(path.join("before-full-rom.bin")).unwrap(), rom);
        assert_eq!(
            fs::metadata(path.join("before-full-rom.bin"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert!(publish_install_snapshot(&path, &rom, None).is_err());
        assert!(read_install_recovery(&path, &Default::default()).is_err());
        let history = scan_backup_history(temp.path()).unwrap();
        assert_eq!(history.invalid_skipped, 0);
        assert_eq!(history.entries.len(), 1);
        assert!(history.entries[0].settings_id.is_none());
        assert!(chrono::DateTime::parse_from_rfc3339(&history.entries[0].created_utc).is_ok());
        assert!(read_backup_auto(&path, None).is_err());
        assert!(delete_validated_archive(&path, &receipt.manifest_sha256).is_err());
        let trusted = std::collections::BTreeSet::from([receipt.manifest_sha256]);
        assert!(read_install_recovery(&path, &trusted).is_err()); // no OEM provenance
        assert!(publish_install_snapshot(&temp.path().join("short"), &rom[..65535], None).is_err());
        fs::write(path.join("before-full-rom.bin"), [0; 65536]).unwrap();
        let history = scan_backup_history(temp.path()).unwrap();
        assert_eq!(history.invalid_skipped, 1);
        assert!(history.entries.is_empty());
    }
    #[test]
    fn deletion_rejects_unvalidated_or_changed_archives_without_removing_files() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("backup");
        fs::create_dir(&path).unwrap();
        envelope(&path);
        assert!(delete_validated_archive(&path, &"0".repeat(64)).is_err());
        for (name, _) in FILES {
            assert!(path.join(name).is_file());
        }
        assert!(path.join(MANIFEST).is_file());
        let link = temp.path().join("link");
        symlink(&path, &link).unwrap();
        assert!(delete_validated_archive(&link, &"0".repeat(64)).is_err());
        assert!(path.join(MANIFEST).is_file());
    }
    #[test]
    fn reference_archive_reader_masks_validation_details_and_preserves_input() {
        let temp = tempfile::tempdir().unwrap();
        envelope(temp.path());
        // Malformed public filesystem fixture, not an admitted firmware archive.
        let manifest = br#"{"synthetic_private_marker":"not-oem"}"#;
        fs::write(temp.path().join(MANIFEST), manifest).unwrap();
        for profile in PROFILES {
            let Err(error) = read_validated_archive(temp.path(), profile) else {
                panic!("malformed archive must fail closed");
            };
            assert_eq!(error, "Backup validation failed");
        }
        assert_eq!(fs::read(temp.path().join(MANIFEST)).unwrap(), manifest);
        for (name, _) in FILES {
            assert_eq!(fs::read(temp.path().join(name)).unwrap(), b"x");
        }
        let missing = temp.path().join("synthetic-private-path-marker");
        let Err(error) = read_validated_archive(&missing, ProfileId::Main) else {
            panic!("missing directory must fail closed");
        };
        assert!(!error.contains("synthetic-private-path-marker"));
        assert!(!missing.exists());
    }
    fn envelope(dir: &Path) {
        fs::write(dir.join(MANIFEST), b"{}").unwrap();
        for (name, _) in FILES {
            fs::write(dir.join(name), b"x").unwrap();
        }
    }
    #[test]
    fn bounded_reader_rejects_extra_symlink_fifo_and_oversized_members() {
        let temp = tempfile::tempdir().unwrap();
        envelope(temp.path());
        assert!(read_directory(temp.path()).is_ok());
        fs::write(temp.path().join("extra"), b"x").unwrap();
        assert!(read_directory(temp.path()).is_err());
        fs::remove_file(temp.path().join("extra")).unwrap();
        let (entry, limit) = FILES[0];
        fs::write(temp.path().join(entry), vec![0; limit + 1]).unwrap();
        assert!(read_directory(temp.path()).is_err());
        fs::remove_file(temp.path().join(entry)).unwrap();
        symlink(MANIFEST, temp.path().join(entry)).unwrap();
        assert!(read_directory(temp.path()).is_err());
        fs::remove_file(temp.path().join(entry)).unwrap();
        use std::os::unix::ffi::OsStrExt;
        let fifo = std::ffi::CString::new(temp.path().join(entry).as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(read_directory(temp.path()).is_err());
    }
    #[test]
    fn history_is_immediate_bounded_and_skips_invalid_archives() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("history");
        fs::create_dir(&root).unwrap();
        let candidate = root.join("candidate");
        fs::create_dir(&candidate).unwrap();
        envelope(&candidate);
        let nested = candidate.join("nested");
        fs::create_dir(&nested).unwrap();
        envelope(&nested);
        fs::write(root.join("ordinary-file"), b"x").unwrap();
        let history = scan_backup_history(&root).unwrap();
        assert!(history.entries.is_empty());
        assert_eq!(history.invalid_skipped, 1);
        let other = root.join("other-invalid");
        fs::create_dir(&other).unwrap();
        envelope(&other);
        let history = scan_backup_history(&root).unwrap();
        assert!(history.entries.is_empty());
        assert_eq!(history.invalid_skipped, 2);
        fs::remove_dir_all(&other).unwrap();
        fs::remove_dir_all(&candidate).unwrap();
        for i in 0..129 {
            fs::create_dir(root.join(format!("d{i}"))).unwrap();
        }
        assert_eq!(scan_backup_history(&root).unwrap().invalid_skipped, 129);
        for i in 129..HISTORY_ENTRY_LIMIT {
            fs::create_dir(root.join(format!("d{i}"))).unwrap();
        }
        assert!(scan_backup_history(&root)
            .unwrap_err()
            .contains("too many entries"));
    }
    #[test]
    fn history_scan_stays_anchored_after_root_rename_and_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("history");
        fs::create_dir(&root).unwrap();
        let original_entry = root.join("original-candidate");
        fs::create_dir(&original_entry).unwrap();
        envelope(&original_entry);
        let anchored_root = anchored::directory(&root).unwrap();
        let moved = temp.path().join("moved-history");
        fs::rename(&root, &moved).unwrap();
        fs::create_dir(&root).unwrap();
        let replacement_entry = root.join("replacement-candidate");
        fs::create_dir(&replacement_entry).unwrap();
        envelope(&replacement_entry);
        fs::write(replacement_entry.join(MANIFEST), b"{\"replacement\":true}").unwrap();
        let original_child = anchored::open_at(
            &anchored_root,
            std::ffi::OsStr::new("original-candidate"),
            libc::O_RDONLY | libc::O_DIRECTORY,
            0,
        )
        .unwrap();
        let (anchored_manifest, _) = anchored::read(&original_child).unwrap();
        let (replacement_manifest, _) = read_directory(&replacement_entry).unwrap();
        assert_eq!(anchored_manifest, b"{}");
        assert_eq!(replacement_manifest, b"{\"replacement\":true}");
        assert_ne!(anchored_manifest, replacement_manifest);
        let history = scan_open_history(&root, &anchored_root).unwrap();
        assert_eq!(history.invalid_skipped, 1);
        assert!(history.entries.is_empty());
    }
    #[test]
    fn automatic_loader_rejects_malformed_and_pinned_manifest_changes() {
        let temp = tempfile::tempdir().unwrap();
        envelope(temp.path());
        let pinned = "00".repeat(32);
        assert!(read_backup_auto(temp.path(), Some(&pinned)).is_err());
        assert!(read_backup_auto(temp.path(), None).is_err());
    }
    #[test]
    fn rejects_symlink_ancestors_and_keeps_open_directory_after_rename() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original");
        fs::create_dir(&original).unwrap();
        envelope(&original);
        symlink(&original, temp.path().join("link")).unwrap();
        assert!(read_directory(&temp.path().join("link")).is_err());
        let dir = anchored::directory(&original).unwrap();
        fs::rename(&original, temp.path().join("moved")).unwrap();
        fs::create_dir(&original).unwrap();
        assert!(anchored::read(&dir).is_ok());
        assert!(read_directory(&original).is_err());
    }
    #[test]
    fn staging_permissions_and_reread_are_explicit() {
        let temp = private_parent();
        let stage = anchored::Stage::new(anchored::directory(temp.path()).unwrap()).unwrap();
        assert_eq!(
            stage.dir.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        stage.write(MANIFEST, b"first").unwrap();
        assert_eq!(
            anchored::regular(&stage.dir, MANIFEST, MANIFEST_LIMIT).unwrap(),
            b"first"
        );
        let file = anchored::open_at(
            &stage.dir,
            std::ffi::OsStr::new(MANIFEST),
            libc::O_RDONLY,
            0,
        )
        .unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert!(stage.write(MANIFEST, b"overwrite").is_err());
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn restrictive_umasks_are_isolated_and_leave_no_stage_leaks() {
        const CHILD: &str = "AK820_BACKUP_UMASK_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            use std::os::unix::process::CommandExt;
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command.args([
                "--exact",
                "ak820_backup_files::tests::restrictive_umasks_are_isolated_and_leave_no_stage_leaks",
                "--nocapture",
            ]).env(CHILD, "1");
            // A privileged test process would hide missing owner permissions.
            if unsafe { libc::geteuid() } == 0 {
                command.gid(65534).uid(65534);
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }
        assert_ne!(unsafe { libc::geteuid() }, 0);
        for mask in [0o000, 0o200, 0o400, 0o700] {
            let temp = private_parent();
            let parent = anchored::directory(temp.path()).unwrap();
            let old_mask = unsafe { libc::umask(mask) };
            let result = anchored::Stage::new(parent);
            unsafe {
                libc::umask(old_mask);
            }
            if mask & 0o400 != 0 {
                let error = match result {
                    Err(error) => error,
                    Ok(_) => panic!("Owner-read masked stage unexpectedly opened"),
                };
                assert!(error.contains("restrictive owner-bit umasks are unsupported"));
                assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
                continue;
            }
            let mut stage = result.unwrap();
            assert_eq!(
                stage.dir.metadata().unwrap().permissions().mode() & 0o777,
                0o700
            );
            // Keep owner-write masked during file creation, independently of
            // directory initialization, and check mandatory local reread.
            let old_mask = unsafe { libc::umask(0o600) };
            stage.write(MANIFEST, b"manifest").unwrap();
            for (name, _) in FILES {
                stage
                    .write(
                        name,
                        if name == ".gitignore" {
                            b"*\n"
                        } else {
                            b"private"
                        },
                    )
                    .unwrap();
            }
            unsafe {
                libc::umask(old_mask);
            }
            for name in std::iter::once(MANIFEST).chain(FILES.iter().map(|(name, _)| *name)) {
                let file =
                    anchored::open_at(&stage.dir, std::ffi::OsStr::new(name), libc::O_RDONLY, 0)
                        .unwrap();
                assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            }
            let (manifest, files) = anchored::read(&stage.dir).unwrap();
            assert_eq!(manifest, b"manifest");
            assert!(files.iter().all(|(name, bytes)| bytes.as_slice()
                == if name == ".gitignore" {
                    &b"*\n"[..]
                } else {
                    &b"private"[..]
                }));
            let target = temp.path().join("published");
            assert!(!target.exists());
            stage.publish(target.file_name().unwrap()).unwrap();
            drop(stage);
            assert_eq!(read_directory(&target).unwrap(), (manifest, files));
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        }
    }
    #[test]
    fn failed_staging_removes_only_its_private_files() {
        let temp = private_parent();
        fs::write(temp.path().join("sentinel"), b"keep").unwrap();
        {
            let stage = anchored::Stage::new(anchored::directory(temp.path()).unwrap()).unwrap();
            stage.write(MANIFEST, b"first").unwrap();
            let mut changed = anchored::open_at(
                &stage.dir,
                std::ffi::OsStr::new(MANIFEST),
                libc::O_WRONLY | libc::O_TRUNC,
                0,
            )
            .unwrap();
            changed.write_all(b"changed").unwrap();
            assert_eq!(
                anchored::regular(&stage.dir, MANIFEST, MANIFEST_LIMIT).unwrap(),
                b"changed"
            );
        }
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        assert_eq!(fs::read(temp.path().join("sentinel")).unwrap(), b"keep");
    }
    #[test]
    fn staging_rejects_a_parent_writable_by_other_users() {
        let temp = tempfile::tempdir().unwrap();
        for mode in [0o775, 0o777] {
            fs::set_permissions(temp.path(), fs::Permissions::from_mode(mode)).unwrap();
            assert!(anchored::Stage::new(anchored::directory(temp.path()).unwrap()).is_err());
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn publication_never_replaces_empty_nonempty_file_or_link_targets() {
        let temp = private_parent();
        for kind in 0..4 {
            let target = temp.path().join(format!("target-{kind}"));
            match kind {
                0 => fs::create_dir(&target).unwrap(),
                1 => {
                    fs::create_dir(&target).unwrap();
                    fs::write(target.join("sentinel"), b"keep").unwrap();
                }
                2 => fs::write(&target, b"keep").unwrap(),
                _ => symlink("missing", &target).unwrap(),
            }
            let mut stage =
                anchored::Stage::new(anchored::directory(temp.path()).unwrap()).unwrap();
            stage.write(MANIFEST, b"stage").unwrap();
            assert!(stage.publish(target.file_name().unwrap()).is_err());
            match kind {
                0 => assert_eq!(fs::read_dir(&target).unwrap().count(), 0),
                1 => assert_eq!(fs::read(target.join("sentinel")).unwrap(), b"keep"),
                2 => assert_eq!(fs::read(&target).unwrap(), b"keep"),
                _ => assert_eq!(fs::read_link(&target).unwrap(), Path::new("missing")),
            }
        }
    }
}
