//! A click is only an intent until FD02 has returned the verified owner.
//! No audio process, socket or keyboard operation can start from cached data.
use super::*;
use crate::app::ak820_os_indicator::WaitingForIndicator;

pub(super) enum Action {
    Scene(Scene),
    Layered(Scene, Option<crate::ak820_rgb_apps::Playback>, Grants),
    Music(Scene, AudioOptions, bool),
    OpenRgb(Scene, u16),
    Applications(Scene, crate::ak820_rgb_apps::Playback, Option<usize>),
    Palette(Option<crate::ak820_rgb::direct::Snapshot>),
    Base(Frame),
    Off,
    Builtin(RgbSettingsState, bool),
}

pub(super) struct Click {
    token: WaitingForIndicator,
    action: Action,
}

impl EntropyApp {
    fn lighting_loan(&self) -> Option<WaitingForIndicator> {
        if self.rgb_uncertain == Some(self.connection_generation)
            || self.rgb_exit_pending
            || self.key_override_dirty
            || self.ak820_rgb_scene_owns_hid()
            || self.ak820_rgb_runtime.off.is_some()
            || self.ak820_rgb_runtime.restore.is_some()
            || !self.ak820_os_indicator_display_rgb_direct()
            || !self
                .ak820_os_indicator_display_image()
                .is_some_and(|i| i.volatile_rgb())
        {
            return None;
        }
        self.wait_for_indicator()
    }

    pub(in crate::app) fn ak820_rgb_controls_ready(&self) -> bool {
        self.ak820_rgb_scene_can_start() || self.lighting_loan().is_some()
    }

    pub(super) fn defer_rgb(&mut self, action: Action) {
        let Some(token) = self.lighting_loan() else {
            return;
        };
        // At most one explicit, replaceable intent. Repeated slider events
        // cannot create a queue of writes.
        self.ak820_rgb_runtime.pending = Some(Box::new(Click { token, action }));
    }

    pub(in crate::app) fn deferred_builtin(&self) -> Option<&RgbSettingsState> {
        let click = self.ak820_rgb_runtime.pending.as_deref()?;
        match &click.action {
            Action::Builtin(value, _) if click.token.same_selection(self) => Some(value),
            _ => None,
        }
    }

    pub(in crate::app) fn defer_builtin(
        &mut self,
        save: bool,
        edit: impl FnOnce(&mut RgbSettingsState),
    ) {
        let mut next = self
            .deferred_builtin()
            .unwrap_or(&self.rgb_settings)
            .clone();
        edit(&mut next);
        self.defer_rgb(Action::Builtin(next, save));
    }

    pub(super) fn resume_rgb_after_indicator(&mut self, ctx: &egui::Context) {
        let Some(click) = self.ak820_rgb_runtime.pending.take() else {
            return;
        };
        if !click.token.returned(self)
            || self.key_override_dirty
            || self.rgb_exit_pending
            || self.rgb_uncertain == Some(self.connection_generation)
            || self.ak820_rgb_scene_running()
            || !self.ak820_rgb_scene_can_start()
        {
            self.ak820_rgb_status(
                "Состояние клавиатуры изменилось. Подсветка не изменена.",
                "Keyboard state changed. Lighting was left unchanged.",
            );
            return;
        }

        // Re-enter the normal admission paths using the live device. In
        // particular, a palette and the built-in settings are revalidated.
        match click.action {
            Action::Scene(scene) => self.ak820_rgb_scene_start(scene),
            Action::Layered(scene, apps, grants) => {
                self.ak820_rgb_layered_start(scene, apps, grants)
            }
            Action::Music(scene, options, test) => self.ak820_rgb_music_start(scene, options, test),
            Action::OpenRgb(scene, port) => self.ak820_rgb_openrgb_start(scene, port),
            Action::Applications(scene, apps, preview) => {
                self.ak820_rgb_apps_start(scene, apps, preview)
            }
            Action::Palette(snapshot) => self.ak820_rgb_palette_request(ctx, snapshot),
            Action::Base(frame) => self.ak820_rgb_apply_base(frame),
            Action::Off => self.ak820_rgb_scene_off(),
            Action::Builtin(value, save) => {
                self.queue_ak820_builtin(ctx, save, |actual| {
                    actual.effect = value.effect;
                    actual.brightness = value.brightness;
                    actual.hue = value.hue;
                    actual.saturation = value.saturation;
                    actual.speed = value.speed;
                });
            }
        }
    }
}
