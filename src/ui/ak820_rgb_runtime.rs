//! Native scene playback borrows the application's existing HID handle for a
//! single frame. Settings work always gets the next opportunity to use it.
use super::*;
use crate::ak820_openrgb_bridge::Bridge;
use crate::ak820_rgb_audio::{Capture, Options as AudioOptions};
use crate::ak820_rgb_compositor::Scene;
use crate::ak820_rgb_layers::LayerHints;
use crate::ak820_rgb_scheduler::{
    Frame, FrameInfo, FrameScheduler, FRAME_INTERVAL_MS, SUSPEND_GAP_MS,
};
use crate::ak820_rgb_source::{Grants, Input, LiveFeeds};
#[cfg(test)]
use crate::hid::HidDevice;
use crate::hid::{Ak820RgbRestoreResult, Ak820RgbStream, Ak820RgbStreamResult};
use chrono::Timelike;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant, SystemTime};

#[path = "ak820_rgb_pending.rs"]
mod pending;

struct Playback {
    scene: Scene,
    input: Input,
    started: Instant,
    last_tick: Instant,
    last_wall_tick: SystemTime,
    generation: u64,
    demo_profile: Option<ak820_profile::ProfileId>,
    demo: bool,
    owned: Option<Ak820RgbStream>,
    once: Option<SingleFrame>,
    // Kept with the last acknowledged RAM frame. A new render or a different
    // foreground window must not retitle or rescale the displayed frame.
    confirmed: Option<FrameInfo>,
}

#[derive(Clone, Copy)]
enum SingleFrame {
    Off,
    Base,
}

struct FrameResult {
    hid: crate::device_session::DeviceSession,
    generation: u64,
    outcome: Result<Ak820RgbStreamResult, String>,
    elapsed_ms: u64,
}

struct FrameJob {
    hid: crate::device_session::DeviceSession,
    generation: u64,
    frame: Frame,
    owned: Option<Ak820RgbStream>,
    continuous: bool,
    hints: Option<LayerHints>,
    cancel: Arc<AtomicBool>,
    sender: mpsc::Sender<FrameResult>,
    repaint: egui::Context,
}

impl FrameJob {
    fn run(self) {
        let Self {
            hid,
            generation,
            frame,
            owned,
            continuous,
            hints,
            cancel,
            sender,
            repaint,
        } = self;
        let started = Instant::now();
        #[cfg(target_os = "macos")]
        let _hid_lock = hid.as_vial().map(|h| h.macos_hid_operation_lock());
        let outcome = hid
            .require_vial()
            .and_then(|h| {
                if continuous {
                    h.ak820_stream_playback_frame(&frame, owned.as_ref(), &cancel, hints.as_ref())
                } else {
                    h.ak820_stream_rgb_frame(&frame, owned.as_ref(), &cancel)
                }
            })
            .map_err(|e| format!("{e:#}"));
        let elapsed_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        let _ = sender.send(FrameResult {
            hid,
            generation,
            outcome,
            elapsed_ms,
        });
        repaint.request_repaint();
    }
}

// The worker owns only the receiving end: dropping the sender closes the loop
// without joining on the UI thread, including while a frame is still running.
struct FrameWorker {
    sender: mpsc::SyncSender<FrameJob>,
}

fn start_frame_worker<J: Send + 'static>(
    mut run: impl FnMut(J) + Send + 'static,
) -> std::io::Result<mpsc::SyncSender<J>> {
    let (sender, receiver) = mpsc::sync_channel::<J>(1);
    std::thread::Builder::new()
        .name("ak820-rgb".into())
        .spawn(move || {
            while let Ok(job) = receiver.recv() {
                run(job);
            }
        })?;
    Ok(sender)
}

impl FrameWorker {
    fn start() -> std::io::Result<Self> {
        Ok(Self {
            sender: start_frame_worker(FrameJob::run)?,
        })
    }
}

struct FrameTask {
    info: FrameInfo,
    receiver: mpsc::Receiver<FrameResult>,
    cancel: Arc<AtomicBool>,
    generation: u64,
}

struct OffRequest {
    generation: u64,
    owned: Option<Ak820RgbStream>,
    requested: Instant,
    wall_requested: SystemTime,
}

struct RestoreRequest {
    generation: u64,
    owned: Option<Ak820RgbStream>,
    requested: Instant,
    wall_requested: SystemTime,
}

struct RestoreResult {
    hid: crate::device_session::DeviceSession,
    generation: u64,
    outcome: Result<Ak820RgbRestoreResult, String>,
}

struct RestoreTask {
    receiver: mpsc::Receiver<RestoreResult>,
    cancel: Arc<AtomicBool>,
    generation: u64,
}

struct PaletteResult {
    hid: crate::device_session::DeviceSession,
    generation: u64,
    image: crate::ak820::ImageContract,
    restored: bool,
    outcome: Result<crate::ak820_rgb::direct::Snapshot, String>,
}
struct PaletteTask {
    receiver: mpsc::Receiver<PaletteResult>,
    cancel: Arc<AtomicBool>,
    generation: u64,
}

struct LightingNotice {
    generation: u64,
    shown: Instant,
    ru: &'static str,
    en: &'static str,
}

pub(super) struct Runtime {
    notice: Option<LightingNotice>,
    pending: Option<Box<pending::Click>>,
    clock: Instant,
    playback: Option<Playback>,
    scheduler: FrameScheduler,
    task: Option<FrameTask>,
    worker: Option<FrameWorker>,
    off: Option<OffRequest>,
    restore: Option<RestoreRequest>,
    restore_task: Option<RestoreTask>,
    palette_task: Option<PaletteTask>,
    direct_capture: Option<(
        u64,
        crate::ak820::ImageContract,
        crate::ak820_rgb::direct::Snapshot,
    )>,
    preview: Option<(Frame, FrameInfo)>,
    last_frame_ms: Option<u64>,
    // A user can opt out for this connection. The preference must never
    // arm or start playback, nor attach a stale choice to another board.
    hints_disabled: Option<u64>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            clock: Instant::now(),
            playback: None,
            pending: None,
            notice: None,
            scheduler: FrameScheduler::default(),
            task: None,
            worker: None,
            off: None,
            restore: None,
            restore_task: None,
            palette_task: None,
            direct_capture: None,
            preview: None,
            last_frame_ms: None,
            hints_disabled: None,
        }
    }
}

impl EntropyApp {
    pub(super) fn ak820_rgb_direct_capture(&self) -> Option<&crate::ak820_rgb::direct::Snapshot> {
        self.ak820_rgb_runtime
            .direct_capture
            .as_ref()
            .map(|(_, _, s)| s)
    }

    pub(super) fn ak820_rgb_current_capture(&self) -> Option<&crate::ak820_rgb::direct::Snapshot> {
        self.ak820_rgb_runtime
            .direct_capture
            .as_ref()
            .filter(|(generation, image, _)| {
                *generation == self.connection_generation
                    && Some(*image) == self.ak820_display_image()
            })
            .map(|(_, _, s)| s)
    }

    /// Transfer the unique HID owner to one cancellable worker. A sidecar has
    /// already been parsed and validated before this operation can start.
    pub(super) fn ak820_rgb_palette_request(
        &mut self,
        ctx: &egui::Context,
        restore: Option<crate::ak820_rgb::direct::Snapshot>,
    ) {
        if self.ak820_os_indicator_owns_hid() {
            self.defer_rgb(pending::Action::Palette(restore));
            return;
        }
        if self.ak820_rgb_scene_running() || !self.ak820_rgb_scene_can_start() {
            return;
        }
        let Some(image) = self
            .hid_device
            .as_ref()
            .and_then(|h| h.ak820_image())
            .filter(|i| i.direct_protocol() == Some(1))
        else {
            return;
        };
        let Some(hid) = self.hid_device.take() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let generation = self.connection_generation;
        let (sender, receiver) = mpsc::channel();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            let _hid_lock = hid.as_vial().map(|h| h.macos_hid_operation_lock());
            let restored = restore.is_some();
            let outcome = (|| -> anyhow::Result<_> {
                if let Some(palette) = restore {
                    hid.require_vial()?
                        .ak820_restore_direct_palette_with_cancel(&palette, &flag)?;
                }
                hid.require_vial()?.ak820_direct_snapshot_with_cancel(&flag)
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = sender.send(PaletteResult {
                hid,
                generation,
                image,
                restored,
                outcome,
            });
            repaint.request_repaint();
        });
        self.ak820_rgb_runtime.palette_task = Some(PaletteTask {
            receiver,
            cancel,
            generation,
        });
        self.ak820_rgb_status("Проверяем палитру…", "Checking the palette…");
    }

    fn poll_ak820_rgb_palette(&mut self) {
        let Some(task) = self.ak820_rgb_runtime.palette_task.as_ref() else {
            return;
        };
        let received = task.receiver.try_recv();
        let result = match received {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                let task = self.ak820_rgb_runtime.palette_task.take().unwrap();
                if task.generation == self.connection_generation {
                    self.ak820_rgb_status(
                        "Связь с клавиатурой потеряна. Подключитесь снова.",
                        "Keyboard connection lost. Reconnect to continue.",
                    );
                }
                self.resume_pending_device_connect();
                return;
            }
        };
        let task = self.ak820_rgb_runtime.palette_task.take().unwrap();
        if result.generation != self.connection_generation
            || self.ak820_demo
            || result.hid.ak820_image() != Some(result.image)
        {
            self.resume_pending_device_connect();
            return;
        }
        self.hid_device = Some(result.hid);
        if task.cancel.load(Ordering::Acquire) {
            self.ak820_rgb_status(
                "Действие с палитрой отменено.",
                "Palette operation cancelled.",
            );
        } else {
            match result.outcome {
                Ok(snapshot) => {
                    self.ak820_rgb_runtime.direct_capture =
                        Some((result.generation, result.image, snapshot));
                    if result.restored {
                        self.ak820_rgb_status(
                            "Все 82 цвета применены и проверены. Режим не менялся.",
                            "All 82 colors were applied and verified. The mode is unchanged.",
                        );
                    } else {
                        self.ak820_rgb_status(
                            "Палитра считана. Все 82 цвета проверены.",
                            "Palette loaded. All 82 colors verified.",
                        );
                    }
                }
                Err(error) => {
                    log::warn!("AK820 Direct palette operation stopped: {error}");
                    self.ak820_rgb_scene_stop();
                    self.ak820_rgb_status(
                        "Не удалось проверить палитру. Заново прочитайте настройки клавиатуры.",
                        "Could not verify the palette. Read keyboard settings again.",
                    );
                }
            }
        }
        self.resume_pending_device_connect();
    }

    pub(super) fn ak820_rgb_scene_owns_hid(&self) -> bool {
        self.ak820_rgb_runtime.task.is_some()
            || self.ak820_rgb_runtime.restore_task.is_some()
            || self.ak820_rgb_runtime.palette_task.is_some()
    }

    pub(super) fn ak820_rgb_local_edit_busy(&self) -> bool {
        let runtime = &self.ak820_rgb_runtime;
        runtime.pending.is_some()
            || runtime.off.is_some()
            || runtime.restore.is_some()
            || self.ak820_rgb_scene_owns_hid()
            || self.ak820_rgb_scene_running()
    }

    pub(crate) fn ak820_rgb_scene_running(&self) -> bool {
        self.ak820_rgb_runtime.playback.is_some()
    }

    /// Only a continuing scene shares the gaps between whole frames. A
    /// one-shot palette, shutdown or restore keeps uninterrupted priority.
    pub(super) fn ak820_rgb_continuous(&self) -> bool {
        self.ak820_rgb_runtime.playback.as_ref().is_some_and(|p| {
            !p.demo && p.once.is_none() && p.generation == self.connection_generation
        })
    }

    fn ak820_rgb_other_work_pending(&self) -> bool {
        self.ak820_install_runtime.waiting_for_owner()
            || self.layer_write_task.is_some()
            || self.combo_write_task.is_some()
            || self.settings_write_task.is_some()
            || self.vial_hid_task_active()
            || !self.settings_write_queue.is_empty()
            || self.qmk_settings_write_pending()
            || !self.pending_layer_name_writes.is_empty()
            || self.pending_layer_write.is_some()
            || self.pending_layout_undo
            || self.combo_dirty
            || self.ak820_tables_pending()
            || self.import_pending()
            || self.pending_file_dialog.is_some()
            || self.pending_device_connect.is_some()
            || self.unlock_open
            || self.exit_after_hid_write
    }

    fn ak820_rgb_hint_layout(&self) -> Option<&crate::keyboard::KeyboardLayout> {
        if self.ak820_demo || !self.deferred_device_load.confirmed_ak820_layers() {
            return None;
        }
        self.layout.as_ref()
    }

    pub(super) fn ak820_rgb_hint_enabled(&self) -> bool {
        self.ak820_rgb_runtime.hints_disabled != Some(self.connection_generation)
    }

    pub(super) fn ak820_rgb_set_hints(&mut self, enabled: bool) {
        self.ak820_rgb_runtime.hints_disabled = (!enabled).then_some(self.connection_generation);
    }

    pub(super) fn ak820_rgb_hints_ready(&self) -> bool {
        self.ak820_rgb_hint_layout()
            .and_then(|layout| LayerHints::from_layout(layout, 0))
            .is_some()
    }

    pub(super) fn ak820_rgb_sampled_layers(&self) -> Option<u8> {
        let p = self.ak820_rgb_runtime.playback.as_ref()?;
        if p.generation != self.connection_generation || p.demo || p.once.is_some() {
            return None;
        }
        p.owned.as_ref()?.displayed()?.1
    }

    pub(crate) fn ak820_rgb_scene_can_start(&self) -> bool {
        if self.headless
            || self.ak820_rgb_scene_owns_hid()
            || self.ak820_rgb_runtime.off.is_some()
            || self.ak820_rgb_runtime.restore.is_some()
        {
            return false;
        }
        if self.ak820_demo {
            return self.ak820_demo_profile.is_some_and(|p| {
                p == ak820_profile::ProfileId::Main
                    && crate::ak820::ImageContract::CurrentMain.volatile_rgb()
            });
        }
        matches!(self.connect_state, ConnectState::Idle)
            && self.rgb_uncertain != Some(self.connection_generation)
            && !self.rgb_exit_pending
            && !self.ak820_rgb_other_work_pending()
            && self.hid_device.as_ref().is_some_and(|h| {
                h.ak820_editing_ready() && h.ak820_image().is_some_and(|i| i.volatile_rgb())
            })
    }

    pub(super) fn ak820_rgb_notice(&self, ru: bool) -> Option<&'static str> {
        if self.rgb_uncertain == Some(self.connection_generation) {
            return Some(if ru {
                "Изменение не подтверждено. Снова прочитайте настройки клавиатуры."
            } else {
                "Lighting change unconfirmed. Read keyboard settings again."
            });
        }
        let notice = self.ak820_rgb_runtime.notice.as_ref()?;
        (notice.generation == self.connection_generation
            && notice.shown.elapsed() < Duration::from_secs(12))
        .then_some(if ru { notice.ru } else { notice.en })
    }

    pub(super) fn ak820_rgb_status(&mut self, ru: &'static str, en: &'static str) {
        // The global status is hidden while an editor is on screen. Show
        // short localized feedback here without raw audio or system errors.
        self.ak820_rgb_runtime.notice =
            (!self.ak820_rgb_scene_running() && !self.ak820_demo).then(|| LightingNotice {
                generation: self.connection_generation,
                shown: Instant::now(),
                ru,
                en,
            });

        self.status_msg = if self.app_settings.language == crate::i18n::Language::Russian {
            ru
        } else {
            en
        }
        .into();
    }

    pub(crate) fn ak820_rgb_scene_start(&mut self, scene: Scene) {
        if self.ak820_os_indicator_owns_hid() {
            self.defer_rgb(pending::Action::Scene(scene));
            return;
        }
        self.begin_rgb(scene, Input::Scene);
    }

    fn begin_rgb(&mut self, scene: Scene, input: Input) {
        if scene.validate().is_err()
            || !self.ak820_rgb_scene_can_start()
            || !input.accepts_scene(&scene)
        {
            self.ak820_rgb_status(
                "Проверьте параметры сцены и подключение клавиатуры.",
                "Check the scene settings and keyboard connection.",
            );
            return;
        }
        self.ak820_rgb_scene_stop();
        self.ak820_rgb_runtime.preview = None;
        let now = Instant::now();
        self.ak820_rgb_runtime.playback = Some(Playback {
            scene,
            input,
            started: now,
            last_tick: now,
            last_wall_tick: SystemTime::now(),
            generation: self.connection_generation,
            demo_profile: self.ak820_demo_profile,
            demo: self.ak820_demo,
            owned: None,
            once: None,
            confirmed: None,
        });
        self.ak820_rgb_runtime
            .scheduler
            .resume(self.ak820_rgb_runtime.clock.elapsed().as_millis() as u64);
        self.ak820_rgb_status(
            "Воспроизведение RGB запущено. Цвета не сохраняются в клавиатуре.",
            "RGB playback started. Colors are not saved in the keyboard.",
        );
    }

    /// A base palette uses the same cancellable worker and device-priority
    /// scheduler as playback. The GUI never waits for its HID transactions.
    pub(super) fn ak820_rgb_apply_base(&mut self, frame: Frame) {
        if self.ak820_os_indicator_owns_hid() {
            self.defer_rgb(pending::Action::Base(frame));
            return;
        }
        if self.ak820_rgb_scene_running() || !self.ak820_rgb_scene_can_start() {
            return;
        }
        if self.ak820_demo {
            self.ak820_rgb_runtime.preview = Some((frame, FrameInfo::default()));
            self.ak820_rgb_status("Пример обновлён на экране.", "Preview updated.");
            return;
        }
        let now = Instant::now();
        self.ak820_rgb_runtime.playback = Some(Playback {
            scene: Scene::default(),
            input: Input::Static(frame),
            started: now,
            last_tick: now,
            last_wall_tick: SystemTime::now(),
            generation: self.connection_generation,
            demo_profile: None,
            demo: false,
            owned: None,
            once: Some(SingleFrame::Base),
            confirmed: None,
        });
        self.ak820_rgb_runtime
            .scheduler
            .resume(self.ak820_rgb_runtime.clock.elapsed().as_millis() as u64);
        self.ak820_rgb_status("Применяем цвета…", "Applying colors…");
    }

    pub(super) fn ak820_rgb_music_running(&self) -> bool {
        matches!(
            self.ak820_rgb_runtime.playback.as_ref().map(|p| &p.input),
            Some(Input::Music { .. } | Input::MusicDemo(_))
        )
    }

    pub(super) fn ak820_rgb_music_visuals(&mut self, source: &AudioOptions) {
        if let Some(Input::Music { options, .. } | Input::MusicDemo(options)) = self
            .ak820_rgb_runtime
            .playback
            .as_mut()
            .map(|p| &mut p.input)
        {
            options.color = source.color;
            options.colors = source.colors;
            options.display = source.display;
        }
    }

    pub(super) fn ak820_openrgb_status(&self) -> Option<crate::ak820_openrgb_bridge::Status> {
        match &self.ak820_rgb_runtime.playback.as_ref()?.input {
            Input::OpenRgb { bridge, .. } => Some(bridge.status()),
            input => input.live_feeds()?.bridge().map(Bridge::status),
        }
    }

    pub(super) fn ak820_rgb_music_start(
        &mut self,
        scene: Scene,
        options: AudioOptions,
        test: bool,
    ) {
        if self.ak820_os_indicator_owns_hid() {
            self.defer_rgb(pending::Action::Music(scene, options, test));
            return;
        }
        if scene.validate().is_err()
            || options.validate().is_err()
            || !self.ak820_rgb_scene_can_start()
        {
            self.ak820_rgb_status(
                "Проверьте настройки светомузыки и подключение клавиатуры.",
                "Check music settings and the keyboard connection.",
            );
            return;
        }
        let test = test || self.ak820_demo;
        let input = if test {
            Input::MusicDemo(options)
        } else {
            match Capture::start(&options) {
                Ok(capture) => Input::Music { capture, options },
                Err(error) => {
                    self.ak820_rgb_status(
                        "Нет звука. Проверьте папку audio, устройство вывода и разрешения.",
                        "Cannot start audio. Check the audio folder, output device and permissions.",
                    );
                    self.status_msg.push_str(&format!(" {error}"));
                    return;
                }
            }
        };
        self.begin_rgb(scene, input);
        self.ak820_rgb_status(
            if test {
                "Тестовый сигнал включён. Захват звука выключен."
            } else {
                "Светомузыка использует системный звук без записи и передачи."
            },
            if test {
                "Test signal active. Audio capture is off."
            } else {
                "Music uses playback audio without saving or uploading it."
            },
        );
    }

    pub(super) fn ak820_rgb_openrgb_start(&mut self, scene: Scene, port: u16) {
        if self.ak820_os_indicator_owns_hid() {
            self.defer_rgb(pending::Action::OpenRgb(scene, port));
            return;
        }
        if self.ak820_demo
            || scene.validate().is_err()
            || port < 1024
            || !self.ak820_rgb_scene_can_start()
        {
            self.ak820_rgb_status(
                "Проверьте подключение и номер порта OpenRGB.",
                "Check the connection and OpenRGB port number.",
            );
            return;
        }
        let bridge = match Bridge::start(port) {
            Ok(bridge) => bridge,
            Err(error) => {
                self.ak820_rgb_status(
                    "Порт OpenRGB недоступен. Выберите другой свободный порт.",
                    "OpenRGB port unavailable. Choose a free port.",
                );
                self.status_msg.push_str(&format!(" {error}"));
                return;
            }
        };
        self.begin_rgb(scene, Input::OpenRgb { bridge, last: None });
        self.ak820_rgb_status(
            "Ожидание локального источника OpenRGB.",
            "Waiting for a local OpenRGB source.",
        );
    }

    pub(super) fn ak820_rgb_apps_start(
        &mut self,
        desktop: Scene,
        rules: crate::ak820_rgb_apps::Playback,
        preview: Option<usize>,
    ) {
        if self.ak820_os_indicator_owns_hid() {
            self.defer_rgb(pending::Action::Applications(desktop, rules, preview));
            return;
        }
        if self.ak820_rgb_scene_running() || !self.ak820_rgb_scene_can_start() {
            return;
        }
        self.begin_rgb(
            desktop,
            Input::Applications {
                rules,
                feeds: None,
                demo: self.ak820_demo,
                active: if self.ak820_demo { preview } else { None },
            },
        );
    }

    pub(super) fn ak820_rgb_layered_start(
        &mut self,
        scene: Scene,
        apps: Option<crate::ak820_rgb_apps::Playback>,
        grants: Grants,
    ) {
        if self.ak820_demo
            || self.headless
            || self.ak820_rgb_scene_running()
            || scene.validate().is_err()
        {
            return;
        }
        let needs = apps
            .as_ref()
            .map_or_else(|| scene.feeds(), |rules| rules.feeds(&scene));
        if !grants.permits(needs) || !needs.any() {
            self.ak820_rgb_status(
                "Выбор источников изменился. Проверьте сцену и включите её снова.",
                "Inputs changed. Check the scene and start again.",
            );
            return;
        }
        if self.ak820_os_indicator_owns_hid() {
            self.defer_rgb(pending::Action::Layered(scene, apps, grants));
            return;
        }
        if !self.ak820_rgb_scene_can_start() {
            return;
        }
        let Ok(feeds) = LiveFeeds::start(needs, &grants) else {
            self.ak820_rgb_status(
                "Не удалось включить источники. Проверьте системный звук и порт OpenRGB.",
                "Cannot start the inputs. Check system audio and the OpenRGB port.",
            );
            return;
        };
        let input = match apps {
            Some(rules) => Input::Applications {
                rules,
                feeds: Some(feeds),
                demo: false,
                active: None,
            },
            None => Input::Layered(feeds),
        };
        self.begin_rgb(scene, input);
    }
    pub(super) fn ak820_rgb_apps_running(&self) -> bool {
        matches!(
            self.ak820_rgb_runtime.playback.as_ref().map(|p| &p.input),
            Some(Input::Applications { .. })
        )
    }
    pub(super) fn ak820_rgb_demo_focus(&mut self, index: Option<usize>) {
        if let Some(Playback {
            input: Input::Applications {
                active, demo: true, ..
            },
            ..
        }) = self.ak820_rgb_runtime.playback.as_mut()
        {
            *active = index;
        }
    }
    fn rgb_frame_info(&self) -> Option<FrameInfo> {
        let p = self.ak820_rgb_runtime.playback.as_ref()?;
        if p.generation != self.connection_generation {
            return None;
        }
        p.confirmed.or_else(|| {
            self.ak820_rgb_runtime
                .preview
                .as_ref()
                .map(|(_, info)| *info)
        })
    }

    pub(super) fn ak820_rgb_visible_rule(&self) -> Option<usize> {
        self.rgb_frame_info()?.active
    }

    pub(super) fn ak820_rgb_input_label(&self, ru: bool) -> Option<String> {
        if self.ak820_rgb_runtime.restore.is_some() || self.ak820_rgb_runtime.restore_task.is_some()
        {
            return Some(
                if ru {
                    "Возврат прежней подсветки…"
                } else {
                    "Restoring previous lighting…"
                }
                .into(),
            );
        }
        let visible = self.rgb_frame_info();
        self.ak820_rgb_runtime
            .playback
            .as_ref()
            .filter(|p| p.generation == self.connection_generation)
            .map(|p| {
                let mut label: String = match &p.input {
                    Input::Applications { rules, .. } => {
                        match visible.and_then(|info| info.active) {
                            Some(i) => {
                                let name = rules.active_name(i).unwrap_or_default();
                                let caption = rules.active_caption(i, ru).unwrap_or_default();
                                format!("{name} · {caption}")
                            }
                            None if visible.is_none() => if ru {
                                "Выбор программы…"
                            } else {
                                "Selecting app…"
                            }
                            .into(),
                            None => if ru {
                                "Рабочий стол"
                            } else {
                                "Desktop scene"
                            }
                            .into(),
                        }
                    }
                    Input::Scene | Input::Layered(_) => if ru { "Сцена" } else { "Scene" }.into(),
                    Input::Static(_) => if ru {
                        "Основа RGB"
                    } else {
                        "Base RGB colors"
                    }
                    .into(),
                    Input::Music { .. } => if ru {
                        "Захват системного звука включён"
                    } else {
                        "System audio capture is active"
                    }
                    .into(),
                    Input::MusicDemo(_) => if ru {
                        "Тестовый спектр — без захвата звука"
                    } else {
                        "Test spectrum — no audio capture"
                    }
                    .into(),
                    Input::OpenRgb { bridge, .. } => {
                        format!("OpenRGB · 127.0.0.1:{}", bridge.port())
                    }
                };
                if let Some(info) = visible {
                    let cap = (u16::from(info.cap) * 100
                        + u16::from(crate::ak820_rgb::RGB_MAX_BRIGHTNESS) / 2)
                        / u16::from(crate::ak820_rgb::RGB_MAX_BRIGHTNESS);
                    let state = match (p.demo || p.confirmed.is_none(), ru) {
                        (true, true) => "Предпросмотр",
                        (true, false) => "Preview",
                        (false, _) => "Direct",
                    };
                    label = format!("{state} · {cap}% · {label}");
                }
                // Keep active inputs before the possibly long, user-supplied rule name.
                if let Some(feeds) = p.input.live_feeds() {
                    let audio = if feeds.needs().audio {
                        if ru { "Захват звука · " } else { "Capturing audio · " }
                    } else { "" };
                    label = if let Some(bridge) = feeds.bridge() {
                        format!("{audio}OpenRGB 127.0.0.1:{} · {label}", bridge.port())
                    } else {
                        format!("{audio}{label}")
                    };
                }
                label
            })
    }

    pub(super) fn ak820_rgb_can_restore(&self) -> bool {
        !self.ak820_demo
            && self.ak820_rgb_runtime.playback.as_ref().is_some_and(|p| {
                p.generation == self.connection_generation
                    && (p
                        .owned
                        .as_ref()
                        .is_some_and(Ak820RgbStream::can_restore_builtin)
                        || (p.owned.is_none() && self.ak820_rgb_runtime.task.is_some()))
            })
    }

    /// This explicit action waits for an intact frame. Ordinary Stop, errors,
    /// settings actions and disconnects continue to cancel without any restore.
    pub(super) fn ak820_rgb_stop_and_restore(&mut self) {
        if !self.ak820_rgb_can_restore() {
            return;
        }
        let playback = self.ak820_rgb_runtime.playback.take().unwrap();
        self.ak820_rgb_runtime.scheduler.pause();
        self.ak820_rgb_runtime.worker = None;
        self.ak820_rgb_runtime.off = None;
        self.ak820_rgb_runtime.restore = Some(RestoreRequest {
            generation: playback.generation,
            owned: playback.owned,
            requested: Instant::now(),
            wall_requested: SystemTime::now(),
        });
        // Dropping playback closes capture/the bridge. An in-flight HID frame
        // finishes once, and its fresh ownership observation is used below.
    }

    pub(crate) fn ak820_rgb_scene_update(&mut self, scene: Scene) {
        if scene.validate().is_err() {
            self.ak820_rgb_scene_stop();
            self.ak820_rgb_status(
                "Сцена остановлена. Проверьте её настройки.",
                "Scene stopped. Check its settings.",
            );
        } else if let Some(p) = self.ak820_rgb_runtime.playback.as_mut() {
            if p.input.accepts_scene(&scene) {
                p.scene = scene;
            } else {
                // Both newly required and newly unused sources end the grant.
                self.ak820_rgb_scene_stop();
                self.ak820_rgb_status(
                    "Набор источников изменился. Воспроизведение остановлено. Включите сцену снова.",
                    "The inputs changed. Playback stopped. Start the scene again.",
                );
            }
        }
    }

    pub(crate) fn ak820_rgb_scene_stop(&mut self) {
        self.ak820_rgb_runtime.pending = None;
        self.ak820_rgb_runtime.playback = None;
        self.ak820_rgb_runtime.worker = None;
        self.ak820_rgb_runtime.off = None;
        self.ak820_rgb_runtime.restore = None;
        self.ak820_rgb_runtime.scheduler.pause();
        if let Some(task) = &self.ak820_rgb_runtime.task {
            task.cancel.store(true, Ordering::Release);
        }
        if let Some(task) = &self.ak820_rgb_runtime.restore_task {
            task.cancel.store(true, Ordering::Release);
        }
        if let Some(task) = &self.ak820_rgb_runtime.palette_task {
            task.cancel.store(true, Ordering::Release);
        }
    }

    pub(crate) fn ak820_rgb_scene_off(&mut self) {
        if self.ak820_os_indicator_owns_hid() && !self.ak820_rgb_scene_running() {
            self.defer_rgb(pending::Action::Off);
            return;
        }
        let owned = self
            .ak820_rgb_runtime
            .playback
            .as_ref()
            .and_then(|p| p.owned.clone());
        let allowed = self.ak820_rgb_scene_can_start()
            || self
                .ak820_rgb_runtime
                .playback
                .as_ref()
                .is_some_and(|p| p.generation == self.connection_generation && !p.demo);
        self.ak820_rgb_scene_stop();
        if self.ak820_demo {
            self.ak820_rgb_runtime.preview =
                Some(([[0; 3]; crate::ak820_rgb::LED_COUNT], FrameInfo::default()));
        } else if allowed {
            self.ak820_rgb_runtime.off = Some(OffRequest {
                generation: self.connection_generation,
                owned,
                requested: Instant::now(),
                wall_requested: SystemTime::now(),
            });
        } else {
            self.ak820_rgb_status(
                "Не удалось выключить подсветку. Проверьте соединение.",
                "Could not switch off the lights. Check the keyboard connection.",
            );
        }
    }

    pub(super) fn ak820_rgb_input_cap(&self, minute: u16) -> Option<u8> {
        let p = self.ak820_rgb_runtime.playback.as_ref()?;
        if p.generation != self.connection_generation {
            return None;
        }
        Some(
            self.rgb_frame_info()
                .map_or_else(|| p.input.brightness_at(&p.scene, minute), |info| info.cap),
        )
    }

    pub(crate) fn ak820_rgb_scene_preview(&self) -> Option<Frame> {
        // Keep the frame confirmed by the last RAM readback on screen until
        // the next worker finishes. Pending frames have no layer sample yet.
        if let Some(p) = &self.ak820_rgb_runtime.playback {
            if p.generation != self.connection_generation {
                return None;
            }
            if let Some((frame, _)) = p.owned.as_ref().and_then(Ak820RgbStream::displayed) {
                return Some(*frame);
            }
        }
        self.ak820_rgb_runtime.preview.map(|(frame, _)| frame)
    }

    /// Poll before settings work so its handle is returned before another
    /// operation is selected. A stale result never replaces a newer handle.
    pub(super) fn poll_ak820_rgb_task(&mut self) {
        self.poll_ak820_rgb_palette();
        self.poll_ak820_rgb_restore();
        let received = match self.ak820_rgb_runtime.task.as_ref() {
            Some(t) => t.receiver.try_recv(),
            None => return,
        };
        let result = match received {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                let task = self.ak820_rgb_runtime.task.take().unwrap();
                self.ak820_rgb_scene_stop();
                if task.generation == self.connection_generation {
                    self.ak820_rgb_status(
                        "Связь с клавиатурой потеряна. Подключитесь снова.",
                        "Keyboard connection lost. Reconnect to continue.",
                    );
                }
                self.resume_pending_device_connect();
                return;
            }
        };
        let info = self.ak820_rgb_runtime.task.take().unwrap().info;
        if result.generation != self.connection_generation {
            self.ak820_rgb_scene_stop();
            self.resume_pending_device_connect();
            return;
        }
        self.hid_device = Some(result.hid);
        self.ak820_rgb_runtime.last_frame_ms = Some(result.elapsed_ms);
        self.ak820_rgb_runtime
            .scheduler
            .completed(self.ak820_rgb_runtime.clock.elapsed().as_millis() as u64);
        match result.outcome {
            Ok(Ak820RgbStreamResult::Applied(owned)) => {
                self.rgb_settings.effect = 1;
                self.rgb_settings.last_enabled_effect = 1;
                if let Some(off) = self.ak820_rgb_runtime.off.as_mut() {
                    off.owned = Some(owned.clone());
                }
                if let Some(restore) = self.ak820_rgb_runtime.restore.as_mut() {
                    restore.owned = Some(owned.clone());
                }
                if let Some(p) = self.ak820_rgb_runtime.playback.as_mut() {
                    p.confirmed = owned.displayed().map(|_| info);
                    p.owned = Some(owned);
                    if let Some(once) = p.once {
                        self.ak820_rgb_scene_stop();
                        match once {
                            SingleFrame::Off => self.ak820_rgb_status(
                                "Подсветка выключена до отключения клавиатуры.",
                                "Lighting is off until the keyboard is disconnected.",
                            ),
                            SingleFrame::Base => self.ak820_rgb_status(
                                "Основа сцены применена до отключения клавиатуры.",
                                "Base RGB colors applied until the keyboard is disconnected.",
                            ),
                        }
                    }
                }
            }
            Ok(Ak820RgbStreamResult::Cancelled) => {
                self.ak820_rgb_runtime.restore = None;
                // The transport retires its ownership observation on any
                // cancelled frame, including a later partial frame. Drop the
                // input too; never resume it with a stale ownership token.
                self.ak820_rgb_runtime.playback = None;
                self.ak820_rgb_runtime.worker = None;
                self.ak820_rgb_runtime.scheduler.pause();
                if let Some(off) = self.ak820_rgb_runtime.off.as_mut() {
                    // Explicit Off can start a new checked black frame.
                    off.owned = None;
                } else {
                    self.ak820_rgb_status(
                        "Сцена остановлена для другой операции.",
                        "Playback stopped for another operation.",
                    );
                }
            }
            Ok(Ak820RgbStreamResult::OwnershipLost) => {
                self.ak820_rgb_scene_stop();
                self.ak820_rgb_status(
                    "Режим на клавиатуре изменился. Заново прочитайте настройки.",
                    "The keyboard mode changed. Read settings again.",
                );
            }
            Err(error) => {
                log::warn!("AK820 RGB stream stopped: {error}");
                self.ak820_rgb_scene_stop();
                self.ak820_rgb_status(
                    "Не удалось проверить цвета. Снова прочитайте настройки клавиатуры.",
                    "Could not verify the colors. Read keyboard settings again.",
                );
            }
        }
        self.resume_pending_device_connect();
    }

    fn poll_ak820_rgb_restore(&mut self) {
        let Some(task) = self.ak820_rgb_runtime.restore_task.as_ref() else {
            return;
        };
        let result = match task.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                let task = self.ak820_rgb_runtime.restore_task.take().unwrap();
                if task.generation == self.connection_generation {
                    self.ak820_rgb_status(
                        "Возврат эффекта прерван. Подключитесь заново.",
                        "Effect restoration interrupted. Connect again.",
                    );
                }
                self.resume_pending_device_connect();
                return;
            }
        };
        self.ak820_rgb_runtime.restore_task = None;
        if result.generation != self.connection_generation {
            self.resume_pending_device_connect();
            return;
        }
        self.hid_device = Some(result.hid);
        match result.outcome {
            Ok(Ak820RgbRestoreResult::Restored(mode)) => {
                self.rgb_settings.effect = u16::from(mode[0]);
                if mode[0] != 0 {
                    self.rgb_settings.last_enabled_effect = u16::from(mode[0]);
                }
                self.rgb_settings.speed = mode[2];
                self.rgb_settings.hue = mode[3];
                self.rgb_settings.saturation = mode[4];
                self.rgb_settings.brightness = mode[5];
                self.ak820_rgb_runtime.preview = None;
                self.ak820_rgb_status("Прежний эффект восстановлен.", "Previous effect restored.");
            }
            Ok(_) => self.ak820_rgb_status(
                "Сцена остановлена. Прежний эффект недоступен.",
                "Scene stopped. The previous effect is unavailable.",
            ),
            Err(error) => {
                log::warn!("AK820 RGB explicit restore failed: {error}");
                self.ak820_rgb_status(
                    "Не удалось вернуть эффект. Снова прочитайте настройки.",
                    "Could not restore the effect. Read settings again.",
                );
            }
        }
        self.resume_pending_device_connect();
    }

    fn dispatch_ak820_rgb_restore(&mut self, ctx: &egui::Context, now: Instant, wall: SystemTime) {
        if self.ak820_rgb_scene_owns_hid() {
            return;
        }
        let Some(request) = self.ak820_rgb_runtime.restore.take() else {
            return;
        };
        let backup_open = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::unique(super::ak820_backup_inspection::OPEN_ID))
                .unwrap_or(false)
        });
        if request.generation != self.connection_generation
            || now.saturating_duration_since(request.requested).as_millis()
                > u128::from(SUSPEND_GAP_MS)
            || wall
                .duration_since(request.wall_requested)
                .map_or(true, |d| d.as_millis() > u128::from(SUSPEND_GAP_MS))
            || !self.ak820_rgb_scene_can_start()
            || backup_open
            || self.modal_or_popup_open(ctx)
        {
            self.ak820_rgb_status(
                "Режим изменился. Возврат эффекта отменён.",
                "Mode changed. Effect restoration cancelled.",
            );
            return;
        }
        let Some(owned) = request.owned.filter(Ak820RgbStream::can_restore_builtin) else {
            return;
        };
        let Some(hid) = self.hid_device.take() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        let repaint = ctx.clone();
        let generation = request.generation;
        std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            let _hid_lock = hid.as_vial().map(|h| h.macos_hid_operation_lock());
            let outcome = hid
                .require_vial()
                .and_then(|h| h.ak820_restore_rgb_stream(&owned, &flag))
                .map_err(|e| format!("{e:#}"));
            let _ = sender.send(RestoreResult {
                hid,
                generation,
                outcome,
            });
            repaint.request_repaint();
        });
        self.ak820_rgb_runtime.restore_task = Some(RestoreTask {
            receiver,
            cancel,
            generation,
        });
    }

    /// Called after all normal native tasks. UI demo calls this too, with no
    /// HID handle or background work. Nothing starts without an explicit click.
    pub(super) fn tick_ak820_rgb_scene(&mut self, ctx: &egui::Context) {
        // An accepted click timestamps the new source. Sample the tick
        // clocks afterwards so its first frame cannot look like a clock rollback.
        if !self.headless && !self.exit_after_hid_write && !self.ak820_os_indicator_owns_hid() {
            self.resume_rgb_after_indicator(ctx);
        }
        self.tick_ak820_rgb_scene_at(ctx, Instant::now(), SystemTime::now(), {
            let now = chrono::Local::now();
            (now.hour() * 60 + now.minute()) as u16
        });
    }

    fn tick_ak820_rgb_scene_at(
        &mut self,
        ctx: &egui::Context,
        now: Instant,
        wall_now: SystemTime,
        minute: u16,
    ) {
        if self.headless || self.exit_after_hid_write {
            self.ak820_rgb_scene_stop();
            return;
        }
        // The layout indicator briefly owns this exact connection. Leave
        // stop/off/restore and the source intact until its reply is checked.
        // On return the usual generation, sleep gap and failure gates apply.
        if self.ak820_os_indicator_owns_hid() {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        if let Some(task) = &self.ak820_rgb_runtime.palette_task {
            if task.generation != self.connection_generation || self.ak820_demo {
                task.cancel.store(true, Ordering::Release);
            }
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        self.dispatch_ak820_rgb_restore(ctx, now, wall_now);
        if self.ak820_rgb_runtime.restore.is_some() || self.ak820_rgb_runtime.restore_task.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        if self.ak820_rgb_runtime.off.is_some() && !self.ak820_rgb_scene_owns_hid() {
            let off = self.ak820_rgb_runtime.off.take().unwrap();
            if off.generation == self.connection_generation
                && now.saturating_duration_since(off.requested).as_millis()
                    <= u128::from(SUSPEND_GAP_MS)
                && wall_now
                    .duration_since(off.wall_requested)
                    .is_ok_and(|gap| gap.as_millis() <= u128::from(SUSPEND_GAP_MS))
                && self.ak820_rgb_scene_can_start()
            {
                self.ak820_rgb_runtime.playback = Some(Playback {
                    scene: Scene::default(),
                    input: Input::Scene,
                    started: now,
                    last_tick: now,
                    last_wall_tick: wall_now,
                    generation: off.generation,
                    demo_profile: None,
                    demo: false,
                    owned: off.owned,
                    once: Some(SingleFrame::Off),
                    confirmed: None,
                });
            } else {
                self.ak820_rgb_status(
                    "Клавиатура занята или отключена. Выключение отменено.",
                    "Keyboard busy or disconnected. Lighting change cancelled.",
                );
            }
        }
        let Some(p) = self.ak820_rgb_runtime.playback.as_ref() else {
            return;
        };
        if p.generation != self.connection_generation
            || p.demo != self.ak820_demo
            || p.demo_profile != self.ak820_demo_profile
            || now.saturating_duration_since(p.last_tick).as_millis() > u128::from(SUSPEND_GAP_MS)
            || wall_now
                .duration_since(p.last_wall_tick)
                .map_or(true, |gap| gap.as_millis() > u128::from(SUSPEND_GAP_MS))
            || (!p.demo && !matches!(self.connect_state, ConnectState::Idle))
        {
            self.ak820_rgb_scene_stop();
            self.ak820_rgb_status(
                "Воспроизведение остановлено после паузы или смены устройства.",
                "Playback stopped after a pause or connection change.",
            );
            return;
        }
        self.ak820_rgb_runtime.playback.as_mut().unwrap().last_tick = now;
        self.ak820_rgb_runtime
            .playback
            .as_mut()
            .unwrap()
            .last_wall_tick = wall_now;
        ctx.request_repaint_after(Duration::from_millis(FRAME_INTERVAL_MS));
        #[cfg(feature = "mcp")]
        if self.mcp_pending.is_some() {
            self.ak820_rgb_runtime.scheduler.pause();
            return;
        }
        let backup_open = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::unique(super::ak820_backup_inspection::OPEN_ID))
                .unwrap_or(false)
        });
        if !self.ak820_demo
            && (self.ak820_rgb_other_work_pending() || backup_open || self.modal_or_popup_open(ctx))
        {
            self.ak820_rgb_runtime.scheduler.pause();
            // Merely opening a menu must not tear down music or leave half
            // an RGB transaction. Complete the active frame before yielding.
            if self.ak820_rgb_other_work_pending() || backup_open {
                if let Some(task) = &self.ak820_rgb_runtime.task {
                    task.cancel.store(true, Ordering::Release);
                }
            }
            return;
        }
        if !self.ak820_demo
            && !self.ak820_rgb_scene_owns_hid()
            && !self
                .hid_device
                .as_ref()
                .is_some_and(|h| h.ak820_editing_ready())
        {
            self.ak820_rgb_scene_stop();
            self.ak820_rgb_status(
                "Подсветка остановлена. Проверьте подключение и снова прочитайте настройки.",
                "Lighting stopped. Check the connection and read settings again.",
            );
            return;
        }
        let use_hints = self.ak820_rgb_continuous()
            && self.ak820_rgb_hint_enabled()
            && self
                .hid_device
                .as_ref()
                .and_then(|device| device.ak820_image())
                .is_some_and(|image| image.layer_status());
        // A final sample also clears the last overlay when the user turns hints off.
        let sample_layers = use_hints || self.ak820_rgb_sampled_layers().is_some();
        let p = self.ak820_rgb_runtime.playback.as_mut().unwrap();
        let frame = match p.input.playback_frame(
            &p.scene,
            now.saturating_duration_since(p.started)
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
            minute,
            sample_layers,
        ) {
            Ok(frame) => frame,
            Err(error) => {
                let audio = matches!(p.input, Input::Music { .. });
                self.ak820_rgb_scene_stop();
                if audio {
                    self.ak820_rgb_status(
                        "Звук недоступен. Проверьте устройство вывода и разрешения.",
                        "Audio unavailable. Check your output device and permissions.",
                    );
                } else {
                    self.ak820_rgb_status(
                        "Источник подсветки отключён. Проверьте его настройки.",
                        "Lighting source stopped. Check the source settings.",
                    );
                }
                self.status_msg.push_str(&format!(" {error}"));
                return;
            }
        };
        let rendered = frame.map(|rgb| {
            let active = match &p.input {
                Input::Applications { active, .. } => *active,
                _ => None,
            };
            (
                rgb,
                FrameInfo {
                    active,
                    cap: p.input.brightness_at(&p.scene, minute),
                },
            )
        });
        if rendered.is_some() {
            self.ak820_rgb_runtime.preview = rendered;
        }
        if self.ak820_demo {
            return;
        }
        let ms = now
            .saturating_duration_since(self.ak820_rgb_runtime.clock)
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        self.ak820_rgb_runtime.scheduler.resume(ms);
        if rendered.is_some_and(|(frame, info)| {
            self.ak820_rgb_runtime
                .scheduler
                .submit(frame, info)
                .is_err()
        }) {
            self.ak820_rgb_scene_stop();
            return;
        }
        if self.ak820_rgb_scene_owns_hid() {
            return;
        }
        let Some((frame, info)) = self.ak820_rgb_runtime.scheduler.take_due(ms) else {
            return;
        };
        let playback = self.ak820_rgb_runtime.playback.as_ref().unwrap();
        let owned = playback.owned.clone();
        let continuous = playback.once.is_none();
        let hints = if use_hints {
            let cap = info.cap;
            let hints = self
                .ak820_rgb_hint_layout()
                .and_then(|layout| LayerHints::from_layout(layout, cap));
            if hints.is_none() && self.ak820_rgb_sampled_layers().is_some() {
                self.ak820_rgb_scene_stop();
                self.ak820_rgb_status(
                    "Подсветка остановлена. Прочитайте раскладку заново.",
                    "Lighting stopped. Read the keymap again.",
                );
                return;
            }
            hints
        } else {
            None
        };
        if self.ak820_rgb_runtime.worker.is_none() {
            match FrameWorker::start() {
                Ok(worker) => self.ak820_rgb_runtime.worker = Some(worker),
                Err(error) => {
                    log::warn!("Could not start AK820 RGB worker: {error}");
                    self.ak820_rgb_scene_stop();
                    self.ak820_rgb_status(
                        "Не удалось запустить подсветку. Попробуйте снова.",
                        "Could not start lighting. Try again.",
                    );
                    return;
                }
            }
        }
        let Some(hid) = self.hid_device.take() else {
            self.ak820_rgb_scene_stop();
            return;
        };
        let generation = self.connection_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let job = FrameJob {
            hid,
            generation,
            frame,
            owned,
            continuous,
            hints,
            cancel: cancel.clone(),
            sender,
            repaint: ctx.clone(),
        };
        if let Err(error) = self
            .ak820_rgb_runtime
            .worker
            .as_ref()
            .unwrap()
            .sender
            .try_send(job)
        {
            let job = match error {
                mpsc::TrySendError::Full(job) | mpsc::TrySendError::Disconnected(job) => job,
            };
            self.hid_device = Some(job.hid);
            self.ak820_rgb_scene_stop();
            self.ak820_rgb_status(
                "Не удалось запустить подсветку. Попробуйте снова.",
                "Could not start lighting. Try again.",
            );
            return;
        }
        self.ak820_rgb_runtime.task = Some(FrameTask {
            info,
            receiver,
            cancel,
            generation,
        });
    }
}

#[cfg(test)]
pub(super) fn script_lighting(log: &crate::hid::TestHidRecorder, fail: bool, fail_indicator: bool) {
    let mut fake = crate::ak820_rgb::direct::tests::Fake::default();
    if fail {
        fake.fail_chunk = Some(0);
    }
    let mut mode = [2, 0, 50, 90, 255, 160];
    log.respond_by(move |p| {
        if p[..2] == [0xfd, 2] {
            if fail_indicator {
                return Some(Err("simulated FD02 failure".into()));
            }
            let mut r = [0; 32];
            r[..10].copy_from_slice(&[0xfd, 2, 1, 0, p[4], 0xa8, 0xb8, 0x0b, 0, 0x10]);
            Some(Ok(r))
        } else if p[..2] == [0xfd, 1] {
            let mut r = [0; 32];
            r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
            Some(Ok(r))
        } else if p[..2] == [8, 0x41] {
            let mut r = *p;
            r[2..8].copy_from_slice(&mode);
            Some(Ok(r))
        } else if p[..2] == [7, 0x41] {
            mode.copy_from_slice(&p[2..8]);
            Some(Ok(*p))
        } else {
            Some(fake.send(p).map_err(|e| e.to_string()))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ak820_profile::ProfileId;

    fn direct_app() -> (EntropyApp, crate::hid::TestHidRecorder) {
        live_app(false)
    }
    fn live_app(fail: bool) -> (EntropyApp, crate::hid::TestHidRecorder) {
        let mut app = EntropyApp::new_inert_for_test();
        let (hid, log) =
            HidDevice::test_loaded_ak820_image(crate::ak820::ImageContract::CurrentMain);
        script_lighting(&log, fail, false);
        app.hid_device = Some(hid.into());
        app.connect_state = ConnectState::Idle;
        (app, log)
    }

    #[test]
    fn notices_are_localized_private_and_bound_to_the_current_session() {
        let (mut app, log) = direct_app();
        app.ak820_rgb_openrgb_start(Scene::default(), 0);
        assert!(app.ak820_rgb_notice(true).unwrap().contains("порт"));
        assert!(app.ak820_rgb_notice(false).unwrap().contains("port"));
        app.status_msg.push_str(" simulated raw diagnostic");
        assert!(!app.ak820_rgb_notice(false).unwrap().contains("diagnostic"));
        assert!(!app.ak820_rgb_scene_running());
        assert!(log.requests().is_empty());
        app.ak820_rgb_runtime.notice.as_mut().unwrap().shown -= Duration::from_secs(13);
        assert!(app.ak820_rgb_notice(true).is_none());
        app.rgb_uncertain = Some(app.connection_generation);
        assert!(app
            .ak820_rgb_notice(true)
            .unwrap()
            .contains("не подтверждено"));
        assert!(!app.ak820_rgb_controls_ready());
        app.connection_generation += 1;
        assert!(app.ak820_rgb_notice(false).is_none());
    }

    #[test]
    fn base_palette_uses_one_worker_then_stops_without_nvm_or_repeated_frames() {
        {
            let (mut app, log) = direct_app();
            let ctx = egui::Context::default();
            app.ak820_rgb_apply_base([[40, 90, 120]; 82]);
            assert!(app.ak820_rgb_scene_running());
            assert!(
                log.requests().is_empty(),
                "GUI dispatch must perform no HID I/O"
            );
            app.tick_ak820_rgb_scene(&ctx);
            assert!(app.ak820_rgb_scene_owns_hid());
            assert!(app.hid_device.is_none());
            finish_frame(&mut app);
            assert!(!app.ak820_rgb_scene_running());
            assert!(app.hid_device.as_ref().unwrap().ak820_editing_ready());
            let sent = log.requests();
            assert!(sent.iter().all(|p| p[0] != 9));
            assert_eq!(sent.iter().filter(|p| p[..2] == [7, 0x41]).count(), 1);
            assert_eq!(sent.iter().filter(|p| p[..2] == [7, 0x45]).count(), 1);
            assert!(!sent.iter().any(|p| p[..2] == [7, 0x42]));
            app.tick_ak820_rgb_scene(&ctx);
            assert_eq!(log.requests().len(), sent.len());
            assert_eq!(app.rgb_settings.effect, 1);
            assert!(
                app.status_msg.contains("основа")
                    || app.status_msg.contains("Основа")
                    || app.status_msg.contains("Base RGB colors")
            );
        }
    }

    #[test]
    fn base_palette_yields_to_settings_and_can_be_cancelled_before_dispatch() {
        let (mut app, log) = direct_app();
        app.ak820_rgb_apply_base([[100; 3]; 82]);
        app.combo_dirty = true;
        app.tick_ak820_rgb_scene(&egui::Context::default());
        assert!(log.requests().is_empty());
        assert!(!app.ak820_rgb_scene_owns_hid());
        assert!(app.hid_device.is_some());
        app.ak820_rgb_scene_stop();
        app.combo_dirty = false;
        app.tick_ak820_rgb_scene(&egui::Context::default());
        assert!(!app.ak820_rgb_scene_running());
        assert!(log.requests().is_empty());
    }

    #[test]
    fn direct_palette_worker_transfers_single_owner_and_restores_without_mode_or_nvm_writes() {
        let (mut app, log) = direct_app();
        let ctx = egui::Context::default();
        app.ak820_rgb_palette_request(&ctx, None);
        assert!(app.ak820_rgb_scene_owns_hid());
        assert!(app.hid_device.is_none());
        assert!(!app.ak820_rgb_scene_can_start());
        finish_frame(&mut app);
        let mut snapshot = app.ak820_rgb_direct_capture().unwrap().clone();
        snapshot.hsv = [[14, 150, 90]; 82];
        app.ak820_rgb_palette_request(&ctx, Some(snapshot.clone()));
        finish_frame(&mut app);
        assert_eq!(app.ak820_rgb_direct_capture().unwrap().hsv, snapshot.hsv);
        assert!(log
            .requests()
            .iter()
            .all(|p| p[0] != 9 && p[..2] != [7, 0x41]));
        assert!(app.hid_device.as_ref().unwrap().ak820_editing_ready());
    }

    #[test]
    fn late_direct_palette_completion_is_discarded_after_connection_change() {
        let (mut app, log) = direct_app();
        let (sender, receiver) = mpsc::channel();
        let hid = app.hid_device.take().unwrap();
        let generation = app.connection_generation;
        let image = hid.ak820_image().unwrap();
        app.ak820_rgb_runtime.palette_task = Some(PaletteTask {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
            generation,
        });
        app.connection_generation += 1;
        app.tick_ak820_rgb_scene(&egui::Context::default());
        assert!(app
            .ak820_rgb_runtime
            .palette_task
            .as_ref()
            .unwrap()
            .cancel
            .load(Ordering::Acquire));
        sender
            .send(PaletteResult {
                hid,
                generation,
                image,
                restored: true,
                outcome: Ok(crate::ak820_rgb::direct::Snapshot {
                    generation: 7,
                    flags: 3,
                    hsv: [[0; 3]; 82],
                }),
            })
            .ok()
            .unwrap();
        app.poll_ak820_rgb_task();
        assert!(!app.ak820_rgb_scene_owns_hid());
        assert!(app.hid_device.is_none());
        assert!(app.ak820_rgb_direct_capture().is_none());
        assert!(log.requests().is_empty());
    }

    #[test]
    fn cancelled_direct_palette_completion_does_not_replace_captured_snapshot() {
        let (mut app, _) = direct_app();
        let (sender, receiver) = mpsc::channel();
        let hid = app.hid_device.take().unwrap();
        let generation = app.connection_generation;
        let image = hid.ak820_image().unwrap();
        app.ak820_rgb_runtime.palette_task = Some(PaletteTask {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
            generation,
        });
        app.ak820_rgb_scene_stop();
        sender
            .send(PaletteResult {
                hid,
                generation,
                image,
                restored: false,
                outcome: Ok(crate::ak820_rgb::direct::Snapshot {
                    generation: 7,
                    flags: 3,
                    hsv: [[0; 3]; 82],
                }),
            })
            .ok()
            .unwrap();
        app.poll_ak820_rgb_task();
        assert!(app.ak820_rgb_direct_capture().is_none());
        assert!(app.hid_device.is_some());
        assert!(!app.ak820_rgb_scene_owns_hid());
    }

    fn finish_frame(app: &mut EntropyApp) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.ak820_rgb_scene_owns_hid() && Instant::now() < deadline {
            app.poll_ak820_rgb_task();
            std::thread::yield_now();
        }
        assert!(
            !app.ak820_rgb_scene_owns_hid(),
            "scripted RGB worker did not complete"
        );
    }

    #[test]
    fn rgb_runtime_layer_hints_are_session_scoped_and_need_a_confirmed_map() {
        let (mut app, log) = live_app(false);
        assert!(app.ak820_rgb_hint_enabled());
        assert!(!app.ak820_rgb_hints_ready());
        let json =
            serde_json::from_slice(include_bytes!("../../assets/ak820/layout.json")).unwrap();
        let mut layout = crate::keyboard::KeyboardLayout::from_vial_json(&json).unwrap();
        layout.layers = vec![vec![crate::keyboard::KeyBinding::Vial(1); layout.keys.len()]; 6];
        app.layout = Some(layout);
        app.deferred_device_load = DeferredDeviceLoadState::complete(5);
        assert!(!app.ak820_rgb_hints_ready());
        app.deferred_device_load = DeferredDeviceLoadState::complete(6);
        assert!(app.ak820_rgb_hints_ready());
        app.deferred_device_load.mark_import_layer_unconfirmed(5);
        assert!(!app.ak820_rgb_hints_ready());
        app.deferred_device_load
            .set_layer_status(5, DeferredLoadStatus::Loaded);
        assert!(app.ak820_rgb_hints_ready());
        app.ak820_rgb_set_hints(false);
        assert!(!app.ak820_rgb_hint_enabled());
        app.connection_generation += 1;
        assert!(app.ak820_rgb_hint_enabled());
        assert_eq!(app.ak820_rgb_sampled_layers(), None);
        app.ak820_demo = true;
        assert!(!app.ak820_rgb_hints_ready());
        assert!(log.requests().is_empty());
    }

    #[test]
    fn rgb_runtime_profile_gate_and_headless_are_enforced_before_start() {
        let mut app = EntropyApp::new_inert_for_test();
        use crate::ak820::ImageContract;
        for (image, direct) in [
            (ImageContract::CurrentMain, true),
            (ImageContract::Beta5(ProfileId::Main), false),
            (ImageContract::Beta3(ProfileId::Main), false),
            (ImageContract::Beta2(ProfileId::Game), false),
            (ImageContract::Alpha3, false),
        ] {
            let (hid, log) = HidDevice::test_loaded_ak820_image(image);
            app.hid_device = Some(hid.into());
            assert_eq!(app.ak820_rgb_scene_can_start(), direct, "{image:?}");
            app.headless = true;
            assert!(!app.ak820_rgb_scene_can_start());
            app.ak820_rgb_scene_start(Scene::default());
            assert!(!app.ak820_rgb_scene_running());
            app.headless = false;
            assert!(log.requests().is_empty());
        }
    }

    #[test]
    fn rgb_runtime_demo_animates_without_hid_and_stops_on_profile_change() {
        let mut app = EntropyApp::new_inert_for_test();
        app.ak820_demo = true;
        app.ak820_demo_profile = Some(ProfileId::Main);
        let scene = Scene {
            layers: vec![crate::ak820_rgb_compositor::Layer {
                effect: crate::ak820_rgb_compositor::Effect::Breathing,
                ..Default::default()
            }],
            ..Default::default()
        };
        app.ak820_rgb_scene_start(scene);
        let p = app.ak820_rgb_runtime.playback.as_ref().unwrap();
        let (start, wall) = (p.started, p.last_wall_tick);
        let ctx = egui::Context::default();
        app.tick_ak820_rgb_scene_at(&ctx, start, wall, 720);
        let first = app.ak820_rgb_scene_preview();
        app.tick_ak820_rgb_scene_at(
            &ctx,
            start + Duration::from_millis(500),
            wall + Duration::from_millis(500),
            720,
        );
        assert_ne!(first, app.ak820_rgb_scene_preview());
        assert!(app.hid_device.is_none());
        assert!(!app.ak820_rgb_scene_owns_hid());
        app.ak820_demo_profile = Some(ProfileId::Game);
        app.tick_ak820_rgb_scene(&ctx);
        assert!(!app.ak820_rgb_scene_running());
    }

    #[test]
    fn rgb_runtime_suspend_and_wall_clock_jump_require_explicit_restart() {
        for wall_delta in [Duration::from_secs(3), Duration::ZERO] {
            let (mut app, log) = live_app(false);
            app.ak820_rgb_scene_start(Scene::default());
            let p = app.ak820_rgb_runtime.playback.as_ref().unwrap();
            let (now, wall) = (p.started, p.last_wall_tick);
            let instant_delta = if wall_delta.is_zero() {
                Duration::from_secs(3)
            } else {
                Duration::ZERO
            };
            app.tick_ak820_rgb_scene_at(
                &egui::Context::default(),
                now + instant_delta,
                wall + wall_delta,
                720,
            );
            assert!(!app.ak820_rgb_scene_running());
            assert!(log.requests().is_empty());
        }
    }

    #[test]
    fn rgb_runtime_backup_pause_discards_pending_frame_and_resumes_fresh() {
        let (mut app, log) = live_app(false);
        let ctx = egui::Context::default();
        let key = egui::Id::unique(super::super::ak820_backup_inspection::OPEN_ID);
        app.ak820_rgb_scene_start(Scene::default());
        ctx.data_mut(|d| d.insert_temp(key, true));
        app.tick_ak820_rgb_scene(&ctx);
        assert!(log.requests().is_empty());
        let mut latest = Scene::default();
        latest.base.colors.fill(crate::ak820_rgb::Rgb([255, 0, 0]));
        app.ak820_rgb_scene_update(latest);
        ctx.data_mut(|d| d.insert_temp(key, false));
        app.tick_ak820_rgb_scene(&ctx);
        assert!(app.hid_write_task_owner_active());
        assert!(app.hid_device.is_none());
        finish_frame(&mut app);
        let requests = log.requests();
        let packet = requests.iter().find(|p| p[..2] == [7, 0x44]).unwrap();
        assert_eq!(&packet[6..9], &[0, 255, 160]);
        app.ak820_rgb_scene_stop();
    }

    #[test]
    fn rgb_runtime_caption_and_dropper_follow_confirmed_frame_across_window_switches() {
        use crate::ak820_rgb_apps::{Look, Rules, Target};
        let (mut app, _log) = direct_app();
        let ctx = egui::Context::default();
        let mut desktop = Look::Game.scene();
        desktop.base.brightness = 120;
        let mut other = Look::Sunset.scene();
        other.base.brightness = 40;
        let mut rules = Rules::default();
        rules
            .bind(Target::named("editor").unwrap(), None, &other)
            .unwrap();
        // Keep the mock HID path. Only the foreground selection is simulated.
        app.begin_rgb(
            desktop,
            Input::Applications {
                rules: rules.compile().unwrap(),
                demo: true,
                active: Some(0),
                feeds: None,
            },
        );
        let p = app.ak820_rgb_runtime.playback.as_ref().unwrap();
        let (now, wall) = (p.started, p.last_wall_tick);
        app.tick_ak820_rgb_scene_at(&ctx, now, wall, 720);
        let before = app.ak820_rgb_scene_preview().unwrap();
        assert!(app
            .ak820_rgb_input_label(false)
            .unwrap()
            .starts_with("Preview · 25%"));
        app.ak820_rgb_demo_focus(None);
        finish_frame(&mut app);
        let label = app.ak820_rgb_input_label(false).unwrap();
        assert!(
            label.starts_with("Direct · 25%") && label.contains("editor"),
            "{label}"
        );
        assert_eq!(app.ak820_rgb_visible_rule(), Some(0));
        let next = Duration::from_millis(650);
        app.tick_ak820_rgb_scene_at(&ctx, now + next, wall + next, 720);
        assert!(app.ak820_rgb_scene_owns_hid());
        assert_eq!(app.ak820_rgb_scene_preview(), Some(before));
        assert_eq!(app.ak820_rgb_input_cap(720), Some(40));
        assert_eq!(app.ak820_rgb_visible_rule(), Some(0));
        finish_frame(&mut app);
        assert_ne!(app.ak820_rgb_scene_preview(), Some(before));
        assert_eq!(app.ak820_rgb_input_cap(720), Some(120));
        assert_eq!(app.ak820_rgb_visible_rule(), None);
        assert!(app
            .ak820_rgb_input_label(true)
            .unwrap()
            .contains("75% · Рабочий стол"));
        app.connection_generation += 1;
        assert!(app.ak820_rgb_scene_preview().is_none());
        assert!(app.ak820_rgb_input_cap(720).is_none());
        assert!(app.ak820_rgb_input_label(true).is_none());
        app.ak820_rgb_scene_stop();
    }

    #[test]
    fn rgb_runtime_failed_frame_never_retries_or_restores() {
        let (mut app, log) = live_app(true);
        let ctx = egui::Context::default();
        app.ak820_rgb_scene_start(Scene::default());
        app.tick_ak820_rgb_scene(&ctx);
        finish_frame(&mut app);
        assert!(!app.ak820_rgb_scene_running());
        assert!(!app.ak820_rgb_scene_can_start());
        let count = log.requests().len();
        for _ in 0..10 {
            app.tick_ak820_rgb_scene(&ctx);
        }
        assert_eq!(log.requests().len(), count);
        assert!(!log
            .requests()
            .iter()
            .any(|p| p[..2] == [7, 0x41] || p[0] == 9));
    }

    #[test]
    fn rgb_runtime_key_picker_modal_pauses_writes_until_closed() {
        let (mut app, log) = live_app(false);
        let ctx = egui::Context::default();
        app.ak820_rgb_scene_start(Scene::default());
        app.keycode_picker
            .open_full_key_picker(crate::keycode_picker::KeycodeTab::Basic);
        app.tick_ak820_rgb_scene(&ctx);
        assert!(app.ak820_rgb_scene_running());
        assert!(!app.ak820_rgb_scene_owns_hid());
        assert!(log.requests().is_empty());
        app.keycode_picker.close_from_backdrop();
        app.tick_ak820_rgb_scene(&ctx);
        finish_frame(&mut app);
        assert_eq!(
            log.requests()
                .iter()
                .filter(|p| p[..2] == [7, 0x44])
                .count(),
            11
        );
        app.ak820_rgb_scene_stop();
    }

    #[test]
    fn rgb_runtime_stale_completion_never_replaces_new_session() {
        let (mut app, current_log) = live_app(false);
        let (old, _) = HidDevice::test_beta2_ak820_device(ProfileId::Code, true);
        let (tx, rx) = mpsc::channel();
        app.ak820_rgb_runtime.task = Some(FrameTask {
            info: FrameInfo::default(),
            receiver: rx,
            cancel: Arc::new(AtomicBool::new(false)),
            generation: 0,
        });
        app.connection_generation = 1;
        assert!(tx
            .send(FrameResult {
                hid: old.into(),
                generation: 0,
                outcome: Ok(Ak820RgbStreamResult::Cancelled),
                elapsed_ms: 1
            })
            .is_ok());
        app.poll_ak820_rgb_task();
        assert!(app.ak820_rgb_scene_can_start());
        assert!(current_log.requests().is_empty());
        assert!(app
            .hid_device
            .unwrap()
            .ak820_image()
            .unwrap()
            .rgb_modes()
            .contains(&1));
    }

    #[test]
    fn rgb_runtime_off_while_starting_sends_one_black_frame_then_stops() {
        let (mut app, log) = live_app(false);
        let ctx = egui::Context::default();
        app.ak820_rgb_scene_start(Scene::default());
        app.tick_ak820_rgb_scene(&ctx);
        app.ak820_rgb_scene_off();
        finish_frame(&mut app);
        // Off respects the same post-completion cooldown as any other frame.
        let delta = Duration::from_millis(FRAME_INTERVAL_MS + 1);
        app.tick_ak820_rgb_scene_at(&ctx, Instant::now() + delta, SystemTime::now() + delta, 720);
        finish_frame(&mut app);
        assert!(!app.ak820_rgb_scene_running());
        let count = log.requests().len();
        app.tick_ak820_rgb_scene(&ctx);
        assert_eq!(count, log.requests().len());
        let requests = log.requests();
        let packets: Vec<_> = requests.iter().filter(|p| p[..2] == [7, 0x44]).collect();
        assert!(packets.len() >= 11);
        assert!(packets[packets.len() - 11..]
            .iter()
            .all(|p| p[6..].iter().all(|&b| b == 0)));
        assert!(!requests.iter().any(|p| p[0] == 9));
    }

    #[test]
    fn rgb_runtime_pending_off_expires_across_suspend_without_writing() {
        for wall_only in [false, true] {
            let (mut app, log) = live_app(false);
            app.ak820_rgb_scene_off();
            let off = app.ak820_rgb_runtime.off.as_ref().unwrap();
            let (now, wall) = (off.requested, off.wall_requested);
            app.tick_ak820_rgb_scene_at(
                &egui::Context::default(),
                now + if wall_only {
                    Duration::ZERO
                } else {
                    Duration::from_secs(3)
                },
                wall + if wall_only {
                    Duration::from_secs(3)
                } else {
                    Duration::ZERO
                },
                720,
            );
            assert!(app.ak820_rgb_runtime.off.is_none());
            assert!(!app.ak820_rgb_scene_running());
            assert!(!app.ak820_rgb_scene_owns_hid());
            assert!(log.requests().is_empty());
        }
    }

    #[test]
    fn rgb_runtime_music_demo_has_no_capture_and_obeys_quiet_hours() {
        let mut app = EntropyApp::new_inert_for_test();
        app.ak820_demo = true;
        app.ak820_demo_profile = Some(ProfileId::Main);
        let scene = Scene {
            quiet_hours: Some(crate::ak820_rgb_compositor::QuietHours {
                start_minute: 60,
                end_minute: 120,
                brightness: 7,
            }),
            ..Default::default()
        };
        app.ak820_rgb_music_start(scene, AudioOptions::default(), true);
        assert!(matches!(
            app.ak820_rgb_runtime.playback.as_ref().unwrap().input,
            Input::MusicDemo(_)
        ));
        let p = app.ak820_rgb_runtime.playback.as_ref().unwrap();
        let (now, wall) = (p.started, p.last_wall_tick);
        app.tick_ak820_rgb_scene_at(&egui::Context::default(), now, wall, 90);
        assert!(app
            .ak820_rgb_scene_preview()
            .unwrap()
            .iter()
            .flatten()
            .all(|&c| c <= 7));
        assert!(app.hid_device.is_none());
        app.ak820_rgb_scene_stop();
        assert!(!app.ak820_rgb_scene_running());
    }

    #[test]
    fn rgb_runtime_explicit_restore_waits_for_frame_then_restores_once() {
        let (mut app, log) = live_app(false);
        let ctx = egui::Context::default();
        app.ak820_rgb_scene_start(Scene::default());
        app.tick_ak820_rgb_scene(&ctx);
        app.ak820_rgb_stop_and_restore();
        assert!(!app.ak820_rgb_scene_running());
        assert!(app.ak820_rgb_runtime.restore.is_some());
        finish_frame(&mut app);
        app.tick_ak820_rgb_scene(&ctx);
        finish_frame(&mut app);
        assert_eq!(app.rgb_settings.effect, 2);
        assert_eq!(
            (
                app.rgb_settings.speed,
                app.rgb_settings.hue,
                app.rgb_settings.saturation,
                app.rgb_settings.brightness
            ),
            (50, 90, 255, 160)
        );
        let requests = log.requests();
        assert_eq!(requests.iter().filter(|p| p[..2] == [7, 0x41]).count(), 2);
        assert!(!requests.iter().any(|p| p[0] == 9));
        app.tick_ak820_rgb_scene(&ctx);
        assert_eq!(log.requests().len(), requests.len());
    }

    #[test]
    fn rgb_runtime_normal_stop_does_not_restore_and_pending_restore_expires() {
        for explicit in [false, true] {
            let (mut app, log) = live_app(false);
            let ctx = egui::Context::default();
            app.ak820_rgb_scene_start(Scene::default());
            app.tick_ak820_rgb_scene(&ctx);
            finish_frame(&mut app);
            if explicit {
                app.ak820_rgb_stop_and_restore();
                app.tick_ak820_rgb_scene_at(
                    &ctx,
                    Instant::now() + Duration::from_secs(3),
                    SystemTime::now() + Duration::from_secs(3),
                    720,
                );
            } else {
                app.ak820_rgb_scene_stop();
                app.tick_ak820_rgb_scene(&ctx);
            }
            assert!(!app.ak820_rgb_scene_running());
            assert_eq!(
                log.requests()
                    .iter()
                    .filter(|p| p[..2] == [7, 0x41])
                    .count(),
                1
            );
        }
    }

    #[test]
    fn rgb_runtime_restore_yields_to_backup_modal_without_writing() {
        let (mut app, log) = live_app(false);
        let ctx = egui::Context::default();
        app.ak820_rgb_scene_start(Scene::default());
        app.tick_ak820_rgb_scene(&ctx);
        finish_frame(&mut app);
        app.ak820_rgb_stop_and_restore();
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::unique(super::super::ak820_backup_inspection::OPEN_ID),
                true,
            )
        });
        let before = log.requests().len();
        app.tick_ak820_rgb_scene(&ctx);
        assert_eq!(log.requests().len(), before);
        assert!(app.ak820_rgb_runtime.restore.is_none());
    }

    #[test]
    fn rgb_runtime_retained_openrgb_colors_follow_live_caps_without_new_packets() {
        let bridge = Bridge::start(0).unwrap();
        let mut input = Input::OpenRgb {
            bridge,
            last: Some([[255, 128, 0]; crate::ak820_rgb::LED_COUNT]),
        };
        let mut scene = Scene {
            quiet_hours: Some(crate::ak820_rgb_compositor::QuietHours {
                start_minute: 60,
                end_minute: 120,
                brightness: 10,
            }),
            ..Default::default()
        };
        assert_eq!(
            input.frame(&scene, 0, 30).unwrap().unwrap()[0],
            [160, 80, 0]
        );
        assert_eq!(input.frame(&scene, 0, 90).unwrap().unwrap()[0], [10, 5, 0]);
        scene.base.brightness = 4;
        assert_eq!(input.frame(&scene, 0, 30).unwrap().unwrap()[0], [4, 2, 0]);
    }

    #[test]
    fn rgb_runtime_cancelled_owned_frame_is_terminal_and_drops_source() {
        let (mut app, log) = live_app(false);
        let ctx = egui::Context::default();
        app.ak820_rgb_music_start(Scene::default(), AudioOptions::default(), true);
        app.tick_ak820_rgb_scene(&ctx);
        finish_frame(&mut app);
        assert!(app
            .ak820_rgb_runtime
            .playback
            .as_ref()
            .unwrap()
            .owned
            .is_some());
        // A cancellation result from a later frame must never keep playback
        // alive with an ownership token retired by the HID layer.
        let (sender, receiver) = mpsc::channel();
        let hid = app.hid_device.take().unwrap();
        app.ak820_rgb_runtime.task = Some(FrameTask {
            info: FrameInfo::default(),
            receiver,
            cancel: Arc::new(AtomicBool::new(true)),
            generation: app.connection_generation,
        });
        sender
            .send(FrameResult {
                hid,
                generation: app.connection_generation,
                outcome: Ok(Ak820RgbStreamResult::Cancelled),
                elapsed_ms: 1,
            })
            .ok()
            .unwrap();
        app.poll_ak820_rgb_task();
        assert!(!app.ak820_rgb_scene_running());
        let count = log.requests().len();
        app.tick_ak820_rgb_scene(&ctx);
        assert_eq!(log.requests().len(), count);
    }
}

#[cfg(test)]
mod worker_tests {
    use super::*;

    #[test]
    fn worker_reuses_thread_and_exits_when_sender_dropped() {
        let (record, observed) = mpsc::channel();
        struct Exit(mpsc::Sender<()>);
        impl Drop for Exit {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let (exited, exit) = mpsc::channel();
        let guard = Exit(exited);
        let worker = start_frame_worker(move |value| {
            let _keep_alive = &guard;
            record.send((value, std::thread::current().id())).unwrap();
        })
        .unwrap();
        worker.try_send(1).unwrap();
        let first = observed.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.try_send(2).unwrap();
        let second = observed.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!((first.0, second.0), (1, 2));
        assert_eq!(first.1, second.1);
        drop(worker);
        exit.recv_timeout(Duration::from_secs(2)).unwrap();
    }
}
