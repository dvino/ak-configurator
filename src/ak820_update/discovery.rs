// SPDX-License-Identifier: GPL-3.0-or-later
use super::catalog::{self, File, Published, Source, BUNDLE};
use super::github::{self, Client, Fetch, Release};
use super::history::History;
use super::package::Inputs;
use crate::ak820_release::ReleaseObservation;
use crate::ak820_settings_backup::sha256;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsEffect {
    Preserve,
    Reset,
    Unknown,
    UnsupportedTransfer,
}

impl SettingsEffect {
    pub fn reset(self) -> bool {
        self != Self::Preserve
    }
    pub fn code(self) -> &'static str {
        match self {
            Self::Preserve => "compatible",
            Self::Reset => "no_backward_compatibility",
            Self::Unknown => "compatibility_unconfirmed",
            Self::UnsupportedTransfer => "transfer_not_supported",
        }
    }
    pub fn message(self, ru: bool) -> &'static str {
        match (self, ru) {
            (Self::Preserve, true) => "Настройки клавиатуры сохранятся.",
            (Self::Preserve, false) => "Your keyboard settings will be kept.",
            (Self::Reset, true) => {
                "Нет обратной совместимости. Настройки клавиатуры будут сброшены."
            }
            (Self::Reset, false) => "No backward compatibility. Keyboard settings will be reset.",
            (Self::Unknown, true) => {
                "Совместимость настроек не подтверждена. Настройки клавиатуры будут сброшены."
            }
            (Self::Unknown, false) => {
                "Compatibility is unconfirmed. Keyboard settings will be reset."
            }
            (Self::UnsupportedTransfer, true) => {
                "Эта версия приложения не может перенести настройки клавиатуры. Они будут сброшены."
            }
            (Self::UnsupportedTransfer, false) => {
                "This app cannot transfer your keyboard settings. They will be reset."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Issue {
    Current,
    Offline,
    Incomplete,
    Invalid,
    Withdrawn,
    Changed,
    Conflict,
    NewApp,
    Unknown,
    Ambiguous,
    History,
}
impl Issue {
    pub fn code(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Offline => "check_failed",
            Self::Incomplete => "release_incomplete",
            Self::Invalid => "verification_failed",
            Self::Withdrawn => "withdrawn",
            Self::Changed => "release_changed",
            Self::Conflict => "incompatible",
            Self::NewApp => "newer_configurator_required",
            Self::Unknown => "unknown_image",
            Self::Ambiguous => "ambiguous_image",
            Self::History => "local_status_unavailable",
        }
    }
    pub fn message(self, ru: bool) -> &'static str {
        let (en, russian) = match self {
            Self::Current => ("No updates available", "Нет доступных обновлений"),
            Self::Offline => (
                "Could not check for updates",
                "Не удалось проверить обновления",
            ),
            Self::Incomplete => (
                "Release files are not ready",
                "Выпуск опубликован не полностью",
            ),
            Self::Invalid => (
                "Could not verify the release",
                "Не удалось проверить файлы выпуска",
            ),
            Self::Withdrawn => ("Release withdrawn", "Версия отозвана"),
            Self::Changed => (
                "Release changed. Check again.",
                "Выпуск изменился. Проверьте ещё раз.",
            ),
            Self::Conflict => (
                "This update is incompatible with your keyboard",
                "Обновление несовместимо с клавиатурой",
            ),
            Self::NewApp => (
                "Update AK Configurator first",
                "Сначала обновите AK Configurator",
            ),
            Self::Ambiguous => (
                "Conflicting release data for the same image",
                "Сведения об одном образе в разных выпусках не совпадают",
            ),
            Self::Unknown => (
                "Unrecognized keyboard version",
                "Версия клавиатуры не распознана",
            ),
            Self::History => (
                "Could not check saved release information",
                "Не удалось прочитать сведения о выпусках",
            ),
        };
        if ru {
            russian
        } else {
            en
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Offer {
    pub(crate) source: Source,
    pub(crate) effect: SettingsEffect,
    pub(crate) offline: bool,
    pub(super) release: Published,
    pub(super) bundle: File,
    remote: Option<Release>,
}

impl Offer {
    pub fn target(&self) -> &str {
        &self.release.image.tag
    }
    pub fn target_editable(&self) -> bool {
        self.release.image.same_build(&Source::current())
    }
    pub fn target_update_source_supported(&self) -> bool {
        self.release.protocol_declared() || self.target_editable()
    }
    pub fn id(&self) -> String {
        // Connectivity is presentation state. Restoring the network must not
        // invalidate the very same verified bytes and settings decision.
        sha256(
            format!(
                "ak820-offer-2|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                self.source.build,
                self.source.code,
                self.source.ihx,
                self.target(),
                self.release.image.catalog,
                self.release.image.code,
                self.release.image.ihx,
                self.bundle.sha256,
                self.bundle.size,
                self.effect.code()
            )
            .as_bytes(),
        )
    }
    pub(super) fn check(
        &self,
        observation: &ReleaseObservation,
        history: &History,
    ) -> Result<(), Issue> {
        history.check_code(&self.source.code)?;
        history.check_code(&self.release.image.code)?;
        history.check_blocked_names(&self.source, &self.release)?;
        if observation.blocks(self.target(), &self.release.image.catalog) {
            return Err(Issue::Withdrawn);
        }
        let pin = self.remote.as_ref().map(Release::pin).transpose()?;
        history.check(
            self.target(),
            pin.as_deref().unwrap_or_else(|| catalog::base_pin()),
        )?;
        if self.effect != self.release.effect(&self.source)? {
            return Err(Issue::Changed);
        }
        Ok(())
    }
    pub(super) fn inputs(&self, fetch: &impl Fetch) -> Result<Inputs, Issue> {
        if let Some(remote) = &self.remote {
            let bytes = remote.download(fetch, BUNDLE)?;
            Inputs::read(self, &bytes)
        } else {
            Inputs::read(
                self,
                include_bytes!("../../assets/ak820/beta7-firmware-bundle.zip"),
            )
        }
    }
    pub(super) fn preflight(
        &self,
        cancel: &AtomicBool,
        observation: &ReleaseObservation,
    ) -> Result<Inputs, Issue> {
        let history = History::local()?;
        self.check(observation, &history)?;
        let fetch = Client::new(cancel);
        let inputs = self.inputs(&fetch)?;
        if cancel.load(Ordering::Acquire) {
            return Err(Issue::Offline);
        }
        // Never silently substitute a newer target or change the settings effect,
        // even if the package shown on the page has since disappeared.
        let fresh = discover(&self.source, observation, &fetch, &history)?;
        if self.id() != fresh.id() {
            return Err(Issue::Changed);
        }
        self.recheck()?;
        Ok(inputs)
    }
    pub(crate) fn recheck(&self) -> Result<(), Issue> {
        let observation = crate::app::read_release_observation()
            .map_err(|_| Issue::History)?
            .unwrap_or_default();
        self.check(&observation, &History::local()?)
    }
}

pub(super) fn bundled(source: &Source, offline: bool) -> Result<Offer, Issue> {
    let release = Published::bundled()?;
    let effect = release.effect(source)?;
    Ok(Offer {
        source: source.clone(),
        effect,
        offline,
        release,
        bundle: File {
            size: include_bytes!("../../assets/ak820/beta7-firmware-bundle.zip").len() as u64,
            sha256: catalog::BASE_BUNDLE.into(),
        },
        remote: None,
    })
}

pub(super) fn discover(
    source: &Source,
    observation: &ReleaseObservation,
    fetch: &impl Fetch,
    history: &History,
) -> Result<Arc<Offer>, Issue> {
    history.check_code(&source.code)?;
    let installed = catalog::version(&source.tag).ok_or(Issue::Unknown)?;
    let base = catalog::version(catalog::BASE_TAG).ok_or(Issue::Invalid)?;
    let listing = match github::releases(fetch) {
        Ok(listing) => listing,
        Err(Issue::Offline) if installed < base => {
            let offer = bundled(source, true)?;
            offer.check(observation, history)?;
            return Ok(Arc::new(offer));
        }
        Err(e) => return Err(e),
    };
    history.reconcile(&listing)?;
    // The highest published candidate is the one the user will see. Never
    // quietly fall back to another release after a conflict or bad download.
    let Some((v, row)) = listing
        .iter()
        .rev()
        .find(|(v, _)| **v > installed && **v >= base)
    else {
        history.check_block(&source.tag)?;
        if installed < base || observation.blocks(&source.tag, &source.catalog) {
            return Err(Issue::Withdrawn);
        }
        github::unique_images(&listing, fetch, history, &[source])?;
        return Err(Issue::Current);
    };
    let release = row.metadata(fetch, history)?;
    github::unique_images(&listing, fetch, history, &[source, &release.image])?;
    let effect = release.effect(source)?;
    let offer = Offer {
        source: source.clone(),
        release,
        effect,
        offline: false,
        bundle: row.asset(BUNDLE)?,
        remote: (v != &base).then(|| row.clone()),
    };
    offer.check(observation, history)?;
    Ok(Arc::new(offer))
}

pub(crate) fn check(source: &Source, cancel: &AtomicBool) -> Result<Arc<Offer>, Issue> {
    if crate::isolated_runtime() || cancel.load(Ordering::Acquire) {
        return Err(Issue::Offline);
    }
    let history = History::local()?;
    let observation = crate::app::read_release_observation()
        .map_err(|_| Issue::History)?
        .unwrap_or_default();
    let offer = discover(source, &observation, &Client::new(cancel), &history)?;
    if cancel.load(Ordering::Acquire) {
        return Err(Issue::Offline);
    }
    Ok(offer)
}

// Only a completed, fully read-back installation may populate this entry.
// It is local to this process, is not a grant to install anything and is
// deliberately absent in the independent installation helper.
#[derive(Clone)]
pub(super) struct Receipt {
    image: Source,
    pin: String,
    update_source_supported: bool,
}

static INSTALLED: Mutex<Option<Receipt>> = Mutex::new(None);

impl Receipt {
    pub(super) fn from_verified(offer: &Offer) -> Option<Self> {
        Some(Self {
            image: offer.release.image.clone(),
            pin: offer.remote.as_ref()?.pin().ok()?,
            update_source_supported: offer.target_update_source_supported(),
        })
    }

    pub(super) fn matches(
        &self,
        code: &str,
        observation: &ReleaseObservation,
        history: &History,
    ) -> Result<Option<Source>, Issue> {
        if self.image.code != code {
            return Ok(None);
        }
        if observation.blocks(&self.image.tag, &self.image.catalog) {
            return Err(Issue::Withdrawn);
        }
        history.check_code(code)?;
        history.check(&self.image.tag, &self.pin)?;
        // Full readback proves which bytes were installed. It does not
        // establish the semantics of this build's physical hold or handoff.
        if !self.update_source_supported {
            return Err(Issue::NewApp);
        }
        Ok(Some(self.image.clone()))
    }
}

pub(super) fn remember_verified(offer: &Offer) {
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = Receipt::from_verified(offer);
}

pub(crate) fn resolve_source(code: &str) -> Result<Source, Issue> {
    if let Some(source) = Source::pinned(code) {
        return Ok(source);
    }
    if crate::isolated_runtime() {
        return Err(Issue::Unknown);
    }
    let history = History::local()?;
    let observation = crate::app::read_release_observation()
        .map_err(|_| Issue::History)?
        .unwrap_or_default();
    let last = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(receipt) = last {
        if let Some(image) = receipt.matches(code, &observation, &history)? {
            return Ok(image);
        }
    }
    let image = github::resolve(&Client::connecting(&AtomicBool::new(false)), &history, code)?;
    if observation.blocks(&image.tag, &image.catalog) {
        return Err(Issue::Withdrawn);
    }
    Ok(image)
}
