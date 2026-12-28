//! Search the same key names and assignment rules used by the desktop.
use crate::ak820::ImageContract;
use crate::ak820_typed_storage::{KeyOverride, TapDance};
use crate::app::ak820_profile::KeycodeSource;
use crate::i18n::{tr_text, Language};
use crate::keycode::{find_keycode, keycode_label, keycode_tooltip};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

#[derive(Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Target {
    #[default]
    Key,
    Encoder,
    MacroTap,
    MacroDown,
    MacroUp,
    ComboInput,
    ComboOutput,
    AltRepeat,
    TapDance,
    OverrideTrigger,
    OverrideReplacement,
}

impl Target {
    fn accepts(self, code: u16) -> bool {
        let image = ImageContract::Beta7;
        let source = match self {
            Self::Key => KeycodeSource::Matrix,
            Self::Encoder => KeycodeSource::Encoder,
            Self::MacroTap => KeycodeSource::MacroTap,
            Self::MacroDown => KeycodeSource::MacroDown,
            Self::MacroUp => KeycodeSource::MacroUp,
            Self::ComboInput | Self::OverrideTrigger => return (4..=0xa4).contains(&code),
            Self::ComboOutput => return image.valid_combo([4, 5, 0, 0], code),
            Self::AltRepeat => return crate::ak820_storage::alt_code(code),
            Self::TapDance => {
                return TapDance {
                    outputs: [code, 0, 0, 0],
                    term: 0,
                }
                .encode_current()
                .is_ok()
            }
            Self::OverrideReplacement => {
                return KeyOverride {
                    trigger: 4,
                    replacement: code,
                    layers: 1,
                    options: 1,
                    ..Default::default()
                }
                .encode_current()
                .is_ok()
            }
        };
        // A zero byte terminates a macro slot and cannot be a macro event.
        (code != 0 || !matches!(self, Self::MacroTap | Self::MacroDown | Self::MacroUp))
            && image.assignable(code, source)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    /// Which editor will use the code. Defaults to a physical key.
    #[serde(default)]
    target: Target,
    /// English or Russian words, QMK name or hexadecimal code beginning with 0x.
    #[serde(default)]
    query: String,
    /// Restrict results to one numeric binding.
    keycode: Option<u16>,
    #[serde(default)]
    offset: usize,
    /// Page size, 1 to 48. Defaults to 16.
    limit: Option<usize>,
}

struct Entry {
    value: u16,
    name: Option<&'static str>,
    label: String,
    detail: String,
    detail_ru: String,
    search: String,
}

impl Entry {
    fn new(value: u16) -> Self {
        let (name, label, detail, detail_ru) =
            if let Some(action) = crate::ak820_actions::control(value) {
                let (label, en) = action.words(Language::English);
                (
                    Some(action.name),
                    label.to_owned(),
                    en.to_owned(),
                    action.words(Language::Russian).1.to_owned(),
                )
            } else {
                let name = find_keycode(value).map(|key| key.name);
                let detail = keycode_tooltip(value, &[], &[]);
                let detail_ru = tr_text(Language::Russian, &detail);
                (name, keycode_label(value), detail, detail_ru)
            };
        let label = label.replace('\n', " ");
        let search =
            format!("{} {label} {detail} {detail_ru}", name.unwrap_or_default()).to_lowercase();
        Self {
            value,
            name,
            label,
            detail,
            detail_ru,
            search,
        }
    }

    fn rank(&self, query: &str) -> u8 {
        if query.is_empty() || self.name.is_some_and(|s| s.eq_ignore_ascii_case(query)) {
            0
        } else if self.label.eq_ignore_ascii_case(query)
            || self.detail.eq_ignore_ascii_case(query)
            || self.detail_ru.to_lowercase() == query
        {
            1
        } else if self.name.is_some() {
            2
        } else {
            3
        }
    }

    fn json(&self) -> Value {
        json!({"keycode":self.value,"hex":format!("0x{:04X}",self.value),
            "name":self.name,"label":self.label,"description":self.detail,"description_ru":self.detail_ru})
    }
}

fn candidates() -> &'static [Entry] {
    static TABLE: OnceLock<Vec<Entry>> = OnceLock::new();
    TABLE.get_or_init(|| {
        // Build the union of destination domains, not just physical keys:
        // generated outputs and Alternate Repeat have different rules.
        (0..=u16::MAX)
            .filter(|&value| {
                [
                    Target::Key,
                    Target::Encoder,
                    Target::MacroTap,
                    Target::MacroDown,
                    Target::MacroUp,
                    Target::ComboInput,
                    Target::ComboOutput,
                    Target::AltRepeat,
                    Target::TapDance,
                    Target::OverrideTrigger,
                    Target::OverrideReplacement,
                ]
                .into_iter()
                .any(|target| target.accepts(value))
            })
            .map(Entry::new)
            .collect()
    })
}

pub(super) fn search(request: Request) -> Result<Value, &'static str> {
    let limit = request.limit.unwrap_or(16);
    if request.query.len() > 160 || !(1..=48).contains(&limit) {
        return Err("Use a query of up to 160 bytes and a limit of 1 to 48");
    }
    let query = request.query.trim().to_lowercase();
    let mut exact = request.keycode;
    if let Some(hex) = query.strip_prefix("0x") {
        if hex.len() > 4 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Expected a hexadecimal keycode");
        }
        let value = u16::from_str_radix(hex, 16).map_err(|_| "Expected a hexadecimal keycode")?;
        if exact.is_some_and(|code| code != value) {
            return Err("The numeric and hexadecimal codes differ");
        }
        exact = Some(value);
    }
    let words: Vec<_> = query.split_whitespace().collect();
    let mut rows: Vec<_> = candidates()
        .iter()
        .filter(|entry| exact.is_none_or(|value| entry.value == value))
        .filter(|entry| {
            query.starts_with("0x") || words.iter().all(|word| entry.search.contains(word))
        })
        .filter(|entry| request.target.accepts(entry.value))
        .collect();
    if !query.is_empty() {
        rows.sort_by_cached_key(|entry| (entry.rank(&query), entry.value));
    }
    let total = rows.len();
    if request.offset > total {
        return Err("Offset exceeds the number of matching bindings");
    }
    let end = (request.offset + limit).min(total);
    let entries: Vec<_> = rows[request.offset..end]
        .iter()
        .map(|row| row.json())
        .collect();
    Ok(
        json!({"target":request.target,"offset":request.offset,"total":total,"next":(end < total).then_some(end),"entries":entries}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(value: Value) -> Value {
        search(serde_json::from_value(value).unwrap()).unwrap()
    }
    #[test]
    fn exact_names_and_translations_match_the_desktop() {
        for query in ["KC_VOLU", "Volume up", "громкость выше", "0xA9"] {
            assert_eq!(
                find(json!({"query":query}))["entries"][0]["keycode"],
                0xa9,
                "{query}"
            );
        }
        for action in crate::ak820_actions::CONTROLS {
            let row = &find(json!({"query":action.name}))["entries"][0];
            assert_eq!(row["keycode"], action.code);
            assert_eq!(row["description_ru"], action.words(Language::Russian).1);
        }
        assert_eq!(find(json!({"query":"QK_MAKE"}))["total"], 0);
        assert_eq!(
            find(json!({"keycode":0x7c14}))["entries"][0]["name"],
            "AS_OFF"
        );
    }
    #[test]
    fn destination_filters_and_paging_do_not_offer_unavailable_codes() {
        for (target, keycode, count) in [
            ("key", 0x7c00, 0),
            ("key", 0x7c03, 0),
            ("key", 0x7c58, 1),
            ("encoder", 0x7c58, 0),
            ("encoder", 0x5700, 1),
            ("encoder", 0x5707, 1),
            ("encoder", 0x5708, 0),
            ("macro_tap", 0x5700, 0),
            ("combo_output", 0xa9, 1),
            ("combo_input", 0xa9, 0),
            ("tap_dance", 0xe1, 1),
            ("tap_dance", 0x5221, 1),
            ("tap_dance", 0x7c73, 1),
            ("tap_dance", 0xa9, 1),
            ("alt_repeat", 0x104, 1),
            ("alt_repeat", 0x4FA4, 1),
            ("key", 0x4FA4, 0),
            ("alt_repeat", 0x4FA5, 0),
            ("alt_repeat", 0x5221, 0),
            ("combo_output", 0x5265, 1),
            ("key", 0x7c5a, 1),
            ("encoder", 0x7c5b, 1),
            ("macro_tap", 0x7c5a, 0),
            ("override_replacement", 0xe1, 0),
            ("macro_down", 0x7c5e, 0),
            ("macro_tap", 0x7c5e, 1),
        ] {
            assert_eq!(
                find(json!({"target":target,"keycode":keycode}))["total"],
                count,
                "{target} {keycode:04x}"
            );
        }
        let first = find(json!({"target":"encoder","limit":1}));
        let second = find(json!({"target":"encoder","limit":1,"offset":first["next"]}));
        assert_ne!(first["entries"], second["entries"]);
        for request in [
            json!({"query":"0x"}),
            json!({"query":"0xFFFFF"}),
            json!({"offset":999999}),
            json!({"limit":49}),
            json!({"limit":0}),
        ] {
            assert!(search(serde_json::from_value(request).unwrap()).is_err());
        }
    }

    #[test]
    fn discovery_contains_every_accepted_destination_code() {
        let entries = candidates();
        for target in [
            Target::Key,
            Target::Encoder,
            Target::MacroTap,
            Target::MacroDown,
            Target::MacroUp,
            Target::ComboInput,
            Target::ComboOutput,
            Target::AltRepeat,
            Target::TapDance,
            Target::OverrideTrigger,
            Target::OverrideReplacement,
        ] {
            for value in 0..=u16::MAX {
                if target.accepts(value) {
                    assert!(
                        entries
                            .binary_search_by_key(&value, |entry| entry.value)
                            .is_ok(),
                        "missing {value:04x} for {}",
                        serde_json::to_string(&target).unwrap()
                    );
                }
            }
        }
    }
}
