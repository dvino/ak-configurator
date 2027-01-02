//! Device-specific names for compact controls. Several numbers mean
//! something else on generic Vial keyboards. Never change Entropy's table.
use crate::i18n::Language;

mod labels;
mod usages;
pub(crate) use usages::ADDITIONAL;
pub(crate) use labels::{description, label, layer_hint, modifier_chord, one_shot_hint};

pub(crate) struct Control {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    en: (&'static str, &'static str),
    ru: (&'static str, &'static str),
}

impl Control {
    pub(crate) fn words(&self, language: Language) -> (&'static str, &'static str) {
        match language {
            Language::English => self.en,
            Language::Russian => self.ru,
        }
    }
}

const CONTROLS: &[Control] = &[
    Control {
        code: 0x7c16, name: "QK_GESC",
        en: ("Esc\n~", "Grave/Escape sends Esc, or a grave accent with Shift or GUI. Settings can force Esc for selected modifiers."),
        ru: ("Esc\n~", "Grave/Escape отправляет Esc, а с Shift или GUI — обратную кавычку. В настройках можно выбрать модификаторы, с которыми всегда срабатывает Esc."),
    },
    Control {
        code: 0x7c58, name: "QK_LEAD",
        en: ("Leader", "After Leader, press 1–9, 0, A–F, a keypad digit or F1–F16 to run a saved macro. The default timeout is 300 ms."),
        ru: ("Leader", "После Leader нажмите 1–9, 0, A–F, цифру на цифровом блоке или F1–F16 для запуска сохранённого макроса. По умолчанию на выбор даётся 300 мс."),
    },
    Control {
        code: 0x7c77, name: "TL_LOWR",
        en: ("Tri\nLower", "Hold Tri-layer Lower to activate layer 1. Hold Lower and Upper together to activate layer 3 with the default mapping."),
        ru: ("Три слоя\nНижний", "Удерживайте Lower, чтобы включить слой 1. По умолчанию совместное удержание Lower и Upper включает слой 3."),
    },
    Control {
        code: 0x7c78, name: "TL_UPPR",
        en: ("Tri\nUpper", "Hold Tri-layer Upper to activate layer 2. Hold Lower and Upper together to activate layer 3 with the default mapping."),
        ru: ("Три слоя\nВерхний", "Удерживайте Upper, чтобы включить слой 2. По умолчанию совместное удержание Lower и Upper включает слой 3."),
    },
    Control {
        code: 0x5221, name: "MO(1)",
        en: ("Fn", "Fn · Hold to activate layer 1 (MO(1))"),
        ru: ("Fn", "Fn · Включает слой 1, пока клавиша нажата (MO(1))"),
    },
    Control {
        code: 0x7c13, name: "AS_ON",
        en: ("AutoShift\nOn", "Enable Auto Shift for this session"),
        ru: ("AutoShift\nВкл", "Включить Auto Shift до перезапуска клавиатуры"),
    },
    Control {
        code: 0x7c14, name: "AS_OFF",
        en: ("AutoShift\nOff", "Disable Auto Shift for this session"),
        ru: ("AutoShift\nВыкл", "Выключить Auto Shift до перезапуска клавиатуры"),
    },
    Control {
        code: 0x7c15, name: "AS_TOGG",
        en: ("Auto\nShift", "Toggle Auto Shift for this session"),
        ru: ("Auto\nShift", "Переключить Auto Shift до перезапуска клавиатуры"),
    },
    Control {
        code: 0x7c50, name: "CM_ON",
        en: ("Combo\nOn", "Enable combos"),
        ru: ("Комбо\nВкл", "Включить комбо"),
    },
    Control {
        code: 0x7c51, name: "CM_OFF",
        en: ("Combo\nOff", "Disable combos"),
        ru: ("Комбо\nВыкл", "Выключить комбо"),
    },
    Control {
        code: 0x7c52, name: "CM_TOGG",
        en: ("Combo\nToggle", "Toggle combos"),
        ru: ("Комбо\nВкл/выкл", "Переключить комбо"),
    },
    Control {
        code: 0x7c5a, name: "OS_ON",
        en: ("One Shot\nOn","Enable One Shot modifiers and layers"),
        ru: ("One Shot\nВкл","Включить одноразовые модификаторы и слои"),
    },
    Control {
        code: 0x7c5b, name: "OS_OFF",
        en: ("One Shot\nOff","Disable One Shot modifiers and layers"),
        ru: ("One Shot\nВыкл","Отключить одноразовые модификаторы и слои"),
    },
    Control {
        code: 0x7c5c, name: "OS_TOGG",
        en: ("One Shot\nToggle","Toggle One Shot modifiers and layers"),
        ru: ("One Shot\nВкл/выкл","Переключить одноразовые модификаторы и слои"),
    },
    Control {
        code: 0x7c5d, name: "KO_TOGG",
        en: ("Override\nToggle", "Toggle Key Overrides"),
        ru: ("Замены\nВкл/выкл", "Переключить переопределения клавиш"),
    },
    Control {
        code: 0x7c5e, name: "KO_ON",
        en: ("Override\nOn", "Enable Key Overrides"),
        ru: ("Замены\nВкл", "Включить переопределения клавиш"),
    },
    Control {
        code: 0x7c5f, name: "KO_OFF",
        en: ("Override\nOff", "Disable Key Overrides"),
        ru: ("Замены\nВыкл", "Выключить переопределения клавиш"),
    },
    Control {
        code: 0x7e00, name: "QK_KB_0",
        en: ("Caps\nEN", "Use English Caps Word rules. The input language stays unchanged."),
        ru: ("Caps\nEN", "Выбрать английские правила Caps Word. Язык ввода останется прежним."),
    },
    Control {
        code: 0x7e01, name: "QK_KB_1",
        en: ("Caps\nRU", "Use Russian Caps Word rules. The input language stays unchanged."),
        ru: ("Caps\nRU", "Выбрать русские правила Caps Word. Язык ввода останется прежним."),
    },
    Control {
        code: 0x7e02, name: "QK_KB_2",
        en: ("Caps\nEN/RU", "Switch Caps Word between English and Russian. The input language stays unchanged."),
        ru: ("Caps\nEN/RU", "Переключить правила Caps Word между русским и английским. Язык ввода останется прежним."),
    },
];

const EXPANDED: &[Control] = &[
    Control {
        code: 0x7c10, name: "AS_DOWN",
        en: ("AutoShift\n−", "Decrease the Auto Shift timeout"),
        ru: ("AutoShift\n−", "Уменьшить задержку Auto Shift"),
    },
    Control {
        code: 0x7c11, name: "AS_UP",
        en: ("AutoShift\n+", "Increase the Auto Shift timeout"),
        ru: ("AutoShift\n+", "Увеличить задержку Auto Shift"),
    },
    Control {
        code: 0x7c12, name: "AS_RPT",
        en: ("AutoShift\nPrint", "Type the current Auto Shift timeout in the active window"),
        ru: ("AutoShift\nПечать", "Напечатать текущую задержку Auto Shift в активном окне"),
    },
    Control {
        code: 0x7c70, name: "DT_PRNT",
        en: ("Tap term\nPrint", "Type the current tapping term in the active window"),
        ru: ("Порог\nПечать", "Напечатать текущий порог удержания в активном окне"),
    },
    Control {
        code: 0x7c71, name: "DT_UP",
        en: ("Tap term\n+", "Increase the tapping term"),
        ru: ("Порог\n+", "Увеличить порог удержания"),
    },
    Control {
        code: 0x7c72, name: "DT_DOWN",
        en: ("Tap term\n−", "Decrease the tapping term"),
        ru: ("Порог\n−", "Уменьшить порог удержания"),
    },
];

// These actions already have a place in Media, Magic or RGB. They must
// not be added again to the general block of special keys.
const ROUTED: &[Control] = &[
    Control {
        code: 0x00bf, name: "KC_CPNL",
        en: ("Control\nPanel", "Open the system control panel"),
        ru: ("Панель\nупр.", "Открыть панель управления системой"),
    },
    Control {
        code: 0x00c0, name: "KC_ASST",
        en: ("Assistant", "Open the system assistant"),
        ru: ("Ассистент", "Вызвать системного ассистента"),
    },
    Control {
        code: 0x00c1, name: "KC_MCTL",
        en: ("Mission\nControl", "Show open windows and spaces in Mission Control"),
        ru: ("Mission\nControl", "Показать открытые окна и рабочие столы в Mission Control"),
    },
    Control {
        code: 0x00c2, name: "KC_LPAD",
        en: ("Launchpad", "Open Launchpad on supported systems"),
        ru: ("Launchpad", "Открыть Launchpad, если система его поддерживает"),
    },
    Control {
        code: 0x7011, name: "NK_ON",
        en: ("NKRO\nOn", "Enable NKRO for this session. Switching releases held keys and cancels pending actions."),
        ru: ("NKRO\nВкл", "Включить NKRO до перезапуска. При переключении клавиатура отпускает нажатые клавиши и отменяет ожидающие действия."),
    },
    Control {
        code: 0x7012, name: "NK_OFF",
        en: ("NKRO\nOff", "Disable NKRO for this session. Switching releases held keys and cancels pending actions."),
        ru: ("NKRO\nВыкл", "Выключить NKRO до перезапуска. При переключении клавиатура отпускает нажатые клавиши и отменяет ожидающие действия."),
    },
    Control {
        code: 0x7013, name: "NK_TOGG",
        en: ("NKRO\nToggle", "Toggle NKRO for this session. Switching releases held keys and cancels pending actions."),
        ru: ("NKRO\nВкл/выкл", "Переключить NKRO до перезапуска. При переключении клавиатура отпускает нажатые клавиши и отменяет ожидающие действия."),
    },
    Control {
        code: 0x782b, name: "RGB_M_P",
        en: ("RGB\nSolid", "Set the RGB matrix to a solid color"),
        ru: ("RGB\nЦвет", "Включить одноцветную подсветку клавиш"),
    },
    Control {
        code: 0x782c, name: "RGB_M_B",
        en: ("RGB\nBreathe", "Set the RGB matrix to the breathing effect"),
        ru: ("RGB\nДыхание", "Включить эффект «Дыхание» на клавишах"),
    },
    Control {
        code: 0x782d, name: "RGB_M_R",
        en: ("RGB\nCycle", "Cycle the RGB matrix colors from left to right"),
        ru: ("RGB\nЦикл", "Включить смену цветов подсветки клавиш слева направо"),
    },
];

impl Control {
    pub(crate) fn aliases(&self) -> &'static str {
        match self.code {
            0x82 => "KC_LCAP",
            0x83 => "KC_LNUM",
            0x84 => "KC_LSCR",
            0x8d => "KC_INT7",
            0x8e => "KC_INT8",
            0x8f => "KC_INT9",
            0x95 => "KC_LNG6",
            0x96 => "KC_LNG7",
            0x97 => "KC_LNG8",
            0x98 => "KC_LNG9",
            0x99 => "KC_ERAS",
            0x9a => "KC_SYRQ",
            0x9b => "KC_CNCL",
            0x9c => "KC_CLR",
            0x9d => "KC_PRIR",
            0x9e => "KC_RETN",
            0x9f => "KC_SEPR",
            0xa2 => "KC_CLAG",
            0xa3 => "KC_CRSL",
            0xa4 => "KC_EXSL",
            0x00bf => "KC_CONTROL_PANEL",
            0x00c0 => "KC_ASSISTANT",
            0x00c1 => "KC_MISSION_CONTROL",
            0x00c2 => "KC_LAUNCHPAD",
            0x7011 => "QK_MAGIC_NKRO_ON",
            0x7012 => "QK_MAGIC_NKRO_OFF",
            0x7013 => "QK_MAGIC_TOGGLE_NKRO",
            0x782b => "RGB_MODE_PLAIN RGB_MATRIX_SOLID_COLOR",
            0x782c => "RGB_MODE_BREATHE RGB_MATRIX_BREATHING",
            0x782d => "RGB_MODE_RAINBOW RGB_MATRIX_CYCLE_LEFT_RIGHT",
            0x7c16 => "QK_GRAVE_ESCAPE KC_GESC",
            0x7c58 => "QK_LEADER",
            0x7c77 => "QK_TRI_LAYER_LOWER FN_MO13",
            0x7c78 => "QK_TRI_LAYER_UPPER FN_MO23",
            _ => "",
        }
    }
}

pub(crate) fn controls() -> impl Iterator<Item = &'static Control> {
    let extra = if crate::ak820_current::EXPANDED_ACTIONS { EXPANDED } else { &[] };
    CONTROLS.iter().chain(extra)
}

pub(crate) fn control(value: u16) -> Option<&'static Control> {
    match value {
        0x66 | 0x76 | 0x7f..=0x84 | 0x86 | 0x8d..=0x8f | 0x95..=0xa4 =>
            ADDITIONAL.iter().find(|c| c.code == value),
        0x00bf..=0x00c2 | 0x7011..=0x7013 | 0x782b..=0x782d => ROUTED.iter().find(|c| c.code == value),
        0x5221 | 0x7c10..=0x7e02 => controls().find(|c| c.code == value),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn timing_controls_are_scoped_to_the_pinned_action_set() {
    for action in EXPANDED {
        assert_eq!(control(action.code).is_some(), crate::ak820_current::EXPANDED_ACTIONS);
        assert!(crate::ak820_next::generated_output(action.code));
        assert_ne!(action.words(Language::English).1, action.words(Language::Russian).1);
    }
}
