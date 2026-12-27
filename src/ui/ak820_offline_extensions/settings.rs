//! Same ten settings for a local project and a connected, read-only snapshot.
use super::{text, Language, SettingsRecord};
use crate::ui_style::{self as style, ResponsiveMetrics};
use std::ops::RangeInclusive;

struct Rows<'a> {
    draft: &'a mut SettingsRecord,
    language: Language,
    width: f32,
    height: f32,
    metrics: ResponsiveMetrics,
    editable: bool,
    changed: bool,
}

impl Rows<'_> {
    fn time(
        &mut self,
        ui: &mut egui::Ui,
        id: u16,
        label: &str,
        tip: &str,
        range: RangeInclusive<u16>,
    ) {
        let Ok(mut value) = self.draft.get(id) else {
            return;
        };
        let size = self.metrics.size(106., 30.);
        let unit = text(self.language, " ms", " мс");
        style::settings_list_row_with_tooltip(
            ui,
            self.width,
            self.height,
            label,
            true,
            Some(tip),
            size.x,
            |ui| {
                if self.editable {
                    let response = ui
                        .push_id(id, |ui| {
                            ui.add_sized(
                                size,
                                egui::DragValue::new(&mut value)
                                    .range(range)
                                    .speed(1)
                                    .suffix(unit),
                            )
                        })
                        .inner;
                    if response.on_hover_text(tip).changed() {
                        self.draft.set(id, value).expect("bounded settings value");
                        self.changed = true;
                    }
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!("{value}{unit}"));
                    });
                }
            },
        );
    }

    fn flag(&mut self, ui: &mut egui::Ui, id: u16, bit: u16, label: &str, tip: &str) {
        let Ok(value) = self.draft.get(id) else {
            return;
        };
        // Present positive choices for Auto Shift. Storage uses exclusion bits.
        let exclusion = id == 3 && bit != 1;
        let mut enabled = (value & bit != 0) != exclusion;
        let size = self.metrics.size(46., 24.);
        style::settings_list_row_with_tooltip(
            ui,
            self.width,
            self.height,
            label,
            true,
            Some(tip),
            size.x,
            |ui| {
                let response = style::settings_switch_sized_stable_interactive(
                    ui,
                    (id, bit),
                    &mut enabled,
                    size,
                    self.editable,
                );
                if self.editable && response.on_hover_text(tip).changed() {
                    let next = if enabled != exclusion {
                        value | bit
                    } else {
                        value & !bit
                    };
                    self.draft.set(id, next).expect("valid settings flag");
                    self.changed = true;
                }
            },
        );
    }

    fn timings(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        self.time(
            ui,
            2,
            t("Combo interval", "Интервал комбо"),
            t(
                "Maximum time between the two keys in a combo.",
                "Сколько времени может пройти между нажатиями двух клавиш комбо.",
            ),
            1..=1000,
        );
        self.time(ui, 7, t("Tap or hold", "Порог удержания"), t("When a dual-function key counts as held. Another key can trigger the hold sooner.", "Через сколько сработает удержание клавиши с двумя функциями. Другая клавиша может вызвать его раньше."), 1..=1000);
        self.time(
            ui,
            6,
            t("One Shot timeout", "Ожидание после One Shot"),
            t(
                "Time to press the next key. Set to 0 to wait indefinitely.",
                "Время до нажатия следующей клавиши. При значении 0 ограничений нет.",
            ),
            0..=30000,
        );
        self.time(
            ui,
            23,
            t("Leader timeout", "Ожидание после Leader"),
            t(
                "Time to press the next key after Leader.",
                "Сколько времени есть на выбор команды после Leader.",
            ),
            1..=1000,
        );
        self.time(ui, 18, t("Generated tap delay", "Пауза при автовводе"), t("Delay for generated taps, including macro text.", "Задержка при автоматическом нажатии клавиш, в том числе при вводе текста макросом."), 0..=100);
        self.time(
            ui,
            19,
            t("Caps Lock tap delay", "Пауза для Caps Lock"),
            t(
                "Delay for generated Caps Lock taps.",
                "Задержка при автоматическом нажатии Caps Lock.",
            ),
            0..=100,
        );
    }

    fn auto_shift(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        self.flag(
            ui,
            3,
            1,
            t("Shift on hold", "Shift при удержании"),
            t(
                "Hold a key to type its shifted form.",
                "Удерживайте клавишу, чтобы ввести символ с Shift.",
            ),
        );
        self.time(
            ui,
            4,
            t("Hold time", "Время удержания"),
            t(
                "How long to hold a key for its shifted form.",
                "Сколько удерживать клавишу для ввода с Shift.",
            ),
            1..=1000,
        );
        style::settings_list_group_heading(
            ui,
            self.width,
            self.metrics.value(38.).min(self.height),
            t("Apply to", "Применять к клавишам"),
        );
        for (bit, en, ru) in [
            (16, "Letters", "Буквы"),
            (8, "Numbers", "Цифры"),
            (4, "Punctuation", "Знаки препинания"),
        ] {
            self.flag(
                ui,
                3,
                bit,
                t(en, ru),
                t(
                    "Use Auto Shift for these keys when enabled.",
                    "Когда Auto Shift включён, он будет работать с этими клавишами.",
                ),
            );
        }
    }

    fn special(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        if let Ok(value) = self.draft.get(22) {
            let labels = [
                t("English", "Английский").to_owned(),
                t("Russian", "Русский").to_owned(),
            ];
            let width = self.metrics.value(210.).min(self.width * 0.53);
            style::settings_list_row_with_tooltip(ui, self.width, self.height, t("Caps Word language","Язык Caps Word"), true, Some(t("Which characters extend an uppercase word. This does not change the computer’s input language.", "Какие символы продолжают слово, набранное заглавными буквами. Язык ввода на компьютере остаётся прежним.")), width, |ui| {
                if self.editable {
                    if let Some(selected) = style::settings_segmented_control(ui, "caps_word_language", &labels, usize::from(value), egui::vec2(width, self.metrics.settings_control_height())) {
                        self.draft.set(22, selected as u16).expect("valid Caps Word language");
                        self.changed = true;
                    }
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(&labels[usize::from(value)]);
                    });
                }
            });
        }
        style::settings_list_group_heading(
            ui,
            self.width,
            self.metrics.value(38.).min(self.height),
            t(
                "Grave Escape · Keep Esc with",
                "Grave Escape · Сохранять Esc при нажатии",
            ),
        );
        for (bit, label) in [(1, "Alt"), (2, "Ctrl"), (4, "Win / Command"), (8, "Shift")] {
            self.flag(ui, 1, bit, label, t("Send Esc instead of the grave accent when this modifier is held.", "Когда модификатор зажат, клавиша Grave Escape отправляет Esc вместо обратной кавычки."));
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    language: Language,
    draft: &mut SettingsRecord,
    editable: bool,
) -> bool {
    let t = |en, ru| text(language, en, ru);
    let id = egui::Id::unique("ak820_key_behavior_group");
    let mut group = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or_default();
    let metrics = ResponsiveMetrics::from_ctx(ui.ctx());
    let width = style::settings_page_list_width(ui).min(ui.available_width());
    let labels = [
        t("Timing", "Интервалы").to_owned(),
        "Auto Shift".to_owned(),
        t("Esc and Caps Word", "Esc и Caps Word").to_owned(),
    ];
    if let Some(selected) = style::settings_segmented_control(
        ui,
        id,
        &labels,
        group,
        egui::vec2(
            width.min(metrics.value(510.)),
            metrics.settings_control_height(),
        ),
    ) {
        group = selected;
        ui.data_mut(|d| d.insert_temp(id, group));
    }
    ui.add_space(metrics.value(10.));
    let height = ((ui.available_height() - metrics.value(20.)) / 6.)
        .clamp(metrics.value(32.), metrics.settings_row_height());
    let mut rows = Rows {
        draft,
        language,
        width,
        height,
        metrics,
        editable,
        changed: false,
    };
    ui.vertical_centered(|ui| {
        ui.set_max_width(width);
        egui::ScrollArea::vertical()
            .id_salt(("ak820_key_behavior", group))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                rows.width = width.min(ui.available_width());
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| match group {
                    1 => rows.auto_shift(ui),
                    2 => rows.special(ui),
                    _ => rows.timings(ui),
                });
            });
    });
    rows.changed
}
