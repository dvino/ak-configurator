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
    if tools::tool(ui, icon, label, 116., true) {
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
                "Ползунок ставит просмотр на паузу. В файле сцены сохраняются все слои."
            } else {
                "Seeking pauses the preview. Scene files keep all layers."
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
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
