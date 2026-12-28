// SPDX-License-Identifier: GPL-3.0-or-later
//! Public HTTPS reads only. Device identifiers, settings, and local paths never
//! enter a URL. Use /releases, since /latest omits the published betas.
use super::catalog::{self, File, Published, Source, BUNDLE, CAPS, CATALOG, MATRIX};
use super::history::History;
use super::Issue;
use crate::ak820_settings_backup::parse_json;
use crate::app::app_update::verified;
use semver::Version;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const API: &str = "https://api.github.com/repos/dvino/ak820/releases";
const BASE: &str = "https://github.com/dvino/ak820/releases";
const PAGE: usize = 20;
const MAX_PAGES: usize = 25;
const INDEX_LIMIT: u64 = 4 * 1024 * 1024;
const MAX_BUNDLE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    state: String,
    digest: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct Release {
    pub tag_name: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    html_url: String,
    assets: Vec<Asset>,
}

pub(super) trait Fetch {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, Issue>;

    fn catalog(&self, url: &str, file: &File) -> Result<Vec<u8>, Issue> {
        self.get(url, file.size)
    }

    fn page(&self, url: &str) -> Result<(Vec<u8>, bool), Issue> {
        Ok((self.get(url, INDEX_LIMIT)?, false))
    }
}

pub(super) struct Client<'a> {
    flag: &'a AtomicBool,
    deadline: Instant,
}
impl<'a> Client<'a> {
    pub fn new(flag: &'a AtomicBool) -> Self {
        Self {
            flag,
            deadline: Instant::now() + Duration::from_secs(90),
        }
    }

    // Cold recognition is inside the native connection worker. Leave time
    // for the next progress notification before its 45 second idle limit.
    pub fn connecting(flag: &'a AtomicBool) -> Self {
        Self {
            flag,
            deadline: Instant::now() + Duration::from_secs(30),
        }
    }

    fn active(&self) -> Result<(), Issue> {
        if crate::isolated_runtime()
            || self.flag.load(Ordering::Acquire)
            || Instant::now() >= self.deadline
        {
            return Err(Issue::Offline);
        }
        #[cfg(feature = "mcp")]
        if crate::mcp::boundary::request_expired() {
            return Err(Issue::Offline);
        }
        Ok(())
    }

    fn read(&self, url: &str, max: u64) -> Result<(Vec<u8>, bool), Issue> {
        self.active()?;
        let response =
            verified::request_until(url, self.flag, self.deadline).map_err(request_issue)?;
        let more = verified::has_next_page(response.header("Link"));
        let bytes = verified::bounded(response.into_reader(), max, self.flag)
            .map_err(|_| Issue::Invalid)?;
        Ok((bytes, more))
    }
}

pub(super) fn request_issue(error: verified::RequestError) -> Issue {
    use verified::RequestError::*;
    match error {
        Transport | Status(403 | 429 | 500..=599) => Issue::Offline,
        Status(404 | 410) => Issue::Incomplete,
        Status(_) | Invalid(_) => Issue::Invalid,
    }
}

impl Fetch for Client<'_> {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, Issue> {
        self.read(url, max).map(|(bytes, _)| bytes)
    }
    fn catalog(&self, url: &str, file: &File) -> Result<Vec<u8>, Issue> {
        self.active()?;
        let dir = crate::cache_dir().map(|root| root.join(crate::APP_ID).join("keyboard-catalogs"));
        super::cache::catalog(dir.as_deref(), file, || self.get(url, file.size))
    }

    fn page(&self, url: &str) -> Result<(Vec<u8>, bool), Issue> {
        self.read(url, INDEX_LIMIT)
    }
}

pub(super) fn releases(fetch: &impl Fetch) -> Result<BTreeMap<Version, Release>, Issue> {
    let mut result = BTreeMap::new();
    let mut promised = false;
    for page in 1..=MAX_PAGES {
        let (bytes, more) = fetch
            .page(&format!("{API}?per_page={PAGE}&page={page}"))
            .map_err(|issue| {
                if page > 1 && issue == Issue::Offline {
                    Issue::Incomplete
                } else {
                    issue
                }
            })?;
        let rows: Vec<Release> =
            serde_json::from_value(parse_json(&bytes).map_err(|_| Issue::Invalid)?)
                .map_err(|_| Issue::Invalid)?;
        if rows.len() > PAGE {
            return Err(Issue::Invalid);
        }
        if rows.is_empty() && (promised || more) {
            return Err(Issue::Incomplete);
        }
        let complete = !more && rows.len() < PAGE;
        promised = more;
        for row in rows {
            let Some(v) = catalog::version(&row.tag_name) else {
                continue;
            };
            if row.draft || row.published_at.is_none() {
                continue;
            }
            if row.html_url != format!("{BASE}/tag/{}", row.tag_name)
                || row.prerelease == v.pre.is_empty()
                || result.insert(v, row).is_some()
            {
                return Err(Issue::Invalid);
            }
        }
        if complete {
            // An empty response cannot prove that all known tags disappeared.
            return if result.is_empty() {
                Err(Issue::Invalid)
            } else {
                Ok(result)
            };
        }
    }
    Err(Issue::Invalid)
}

impl Release {
    pub(super) fn pin(&self) -> Result<String, Issue> {
        Ok(catalog::release_pin(
            self.asset(CATALOG)?,
            self.asset(MATRIX)?,
            self.asset(CAPS)?,
            self.asset(BUNDLE)?,
        ))
    }

    pub(super) fn asset(&self, name: &str) -> Result<File, Issue> {
        let mut items = self.assets.iter().filter(|a| a.name == name);
        let asset = items.next().ok_or(Issue::Incomplete)?;
        let limit = match name {
            BUNDLE => MAX_BUNDLE,
            MATRIX => INDEX_LIMIT,
            CAPS | CATALOG => 1024 * 1024,
            _ => return Err(Issue::Invalid),
        };
        if items.next().is_some()
            || !(1..=limit).contains(&asset.size)
            || asset.state != "uploaded"
            || asset.browser_download_url != self.url(name)
        {
            return Err(Issue::Invalid);
        }
        let hash = asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .filter(|s| catalog::digest(s))
            .ok_or(Issue::Invalid)?;
        Ok(File {
            size: asset.size,
            sha256: hash.into(),
        })
    }

    fn url(&self, name: &str) -> String {
        format!("{BASE}/download/{}/{name}", self.tag_name)
    }

    pub fn download(&self, fetch: &impl Fetch, name: &str) -> Result<Vec<u8>, Issue> {
        let file = self.asset(name)?;
        let bytes = if name == CATALOG {
            fetch.catalog(&self.url(name), &file)?
        } else {
            fetch.get(&self.url(name), file.size)?
        };
        file.check(&bytes)?;
        Ok(bytes)
    }

    /// Only complete, addressable releases can define a second installable
    /// identity. A broken intermediate publication is never used as a target,
    /// and need not be downloaded on the way to a different complete release.
    fn matching(
        &self,
        fetch: &impl Fetch,
        history: &History,
        codes: &[&str],
    ) -> Result<Option<Published>, Issue> {
        if self.pin().is_err() {
            return Ok(None);
        }
        let bytes = match self.download(fetch, CATALOG) {
            Ok(data) => data,
            Err(Issue::Incomplete) => return Ok(None),
            Err(issue) => return Err(issue),
        };
        if !catalog::claims(&bytes, &self.tag_name, codes) {
            return Ok(None);
        }
        let release = self.metadata_with_catalog(fetch, history, Some(bytes))?;
        if !codes.contains(&release.image.code.as_str()) {
            return Err(Issue::Changed);
        }
        Ok(Some(release))
    }

    pub(super) fn metadata(
        &self,
        fetch: &impl Fetch,
        history: &History,
    ) -> Result<Published, Issue> {
        self.metadata_with_catalog(fetch, history, None)
    }

    fn metadata_with_catalog(
        &self,
        fetch: &impl Fetch,
        history: &History,
        catalog_bytes: Option<Vec<u8>>,
    ) -> Result<Published, Issue> {
        let tag = self.tag_name.as_str();
        history.check_block(tag)?;
        let hash = self.pin()?;
        history.check(tag, &hash)?;
        if tag == catalog::BASE_TAG {
            let p = Published::bundled()?;
            if self.asset(BUNDLE)?.sha256 != catalog::BASE_BUNDLE
                || catalog::required(&p.files, MATRIX)? != &self.asset(MATRIX)?
                || catalog::required(&p.files, CAPS)? != &self.asset(CAPS)?
            {
                return Err(Issue::Changed);
            }
            return Ok(p);
        }
        // A cold connection may already have fetched this exact catalog to
        // locate the installed CODE. Recheck the digest without a second GET.
        let bytes = match catalog_bytes {
            Some(data) => {
                self.asset(CATALOG)?.check(&data)?;
                data
            }
            None => self.download(fetch, CATALOG)?,
        };
        if let Err(issue) = catalog::validate_permissions(&bytes, tag) {
            if issue == Issue::Withdrawn {
                history.block(tag)?;
            }
            return Err(issue);
        }
        let matrix = self.download(fetch, MATRIX)?;
        let caps = self.download(fetch, CAPS)?;
        let release = match Published::verified(tag, &bytes, &matrix, &caps) {
            Err(Issue::Withdrawn) => {
                history.block(tag)?;
                return Err(Issue::Withdrawn);
            }
            result => result?,
        };
        history.remember(tag, &hash)?;
        history.remember_image(&release.image)?;
        Ok(release)
    }
}

// CODE cannot distinguish a relabeled release from a different build.
// Require identical approved inputs and policy for every matching label.
pub(super) fn unique_images(
    listing: &BTreeMap<Version, Release>,
    fetch: &impl Fetch,
    history: &History,
    images: &[&Source],
) -> Result<(), Issue> {
    let base = catalog::version(catalog::BASE_TAG).ok_or(Issue::Invalid)?;
    for image in images {
        history.check_code(&image.code)?;
        if Source::pinned(&image.code).is_some_and(|known| !known.same_build(image))
            || images
                .iter()
                .any(|other| other.code == image.code && !other.same_build(image))
        {
            return history.reject_ambiguous(&image.code);
        }
        let v = catalog::version(&image.tag).ok_or(Issue::Unknown)?;
        if v > base {
            history.check_block(&image.tag)?;
            let row = listing.get(&v).ok_or(Issue::Withdrawn)?;
            if row.asset(CATALOG)?.sha256 != image.catalog {
                return Err(Issue::Changed);
            }
        }
    }
    let codes: Vec<_> = images.iter().map(|image| image.code.as_str()).collect();
    for (v, row) in listing.iter().rev() {
        if v <= &base {
            break;
        }
        if images.iter().any(|image| image.tag == row.tag_name) {
            // Already verified above. Each catalog has a single approved main.
            continue;
        }
        if let Some(other) = row.matching(fetch, history, &codes)? {
            if !images.iter().any(|image| image.same_build(&other.image)) {
                return history.reject_ambiguous(&other.image.code);
            }
        }
    }
    Ok(())
}

/// A newer installed image can be recognized by this same binary after restart.
/// The public catalog is looked up locally by digest, never with a hash query.
pub(super) fn resolve(fetch: &impl Fetch, history: &History, code: &str) -> Result<Source, Issue> {
    history.check_code(code)?;
    let releases = releases(fetch)?;
    history.reconcile(&releases)?;
    let base = catalog::version(catalog::BASE_TAG).ok_or(Issue::Invalid)?;
    let mut matched: Option<(&Release, Published)> = None;
    for (v, row) in releases.iter().rev() {
        if v <= &base {
            break;
        }
        if let Some(release) = row.matching(fetch, history, &[code])? {
            if let Some((_, known)) = &matched {
                if !known.image.same_build(&release.image) {
                    return history.reject_ambiguous(code);
                }
            } else {
                // Use the highest release label only for identical publications.
                matched = Some((row, release));
            }
        }
    }
    let (row, release) = matched.ok_or(Issue::Unknown)?;
    if !release.protocol_declared() {
        let bundle = row.download(fetch, BUNDLE)?;
        super::package::Inputs::verified(&release, &row.asset(BUNDLE)?, &bundle)?;
        // A release can be a valid installation target even when it supplies
        // no contract for a future hold and loader transition. Pinned sources
        // are identified separately, before this network lookup.
        return Err(Issue::NewApp);
    }
    history.check_code(code)?;
    history.check(&release.image.tag, &row.pin()?)?;
    Ok(release.image)
}
