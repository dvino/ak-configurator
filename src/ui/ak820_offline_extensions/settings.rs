//! Same ten settings for a local project and a connected, read-only snapshot.
use super::{text, Language, SettingsRecord};
use crate::ui_style::{self as style, ResponsiveMetrics};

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
    fn time(&mut self, ui: &mut egui::Ui, id: u16, label: &str, tip: &str) {
        let Some((lo, hi)) = SettingsRecord::bounds(id) else {
            return;
        };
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
                                    .range(lo..=hi)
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
        let exclusion = id == 3 && matches!(bit, 4 | 8 | 16);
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
                "Press both keys within this interval. Zero leaves no time for the second key.",
                "За это время нужно нажать обе клавиши. При нуле для второго нажатия времени нет.",
            ),
        );
        self.time(ui, 7, t("Tap or hold", "Порог удержания"), t("Time until a dual-function key counts as held. Zero selects hold on the next check. Also sets the quick repeat interval for Auto Shift.", "Когда срабатывает удержание клавиши с двумя функциями. При нуле оно сработает при следующей проверке. Этот же интервал используется для быстрого повтора Auto Shift."));
        self.time(
            ui,
            6,
            t("One Shot timeout", "Ожидание после One Shot"),
            t(
                "Time to press the next key. Set to 0 to wait indefinitely.",
                "Время до нажатия следующей клавиши. При значении 0 ограничений нет.",
            ),
        );
        self.time(
            ui,
            23,
            t("Leader timeout", "Ожидание после Leader"),
            t(
                "Time to press the next key after Leader.",
                "Сколько времени есть на выбор команды после Leader.",
            ),
        );
        self.time(
            ui,
            18,
            t("Macro tap delay", "Нажатие в макросе"),
            t(
                "How long a macro holds a key for a tap. This includes extended Caps Lock taps. Separate press and release actions have their own timing.",
                "Как долго макрос удерживает клавишу при коротком нажатии. Применяется и к расширенной команде Caps Lock. На отдельные команды нажатия и отпускания не влияет.",
            ),
        );
        self.time(
            ui,
            19,
            t("Caps Lock in macros", "Caps Lock в макросе"),
            t(
                "How long a basic Caps Lock tap in a macro holds the key.",
                "Как долго обычная команда Caps Lock в макросе удерживает клавишу.",
            ),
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
                "Time until the shifted character is sent. Zero applies Shift on the next check.",
                "Порог ввода с Shift. При нуле Shift сработает при следующей проверке.",
            ),
        );
        self.flag(
            ui, 3, 2,
            t("With modifiers", "С модификаторами"),
            t("Apply Auto Shift while a modifier is pressed. Otherwise shortcuts respond immediately.",
              "Учитывать удержание при нажатом модификаторе. Если выключить, сочетания срабатывают сразу."),
        );
        self.flag(
            ui, 3, 32,
            t("Key repeat", "Автоповтор"),
            t("Hold to repeat the shifted character. Quickly press the same key a second time and hold to repeat the previous character.",
              "Удерживайте клавишу для повтора символа с Shift. Для повтора последнего символа быстро нажмите ту же клавишу ещё раз и удерживайте."),
        );
        self.flag(
            ui, 3, 64,
            t("Single tap on hold", "Один раз при удержании"),
            t("With repeat enabled, holding sends one shifted character. Press again quickly and hold to repeat it.",
              "При включённом автоповторе удержание даст один символ с Shift. Для повтора сразу нажмите ту же клавишу и удерживайте."),
        );
    }

    fn auto_shift_keys(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        style::settings_list_group_heading(
            ui,
            self.width,
            self.metrics.value(38.).min(self.height),
            if self.draft.get(3).is_ok_and(|flags| flags & 0x1c == 0x1c) {
                t("Select key groups", "Выберите группы клавиш")
            } else {
                t("Apply to", "Применять к клавишам")
            },
        );
        for (bit, label, tip) in [
            (
                16,
                t("Letters", "Буквы"),
                t("The A through Z keys.", "Клавиши от A до Z."),
            ),
            (
                8,
                t("Numbers", "Цифры"),
                t("The 1 through 0 keys in the number row.", "Клавиши от 1 до 0 в цифровом ряду."),
            ),
            (
                4,
                t("Tab and symbols", "Tab и знаки"),
                t(
                    "Tab, Minus through Slash, non-US Hash and non-US Backslash.",
                    "Tab, клавиши от минуса до косой черты, а также Non-US Hash и Non-US Backslash.",
                ),
            ),
        ] {
            self.flag(ui, 3, bit, label, tip);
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
    let spacing = ui.spacing().item_spacing.y;
    let available = ui.available_height() - metrics.value(6.);
    // The full Auto Shift form has eight controls and a group heading. In
    // short windows the key groups can sit next to the five main controls.
    let split = group == 1
        && available < metrics.value(38.) + 8. * metrics.value(32.) + 9. * spacing
        && width >= metrics.value(500.);
    let (count, heading) = match group {
        1 if split => (5., 0.),
        1 => (8., metrics.value(38.) + spacing),
        2 => (5., metrics.value(38.) + spacing),
        _ => (6., 0.),
    };
    let height = ((available - heading) / count - spacing)
        .floor()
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
                    1 if split => {
                        ui.spacing_mut().item_spacing.x = metrics.value(28.);
                        ui.columns(2, |columns| {
                            rows.width = columns[0].available_width();
                            rows.auto_shift(&mut columns[0]);
                            rows.width = columns[1].available_width();
                            rows.auto_shift_keys(&mut columns[1]);
                        });
                    }
                    1 => {
                        rows.auto_shift(ui);
                        rows.auto_shift_keys(ui);
                    }
                    2 => rows.special(ui),
                    _ => rows.timings(ui),
                });
            });
    });
    rows.changed
}
