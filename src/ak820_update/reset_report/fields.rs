// SPDX-License-Identifier: GPL-3.0-or-later
//! Names are attached to a selector only after choosing the exact image.
use super::{hex, Capabilities};
use crate::ak820_storage::{self as storage, SettingsRecord};
use serde_json::{json, Value};

const LEGACY_KEYS: &[u16] = &[
    1,
    2,
    3,
    4,
    6,
    7,
    18,
    19,
    storage::CAPS_WORD_LANGUAGE,
    storage::LEADER_TIMEOUT,
];

fn selector(caps: &Capabilities, key: u16) -> Option<(&'static str, u16)> {
    let (_, id) = storage::selector(key)?;
    if !caps.v4
        && (!LEGACY_KEYS.contains(&key)
            || (!caps.leader && key == storage::LEADER_TIMEOUT)
            || (!caps.auto_shift && matches!(key, 3 | 4)))
    {
        return None;
    }
    // beta.5 published Caps Word and Leader under FE 22/23. In later
    // releases those private fields moved to FD. V4 reuses FE 22/23.
    Some((
        if caps.beta5 {
            "vial"
        } else {
            storage::namespace(key)
        },
        id,
    ))
}

fn legacy_default(caps: &Capabilities, id: u16) -> Option<u16> {
    // AK820 default_record and ak820_leader_default_marker in beta.5 and beta.6.
    Some(match id {
        1 | 6 | 18 => 0,
        2 => 40,
        3 => u16::from(caps.beta5),
        4 => 175,
        7 => 200,
        19 => 80,
        22 => 1,
        23 => 300,
        _ => return None,
    })
}

fn lighting(raw: &[u8], direct: bool) -> Value {
    let index = raw[0] >> 2;
    let effect = match (index, direct) {
        (1, _) => Some(2),
        (2, _) => Some(6),
        (3, _) => Some(13),
        (4, _) => Some(14),
        (5, true) => Some(1),
        (5, false) | (6, true) => Some(31),
        _ => None,
    };
    let enabled = match raw[0] & 3 {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    json!({
        "raw_hex":hex(raw),"enabled":enabled,"stored_mode_index":index,
        "vialrgb_effect":effect,"effect":effect.map(|id| crate::ak820_rgb_builtin::label(id,false)),
        "hue":raw[1],"saturation":raw[2],"brightness":raw[3],"speed":raw[4],
        "valid":effect.is_some() && enabled.is_some() && raw[3] <= 160
    })
}

pub(super) fn describe(
    nvm: &[u8],
    caps: &Capabilities,
    defaults: Option<&SettingsRecord>,
) -> Value {
    let raw = if caps.v4 {
        &nvm[storage::QS]
    } else {
        &nvm[0x6a8..0x6c0]
    };
    let blank = raw.iter().all(|&b| b == 0) || raw.iter().all(|&b| b == 255);
    let current = if caps.v4 && !blank {
        SettingsRecord::decode(raw).ok()
    } else {
        None
    };
    let legacy = if !caps.v4 && !blank {
        use crate::ak820_qs_versioned_offline::SettingsRecord as Legacy;
        raw.try_into()
            .ok()
            .and_then(|bytes| Legacy::reference_values(bytes, caps.beta5).ok())
    } else {
        None
    };
    let status = if blank {
        "blank"
    } else if current.is_some() || legacy.is_some() {
        "stored"
    } else {
        "undecoded"
    };
    let mut fields = Vec::new();
    for (key, name, mut description) in crate::ak820_current::setting_fields() {
        let Some((namespace, id)) = selector(caps, key) else {
            continue;
        };
        let default = if caps.v4 {
            defaults.and_then(|record| record.get(key).ok())
        } else {
            legacy_default(caps, id)
        };
        let from_header = match key {
            storage::DEFAULT_LAYER_MASK => Some(u16::from(nvm[3])),
            storage::ONE_SHOT_ENABLED => Some(u16::from(nvm[5] & 4 != 0)),
            _ => None,
        };
        let saved = from_header.or_else(|| {
            if caps.v4 {
                current.as_ref()?.get(key).ok()
            } else {
                legacy.as_ref()?.iter().find(|f| f.0 == id).map(|f| f.1)
            }
        });
        let (value, origin) = match saved {
            Some(value) => (Some(value), "stored"),
            // The old bytes remain absent. Identify values selected in RAM
            // by beta.5 ak820_settings_init before reporting a manual recipe.
            None if caps.beta5 && legacy.is_some() && raw[2] < 3 => match (raw[2], id) {
                (1, 3) => (Some(1), "source_upgrade"),
                (1, 6 | 22) => (Some(0), "source_upgrade"),
                (1 | 2, 23) => (Some(300), "source_upgrade"),
                _ => (None, "unknown"),
            },
            None if blank && default.is_some() => (default, "source_default"),
            None => (None, "unknown"),
        };
        if key == 3 && caps.beta5 {
            // The early firmware has only the 0x1d bits.
            if let Some(bits) = description["bits"].as_object_mut() {
                bits.retain(|_, bit| bit.as_u64().is_some_and(|v| v & 0x1d != 0));
            }
        }
        description["namespace"] = json!(namespace);
        description["id"] = json!(id);
        description["name"] = json!(name);
        description["stored_value"] = json!(saved);
        description["value"] = json!(value);
        description["origin"] = json!(origin);
        if let Some(value) = default {
            description["default"] = json!(value);
        }
        fields.push(description);
    }
    json!({
        "record_status":status, "record_hex":hex(raw), "fields":fields,
        "header":{"default_layer_mask":nvm[3],"flags":nvm[5],"layout_options":nvm[40]},
        "saved_lighting":lighting(&nvm[24..32],caps.direct)
    })
}
