// SPDX-License-Identifier: GPL-3.0-or-later
//! One explicit local choice per attempted install. Nothing here opens or writes a device.
use crate::ak820_settings_backup::BackupResult;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

pub(crate) enum CopyDecision {
    Save(PathBuf),
    Skip,
    Cancel,
}

pub(crate) enum CopyEvent {
    Saved,
    Skipped,
    Failed {
        can_save: bool,
        reply: Sender<CopyDecision>,
    },
}

/// No inferred folder or silent fallback. A UI can react to a failed local
/// file write before the physical hold starts. MCP has no retry channel.
pub(crate) struct InstallCopy {
    path: Option<PathBuf>,
    events: Option<Sender<CopyEvent>>,
}

impl InstallCopy {
    #[cfg(any(test, feature = "mcp"))]
    pub(crate) fn once(path: Option<PathBuf>) -> Self {
        Self { path, events: None }
    }

    pub(crate) fn interactive(path: Option<PathBuf>) -> (Self, Receiver<CopyEvent>) {
        let (tx, rx) = mpsc::channel();
        (
            Self {
                path,
                events: Some(tx),
            },
            rx,
        )
    }

    fn emit(&self, event: CopyEvent) -> BackupResult<()> {
        if let Some(tx) = &self.events {
            tx.send(event).map_err(|_| "Copy dialog closed")?;
        }
        Ok(())
    }

    pub(crate) fn save(
        &self,
        cancel: &AtomicBool,
        capture: impl FnOnce() -> BackupResult<Vec<u8>>,
    ) -> BackupResult<()> {
        let check = || -> BackupResult<()> {
            if cancel.load(Ordering::Acquire) || crate::ak820_install_executor::expired() {
                Err("Copy cancelled".into())
            } else {
                Ok(())
            }
        };
        check()?;
        let Some(mut target) = self.path.clone() else {
            return self.emit(CopyEvent::Skipped);
        };
        // Keep the same verified snapshot throughout the choice. This loop only
        // repeats local file publication after the user selects a new name.
        let bytes = capture();
        loop {
            check()?;
            if let Ok(bytes) = &bytes {
                if crate::ak820_backup_files::publish_private_file(&target, bytes).is_ok() {
                    return self.emit(CopyEvent::Saved);
                }
            }
            if self.events.is_none() {
                return Err("The selected copy could not be verified".into());
            }
            let (reply, choice) = mpsc::channel();
            self.emit(CopyEvent::Failed {
                can_save: bytes.is_ok(),
                reply,
            })?;
            let decision = loop {
                check()?;
                match choice.recv_timeout(Duration::from_millis(100)) {
                    Ok(value) => break value,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err("Copy dialog closed".into())
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                }
            };
            check()?;
            match decision {
                CopyDecision::Save(path) if bytes.is_ok() => target = path,
                CopyDecision::Skip => return self.emit(CopyEvent::Skipped),
                _ => return Err("Copy cancelled".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn skipping_does_not_capture_or_write_anything() {
        let (copy, events) = InstallCopy::interactive(None);
        copy.save(&AtomicBool::new(false), || panic!("unexpected export"))
            .unwrap();
        assert!(matches!(events.try_recv(), Ok(CopyEvent::Skipped)));
    }

    #[test]
    fn local_failure_has_no_implicit_skip_or_second_capture() {
        let cancel = AtomicBool::new(false);
        let invalid = Path::new("relative").to_owned();
        assert!(InstallCopy::once(Some(invalid.clone()))
            .save(&cancel, || Ok(vec![1]))
            .is_err());
        for skip in [true, false] {
            let (copy, events) = InstallCopy::interactive(Some(invalid.clone()));
            std::thread::scope(|s| {
                let worker = s.spawn(|| copy.save(&cancel, || Ok(vec![1])));
                let CopyEvent::Failed { can_save, reply } = events.recv().unwrap() else {
                    panic!()
                };
                assert!(can_save);
                reply
                    .send(if skip {
                        CopyDecision::Skip
                    } else {
                        CopyDecision::Cancel
                    })
                    .unwrap();
                assert_eq!(worker.join().unwrap().is_ok(), skip);
                assert_eq!(matches!(events.try_recv(), Ok(CopyEvent::Skipped)), skip);
            });
        }
    }

    #[test]
    fn cancelled_or_closed_chooser_cannot_release_an_install() {
        for closed in [false, true] {
            let cancel = AtomicBool::new(false);
            let (copy, events) = InstallCopy::interactive(Some("bad".into()));
            std::thread::scope(|s| {
                let worker = s.spawn(|| copy.save(&cancel, || Err("cannot encode".into())));
                let CopyEvent::Failed { can_save, reply } = events.recv().unwrap() else {
                    panic!()
                };
                assert!(!can_save);
                if closed {
                    drop(reply);
                } else {
                    cancel.store(true, Ordering::Release);
                    let _ = reply.send(CopyDecision::Skip);
                }
                assert!(worker.join().unwrap().is_err());
            });
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    #[test]
    fn save_as_after_collision_uses_the_same_bytes_and_keeps_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        // Temporary roots on macOS can involve /var -> /private/var.
        let root = dir.path().canonicalize().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let old = root.join("old.bin");
        std::fs::write(&old, b"old").unwrap();
        let new = root.join("new.bin");
        let (copy, events) = InstallCopy::interactive(Some(old.clone()));
        std::thread::scope(|s| {
            let worker = s.spawn(|| copy.save(&AtomicBool::new(false), || Ok(b"chosen".to_vec())));
            let CopyEvent::Failed { can_save, reply } = events.recv().unwrap() else {
                panic!()
            };
            assert!(can_save);
            reply.send(CopyDecision::Save(new.clone())).unwrap();
            assert!(matches!(events.recv().unwrap(), CopyEvent::Saved));
            worker.join().unwrap().unwrap();
        });
        assert_eq!(std::fs::read(old).unwrap(), b"old");
        assert_eq!(std::fs::read(new).unwrap(), b"chosen");
    }
}
