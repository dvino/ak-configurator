//! Immutable restore input and local safety-backup publication for the HID worker.
use crate::ak820_backup_capture::CapturedBackup;
use crate::ak820_backup_files::{self as files, LoadedBackup};
use crate::ak820_restore_plan::RestorePlan;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(super) struct BackupLocation {
    pub(super) path: PathBuf,
    pub(super) manifest_sha256: String,
}

#[derive(Clone)]
enum RestoreSource {
    Archive {
        data: LoadedBackup,
        location: BackupLocation,
    },
    Defaults(crate::app::ak820_profile::ProfileId),
    InterruptedMacros,
}
#[derive(Clone)]
pub(crate) struct PreparedRestore {
    plan: Arc<RestorePlan>,
    source: RestoreSource,
    safety_path: PathBuf,
    saved: Arc<std::sync::Mutex<Option<BackupLocation>>>,
    pub(super) hold: Arc<crate::ak820_update::HoldProgress>,
}

pub(crate) struct RestoreCompleted {
    pub(super) snapshot: CapturedBackup,
    pub(super) safety: Option<BackupLocation>,
}

impl PreparedRestore {
    pub(crate) fn new(
        plan: Arc<RestorePlan>,
        source: LoadedBackup,
        source_path: PathBuf,
        backup_root: &std::path::Path,
    ) -> Result<Self, String> {
        if plan.source() != &source.archive().source || plan.steps().is_empty() {
            return Err("Restore source differs or no changes are needed".into());
        }
        let name = format!(
            "ak820-before-restore-{}",
            chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
        );
        let location = BackupLocation {
            path: source_path,
            manifest_sha256: source.archive().manifest_sha256.clone(),
        };
        Ok(Self {
            plan,
            source: RestoreSource::Archive {
                data: source,
                location,
            },
            safety_path: backup_root.join(name),
            saved: Default::default(),
            hold: Default::default(),
        })
    }

    pub(crate) fn factory_defaults(
        plan: Arc<RestorePlan>,
        profile: crate::app::ak820_profile::ProfileId,
        backup_root: &std::path::Path,
    ) -> Result<Self, String> {
        let checked = crate::ak820_restore_plan::plan_factory_reset(
            profile,
            plan.target(),
            plan.before_nvm(),
        )?
        .with_lighting_preview(plan.applies_rgb())?;
        if checked.expected_nvm() != plan.expected_nvm()
            || checked.steps() != plan.steps()
            || plan.steps().is_empty()
        {
            return Err("Factory reset plan differs or no changes are needed".into());
        }
        Ok(Self {
            plan,
            source: RestoreSource::Defaults(profile),
            safety_path: backup_root.join(format!(
                "ak820-before-reset-{}",
                chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
            )),
            saved: Default::default(),
            hold: Default::default(),
        })
    }

    pub(crate) fn interrupted_macros(
        plan: Arc<RestorePlan>,
        backup_root: &std::path::Path,
    ) -> Self {
        Self {
            plan,
            source: RestoreSource::InterruptedMacros,
            safety_path: backup_root.join(format!(
                "ak820-before-macro-repair-{}",
                chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ")
            )),
            saved: Default::default(),
            hold: Default::default(),
        }
    }

    pub(super) fn is_macro_repair(&self) -> bool {
        matches!(self.source, RestoreSource::InterruptedMacros)
    }

    #[cfg(feature = "mcp")]
    pub(crate) fn safety_id(&self) -> Option<String> {
        self.safety_location().map(|saved| saved.manifest_sha256)
    }

    pub(super) fn safety_location(&self) -> Option<BackupLocation> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn run(
        &self,
        hid: &crate::hid::HidDevice,
        cancel: &AtomicBool,
        progress: &AtomicU32,
        hold: &crate::ak820_update::HoldProgress,
    ) -> anyhow::Result<RestoreCompleted> {
        if self.is_macro_repair() {
            let root = self
                .safety_path
                .parent()
                .ok_or_else(|| anyhow::anyhow!("Missing backup directory"))?;
            let snapshot =
                hid.ak820_clear_interrupted_macros(&self.plan, cancel, progress, hold, |rom| {
                    super::ensure_ak820_backup_folder(root)?;
                    files::publish_interrupted_macros(&self.safety_path, rom)
                        .map_err(anyhow::Error::msg)
                })?;
            // This complete memory snapshot cannot undo an interrupted upload.
            return Ok(RestoreCompleted {
                snapshot,
                safety: None,
            });
        }
        let mut safety = None;
        let snapshot = hid.ak820_restore_backup(
            &self.plan,
            cancel,
            progress,
            hold,
            || {
                match &self.source {
                    RestoreSource::InterruptedMacros => anyhow::bail!("Incorrect recovery command"),
                    RestoreSource::Archive { data, location } => {
                        let reopened = files::read_backup_auto(
                            &location.path,
                            Some(&location.manifest_sha256),
                        )
                        .map_err(anyhow::Error::msg)?;
                        anyhow::ensure!(
                            reopened.archive().source == data.archive().source
                                && reopened.files() == data.files(),
                            "Restore source changed since preview"
                        );
                    }
                    RestoreSource::Defaults(profile) => {
                        let checked = crate::ak820_restore_plan::plan_factory_reset(
                            *profile,
                            self.plan.target(),
                            self.plan.before_nvm(),
                        )
                        .and_then(|plan| plan.with_lighting_preview(self.plan.applies_rgb()))
                        .map_err(anyhow::Error::msg)?;
                        anyhow::ensure!(
                            checked.expected_nvm() == self.plan.expected_nvm()
                                && checked.steps() == self.plan.steps(),
                            "Reset defaults changed since preview"
                        );
                    }
                }
                Ok(())
            },
            |captured| {
                let root = self
                    .safety_path
                    .parent()
                    .ok_or_else(|| anyhow::anyhow!("Missing backup directory"))?;
                super::ensure_ak820_backup_folder(root)?;
                let archive = files::publish_validated_archive(
                    &self.safety_path,
                    captured.profile(),
                    captured.files(),
                )
                .map_err(anyhow::Error::msg)?;
                let reopened =
                    files::read_backup_auto(&self.safety_path, Some(&archive.manifest_sha256))
                        .map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    &reopened.archive().source == captured.identity()
                        && reopened.files() == captured.files(),
                    "Safety backup reread differs"
                );
                safety = Some(BackupLocation {
                    path: self.safety_path.clone(),
                    manifest_sha256: archive.manifest_sha256,
                });
                *self.saved.lock().unwrap_or_else(|e| e.into_inner()) = safety.clone();
                Ok(())
            },
        )?;
        Ok(RestoreCompleted { snapshot, safety })
    }
}
