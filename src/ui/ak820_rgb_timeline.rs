//! This clock is local. Seeking and soloing never start or modify a Direct stream.
use super::*;
use crate::ui_style::icon_only_button;

#[derive(Clone, Copy, Default)]
pub(super) struct PreviewClock {
    origin: u64,
    position: u64,
    pub(super) paused: bool,
}
impl PreviewClock {
    pub(super) fn toggle(&mut self, now: u64) {
        self.position = self.sample(now);
        self.origin = now;
        self.paused = !self.paused;
    }

    pub(super) fn sample(self, now: u64) -> u64 {
        if self.paused {
            self.position
        } else {
            self.position
                .saturating_add(now.saturating_sub(self.origin))
        }
    }

    fn step(&mut self, now: u64, forward: bool) {
        let t = self.sample(now);
        let step = crate::ak820_rgb_scheduler::FRAME_INTERVAL_MS;
        self.seek(if forward {
            t.saturating_add(step)
        } else {
            t.saturating_sub(step)
        });
    }

    fn seek(&mut self, position: u64) {
        self.position = position;
        self.paused = true;
    }
}

fn now(ui: &egui::Ui) -> u64 {
    ui.input(|input| (input.time * 1000.) as u64)
}

fn update(ui: &egui::Ui, clock: PreviewClock) {
    ui.ctx().data_mut(|d| d.insert_temp(clock_id(), clock));
    ui.ctx().request_repaint();
}

pub(super) fn clock_id() -> egui::Id {
    egui::Id::unique("ak820-lighting-preview-time")
}

fn read(ui: &egui::Ui) -> PreviewClock {
    ui.ctx()
        .data(|d| d.get_temp::<PreviewClock>(clock_id()))
        .unwrap_or_default()
}

pub(in crate::app) fn pause_button(ui: &mut egui::Ui, ru: bool) {
    pause_control(ui, ru, false);
}

pub(super) fn pause_control(ui: &mut egui::Ui, ru: bool, compact: bool) {
    let mut clock = read(ui);
    let label = match (ru, clock.paused) {
        (true, false) => "Пауза",
        (true, true) => "Продолжить",
        (false, false) => "Pause",
        (false, true) => "Resume",
    };
    let icon = if clock.paused {
        Icon::Play
    } else {
        Icon::Pause
    };
    let toggle = if compact {
        icon_only_button(ui, icon, label, egui::vec2(34., 32.), true).clicked()
    } else {
        tools::tool(ui, icon, label, 116., true)
    };
    if toggle {
        clock.toggle(now(ui));
        update(ui, clock);
    }
}

pub(in crate::app) fn preview_time(ui: &egui::Ui) -> u64 {
    read(ui).sample(now(ui))
}

pub(super) fn controls(ui: &mut egui::Ui, editor: &mut Editor, id: egui::Id, ru: bool) {
    let clock = read(ui);
    let caption = match (ru, clock.paused) {
        (true, true) => "Время предпросмотра · Пауза",
        (true, false) => "Время предпросмотра",
        (false, true) => "Preview timeline · Paused",
        (false, false) => "Preview timeline",
    };
    let response = icon_only_button(ui, Icon::Timer, caption, egui::vec2(34., 32.), true);
    if clock.paused || editor.solo {
        ui.painter().rect_stroke(
            response.rect.shrink(1.),
            8.,
            egui::Stroke::new(1.7, crate::ui_style::accent()),
            egui::StrokeKind::Inside,
        );
    }
    let popup = id.with("timeline");
    if response.clicked() {
        editor.sampling = false;
        egui::Popup::toggle_id(ui.ctx(), popup);
    }
    crate::ui_style::popup_below_widget_with_width(
        ui,
        popup,
        &response,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        288.,
        |ui| {
            ui.set_min_width(288.);
            let active = editor.active_layer.and_then(|i| editor.scene.layers.get(i));
            let elapsed = clock.sample(now(ui));
            let cycle = u64::from(active.map_or(60_000, |l| l.period_ms)).max(1);
            let position = elapsed % cycle;
            let unit = if ru { "с" } else { "s" };
            let name = if ru {
                "Время в цикле"
            } else {
                "Cycle position"
            };
            let caption = ui.label(format!(
                "{name} · {:.3} / {:.3} {unit}",
                position as f64 / 1000.,
                cycle as f64 / 1000.
            ));
            ui.spacing_mut().slider_width = 284.;
            let mut phase = position;
            if ui
                .add(
                    egui::Slider::new(&mut phase, 0..=cycle - 1)
                        .show_value(false)
                        .trailing_fill(true),
                )
                .labelled_by(caption.id)
                .changed()
            {
                let mut next = clock;
                next.seek(elapsed - position + phase);
                update(ui, next);
            }
            ui.horizontal_wrapped(|ui| {
                pause_button(ui, ru);
                if tools::tool(
                    ui,
                    Icon::RotateCcw,
                    if ru { "В начало" } else { "Rewind" },
                    115.,
                    true,
                ) {
                    let mut next = clock;
                    next.seek(0);
                    update(ui, next);
                }
            });
            ui.horizontal(|ui| {
                for (forward, icon, name) in [
                    (
                        false,
                        Icon::ChevronLeft,
                        if ru { "−100 мс" } else { "−100 ms" },
                    ),
                    (
                        true,
                        Icon::ChevronRight,
                        if ru { "+100 мс" } else { "+100 ms" },
                    ),
                ] {
                    if tools::tool(ui, icon, name, 115., forward || elapsed > 0) {
                        let mut next = clock;
                        next.step(now(ui), forward);
                        update(ui, next);
                    }
                }
            });
            let has_layer = active.is_some();
            let solo = if ru {
                "Только выбранный слой и основа"
            } else {
                "Selected layer and base only"
            };
            if ui
                .add_enabled(has_layer, egui::Checkbox::new(&mut editor.solo, solo))
                .changed()
            {
                editor.preview_layers = 0;
                ui.ctx().request_repaint();
            }
            ui.weak(if ru {
                "Перемотка ставит просмотр на паузу. На клавиатуре сцена начнётся с нуля. В файл войдут все слои."
            } else {
                "Seeking pauses the preview. Keyboard playback starts at zero. Scene files keep every layer."
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_step_uses_the_rendered_time_and_pauses_at_the_bounds() {
        let mut clock = PreviewClock::default();
        clock.step(850, true);
        assert!(clock.paused);
        assert_eq!(clock.sample(3_000), 950);
        clock.step(4_000, false);
        assert_eq!(clock.sample(4_000), 850);
        clock.seek(30);
        clock.step(4_000, false);
        assert_eq!(clock.sample(5_000), 0);
        clock.seek(u64::MAX - 10);
        clock.step(5_000, true);
        assert_eq!(clock.sample(6_000), u64::MAX);
    }
    #[test]
    fn seeking_ahead_of_uptime_then_resuming_stays_continuous() {
        let mut c = PreviewClock::default();
        c.seek(54_123);
        assert_eq!(c.sample(90), 54_123);
        c.toggle(400);
        assert_eq!(c.sample(511), 54_234);
        assert_eq!(c.sample(90), 54_123);
        c.seek(0);
        c.toggle(32_100);
        assert_eq!(c.sample(32_101), 1);
    }
}
