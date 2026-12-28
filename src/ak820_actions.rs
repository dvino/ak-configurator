//! Device-specific names for compact controls. Several numbers mean
//! something else on generic Vial keyboards. Never change Entropy's table.
use crate::i18n::Language;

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

pub(crate) const CONTROLS: &[Control] = &[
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

pub(crate) fn control(value: u16) -> Option<&'static Control> {
    if value < 0x7c13 && value != 0x5221 {
        return None;
    }
    CONTROLS.iter().find(|c| c.code == value)
}
