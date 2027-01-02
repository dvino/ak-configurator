//! Additional keyboard-page usages in the pinned AK820 header.
//! A host may ignore an unfamiliar usage even when firmware accepts it.
use super::Control;

const fn usage(
    code: u16,
    name: &'static str,
    caption: &'static str,
    en: &'static str,
    ru: &'static str,
) -> Control {
    Control {
        code,
        name,
        en: (caption, en),
        ru: (caption, ru),
    }
}

#[rustfmt::skip]
pub(crate) const ADDITIONAL: &[Control] = &[
    usage(0x66, "KC_KB_POWER", "KB Power", "Keyboard Power (HID keyboard usage)", "Питание (клавиатурный код HID)"),
    usage(0x76, "KC_MENU", "Menu", "Keyboard Menu", "Меню клавиатуры"),
    usage(0x7f, "KC_KB_MUTE", "KB Mute", "Mute (HID keyboard usage)", "Выключить звук (клавиатурный код HID)"),
    usage(0x80, "KC_KB_VOLUME_UP", "KB Vol+", "Volume up (HID keyboard usage)", "Громче (клавиатурный код HID)"),
    usage(0x81, "KC_KB_VOLUME_DOWN", "KB Vol−", "Volume down (HID keyboard usage)", "Тише (клавиатурный код HID)"),
    usage(0x82, "KC_LOCKING_CAPS_LOCK", "Lock Caps", "Locking Caps Lock switch", "Фиксируемый переключатель Caps Lock"),
    usage(0x83, "KC_LOCKING_NUM_LOCK", "Lock Num", "Locking Num Lock switch", "Фиксируемый переключатель Num Lock"),
    usage(0x84, "KC_LOCKING_SCROLL_LOCK", "Lock Scr", "Locking Scroll Lock switch", "Фиксируемый переключатель Scroll Lock"),
    usage(0x86, "KC_KP_EQUAL_AS400", "KP =", "Keypad Equal on AS/400", "Знак равенства на цифровом блоке AS/400"),
    usage(0x8d, "KC_INTERNATIONAL_7", "Intl 7", "International 7", "Национальная клавиша 7"),
    usage(0x8e, "KC_INTERNATIONAL_8", "Intl 8", "International 8", "Национальная клавиша 8"),
    usage(0x8f, "KC_INTERNATIONAL_9", "Intl 9", "International 9", "Национальная клавиша 9"),
    usage(0x95, "KC_LANGUAGE_6", "Lang 6", "Language 6", "Языковая клавиша 6"),
    usage(0x96, "KC_LANGUAGE_7", "Lang 7", "Language 7", "Языковая клавиша 7"),
    usage(0x97, "KC_LANGUAGE_8", "Lang 8", "Language 8", "Языковая клавиша 8"),
    usage(0x98, "KC_LANGUAGE_9", "Lang 9", "Language 9", "Языковая клавиша 9"),
    usage(0x99, "KC_ALTERNATE_ERASE", "Alt Erase", "Alternate Erase", "Альтернативное стирание"),
    usage(0x9a, "KC_SYSTEM_REQUEST", "SysRq", "System Request", "Системный запрос"),
    usage(0x9b, "KC_CANCEL", "Cancel", "Cancel", "Отмена"),
    usage(0x9c, "KC_CLEAR", "Clear", "Clear", "Очистка"),
    usage(0x9d, "KC_PRIOR", "Prior", "Prior", "Предыдущий элемент (Prior)"),
    usage(0x9e, "KC_RETURN", "Return", "Return (HID usage 0x9E)", "Возврат (код HID 0x9E)"),
    usage(0x9f, "KC_SEPARATOR", "Separator", "Separator", "Разделитель"),
    usage(0xa0, "KC_OUT", "Out", "Keyboard Out", "Клавиша Out"),
    usage(0xa1, "KC_OPER", "Oper", "Keyboard Oper", "Клавиша Oper"),
    usage(0xa2, "KC_CLEAR_AGAIN", "Clear ×2", "Clear Again", "Повторная очистка"),
    usage(0xa3, "KC_CRSEL", "CrSel", "CrSel / Props", "Выбор курсором (CrSel / Props)"),
    usage(0xa4, "KC_EXSEL", "ExSel", "ExSel", "Расширенное выделение (ExSel)"),
];
