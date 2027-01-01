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

const CONTROLS: &[Control] = &[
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

pub(crate) fn controls() -> impl Iterator<Item = &'static Control> {
    let extra = if crate::ak820_current::EXPANDED_ACTIONS { EXPANDED } else { &[] };
    CONTROLS.iter().chain(extra)
}

pub(crate) fn control(value: u16) -> Option<&'static Control> {
    if value < 0x7c10 && value != 0x5221 {
        return None;
    }
    controls().find(|c| c.code == value)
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
