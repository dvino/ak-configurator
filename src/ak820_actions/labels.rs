//! Text for actions whose meaning depends on the pinned AK820 build.
//! These helpers never decide whether a code may be assigned.
use super::control;
use crate::i18n::Language;
use crate::keycode::{modifier_full_name_from_bits, osm_mod_short_name};

fn localized(language: Language, en: &'static str, ru: &'static str) -> &'static str {
    match language {
        Language::English => en,
        Language::Russian => ru,
    }
}

pub(crate) fn one_shot_hint(language: Language) -> &'static str {
    localized(
        language,
        "Tap for the next key or hold to use while pressed. Timeout and repeated-tap locking are configurable.",
        "Нажмите один раз для следующей клавиши или удерживайте для непрерывного действия. Время ожидания и фиксацию повторными нажатиями можно настроить.",
    )
}

pub(crate) fn layer_hint(base: u16, language: Language) -> Option<&'static str> {
    Some(match base {
        0x5240 => localized(
            language,
            "Change the default layer until restart",
            "Сменить основной слой до перезапуска",
        ),
        0x5280 => one_shot_hint(language),
        0x52c0 => localized(
            language,
            "Hold to activate the layer. Tap the configured number of times to toggle it.",
            "Удерживайте для включения слоя. Чтобы переключить его, нажмите клавишу заданное число раз.",
        ),
        0x52e0 => localized(
            language,
            "Save the default layer. It stays selected after restart.",
            "Сохранить основной слой. Он останется выбранным после перезапуска.",
        ),
        _ => return None,
    })
}

pub(crate) fn modifier_chord(code: u16) -> Option<&'static str> {
    match code {
        0x0700 => Some("KC_MEH"),
        0x0f00 => Some("KC_HYPR"),
        _ => None,
    }
}

fn modifier_label(mask: u16) -> String {
    let name = osm_mod_short_name(mask);
    if mask & 0x10 == 0 {
        name
    } else {
        format!("R{name}")
    }
}

fn modifiers(mask: u16, language: Language) -> String {
    let name = modifier_full_name_from_bits(mask);
    if language == Language::Russian {
        name.replacen("Left ", "Слева · ", 1)
            .replacen("Right ", "Справа · ", 1)
    } else {
        name
    }
}

// The last four consumer usages are displaced in the generic Vial
// table. Also resolve them inside a modifier, mod-tap or layer-tap.
fn media_operand(value: u16) -> Option<&'static super::Control> {
    match (value >> 8, value & 0xff) {
        (1..=0x45, low @ 0xbf..=0xc2) => control(low),
        _ => None,
    }
}

fn modifier_only(value: u16) -> bool {
    value < 0x2000 && value & 0xff == 0 && value & 0x0f00 != 0
}

pub(crate) fn label(value: u16, language: Language) -> Option<String> {
    if let Some(action) = control(value) {
        return Some(action.words(language).0.to_owned());
    }
    if modifier_only(value) {
        return Some(modifier_label(value >> 8));
    }
    if matches!(value, 0x52a1..=0x52af | 0x52b1..=0x52bf) {
        return Some(format!("OSM\n{}", modifier_label(value & 31)));
    }
    let media = media_operand(value)?;
    let part = match value >> 8 {
        0x40..=0x45 => format!("LT {}", (value >> 8) & 15),
        0x20..=0x3f => format!("MT {}", modifier_label((value >> 8) & 31)),
        mask => modifier_label(mask),
    };
    Some(format!("{part}\n{}", media.name.trim_start_matches("KC_")))
}

pub(crate) fn description(value: u16, language: Language, names: &[String]) -> Option<String> {
    if let Some(action) = control(value) {
        return Some(action.words(language).1.to_owned());
    }
    if modifier_only(value) {
        return Some(modifiers(value >> 8, language));
    }
    if matches!(value, 0x52a1..=0x52af | 0x52b1..=0x52bf) {
        let chord = modifiers(value & 31, language);
        return Some(format!("OSM · {chord} · {}", one_shot_hint(language)));
    }
    let number = (value & 31) as usize;
    if number < 6 {
        if let Some(hint) = layer_hint(value & !31, language) {
            let code = crate::keycode::keycode_label(value).replace('\n', " ");
            let name = names
                .get(number)
                .filter(|s| !s.is_empty() && **s != number.to_string());
            return Some(match name {
                Some(name) => format!("{code} · {name} · {hint}"),
                None => format!("{code} · {hint}"),
            });
        }
    }
    let media = media_operand(value)?;
    let action = media.words(language).1;
    let mask = (value >> 8) & 31;
    Some(match value >> 8 {
        0x40..=0x45 => match language {
            Language::English => format!("Hold for layer {mask}. Tap · {action}"),
            Language::Russian => format!("Удерживайте для слоя {mask}. Нажатие · {action}"),
        },
        0x20..=0x3f => match language {
            Language::English => format!("Hold for {}. Tap · {action}", modifiers(mask, language)),
            Language::Russian => format!(
                "Удержание · {}. Нажатие · {action}",
                modifiers(mask, language)
            ),
        },
        _ => format!("{} · {action}", modifiers(mask, language)),
    })
}
