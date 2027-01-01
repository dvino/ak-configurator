//! Paint a launch acknowledgement before full editor/font initialization and discovery.
//! Timings are local observations; a submitted egui frame is not an OS display fence.
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static PROCESS_ENTRY: OnceLock<Instant> = OnceLock::new();
static TIMINGS: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());

pub(crate) fn mark_process_entry() {
    PROCESS_ENTRY.get_or_init(Instant::now);
}

pub(crate) fn mark(phase: &'static str) {
    let elapsed = PROCESS_ENTRY
        .get_or_init(Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1000.0;
    log::info!("Startup {phase}: {elapsed:.1} ms from process entry");
    TIMINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((phase, elapsed));
}

pub(crate) fn timings() -> serde_json::Value {
    let entries = TIMINGS.lock().unwrap_or_else(|e| e.into_inner());
    serde_json::json!({
        "unit": "milliseconds_from_process_entry",
        "phases": entries.iter().map(|(name, elapsed)| serde_json::json!({
            "phase": name, "elapsed_ms": elapsed
        })).collect::<Vec<_>>(),
        "display_fence_measured": false
    })
}

#[derive(Default)]
struct LaunchGate {
    initially_hidden: bool,
    splash_frame: Option<u64>,
    first_editor_frame: Option<u64>,
}

impl LaunchGate {
    fn new(initially_hidden: bool) -> Self {
        Self {
            initially_hidden,
            ..Self::default()
        }
    }

    fn splash_submitted(&mut self, frame: u64) -> bool {
        if self.splash_frame.is_none() {
            self.splash_frame = Some(frame);
            true
        } else {
            false
        }
    }

    fn editor_can_render(&self, frame: u64) -> bool {
        self.first_editor_frame.is_some_and(|first| frame >= first)
    }

    fn take_before_root_pass(&mut self, frame: u64) -> bool {
        if self.initially_hidden || !self.take_initialization(frame) {
            return false;
        }
        // The root Ui has not been built yet, so it will use the new style.
        self.first_editor_frame = Some(frame);
        true
    }

    fn take_initialization(&mut self, frame: u64) -> bool {
        if self.first_editor_frame.is_none()
            && (self.initially_hidden || self.splash_frame.is_some_and(|previous| frame > previous))
        {
            self.first_editor_frame = Some(frame.saturating_add(1));
            true
        } else {
            false
        }
    }
}

pub(crate) struct StartupApp {
    launch_minimized: bool,
    launch_device: Option<String>,
    gate: LaunchGate,
    settings: crate::app::StartupSettings,
    logo: Option<egui::TextureHandle>,
    inner: Option<Box<dyn eframe::App>>,
}

impl StartupApp {
    pub(crate) fn new(launch_minimized: bool, launch_device: Option<String>) -> Self {
        mark("window_creator");
        Self {
            launch_minimized,
            launch_device,
            // Windows creates --minimized windows invisible. Eframe calls logic
            // there but skips ui; initialize the tray/restore handlers directly.
            // Visible launches still require a completed splash frame.
            gate: LaunchGate::new(cfg!(target_os = "windows") && launch_minimized),
            settings: Default::default(),
            logo: None,
            inner: None,
        }
    }

    fn initialize(&mut self, ctx: &egui::Context) {
        mark("editor_initialization_started");
        self.inner = Some(crate::initialize_gui(
            ctx,
            self.launch_minimized,
            self.launch_device.take(),
            std::mem::take(&mut self.settings),
        ));
        mark("editor_initialization_finished");
    }
}

impl eframe::App for StartupApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        // eframe calls this before begin_pass applies pending fonts and zoom.
        // Never initialize from a child viewport or a repeated splash pass.
        if self.inner.is_none()
            && input.viewport_id == egui::ViewportId::ROOT
            && self.gate.splash_frame.is_some()
            && self.gate.take_before_root_pass(ctx.cumulative_frame_nr_for(egui::ViewportId::ROOT))
        {
            self.initialize(ctx);
        }
        if let Some(inner) = &mut self.inner {
            inner.raw_input_hook(ctx, input);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Visible launches wait for a later completed splash frame, including
        // repeated egui passes. Initially invisible Windows launches have no ui
        // callback and must initialize from logic to install tray/restore handlers.
        if self.inner.is_none() && self.gate.take_initialization(ctx.cumulative_frame_nr()) {
            self.initialize(ctx);
            ctx.request_repaint();
        }
        if let Some(inner) = &mut self.inner {
            inner.logic(ctx, frame);
        }
    }

    fn ui(&mut self, root: &mut egui::Ui, frame: &mut eframe::Frame) {
        // set_fonts applies at the next egui frame. The root Ui also needs to
        // inherit the newly applied editor visuals; keep the launch screen until
        // that frame instead of submitting a partially initialized editor.
        if self
            .gate
            .editor_can_render(root.ctx().cumulative_frame_nr())
        {
            let inner = self
                .inner
                .as_mut()
                .expect("render readiness requires initialization");
            inner.ui(root, frame);
            self.logo = None;
            if self.gate.splash_frame.take().is_some() {
                mark("editor_first_frame_submitted");
            }
            return;
        }
        let texture = self.logo.get_or_insert_with(|| {
            // 200 points at up to 3x scale, prepared by build.rs.
            let rgba: &[u8; 600 * 600 * 4] = include_bytes!(concat!(env!("OUT_DIR"), "/logo-600.rgba"));
            root.ctx().load_texture(
                "launch-logo",
                egui::ColorImage::from_rgba_unmultiplied(
                    [600, 600], rgba,
                ),
                egui::TextureOptions::LINEAR,
            )
        });
        egui::CentralPanel::default().show(root, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() - 320.0).max(0.0) * 0.5);
                ui.add(egui::Image::new(&*texture).fit_to_exact_size(egui::vec2(200.0, 200.0)));
                ui.add_space(12.0);
                ui.heading(crate::APP_TITLE);
                ui.add_space(12.0);
                ui.spinner();
                // Both languages acknowledge launch before reading saved settings.
                // The editor then restores its configured language normally.
                ui.label("Запуск приложения… / Starting application…");
                ui.small("Подготовка интерфейса / Preparing the interface");
            });
        });
        if self.gate.splash_submitted(root.ctx().cumulative_frame_nr()) {
            mark("splash_first_frame_submitted");
            if self.inner.is_none() {
                self.settings.begin();
            }
        }
        root.ctx().request_repaint();
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.inner.as_ref().map_or_else(
            || visuals.panel_fill.to_normalized_gamma_f32(),
            |inner| inner.clear_color(visuals),
        )
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(inner) = &mut self.inner {
            inner.save(storage);
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(inner) = &mut self.inner {
            inner.on_exit(gl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LaunchGate;

    #[test]
    fn initialized_editor_receives_native_events_before_layout_and_shortcuts() {
        struct Editor;
        impl eframe::App for Editor {
            fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
                raw.events.clear();
            }

            fn ui(&mut self, _: &mut egui::Ui, _: &mut eframe::Frame) {}
        }
        let ctx = egui::Context::default();
        let mut wrapper = super::StartupApp::new(false, None);
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Copy);
        eframe::App::raw_input_hook(&mut wrapper, &ctx, &mut raw);
        assert_eq!(raw.events.len(), 1);
        wrapper.inner = Some(Box::new(Editor));
        eframe::App::raw_input_hook(&mut wrapper, &ctx, &mut raw);
        assert!(raw.events.is_empty());
    }

    #[test]
    fn editor_cannot_initialize_before_a_later_frame() {
        let mut gate = LaunchGate::default();
        assert!(!gate.take_initialization(0));
        assert!(gate.splash_submitted(7));
        assert!(!gate.take_initialization(7));
        assert!(!gate.splash_submitted(7)); // repeated layout pass
        assert!(!gate.take_initialization(6));
        assert!(gate.take_initialization(8));
        assert!(!gate.take_initialization(9)); // initialize exactly once
    }

    #[test]
    fn repaint_without_splash_cannot_start_editor() {
        let mut gate = LaunchGate::default();
        assert!(!gate.take_initialization(100));
        assert!(gate.splash_submitted(100));
        assert!(gate.take_initialization(101)); // no artificial minimum duration
    }

    #[test]
    fn initially_hidden_launch_initializes_once_without_a_ui_frame() {
        let mut gate = LaunchGate::new(true);
        assert!(gate.take_initialization(0));
        assert!(!gate.take_initialization(0));
        assert!(!gate.take_initialization(1));
        assert!(gate.splash_frame.is_none());
    }

    #[test]
    fn visible_launch_still_requires_splash_then_a_later_frame() {
        let mut gate = LaunchGate::new(false);
        assert!(!gate.take_initialization(0));
        assert!(gate.splash_submitted(0));
        assert!(!gate.take_initialization(0));
        assert!(gate.take_initialization(1));
    }

    #[test]
    fn pre_pass_launch_uses_the_first_root_after_the_splash() {
        let mut gate = LaunchGate::default();
        assert!(!gate.take_before_root_pass(0));
        assert!(gate.splash_submitted(0));
        assert!(!gate.take_before_root_pass(0));
        assert!(gate.take_before_root_pass(1));
        assert!(!gate.take_initialization(1));
        assert!(gate.editor_can_render(1));
        assert!(!gate.take_before_root_pass(2));
        let mut hidden = LaunchGate::new(true);
        assert!(!hidden.take_before_root_pass(0));
        assert!(hidden.take_initialization(0));
    }

    #[test]
    fn editor_render_waits_for_fonts_and_root_style_to_reach_the_next_frame() {
        for hidden in [false, true] {
            let mut gate = LaunchGate::new(hidden);
            assert!(!gate.editor_can_render(0));
            if !hidden {
                gate.splash_submitted(0);
            }
            assert!(gate.take_initialization(1));
            assert!(!gate.editor_can_render(1)); // old fonts/root style, including repeat passes
            assert!(gate.editor_can_render(2));
            assert!(gate.editor_can_render(3));
        }
    }
}
