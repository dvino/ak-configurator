//! Only the owning worker handles inverses. Never include a prior value in
//! an operation result, a trace or a diagnostic.
use super::{check, deny, failed, progress, Engine, Result, Shared};
use crate::ak820_edit::Edit;
use serde_json::{json, Value};

const LIMIT: usize = 64;

#[derive(Clone, PartialEq, Eq)]
struct Saved {
    edit: Edit,
    // Turning lights off preserves the previous mode. Remember it even if
    // a volatile preview had temporarily selected a different one.
    disabled_mode: Option<u16>,
}

#[derive(Clone)]
struct Change {
    before: Saved,
    after: Saved,
}

#[derive(Default)]
pub(super) struct History {
    revision: u64,
    undo: Vec<Change>,
    redo: Vec<Change>,
    mock_saved_rgb: Option<Saved>,
}

impl History {
    pub(super) fn invalidate(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.revision = self.revision.saturating_add(1);
    }

    pub(super) fn status(&self) -> Value {
        json!({"revision": self.revision, "undo_depth": self.undo.len(), "redo_depth": self.redo.len(), "limit": LIMIT})
    }

    fn next(&self) -> Result<u64> {
        self.revision
            .checked_add(1)
            .ok_or_else(|| deny("REVISION_EXHAUSTED", "Reopen the keyboard session"))
    }
}

impl Saved {
    fn rgb(raw: &[u8]) -> Result<Self> {
        use crate::ak820_settings_backup::rgb_wire;
        let [lo, hi, speed, hue, saturation, brightness] =
            rgb_wire(raw, false).map_err(|_| failed())?;
        let effect = u16::from_le_bytes([lo, hi]);
        let selected = rgb_wire(raw, true).map_err(|_| failed())?;
        let edit = Edit::Rgb {
            effect,
            speed,
            hue,
            saturation,
            brightness,
            save: true,
        };
        edit.validate().map_err(|_| failed())?;
        Ok(Self {
            edit,
            disabled_mode: (effect == 0).then(|| u16::from_le_bytes([selected[0], selected[1]])),
        })
    }

    fn select_before_off(&self) -> Option<Edit> {
        let effect = self.disabled_mode?;
        let Edit::Rgb {
            effect: 0,
            speed,
            hue,
            saturation,
            brightness,
            ..
        } = self.edit
        else {
            return None;
        };
        Some(Edit::Rgb {
            effect,
            speed,
            hue,
            saturation,
            brightness,
            save: false,
        })
    }
}

// Compare only the write footprint. Macro publication replaces every slot,
// including when the client cannot view the previous macro contents.
#[derive(PartialEq, Eq)]
enum Baseline {
    Field(Edit),
    Macros([u8; 32]),
    Rgb([u8; 8]),
}

impl Baseline {
    fn capture(snapshot: &crate::app::ak820_snapshot::Snapshot, edit: &Edit) -> Result<Self> {
        match edit {
            Edit::Macros { .. } => Ok(Self::Macros(snapshot.macro_stamp)),
            Edit::Rgb { .. } => Ok(Self::Rgb(snapshot.saved_rgb)),
            _ => edit.value_in(snapshot).map(Self::Field).ok_or_else(failed),
        }
    }
}

impl Engine {
    fn prepare_edit(&mut self, s: &Shared) -> Result<()> {
        check(s)?;
        if s.mock {
            return if self.keyboard.simulated_unlocked {
                Ok(())
            } else {
                Err(deny("DEVICE_LOCKED", "The synthetic keyboard is locked"))
            };
        }
        let hid = self.hid.as_ref().ok_or_else(failed)?;
        if !hid.ak820_saved_writes_allowed() {
            return Err(deny(
                "POLICY_BLOCKED",
                "This exact image does not admit saved changes",
            ));
        }
        hid.ak820_storage_check().map_err(|_| failed())?;
        if !hid.get_unlock_status().map_err(|_| failed())?.0 {
            return Err(deny("DEVICE_LOCKED", "Request physical unlock first"));
        }
        // The connected keyboard can change independently of this process.
        // Reconcile getters against NVM before recording or replaying an edit.
        if self.keyboard.observed.is_none() {
            self.keyboard.observed = self.snapshot.take().map(|view| view.comparison_only());
        }
        self.refresh_settings(s).map_err(|_| failed())?;
        check(s)
    }

    fn saved_value(&self, s: &Shared, edit: &Edit) -> Result<Option<Saved>> {
        let snapshot = self.snapshot.as_ref().ok_or_else(failed)?;
        if matches!(edit, Edit::Rgb { .. }) {
            if s.mock {
                return Ok(Some(
                    self.keyboard
                        .history
                        .mock_saved_rgb
                        .clone()
                        .unwrap_or(Saved {
                            edit: Edit::Rgb {
                                effect: 0,
                                speed: 0,
                                hue: 0,
                                saturation: 0,
                                brightness: 0,
                                save: true,
                            },
                            disabled_mode: Some(2),
                        }),
                ));
            }
            let hid = self.hid.as_ref().ok_or_else(failed)?;
            let raw = hid
                .ak820_read_rom(crate::ak820_storage::START + 24, 8)
                .map_err(|_| failed())?;
            return Saved::rgb(&raw).map(Some);
        }
        if matches!(edit, Edit::Macros { .. }) && !s.expose_bindings {
            return Ok(None);
        }
        let Some(value) = edit.value_in(snapshot) else {
            // An unrepresentable previous macro can still be replaced. Do
            // not retain raw bytes or manufacture an approximate inverse.
            if matches!(edit, Edit::Macros { .. }) {
                return Ok(None);
            }
            return Err(failed());
        };
        Ok(Some(Saved {
            edit: value,
            disabled_mode: None,
        }))
    }

    fn write_edit(&mut self, s: &Shared, target: &Saved) -> Result<Option<Saved>> {
        check(s)?;
        let edit = &target.edit;
        if matches!(edit, Edit::Rgb { .. }) {
            self.require_idle_lighting()?;
        }
        if s.mock {
            let snapshot = self.snapshot.as_mut().ok_or_else(failed)?;
            if let Some(select) = target.select_before_off() {
                select.simulate(snapshot).map_err(|_| failed())?;
            }
            edit.simulate(snapshot).map_err(|_| failed())?;
            if let Edit::Rgb { effect, .. } = edit {
                let disabled_mode = if *effect == 0 {
                    Some(
                        snapshot
                            .section("rgb")
                            .and_then(|v| v["last_enabled_effect"].as_u64())
                            .and_then(|v| u16::try_from(v).ok())
                            .ok_or_else(failed)?,
                    )
                } else {
                    None
                };
                self.keyboard.history.mock_saved_rgb = Some(Saved {
                    edit: edit.clone(),
                    disabled_mode,
                });
            }
        } else {
            let hid = self.hid.as_ref().ok_or_else(failed)?;
            let select = target.select_before_off();
            if let Some(mode) = &select {
                mode.execute(hid, &s.cancel).map_err(|_| failed())?;
            }
            match edit.execute(hid, &s.cancel) {
                Ok(()) => {}
                Err(message) if message == "device_locked" && select.is_none() => {
                    return Err(deny("DEVICE_LOCKED", "Request physical unlock first"));
                }
                Err(_) => return Err(failed()),
            }
            progress(s, "verifying_settings", json!({}));
            self.refresh_settings(s).map_err(|_| failed())?;
        }
        let actual = self.saved_value(s, edit)?;
        if let Some(value) = &actual {
            if !edit.matches_value(&value.edit)
                || (target.disabled_mode.is_some() && target.disabled_mode != value.disabled_mode)
            {
                return Err(failed());
            }
        }
        if let Some(view) = &mut self.keyboard.observed {
            let current = self.snapshot.as_ref().ok_or_else(failed)?;
            match edit {
                Edit::Rgb { .. } => view.saved_rgb = current.saved_rgb,
                Edit::Macros { .. } => view.macro_stamp = current.macro_stamp,
                _ => edit.simulate(view).map_err(|_| failed())?,
            }
        }
        Ok(actual)
    }

    fn edit_result(&self, s: &Shared, recorded: bool) -> Value {
        json!({"scope":if s.mock {"simulation"} else {"saved"},
            "readback":if s.mock {"model_only"}else{"verified"},
            "history":self.keyboard.history.status(),"undoable":recorded})
    }

    pub(super) fn record_edit(&mut self, s: &Shared, edit: Edit) -> Result<Value> {
        let next = self.keyboard.history.next()?;
        let observed = self
            .keyboard
            .observed
            .as_ref()
            .or(self.snapshot.as_ref())
            .ok_or_else(failed)?;
        let expected = Baseline::capture(observed, &edit)?;
        self.prepare_edit(s)?;
        let current = Baseline::capture(self.snapshot.as_ref().ok_or_else(failed)?, &edit)?;
        if current != expected {
            self.keyboard.history.invalidate();
            return Err(deny(
                "EDIT_CONFLICT",
                "The target changed since the previous snapshot. Read it again before editing",
            ));
        }
        let before = self.saved_value(s, &edit)?;
        let after = self.write_edit(
            s,
            &Saved {
                edit,
                disabled_mode: None,
            },
        )?;
        let history = &mut self.keyboard.history;
        if let (Some(before), Some(after)) = (before, after) {
            if history.undo.len() == LIMIT {
                history.undo.remove(0);
            }
            history.undo.push(Change { before, after });
            history.redo.clear();
            history.revision = next;
            Ok(self.edit_result(s, true))
        } else {
            // The unrecorded write must not be skipped by an older undo.
            history.invalidate();
            Ok(self.edit_result(s, false))
        }
    }

    pub(super) fn replay_edit(&mut self, s: &Shared, revision: u64, redo: bool) -> Result<Value> {
        let history = &self.keyboard.history;
        if revision != history.revision {
            return Err(deny("HISTORY_STALE", "Read the current history revision"));
        }
        let next = history.next()?;
        let source = if redo { &history.redo } else { &history.undo };
        let change = source
            .last()
            .cloned()
            .ok_or_else(|| deny("HISTORY_EMPTY", "No saved edit in this direction"))?;
        let (expected, target) = if redo {
            (&change.before, &change.after)
        } else {
            (&change.after, &change.before)
        };
        self.prepare_edit(s)?;
        if self.saved_value(s, &expected.edit)?.as_ref() != Some(expected) {
            self.keyboard.history.invalidate();
            return Err(deny(
                "HISTORY_STALE",
                "The keyboard setting changed. Read settings again",
            ));
        }
        if self.write_edit(s, target)?.as_ref() != Some(target) {
            return Err(failed());
        }
        let history = &mut self.keyboard.history;
        let (source, destination) = if redo {
            (&mut history.redo, &mut history.undo)
        } else {
            (&mut history.undo, &mut history.redo)
        };
        source.pop();
        destination.push(change);
        history.revision = next;
        let can_undo = !history.undo.is_empty();
        Ok(self.edit_result(s, can_undo))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_macros_and_saved_rgb_have_private_conflict_checks() {
        let mut snapshot = crate::app::ak820_snapshot::synthetic(false).unwrap();
        let macros = Edit::Macros {
            slots: vec![vec![]; 16],
        };
        snapshot.set_macros(vec![vec![65], vec![66]]);
        let before = Baseline::capture(&snapshot, &macros).ok().unwrap();
        let public = snapshot.section("macros");
        snapshot.set_macros(vec![vec![65], vec![67]]);
        assert_eq!(public, snapshot.section("macros"));
        assert!(snapshot.macro_slots().is_none());
        assert!(Some(before) != Baseline::capture(&snapshot, &macros).ok());

        let rgb = Edit::Rgb {
            effect: 2,
            speed: 10,
            hue: 5,
            saturation: 20,
            brightness: 30,
            save: false,
        };
        let saved = Baseline::capture(&snapshot, &rgb).ok().unwrap();
        rgb.simulate(&mut snapshot).unwrap();
        assert!(saved == Baseline::capture(&snapshot, &rgb).ok().unwrap());
        snapshot.saved_rgb[1] ^= 1;
        assert!(saved != Baseline::capture(&snapshot, &rgb).ok().unwrap());
    }
}
