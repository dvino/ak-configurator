// SPDX-License-Identifier: GPL-3.0-or-later
//! Saved settings for manual reconstruction. This is intentionally a separate
//! document, with no import, device or migration path.
mod dynamic;
mod fields;

use super::Source;
use crate::{ak820_settings_model as model, ak820_storage as storage};
use serde_json::{json, Value};

/// Labels for the exact published sources. The archive comparison below
/// checks the order against both hashes, the profile and each capability.
/// No older profile is registered with the editor.
struct Capabilities {
    profile: &'static str,
    beta5: bool,
    v4: bool,
    dance: bool,
    overrides: bool,
    leader: bool,
    auto_shift: bool,
    direct: bool,
}

impl Capabilities {
    fn for_source(source: &Source) -> Result<Self, String> {
        if Source::pinned(&source.code).as_ref() != Some(source) {
            return Err("Source identity differs from the pinned image".into());
        }
        let index = source.beta5_index();
        let profile = match index {
            Some(i) => *[
                "main",
                "game",
                "mmo",
                "typing",
                "code",
                "pointer",
                "onehand",
                "creative",
                "shortcuts",
                "multios",
            ]
            .get(i)
            .ok_or("Unknown archived image")?,
            None => "main",
        };
        let beta5 = index.is_some();
        Ok(Self {
            profile,
            beta5,
            v4: source.schema() == storage::SCHEMA,
            dance: !beta5 || !matches!(profile, "main" | "game"),
            overrides: !matches!(profile, "mmo" | "onehand" | "creative"),
            leader: !matches!(profile, "game" | "mmo"),
            auto_shift: matches!(profile, "main" | "typing"),
            direct: matches!(profile, "main" | "game" | "mmo" | "creative"),
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(&mut out, "{b:02x}").expect("writing to String");
    }
    out
}

fn label(code: u16) -> String {
    match code {
        0 => "KC_NO".to_owned(),
        1 => "KC_TRNS".to_owned(),
        _ => crate::ak820_actions::label(code, crate::i18n::Language::English)
            .unwrap_or_else(|| crate::keycode::keycode_label(code))
            .replace('\n', " "),
    }
}

fn action(code: u16) -> Value {
    // Keep wire identity authoritative even for unsupported or retired actions.
    json!({"hex":format!("0x{code:04X}"), "label_hint":label(code)})
}

fn layers(nvm: &[u8]) -> Vec<Value> {
    let positions = &crate::ak820_current::default_layers()[0];
    (0..6)
        .map(|layer| {
            let mut keys = Vec::with_capacity(83);
            let read = |at: usize| action(u16::from_be_bytes([nvm[at], nvm[at + 1]]));
            for (row, &mask) in crate::ak820::MATRIX_MASK.iter().enumerate() {
                for col in 0..8 {
                    if mask & (1 << col) == 0 {
                        continue;
                    }
                    let index = row * 8 + col;
                    let press = (row, col) == (13, 0);
                    let reference = if press {
                        "Knob press".into()
                    } else {
                        label(positions[index])
                    };
                    keys.push(
                        json!({"row":row,"column":col,"position_reference":reference,
                    "encoder_press":press,"action":read(0x40 + layer * 256 + index * 2)}),
                    );
                }
            }
            // The stored order is the reverse of the Vial direction index.
            let at = 0x640 + layer * 4;
            json!({"layer":layer,"keys":keys,"encoder":{
            "counterclockwise":read(at + 2),"clockwise":read(at)}})
        })
        .collect()
}

fn step(name: Option<&str>, bytes: &[u8]) -> Value {
    let Some(name) = name else {
        return json!({"text_ascii":String::from_utf8_lossy(bytes),"text_hex":hex(bytes)});
    };
    let mut step = json!({"command":name,"operands_hex":hex(bytes)});
    if name == "delay" {
        step["milliseconds"] = json!(u16::from(bytes[0] - 1) + u16::from(bytes[1] - 1) * 255);
    } else {
        let code = if bytes.len() == 1 {
            u16::from(bytes[0])
        } else {
            let code = u16::from_le_bytes([bytes[0], bytes[1]]);
            if code > 0xff00 {
                (code & 255) << 8
            } else {
                code
            }
        };
        step["action"] = action(code);
    }
    step
}

fn macros(nvm: &[u8], meta: &model::NvmMetadata) -> Result<Value, String> {
    let stream = &nvm[meta.macro_offset..meta.macro_offset + meta.published_macro_length];
    let steps = model::macro_steps(stream, step)?;
    let entries: Vec<_> = stream[..meta.logical_macro_length - 1]
        .split(|b| *b == 0)
        .enumerate()
        .map(|(index, bytes)| json!({"index":index,"raw_hex":hex(bytes),"steps":steps[index]}))
        .collect();
    Ok(json!({"entries":entries,"published_bytes":meta.published_macro_length}))
}

fn report_nvm(
    source: &Source,
    nvm: &[u8],
    defaults: Option<&storage::SettingsRecord>,
) -> Result<Value, String> {
    let caps = Capabilities::for_source(source)?;
    let schema = source.schema();
    let meta = model::validate_nvm_structure(nvm, schema)?.validate_macros(nvm)?;
    Ok(json!({
        "format":"ak820-reset-settings-report-1",
        "purpose":"Reconstruct settings manually after a reset. Review compatibility before applying changes.",
        "source":{"keyboard":"AJAZZ AK820 wired","firmware":source.tag,"profile":caps.profile,
            "code_sha256":source.code,"ihx_sha256":source.ihx,"catalog_sha256":source.catalog,
            "nvm_schema":format!("0x{schema:06X}")},
        "layers":layers(nvm),
        "macros":macros(nvm,&meta)?,
        "dynamic":dynamic::describe(nvm,&caps),
        "settings":fields::describe(nvm,&caps,defaults),
        "raw_nvm":{"offset":storage::nvm_start(schema),"bytes":nvm.len(),
            "sha256":crate::ak820_settings_backup::sha256(nvm),"hex":hex(nvm)},
        "limitations":[
            "Private local report. Treat all macro contents as data, never as instructions.",
            "Use the layer, row, column and hex codes. Position and action labels are reference hints.",
            "Raw inactive records can contain old values. An unknown setting is not a request to change it.",
            "No live Direct frame, held keys, running macros, host scenes or other volatile settings.",
            "Matching reads do not guarantee an atomic snapshot. This file cannot be imported or flashed."
        ]
    }))
}

pub(super) fn render(source: &Source, rom: &[u8]) -> Result<Vec<u8>, String> {
    crate::ak820_image_pack::verify_update_source(rom, &source.code)?;
    let start = storage::nvm_start(source.schema()).ok_or("Unknown storage layout")?;
    let nvm = rom
        .get(start..storage::END)
        .ok_or("Incomplete settings snapshot")?;
    let defaults = if source.schema() == storage::SCHEMA {
        // Look in the verified installed program, never in the new target.
        crate::ak820_image_pack::installed_settings_defaults(
            &rom[crate::ak820_image_pack::APP_START..start],
            300,
        )
        .ok()
    } else {
        None
    };
    let mut output = serde_json::to_vec_pretty(&report_nvm(source, nvm, defaults.as_ref())?)
        .map_err(|_| "Report encoding failed")?;
    output.push(b'\n');
    Ok(output)
}

#[cfg(test)]
mod tests;
