//! The same settings for local projects and connected keyboards.
use super::{storage, text, KeyboardSettings, Language};
use crate::app::{ak820_help_ui::setting_row, SettingsTab};
use crate::ui_style::{self as style, ResponsiveMetrics};

#[derive(Default)]
pub(super) struct Edits {
    pub(super) changed: bool,
    pub(super) reapply_layer: bool,
}

struct Rows<'a> {
    draft: &'a mut KeyboardSettings,
    language: Language,
    width: f32,
    height: f32,
    metrics: ResponsiveMetrics,
    editable: bool,
    query: String,
    matches: usize,
    edits: Edits,
}

fn topic(id: u16, bit: u16) -> &'static str {
    match id {
        1 => "feature-grave-escape",
        2 | 18 | 19 => "macros-combo",
        3 | 4 => "feature-auto-shift",
        5 | 6 | storage::ONE_SHOT_ENABLED => "feature-one-shot",
        9..=17 => "feature-mouse-keys",
        20 | storage::DEFAULT_LAYER_MASK => "layers-modules",
        21 if bit == 128 => "feature-nkro-control",
        21 if matches!(bit, 256 | 512) => "feature-ctrl-gui-swap",
        21 => "key-swaps",
        storage::LEADER_TIMEOUT => "feature-leader",
        _ => "feature-qmk-settings",
    }
}

fn search_matches(query: &str, label: &str, tip: &str) -> bool {
    let haystack = format!("{} {}", label.to_lowercase(), tip.to_lowercase());
    query.split_whitespace().all(|word| haystack.contains(word))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExampleKey {
    Letter,
    Number,
    Symbol,
}

impl ExampleKey {
    fn exclusion(self) -> u16 {
        match self {
            Self::Letter => 16,
            Self::Number => 8,
            Self::Symbol => 4,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Letter => "A",
            Self::Number => "1",
            Self::Symbol => "−",
        }
    }

    fn shifted(self, flags: u16, timeout: u16, duration: u16) -> bool {
        flags & 1 != 0 && flags & self.exclusion() == 0 && duration >= timeout
    }
}

// This is a local timing illustration. It never submits a key or edits a row.
fn auto_shift_guide(ui: &mut egui::Ui, language: Language, flags: u16, timeout: u16) {
    let t = |en, ru| text(language, en, ru);
    egui::CollapsingHeader::new(t("How to set up Auto Shift", "Как настроить Auto Shift"))
        .id_salt("ak820_auto_shift_guide")
        .show(ui, |ui| {
            ui.label(t(
                "1. Enable Shift on hold. Increase the hold time if Shift triggers too often.",
                "1. Включите Shift при удержании. Если Shift срабатывает слишком часто, увеличьте время удержания.",
            ));
            ui.label(t(
                "2. Choose the key groups. Leave modifiers off for immediate shortcuts.",
                "2. Выберите группы клавиш. Оставьте модификаторы выключенными, чтобы сочетания работали сразу.",
            ));
            ui.label(t(
                "3. Choose whether a long press should repeat the key.",
                "3. Выберите, нужен ли автоповтор при долгом нажатии.",
            ));
            ui.add_space(4.0);
            let id = ui.make_persistent_id("auto_shift_example");
            let (mut key, mut duration) = ui
                .data(|d| d.get_temp::<(ExampleKey, u16)>(id))
                .unwrap_or((ExampleKey::Letter, 100));
            let ms = t("ms", "мс");
            ui.horizontal_wrapped(|ui| {
                ui.strong(t("Try it", "Пример"));
                for example in [ExampleKey::Letter, ExampleKey::Number, ExampleKey::Symbol] {
                    ui.selectable_value(&mut key, example, example.label());
                }
                ui.label(format!("{} {timeout} {ms}", t("Threshold", "Порог")));
            });
            ui.add(
                egui::Slider::new(&mut duration, 0..=timeout.saturating_add(100).max(1000))
                    .text(t("Hold", "Нажатие"))
                    .suffix(format!(" {ms}")),
            );
            ui.data_mut(|d| d.insert_temp(id, (key, duration)));
            let shift = if key.shifted(flags, timeout, duration) { "Shift + " } else { "" };
            ui.strong(format!("{}   {shift}{}", t("Output", "Результат"), key.label()));
            if flags & 1 == 0 {
                ui.label(t("Shift on hold is off.", "Shift при удержании выключен."));
            } else if flags & key.exclusion() != 0 {
                ui.label(t("This key group is excluded.", "Эта группа клавиш выключена."));
            } else if timeout == 0 {
                ui.label(t("At zero, Shift applies on the next check.", "При нуле Shift срабатывает при следующей проверке."));
            }
            ui.small(t(
                "Local example only. No typing or changes. Repeat and modifiers are omitted. The computer layout determines the character.",
                "Пример без ввода текста и изменения настроек. Повтор и модификаторы не учитываются. Символ зависит от раскладки компьютера.",
            ));
            ui.separator();
        });
}

impl Rows<'_> {
    fn number(&mut self, ui: &mut egui::Ui, id: u16, label: &str, tip: &str) {
        if !search_matches(&self.query, label, tip) {
            return;
        }
        self.matches += 1;
        let Some((lo, hi)) = KeyboardSettings::bounds(id) else {
            return;
        };
        let Ok(mut value) = self.draft.get(id) else {
            return;
        };
        let size = self.metrics.size(106., 30.);
        let unit = if matches!(id, 5 | 11..=13 | 16 | 17 | 20) {
            ""
        } else {
            text(self.language, " ms", " мс")
        };
        setting_row(
            ui,
            self.width,
            self.height,
            label,
            true,
            tip,
            self.language,
            topic(id, 0),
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
                        self.edits.changed = true;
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
        if !search_matches(&self.query, label, tip) {
            return;
        }
        self.matches += 1;
        let Ok(value) = self.draft.get(id) else {
            return;
        };
        // Present positive choices for Auto Shift. Storage uses exclusion bits.
        let exclusion = id == 3 && matches!(bit, 4 | 8 | 16);
        let mut enabled = (value & bit != 0) != exclusion;
        let size = self.metrics.size(46., 24.);
        setting_row(
            ui,
            self.width,
            self.height,
            label,
            true,
            tip,
            self.language,
            topic(id, bit),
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
                    self.edits.changed = true;
                }
            },
        );
    }

    fn layers(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        let mask = self
            .draft
            .get(storage::DEFAULT_LAYER_MASK)
            .expect("checked default layer");
        let labels: Vec<_> = (0..6).map(|i| i.to_string()).collect();
        let width = self.metrics.value(228.).min(self.width * 0.53);
        let layer = mask.trailing_zeros() as usize;
        if search_matches(
            &self.query,
            t("Saved default layer", "Сохранённый основной слой"),
            t(
                "Click a layer to save and activate it",
                "Выберите слой, чтобы сохранить и включить его",
            ),
        ) {
            self.matches += 1;
            setting_row(
            ui, self.width, self.height,
            t("Saved default layer", "Сохранённый основной слой"), true,
            t("Click a layer to save and activate it. After a temporary DF switch, click the saved layer again to return to it. The editor view stays on its own layer.",
                   "Выберите слой, чтобы сохранить и включить его. После временного переключения через DF нажмите на сохранённый слой ещё раз. Открытый в редакторе слой останется прежним."),
            self.language, topic(storage::DEFAULT_LAYER_MASK, 0),
            width,
            |ui| {
                if self.editable {
                    if let Some(selected) = style::settings_segmented_click(
                        ui, "default_layer", &labels, layer,
                        egui::vec2(width, self.metrics.settings_control_height()),
                    ) {
                        self.draft.set(storage::DEFAULT_LAYER_MASK, 1 << selected).expect("valid layer");
                        self.edits.reapply_layer = selected == layer;
                        self.edits.changed |= selected != layer;
                    }
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(&labels[layer]);
                    });
                }
            },
        );
        }
        if self.query.is_empty() {
            style::settings_list_group_heading(
                ui,
                self.width,
                self.metrics.value(38.).min(self.height),
                t(
                    "One Shot · Modifiers and layers",
                    "One Shot · Модификаторы и слои",
                ),
            );
        }
        self.flag(ui, storage::ONE_SHOT_ENABLED, 1,
            t("Apply to the next key", "Применять к следующей клавише"),
            t("Tap a modifier or layer and release it before pressing the next key. When off, hold it instead.",
              "Отпустите модификатор или слой, затем нажмите нужную клавишу. Если выключить, модификатор или слой нужно держать."));
        self.number(ui,5,t("Taps to lock One Shot","Нажатий для фиксации One Shot"),t(
            "Tap a One Shot modifier or layer repeatedly to lock it. Set to 0 or 1 to disable locking.",
            "Сколько раз нажать одноразовый модификатор или слой, чтобы его зафиксировать. Значения 0 и 1 отключают фиксацию."));
        self.number(
            ui,
            6,
            t("One Shot timeout", "Ожидание после One Shot"),
            t(
                "Time to press the next key. Set to 0 to wait indefinitely.",
                "Время до нажатия следующей клавиши. При значении 0 ограничений нет.",
            ),
        );
    }

    fn timings(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        self.number(
            ui,
            2,
            t("Combo interval", "Интервал комбо"),
            t(
                "Press all keys in the combo within this interval.",
                "За это время нужно нажать все клавиши комбинации.",
            ),
        );
        self.number(
            ui,
            storage::LEADER_TIMEOUT,
            t("Leader timeout", "Ожидание после Leader"),
            t(
                "Time to press the next key after Leader.",
                "Сколько времени есть на выбор команды после Leader.",
            ),
        );
        self.number(
            ui,
            18,
            t("Macro tap delay", "Нажатие в макросе"),
            t(
                "How long a macro holds a key for a tap. This includes extended Caps Lock taps. Separate press and release actions have their own timing.",
                "Как долго макрос удерживает клавишу при коротком нажатии. Применяется и к расширенной команде Caps Lock. На отдельные команды нажатия и отпускания не влияет.",
            ),
        );
        self.number(
            ui,
            19,
            t("Caps Lock in macros", "Caps Lock в макросе"),
            t(
                "How long a basic Caps Lock tap in a macro holds the key.",
                "Как долго обычная команда Caps Lock в макросе удерживает клавишу.",
            ),
        );
    }

    fn tapping(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        self.number(
            ui,
            7,
            t("Hold threshold", "Порог удержания"),
            t(
                "How long a dual-function key must stay down to count as held.",
                "Через сколько времени у клавиши с двумя функциями сработает удержание.",
            ),
        );
        self.number(ui,25,t("Quick repeat","Быстрый повтор"),t(
            "Press the same key again within this interval to repeat its tap. Zero disables quick repeats.",
            "Повторное нажатие той же клавиши за это время повторяет короткое нажатие. Ноль отключает быстрый повтор."));
        self.number(
            ui,
            27,
            t("Flow Tap", "Быстрый набор"),
            t(
                "Prefer taps when typing in quick succession. Zero turns Flow Tap off.",
                "При быстром наборе отдавать приоритет коротким нажатиям. Ноль отключает Flow Tap.",
            ),
        );
        self.number(
            ui,
            20,
            t("Taps to toggle a layer", "Нажатий для смены слоя"),
            t(
                "How many taps on a Tap Toggle key switch the layer on or off.",
                "Сколько раз нажать клавишу Tap Toggle, чтобы включить или выключить слой.",
            ),
        );
    }

    fn combinations(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        for (id,label,tip) in [
            (22,t("On another key’s release","При отпускании другой клавиши"),t(
                "Treat the first key as held if another key is pressed and released while it is down (Permissive Hold).",
                "Считать первую клавишу удерживаемой, если за это время нажали и отпустили вторую (Permissive Hold).")),
            (23,t("On another key’s press","При нажатии другой клавиши"),t(
                "Treat the first key as held as soon as another key goes down (Hold on Other Key Press).",
                "Считать первую клавишу удерживаемой сразу при нажатии второй (Hold on Other Key Press).")),
            (24,t("Tap when used alone","Короткое нажатие в одиночку"),t(
                "Send a tap on release after a long hold if no other key was used (Retro Tapping).",
                "При отпускании после долгого удержания отправить короткое нажатие, если другие клавиши не нажимали (Retro Tapping).")),
            (26,t("Same hand prefers taps","Набор одной рукой"),t(
                "Prefer a tap when both keys are on the same side of the keyboard (Chordal Hold).",
                "Если обе клавиши на одной стороне клавиатуры, отдавать приоритет короткому нажатию (Chordal Hold).")),
        ] { self.flag(ui,id,1,label,tip); }
    }

    fn mouse(&mut self, ui: &mut egui::Ui, wheel: bool) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        let start = if wheel { 14 } else { 9 };
        self.number(
            ui,
            start,
            t("Delay before repeat", "Задержка до повтора"),
            t(
                "Time from the first movement to the first repeat while holding a mouse key.",
                "Время от первого движения до повтора при удержании клавиши мыши.",
            ),
        );
        self.number(
            ui,
            start + 1,
            t("Repeat interval", "Интервал повтора"),
            t(
                "Time between subsequent movements. A shorter interval gives more frequent steps.",
                "Время между последующими движениями. Чем короче интервал, тем чаще шаги.",
            ),
        );
        if !wheel {
            self.number(
                ui,
                11,
                t("Step size", "Шаг указателя"),
                t(
                    "Base distance moved with one press of a direction key.",
                    "На сколько сдвигается указатель при одном нажатии клавиши направления.",
                ),
            );
        }
        let max_speed = if wheel { 16 } else { 12 };
        self.number(
            ui,
            max_speed,
            t("Maximum speed", "Максимальная скорость"),
            t(
                "Step multiplier at full acceleration.",
                "Во сколько раз увеличивается шаг при полном разгоне.",
            ),
        );
        self.number(
            ui,
            max_speed + 1,
            t("Repeats to full speed", "Повторов до разгона"),
            t(
                "Number of repeat steps to reach maximum speed.",
                "За сколько повторов достигается максимальная скорость.",
            ),
        );
    }

    fn magic(&mut self, ui: &mut egui::Ui, modifiers: bool) {
        let lang = self.language;
        let t = |en, ru| text(lang, en, ru);
        let swap = t(
            "Swap the functions of the two keys.",
            "Поменять функции двух клавиш местами.",
        );
        if modifiers {
            for (bit, label) in [
                (4, t("Left Alt ↔ Win", "Левые Alt ↔ Win")),
                (8, t("Right Alt ↔ Win", "Правые Alt ↔ Win")),
                (256, t("Left Ctrl ↔ Win", "Левые Ctrl ↔ Win")),
                (512, t("Right Ctrl ↔ Win", "Правые Ctrl ↔ Win")),
            ] {
                self.flag(ui, 21, bit, label, swap);
            }
            self.flag(
                ui,
                21,
                16,
                t("Disable Win / Command", "Отключить Win / Command"),
                t(
                    "Ignore the Windows or Command modifier while typing.",
                    "Игнорировать модификатор Win или Command при наборе.",
                ),
            );
        } else {
            self.flag(
                ui,
                21,
                1,
                t("Left Ctrl ↔ Caps Lock", "Левый Ctrl ↔ Caps Lock"),
                swap,
            );
            self.flag(
                ui,
                21,
                2,
                t("Caps Lock acts as Ctrl", "Caps Lock работает как Ctrl"),
                t(
                    "Use Caps Lock as an extra left Ctrl.",
                    "Использовать Caps Lock как дополнительный левый Ctrl.",
                ),
            );
            self.flag(
                ui,
                21,
                32,
                "Esc ↔ `",
                t(
                    "Swap Escape with the grave accent key.",
                    "Поменять местами Esc и клавишу обратной кавычки.",
                ),
            );
            self.flag(ui, 21, 64, "\\ ↔ Backspace", swap);
            self.flag(ui,21,128,t("All simultaneous keys (NKRO)","Все одновременные нажатия (NKRO)"),t(
                "Report more than six keys at once when the computer supports NKRO.",
                "Передавать больше шести одновременных нажатий, если компьютер поддерживает NKRO."));
        }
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
        self.number(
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
        if self.query.is_empty() {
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
        }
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
        if search_matches(&self.query, t("Caps Word language", "Язык Caps Word"), t("Which characters extend an uppercase word. This does not change the computer’s input language.", "Какие символы продолжают слово, набранное заглавными буквами. Язык ввода на компьютере остаётся прежним.")) {
        if let Ok(value) = self.draft.get(storage::CAPS_WORD_LANGUAGE) {
            self.matches += 1;
            let labels = [
                t("English", "Английский").to_owned(),
                t("Russian", "Русский").to_owned(),
            ];
            let width = self.metrics.value(210.).min(self.width * 0.53);
            setting_row(ui, self.width, self.height, t("Caps Word language","Язык Caps Word"), true, t("Which characters extend an uppercase word. This does not change the computer’s input language.", "Какие символы продолжают слово, набранное заглавными буквами. Язык ввода на компьютере остаётся прежним."), self.language, topic(storage::CAPS_WORD_LANGUAGE, 0), width, |ui| {
                if self.editable {
                    if let Some(selected) = style::settings_segmented_control(ui, "caps_word_language", &labels, usize::from(value), egui::vec2(width, self.metrics.settings_control_height())) {
                        self.draft.set(storage::CAPS_WORD_LANGUAGE, selected as u16).expect("valid Caps Word language");
                        self.edits.changed = true;
                    }
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(&labels[usize::from(value)]);
                    });
                }
            });
        }
        }
        if self.query.is_empty() {
            style::settings_list_group_heading(
                ui,
                self.width,
                self.metrics.value(38.).min(self.height),
                t(
                    "Grave Escape · Keep Esc with",
                    "Grave Escape · Сохранять Esc при нажатии",
                ),
            );
        }
        for (bit, label) in [(1, "Alt"), (2, "Ctrl"), (4, "Win / Command"), (8, "Shift")] {
            self.flag(ui, 1, bit, label, t("Send Esc instead of the grave accent when this modifier is held.", "Когда модификатор зажат, клавиша Grave Escape отправляет Esc вместо обратной кавычки."));
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    language: Language,
    draft: &mut KeyboardSettings,
    editable: bool,
    tab: SettingsTab,
) -> Edits {
    let t = |en, ru| text(language, en, ru);
    let (page, labels) = match tab {
        SettingsTab::MouseKeys => (
            "ak820_mouse_group",
            vec![t("Pointer", "Указатель"), t("Scrolling", "Прокрутка")],
        ),
        SettingsTab::Magic => (
            "ak820_magic_group",
            vec![t("Keys", "Клавиши"), t("Modifiers", "Модификаторы")],
        ),
        _ => (
            "ak820_key_behavior_group",
            vec![
                t("Timing", "Интервалы"),
                t("Tap or hold", "Удержание"),
                "Auto Shift",
                t("Esc and Caps", "Esc и Caps"),
                t("Layers", "Слои"),
            ],
        ),
    };
    let search_id = egui::Id::unique((page, "search"));
    let mut query = ui
        .data(|d| d.get_temp::<String>(search_id))
        .unwrap_or_default();
    let labels: Vec<_> = labels.into_iter().map(str::to_owned).collect();
    let id = egui::Id::unique(page);
    let mut group = ui
        .data(|d| d.get_temp::<usize>(id))
        .unwrap_or_default()
        .min(labels.len() - 1);
    let metrics = ResponsiveMetrics::from_ctx(ui.ctx());
    let width = style::settings_page_list_width(ui).min(ui.available_width());
    let viewport = style::ResponsiveViewport::from_ctx(ui.ctx());
    let search = |ui: &mut egui::Ui, query: &mut String, space: f32| {
        ui.add(
            egui::TextEdit::singleline(query)
                .id(search_id)
                .desired_width(space.max(1.))
                .hint_text(t("Search settings…", "Поиск настроек…")),
        );
    };
    let choose = |ui: &mut egui::Ui, space: f32| {
        let mut selected = group;
        egui::ComboBox::from_id_salt(id)
            .selected_text(&labels[group])
            .width(space)
            .truncate()
            .show_ui(ui, |ui| {
                for (index, label) in labels.iter().enumerate() {
                    ui.selectable_value(&mut selected, index, label);
                }
            });
        (selected != group).then_some(selected)
    };
    let selected = if viewport.short() && width >= 300. {
        ui.horizontal(|ui| {
            let group_width = (width * 0.46).min(metrics.value(260.));
            search(ui, &mut query, width - group_width - ui.spacing().item_spacing.x - 12.);
            choose(ui, group_width)
        }).inner
    } else {
        search(ui, &mut query, width.min(280.));
        if viewport.narrow() {
            choose(ui, width.min(metrics.value(510.)))
        } else {
            style::settings_segmented_control(
                ui, id, &labels, group,
                egui::vec2(width.min(metrics.value(510.)), metrics.settings_control_height()),
            )
        }
    };
    if let Some(selected) = selected {
        group = selected;
        query.clear();
        ui.data_mut(|d| d.insert_temp(id, group));
    }
    ui.data_mut(|d| d.insert_temp(search_id, query.clone()));
    let query = query.trim().to_lowercase();
    ui.add_space(metrics.value(if viewport.short() { 2. } else { 10. }));
    let spacing = ui.spacing().item_spacing.y;
    let available = ui.available_height() - metrics.value(6.);
    // Use two columns for longer sections in short windows.
    let split = available < metrics.value(38.) + 8. * metrics.value(32.) + 9. * spacing
        && width >= metrics.value(500.);
    let (count, heading) = match (tab, group) {
        (SettingsTab::MouseKeys, _) | (SettingsTab::Magic, _) => (5., 0.),
        (_, 1) if split => (4., 0.),
        (_, 1) => (8., 0.),
        (_, 2) if split => (5., metrics.value(26.) + spacing),
        (_, 2) => (8., metrics.value(64.) + spacing),
        (_, 3) => (5., metrics.value(38.) + spacing),
        (_, 4) => (4., metrics.value(38.) + spacing),
        _ => (4., 0.),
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
        query,
        matches: 0,
        edits: Edits::default(),
    };
    ui.vertical_centered(|ui| {
        ui.set_max_width(width);
        egui::ScrollArea::vertical()
            .id_salt((id, group))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                rows.width = width.min(ui.available_width());
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    if !rows.query.is_empty() {
                        match tab {
                            SettingsTab::MouseKeys => {
                                rows.mouse(ui, false);
                                rows.mouse(ui, true);
                            }
                            SettingsTab::Magic => {
                                rows.magic(ui, false);
                                rows.magic(ui, true);
                            }
                            _ => {
                                rows.timings(ui);
                                rows.tapping(ui);
                                rows.combinations(ui);
                                rows.auto_shift(ui);
                                rows.auto_shift_keys(ui);
                                rows.special(ui);
                                rows.layers(ui);
                            }
                        }
                        if rows.matches == 0 {
                            ui.label(t("No matching settings", "Настройки не найдены"));
                        }
                    } else {
                        if !matches!(tab, SettingsTab::MouseKeys | SettingsTab::Magic) && group == 2 {
                            if let (Ok(flags), Ok(timeout)) = (rows.draft.get(3), rows.draft.get(4)) {
                                auto_shift_guide(ui, language, flags, timeout);
                            }
                        }
                        match (tab, group) {
                            (SettingsTab::MouseKeys, _) => rows.mouse(ui, group == 1),
                            (SettingsTab::Magic, _) => rows.magic(ui, group == 1),
                            (_, 1 | 2) if split => {
                                ui.spacing_mut().item_spacing.x = metrics.value(28.);
                                ui.columns(2, |columns| {
                                    rows.width = columns[0].available_width();
                                    if group == 1 {
                                        rows.tapping(&mut columns[0]);
                                    } else {
                                        rows.auto_shift(&mut columns[0]);
                                    }
                                    rows.width = columns[1].available_width();
                                    if group == 1 {
                                        rows.combinations(&mut columns[1]);
                                    } else {
                                        rows.auto_shift_keys(&mut columns[1]);
                                    }
                                });
                            }
                            (_, 1) => {
                                rows.tapping(ui);
                                rows.combinations(ui);
                            }
                            (_, 2) => {
                                rows.auto_shift(ui);
                                rows.auto_shift_keys(ui);
                            }
                            (_, 3) => rows.special(ui),
                            (_, 4) => rows.layers(ui),
                            _ => rows.timings(ui),
                        }
                    }
                });
            });
    });
    rows.edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_shift_example_respects_threshold_and_exclusions() {
        for (key, exclude) in [(ExampleKey::Letter, 16), (ExampleKey::Number, 8), (ExampleKey::Symbol, 4)] {
            assert!(!key.shifted(1, 175, 174));
            assert!(key.shifted(1, 175, 175));
            assert!(key.shifted(1, 0, 0));
            assert!(!key.shifted(0, 0, 500));
            assert!(!key.shifted(1 | exclude, 0, 500));
            assert!(key.shifted(1 | (28 ^ exclude), 0, 500));
        }
    }

    #[test]
    fn auto_shift_guide_renders_in_both_languages() {
        use egui_kittest::{kittest::Queryable, Harness};
        for language in [Language::English, Language::Russian] {
            let mut h = Harness::builder().with_context_setup(crate::install_editor_fonts)
                .with_size(egui::vec2(400., 250.)).build_ui(|ui| {
                egui::ScrollArea::vertical().show(ui, |ui| auto_shift_guide(ui, language, 1, 75));
            });
            h.run();
            h.get_by_label_contains("Auto Shift").click();
            h.run();
            h.set_size(egui::vec2(640., 420.));
            h.run();
            h.get_by_label_contains("Shift + A");
            h.get_by_label("1").click();
            h.run();
            h.get_by_label_contains("Shift + 1");
        }
    }

    #[test]
    fn search_matches_localized_words_and_requires_all_terms() {
        assert!(search_matches("интервал комбо", "Интервал комбо", ""));
        assert!(search_matches(
            "combo interval",
            "Combo interval",
            "Press keys"
        ));
        assert!(!search_matches(
            "combo mouse",
            "Combo interval",
            "Press keys"
        ));
    }

    #[test]
    fn every_setting_opens_an_existing_local_article() {
        for language in [Language::English, Language::Russian] {
            let topics = crate::ak820_help::topics(language);
            assert_eq!(storage::SETTING_IDS.len(), 30);
            for &id in storage::SETTING_IDS {
                for bit in [0, 1, 2, 4, 8, 16, 32, 64, 128, 256, 512] {
                    let section = topic(id, bit);
                    assert!(
                        topics.iter().any(|entry| entry.id == section),
                        "{id} {bit} {section}"
                    );
                }
            }
        }
    }
}
