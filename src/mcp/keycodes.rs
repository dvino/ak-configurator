//! Search the same key names and assignment rules used by the desktop.
use crate::ak820::ImageContract;
use crate::ak820_typed_storage::{KeyOverride, TapDance};
use crate::app::ak820_profile::KeycodeSource;
use crate::i18n::{tr_text, Language};
use crate::keycode::{find_keycode, keycode_label, keycode_tooltip};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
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
        let image = ImageContract::CurrentMain;
        let source = match self {
            Self::Key => KeycodeSource::Matrix,
            Self::Encoder => KeycodeSource::Encoder,
            Self::MacroTap => KeycodeSource::MacroTap,
            Self::MacroDown => KeycodeSource::MacroDown,
            Self::MacroUp => KeycodeSource::MacroUp,
            Self::ComboInput => return crate::ak820_storage::combo_member(code),
            Self::OverrideTrigger => return (4..=0xa4).contains(&code),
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
        use crate::ak820_actions as actions;
        let action = actions::control(value);
        let name = action.map(|a| a.name)
            .or_else(|| actions::modifier_chord(value))
            .or_else(|| find_keycode(value).map(|key| key.name));
        let label = actions::label(value, Language::English)
            .unwrap_or_else(|| keycode_label(value)).replace('\n', " ");
        let detail = actions::description(value, Language::English, &[])
            .unwrap_or_else(|| keycode_tooltip(value, &[], &[]));
        let detail_ru = actions::description(value, Language::Russian, &[])
            .unwrap_or_else(|| tr_text(Language::Russian, &detail));
        let aliases = action.map(|a| a.aliases()).unwrap_or_default();
        let search = format!("{} {aliases} {label} {detail} {detail_ru}", name.unwrap_or_default())
            .to_lowercase();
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

// The worker owns this cache. Codes depend only on the pinned firmware
// contract. Format labels lazily, and retain just one ranked text result.
#[derive(Default)]
pub(super) struct Search {
    domains: HashMap<Target, Vec<u16>>,
    entries: HashMap<u16, Entry>,
    ranked: Option<(Target, String, Vec<u16>)>,
}

fn domain(target: Target) -> Vec<u16> {
    (0..=u16::MAX)
        .filter(|&value| target.accepts(value))
        .collect()
}

impl Search {
    pub(super) fn search(&mut self, request: Request) -> Result<Value, &'static str> {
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
            let value =
                u16::from_str_radix(hex, 16).map_err(|_| "Expected a hexadecimal keycode")?;
            if exact.is_some_and(|code| code != value) {
                return Err("The numeric and hexadecimal codes differ");
            }
            exact = Some(value);
        }
        let target = request.target;
        let direct;
        let rows = if let Some(value) = exact {
            // Numeric and hex requests never need to enumerate a domain.
            direct = Some(value)
                .filter(|&code| target.accepts(code))
                .filter(|&code| {
                    if query.is_empty() || query.starts_with("0x") {
                        return true;
                    }
                    let entry = self.entries.entry(code).or_insert_with(|| Entry::new(code));
                    query
                        .split_whitespace()
                        .all(|word| entry.search.contains(word))
                });
            direct.as_slice()
        } else {
            let codes = self.domains.entry(target).or_insert_with(|| domain(target));
            if query.is_empty() {
                codes.as_slice()
            } else {
                if !self
                    .ranked
                    .as_ref()
                    .is_some_and(|(t, q, _)| *t == target && q == &query)
                {
                    let words: Vec<_> = query.split_whitespace().collect();
                    // Codes are ascending, so stable buckets preserve the numeric tie break.
                    let mut ranks: [Vec<u16>; 4] = Default::default();
                    for &code in codes.iter() {
                        let entry = self.entries.entry(code).or_insert_with(|| Entry::new(code));
                        if words.iter().all(|word| entry.search.contains(word)) {
                            ranks[entry.rank(&query) as usize].push(code);
                        }
                    }
                    self.ranked = Some((target, query, ranks.into_iter().flatten().collect()));
                }
                self.ranked.as_ref().unwrap().2.as_slice()
            }
        };
        let total = rows.len();
        if request.offset > total {
            return Err("Offset exceeds the number of matching bindings");
        }
        let end = (request.offset + limit).min(total);
        let entries: Vec<_> = rows[request.offset..end]
            .iter()
            .map(|&code| {
                self.entries
                    .entry(code)
                    .or_insert_with(|| Entry::new(code))
                    .json()
            })
            .collect();
        Ok(
            json!({"target":request.target,"offset":request.offset,"total":total,"next":(end < total).then_some(end),"entries":entries}),
        )
    }
}

#[cfg(test)]
fn search(request: Request) -> Result<Value, &'static str> {
    Search::default().search(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(value: Value) -> Value {
        search(serde_json::from_value(value).unwrap()).unwrap()
    }
    #[test]
    fn exact_action_names_and_aliases_follow_the_pinned_matrix() {
        let mut search = Search::default();
        for (code, queries) in [
            (0xbfu16, ["KC_CPNL", "KC_CONTROL_PANEL", "панель управления"]),
            (0xc0, ["KC_ASST", "KC_ASSISTANT", "системного ассистента"]),
            (0xc1, ["KC_MCTL", "KC_MISSION_CONTROL", "Mission Control"]),
            (0xc2, ["KC_LPAD", "KC_LAUNCHPAD", "Launchpad"]),
            (0x7c77, ["TL_LOWR", "QK_TRI_LAYER_LOWER", "FN_MO13"]),
            (0x7c78, ["TL_UPPR", "QK_TRI_LAYER_UPPER", "FN_MO23"]),
            (0x7c58, ["QK_LEAD", "QK_LEADER", "Leader"]),
            (0x7c16, ["QK_GESC", "QK_GRAVE_ESCAPE", "KC_GESC"]),
            (0x782d, ["RGB_M_R", "RGB_MATRIX_CYCLE_LEFT_RIGHT", "слева направо"]),
        ] {
            for query in queries {
                let row = search.search(serde_json::from_value(json!({"query":query})).unwrap()).unwrap();
                assert_eq!(row["entries"][0]["keycode"], code, "{query}");
            }
        }
        for (code, name) in [(0x700, "KC_MEH"), (0xf00, "KC_HYPR")] {
            assert_eq!(find(json!({"target":"override_replacement","query":name}))["entries"][0]["keycode"], code);
            assert_eq!(find(json!({"target":"override_trigger","query":name}))["total"], 0);
        }
        let query = find(json!({"target":"combo_output", "keycode":0x01c2}));
        assert!(query["entries"][0]["description"].as_str().unwrap().contains("Launchpad"));
        for code in [0x00bf, 0x00c0, 0x01bf, 0x01c0, 0x21bf, 0x21c0, 0x43bf, 0x43c0] {
            for query in ["Launchpad", "Mission Control"] {
                assert_eq!(find(json!({"keycode":code, "query":query}))["total"], 0);
            }
        }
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
        for action in crate::ak820_actions::controls() {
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
        let expanded = u32::from(crate::ak820_current::EXPANDED_ACTIONS);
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
            ("combo_input", 0xa9, u32::from(crate::ak820_current::EXPANDED_ACTIONS)),
            ("combo_input", 0xdf, u32::from(crate::ak820_current::EXPANDED_ACTIONS)),
            ("combo_input", 0x1cd, 0),
            ("override_trigger", 0xa9, 0),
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
            ("override_replacement", 0xe1, expanded),
            ("override_replacement", 0x1cd, 0),
            ("encoder", 0x7c14, expanded),
            ("combo_output", 0x7c13, expanded),
            ("tap_dance", 0x7c5b, expanded),
            ("combo_output", 0x7c7b, expanded),
            ("macro_tap", 0x7c14, 0),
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
        let mut search = Search::default();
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
            let page = search
                .search(serde_json::from_value(json!({"target":target,"limit":1})).unwrap())
                .unwrap();
            let entries = &search.domains[&target];
            assert_eq!(page["total"], entries.len());
            assert!(entries.windows(2).all(|pair| pair[0] < pair[1]));
            for value in 0..=u16::MAX {
                assert_eq!(entries.binary_search(&value).is_ok(), target.accepts(value));
            }
        }
        assert!(search.entries.len() <= 11);
    }

    #[test]
    fn cached_pages_stay_scoped_to_query_and_destination() {
        let mut cache = Search::default();
        for args in [
            json!({"query":"a","limit":1}),
            json!({"query":" A ","offset":1}),
            json!({"query":"a","target":"combo_input"}),
            json!({"query":"0x04"}),
            json!({"query":"мышь"}),
            json!({"query":"a","keycode":4}),
            json!({"query":"a","offset":3}),
        ] {
            let request = || serde_json::from_value(args.clone()).unwrap();
            assert_eq!(cache.search(request()), search(request()));
        }
    }
}
