//! Bind the graphical installer to the archive validated by the six-target index.
use super::*;

#[derive(Deserialize)]
struct Report {
    format: String,
    application_version: String,
    platform: String,
    input_zip: String,
    input_zip_sha256: String,
    output: String,
    output_sha256: String,
    candidate_source_dirty: bool,
    checkout_dirty: bool,
    signing: Signing,
}
#[derive(Deserialize)]
struct Signing {
    mode: String,
    setup_signature_verified: bool,
    signed_uninstaller_requested: bool,
    signer_thumbprint: String,
}

pub(super) fn select(
    release: &Release,
    archive: Offer,
    arch: &str,
    mut fetch: impl FnMut(&Asset) -> Result<Vec<u8>, String>,
    authentic: impl FnOnce(&[u8], &[u8]) -> bool,
) -> Result<Offer, String> {
    let (arch, _, _) = platform("windows", arch).ok_or("Unsupported Windows architecture")?;
    let stem = format!("ak-configurator-{}-windows-{arch}", archive.version);
    if archive.name != format!("{stem}.zip") || archive.tag != release.tag_name {
        return Err("Wrong Windows archive".into());
    }
    let name = format!("{stem}-setup.exe");
    let setup = asset(release, &name)?;
    let hash = digest(setup)?;
    let mut metadata = |ext: &str| {
        let a = asset(release, &format!("{name}.build.{ext}"))?;
        if a.size > META_LIMIT {
            return Err("Installer metadata exceeds limit".to_owned());
        }
        let bytes = fetch(a)?;
        verify(&bytes, a.size, digest(a)?)?;
        Ok(bytes)
    };
    let report = metadata("json")?;
    let signature = metadata("p7s")?;
    if !authentic(&report, &signature) {
        return Err("Invalid Windows installer report signature".into());
    }
    let r: Report = serde_json::from_slice(&report).map_err(|e| e.to_string())?;
    if r.format != "ak-configurator-windows-installer-build-1"
        || r.application_version != archive.version
        || r.platform != format!("windows-{arch}")
        || r.input_zip != archive.name
        || r.input_zip_sha256 != archive.sha256
        || r.output != name
        || r.output_sha256 != hash
        || r.candidate_source_dirty
        || r.checkout_dirty
        || r.signing.mode != "local-development"
        || !r.signing.setup_signature_verified
        || !r.signing.signed_uninstaller_requested
        || r.signing.signer_thumbprint != "1D9596F961B7F24D9F66AE7BE2B1EA39FF1543C7"
    {
        return Err("Windows installer does not match signed build report".into());
    }
    Ok(Offer {
        name,
        url: setup.browser_download_url.clone(),
        sha256: hash.into(),
        size: setup.size,
        ..archive
    })
}

#[cfg(windows)]
pub(super) fn authentic(report: &[u8], signature: &[u8]) -> bool {
    use windows_sys::Win32::Security::Cryptography::*;
    const PIN: &[u8] = include_bytes!("../../assets/windows/ak-configurator-development.cer");
    let params = CRYPT_VERIFY_MESSAGE_PARA {
        cbSize: std::mem::size_of::<CRYPT_VERIFY_MESSAGE_PARA>() as u32,
        dwMsgAndCertEncodingType: X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
        ..Default::default()
    };
    let mut signer = std::ptr::null_mut();
    // SAFETY: Both slices are bounded by META_LIMIT, fit u32 and outlive the
    // synchronous call. The single content buffer and length are passed by address.
    let ok = unsafe {
        CryptVerifyDetachedMessageSignature(
            &params,
            0,
            signature.as_ptr(),
            signature.len() as u32,
            1,
            &report.as_ptr(),
            &(report.len() as u32),
            &mut signer,
        )
    };
    if signer.is_null() {
        return false;
    }
    // SAFETY: Crypt32 owns the DER buffer until this returned context is freed.
    unsafe {
        let pinned = ok != 0
            && (*signer).cbCertEncoded as usize == PIN.len()
            && !(*signer).pbCertEncoded.is_null()
            && std::slice::from_raw_parts((*signer).pbCertEncoded, PIN.len()) == PIN;
        CertFreeCertificateContext(signer);
        pinned
    }
}

#[cfg(windows)]
#[derive(Debug)]
pub(super) struct Prepared {
    _file: std::fs::File,
    _directory: std::fs::File,
    temp: tempfile::TempDir,
}

#[cfg(windows)]
pub(super) fn prepare(
    reader: impl Read,
    offer: &Offer,
    flag: &AtomicBool,
) -> Result<VerifiedDownload, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::*;
    let temp = tempfile::Builder::new()
        .prefix("AK-Configurator-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    if !temp.path().is_absolute() || !offer.name.ends_with("-setup.exe") {
        return Err("Invalid installer destination".into());
    }
    let open = |path: &std::path::Path, flags, share| -> Result<std::fs::File, String> {
        let file = std::fs::File::options()
            .read(true)
            .share_mode(share)
            .custom_flags(flags | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || meta.is_dir() != (flags != 0)
        {
            return Err("Unexpected installer path".into());
        }
        Ok(file)
    };
    let directory = open(
        temp.path(),
        FILE_FLAG_BACKUP_SEMANTICS,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )?;
    let mut result = save_verified(reader, offer, temp.path(), flag)?;
    // Deny writes and renames before checking the final file through launch.
    let mut file = open(&result.path, 0, FILE_SHARE_READ)?;
    verify_file(&mut file, offer, flag)?;
    result.installer = Some(Prepared {
        _file: file,
        _directory: directory,
        temp,
    });
    Ok(result)
}

#[cfg(windows)]
impl VerifiedDownload {
    pub(crate) fn launch(&mut self, lang: crate::i18n::Language) -> Result<(), String> {
        let setup = self.installer.as_ref().ok_or("No verified installer")?;
        let language = match lang {
            crate::i18n::Language::Russian => "/LANG=russian",
            crate::i18n::Language::English => "/LANG=english",
        };
        std::process::Command::new(&self.path)
            .current_dir(setup.temp.path())
            .arg(language)
            .spawn()
            .map_err(|e| e.to_string())?;
        self.keep_installer();
        Ok(())
    }

    pub(crate) fn keep_installer(&mut self) {
        if let Some(setup) = self.installer.take() {
            let _ = setup.temp.keep();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const REPORT: &[u8] = include_bytes!("../../tests/fixtures/windows-update/ak-configurator-0.1.0-beta.2-windows-x86_64-setup.exe.build.json");
    const SIG: &[u8] = include_bytes!("../../tests/fixtures/windows-update/ak-configurator-0.1.0-beta.2-windows-x86_64-setup.exe.build.p7s");

    #[cfg(windows)]
    #[test]
    fn pinned_windows_signature_covers_the_exact_report() {
        assert!(authentic(REPORT, SIG));
        assert!(!authentic(&REPORT[1..], SIG));
        assert!(!authentic(REPORT, &SIG[1..]));
    }

    #[test]
    fn setup_requires_matching_archive_platform_signature_and_asset() {
        let r: Report = serde_json::from_slice(REPORT).unwrap();
        let tag = format!("v{}", r.application_version);
        let url = |name: &str| format!("{BASE}/download/{tag}/{name}");
        let mut release = Release {
            tag_name: tag.clone(),
            html_url: format!("{BASE}/tag/{tag}"),
            draft: false,
            prerelease: true,
            assets: vec![],
        };
        let archive = Offer {
            tag: tag.clone(),
            version: r.application_version,
            release_url: release.html_url.clone(),
            size: 1,
            sha256: r.input_zip_sha256,
            url: url(&r.input_zip),
            name: r.input_zip,
        };
        let asset = |name: String, size, hash: String| Asset {
            browser_download_url: url(&name),
            name,
            size,
            digest: Some(format!("sha256:{hash}")),
        };
        release
            .assets
            .push(asset(r.output.clone(), 42, r.output_sha256));
        for (ext, bytes) in [("json", REPORT), ("p7s", SIG)] {
            release.assets.push(asset(
                format!("{}.build.{ext}", r.output),
                bytes.len() as u64,
                format!("{:x}", Sha256::digest(bytes)),
            ));
        }
        let pick = |release: &Release, zip: Offer, arch: &str, trusted: bool| {
            select(
                release,
                zip,
                arch,
                |a| {
                    Ok(if a.name.ends_with(".json") {
                        REPORT
                    } else {
                        SIG
                    }
                    .to_vec())
                },
                |data, sig| trusted && data == REPORT && sig == SIG,
            )
        };
        assert_eq!(
            pick(&release, archive.clone(), "x86_64", true)
                .unwrap()
                .name,
            r.output
        );
        assert!(pick(&release, archive.clone(), "aarch64", true).is_err());
        assert!(pick(&release, archive.clone(), "x86_64", false).is_err());
        let mut bad = archive.clone();
        bad.sha256 = "0".repeat(64);
        assert!(pick(&release, bad, "x86_64", true).is_err());
        let mut bad = archive.clone();
        bad.version = "99.0.0".into();
        assert!(pick(&release, bad, "x86_64", true).is_err());
        release.assets[0].digest = Some(format!("sha256:{}", "a".repeat(64)));
        assert!(pick(&release, archive.clone(), "x86_64", true).is_err());
        release.assets.pop();
        assert!(pick(&release, archive, "x86_64", true).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn temporary_setup_is_locked_and_removed_on_cancel() {
        let offer = Offer {
            name: "test-setup.exe".into(),
            tag: String::new(),
            version: String::new(),
            url: String::new(),
            release_url: String::new(),
            size: 4,
            sha256: format!("{:x}", Sha256::digest(b"test")),
        };
        let flag = AtomicBool::new(false);
        let download = prepare(&b"test"[..], &offer, &flag).unwrap();
        let path = download.path.clone();
        assert!(path.starts_with(std::env::temp_dir()));
        assert!(std::fs::write(&path, b"evil").is_err());
        assert!(std::fs::remove_file(&path).is_err());
        drop(download);
        assert!(!path.exists());
        assert!(prepare(&b"evil"[..], &offer, &flag).is_err());
    }
}
