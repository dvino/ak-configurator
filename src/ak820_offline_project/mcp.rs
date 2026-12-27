//! Process-local, transactional editor for the canonical offline project.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use schemars::JsonSchema;
use serde_json::{json, Value};

const CHUNK: usize = 16 * 1024;
const FRAME: usize = 64 * 1024;

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    New {
        revision: u64,
    },
    Status {},
    Read {
        section: Section,
        offset: usize,
        limit: usize,
    },
    Export {
        offset: usize,
        length: usize,
    },
    ImportStart {
        revision: u64,
    },
    ImportChunk {
        revision: u64,
        offset: usize,
        data: String,
    },
    ImportFinish {
        revision: u64,
    },
    SetKey {
        revision: u64,
        layer: usize,
        index: usize,
        keycode: u16,
    },
    SetEncoder {
        revision: u64,
        layer: usize,
        index: usize,
        keycode: u16,
    },
    SetLayerName {
        revision: u64,
        layer: usize,
        name: String,
    },
    SetMacro {
        revision: u64,
        index: usize,
        name: String,
        description: String,
        actions: Vec<MacroEdit>,
    },
    SetRgb {
        revision: u64,
        rgb: RgbEdit,
    },
    SetCombo {
        revision: u64,
        index: usize,
        keys: [u16; 2],
        output: u16,
        name: String,
        description: String,
        color: u32,
    },
    SetQsid {
        revision: u64,
        qsid: u16,
        value: u16,
    },
    SetTapDance {
        revision: u64,
        index: usize,
        outputs: [u16; 4],
        term: u16,
        name: String,
        description: String,
    },
    SetKeyOverride {
        revision: u64,
        index: usize,
        entry: OverrideEdit,
        name: String,
        description: String,
    },
    Undo {
        revision: u64,
    },
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Section {
    Identity,
    /// Physical positions with the set_key index, factory legend, LED and all six current bindings.
    Positions,
    Layers,
    Encoders,
    LayerNames,
    Macros,
    Combos,
    Rgb,
    Settings,
    TapDances,
    KeyOverrides,
}
#[derive(Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum MacroEdit {
    Text(String),
    Tap(u16),
    Down(u16),
    Up(u16),
    Delay(u16),
}
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RgbEdit {
    effect: u16,
    brightness: u8,
    speed: u8,
    hue: u8,
    saturation: u8,
    last_enabled_effect: u16,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct OverrideEdit {
    trigger: u16,
    replacement: u16,
    layers: u16,
    mods: u8,
    negative: u8,
    suppressed: u8,
    options: u8,
}

#[derive(Default)]
pub(crate) struct Editor {
    project: Option<Project>,
    revision: u64,
    undo: Option<Project>,
    upload: Option<Vec<u8>>,
}
fn positions(p: &Project) -> Vec<Value> {
    p.physical_keys
        .iter()
        .enumerate()
        .map(|(index, &[row, col])| {
            let factory =
                crate::ak820_current::default_layers()[0][usize::from(row) * 8 + usize::from(col)];
            let label = crate::ak820_actions::control(factory)
                .map(|action| action.words(crate::i18n::Language::English).0.to_owned())
                .unwrap_or_else(|| crate::keycode::keycode_label(factory));
            let bindings: Vec<_> = p.layers.iter().map(|layer| layer[index]).collect();
            json!({"index":index, "row":row, "column":col, "legend":label.replace('\n', " "),
            "factory_keycode":factory, "bindings":bindings, "encoder_press":(row,col)==(13,0),
            "led":crate::ak820_rgb::slot_for_matrix(row,col)})
        })
        .collect()
}

impl Editor {
    fn current(&self) -> Result<&Project> {
        self.project
            .as_ref()
            .ok_or_else(|| "No project loaded".into())
    }
    fn check(&self, revision: u64) -> Result<()> {
        require(revision == self.revision, "Stale revision")
    }
    fn next(&mut self, candidate: Project) -> Result<Value> {
        let raw = serde_json::to_vec(&candidate).map_err(|_| "Cannot serialize project")?;
        let template = crate::app::ak820_local_project_template()?;
        let native = import_project(&raw, template).map_err(|_| "Project validation failed")?;
        let canonical = export_project(&native).map_err(|_| "Project validation failed")?;
        let candidate = parse(&canonical).map_err(|_| "Project validation failed")?;
        let revision = self.revision.checked_add(1).ok_or("Revision exhausted")?;
        self.undo = self.project.replace(candidate);
        self.revision = revision;
        self.upload = None;
        Ok(json!({"revision": self.revision}))
    }
    pub(crate) fn call(&mut self, request: Request) -> Result<Value> {
        match request {
            Request::Status {} => Ok(
                json!({"revision": self.revision, "loaded": self.project.is_some(), "undoAvailable": self.undo.is_some(), "uploadBytes": self.upload.as_ref().map(Vec::len)}),
            ),
            Request::New { revision } => {
                self.check(revision)?;
                let p = crate::app::ak820_local_project_template()?;
                let raw = export_project(&p).map_err(|_| "Template validation failed")?;
                self.next(parse(&raw).map_err(|_| "Template validation failed")?)
            }
            Request::Read {
                section,
                offset,
                limit,
            } => {
                require(limit > 0 && limit <= 16, "Invalid page limit")?;
                let p = self.current()?;
                let records = p.extensions.as_ref().ok_or("Missing records")?;
                let entries: Vec<Value> = match section {
                    Section::Identity => vec![json!({"format": p.format, "version": p.version, "targetRelease": p.target_release, "profileId": p.profile_id, "sourceCatalogSha256": p.source_catalog_sha256, "sourceIhxSha256": p.source_ihx_sha256, "physicalKeys": p.physical_keys, "encoderDirections": p.encoder_directions})],
                    Section::Positions => positions(p),
                    Section::Layers => p.layers.iter().map(|x| json!(x)).collect(),
                    Section::Encoders => p.encoders.iter().map(|x| json!(x)).collect(),
                    Section::LayerNames => p.layer_names.iter().map(|x| json!(x)).collect(),
                    Section::Macros => p.macros.iter().map(|x| json!({"name":x.name,"description":x.description,"actions":x.actions})).collect(),
                    Section::Combos => p.combos.iter().enumerate().map(|(i,x)| json!({"keys":x.keys,"output":x.output,"name":x.name,"description":p.combo_descriptions[i],"color":x.color})).collect(),
                    Section::Rgb => vec![json!(p.rgb)],
                    Section::Settings => { let s = settings(&records.settings)?; [1,2,3,4,6,7,18,19,22,23].iter().map(|id| Ok(json!({"qsid":id,"value":s.get(*id)?}))).collect::<Result<Vec<_>>>()? },
                    Section::TapDances => records.tap_dance.iter().enumerate().map(|(i,x)| { let t = TapDance::decode(x)?; Ok(json!({"outputs":t.outputs,"term":t.term,"name":p.tap_dance_names[i],"description":p.tap_dance_descriptions[i]})) }).collect::<Result<Vec<_>>>()?,
                    Section::KeyOverrides => records.key_overrides.iter().enumerate().map(|(i,x)| { let k = KeyOverride::decode(x)?; Ok(json!({"trigger":k.trigger,"replacement":k.replacement,"layers":k.layers,"mods":k.mods,"negative":k.negative,"suppressed":k.suppressed,"options":k.options,"name":p.key_override_names[i],"description":p.key_override_descriptions[i]})) }).collect::<Result<Vec<_>>>()?,
                };
                require(offset <= entries.len(), "Invalid page offset")?;
                let end = offset.saturating_add(limit).min(entries.len());
                let value = json!({"revision":self.revision,"offset":offset,"total":entries.len(),"items": &entries[offset..end]});
                require(
                    serde_json::to_vec(&value)
                        .map_err(|_| "Cannot serialize page")?
                        .len()
                        <= FRAME,
                    "Page too large; use export chunks",
                )?;
                Ok(value)
            }
            Request::Export { offset, length } => {
                require(length > 0 && length <= CHUNK, "Invalid chunk length")?;
                let p = self.current()?;
                let raw = serde_json::to_vec_pretty(p).map_err(|_| "Cannot serialize project")?;
                require(offset <= raw.len(), "Invalid chunk offset")?;
                let end = offset.saturating_add(length).min(raw.len());
                Ok(
                    json!({"revision":self.revision,"offset":offset,"total":raw.len(),"data":STANDARD.encode(&raw[offset..end])}),
                )
            }
            Request::ImportStart { revision } => {
                self.check(revision)?;
                self.upload = Some(Vec::new());
                Ok(json!({"revision":self.revision,"offset":0}))
            }
            Request::ImportChunk {
                revision,
                offset,
                data,
            } => {
                self.check(revision)?;
                require(data.len() <= CHUNK.div_ceil(3) * 4, "Chunk exceeds limit")?;
                let decoded = STANDARD.decode(data).map_err(|_| "Invalid base64")?;
                require(decoded.len() <= CHUNK, "Chunk exceeds limit")?;
                let upload = self.upload.as_mut().ok_or("No import in progress")?;
                require(upload.len() == offset, "Invalid chunk offset")?;
                require(
                    upload.len().saturating_add(decoded.len()) <= MAX_JSON,
                    "Project exceeds size limit",
                )?;
                upload.extend(decoded);
                Ok(json!({"revision":self.revision,"offset":upload.len()}))
            }
            Request::ImportFinish { revision } => {
                self.check(revision)?;
                let raw = self.upload.as_ref().ok_or("No import in progress")?;
                let p = parse(raw).map_err(|_| "Invalid project")?;
                self.next(p)
            }
            Request::Undo { revision } => {
                self.check(revision)?;
                let p = self.undo.clone().ok_or("Nothing to undo")?;
                self.next(p)
            }
            other => {
                let revision = match &other {
                    Request::SetKey { revision, .. }
                    | Request::SetEncoder { revision, .. }
                    | Request::SetLayerName { revision, .. }
                    | Request::SetMacro { revision, .. }
                    | Request::SetRgb { revision, .. }
                    | Request::SetCombo { revision, .. }
                    | Request::SetQsid { revision, .. }
                    | Request::SetTapDance { revision, .. }
                    | Request::SetKeyOverride { revision, .. } => *revision,
                    _ => unreachable!(),
                };
                self.check(revision)?;
                let mut p = self.current()?.clone();
                match other {
                    Request::SetKey {
                        layer,
                        index,
                        keycode,
                        ..
                    } => {
                        *p.layers
                            .get_mut(layer)
                            .and_then(|x| x.get_mut(index))
                            .ok_or("Invalid key index")? = keycode
                    }
                    Request::SetEncoder {
                        layer,
                        index,
                        keycode,
                        ..
                    } => {
                        *p.encoders
                            .get_mut(layer)
                            .and_then(|x| x.get_mut(index))
                            .ok_or("Invalid encoder index")? = keycode
                    }
                    Request::SetLayerName { layer, name, .. } => {
                        *p.layer_names.get_mut(layer).ok_or("Invalid layer index")? = name
                    }
                    Request::SetMacro {
                        index,
                        name,
                        description,
                        actions,
                        ..
                    } => {
                        let actions: Vec<Action> = actions
                            .into_iter()
                            .map(|a| match a {
                                MacroEdit::Text(v) => Action::Text(v),
                                MacroEdit::Tap(v) => Action::Tap(v),
                                MacroEdit::Down(v) => Action::Down(v),
                                MacroEdit::Up(v) => Action::Up(v),
                                MacroEdit::Delay(v) => Action::Delay(v),
                            })
                            .collect();
                        let mut stream = Vec::new();
                        for a in &actions {
                            stream.extend(a.bytes()?);
                            require(stream.len() <= 8192, "Macro exceeds capacity")?;
                        }
                        *p.macros.get_mut(index).ok_or("Invalid macro index")? = Macro {
                            stream,
                            actions,
                            name,
                            description,
                        };
                    }
                    Request::SetRgb { rgb, .. } => {
                        p.rgb = Rgb {
                            effect: rgb.effect,
                            brightness: rgb.brightness,
                            speed: rgb.speed,
                            hue: rgb.hue,
                            saturation: rgb.saturation,
                            last_enabled_effect: rgb.last_enabled_effect,
                        }
                    }
                    Request::SetCombo {
                        index,
                        keys,
                        output,
                        name,
                        description,
                        color,
                        ..
                    } => {
                        *p.combos.get_mut(index).ok_or("Invalid combo index")? = Combo {
                            keys: [keys[0], keys[1], 0, 0],
                            output,
                            layer: None,
                            name,
                            color,
                        };
                        p.combo_descriptions[index] = description;
                    }
                    Request::SetQsid { qsid, value, .. } => {
                        let r = p.extensions.as_mut().ok_or("Missing records")?;
                        let mut s = settings(&r.settings)?;
                        s.set(qsid, value)?;
                        r.settings = s.encode().to_vec();
                        if qsid == 2 {
                            p.combo_term = Some(value);
                        }
                    }
                    Request::SetTapDance {
                        index,
                        outputs,
                        term,
                        name,
                        description,
                        ..
                    } => {
                        let r = p.extensions.as_mut().ok_or("Missing records")?;
                        *r.tap_dance
                            .get_mut(index)
                            .ok_or("Invalid tap dance index")? =
                            TapDance { outputs, term }.encode()?.to_vec();
                        p.tap_dance_names[index] = name;
                        p.tap_dance_descriptions[index] = description;
                    }
                    Request::SetKeyOverride {
                        index,
                        entry,
                        name,
                        description,
                        ..
                    } => {
                        let r = p.extensions.as_mut().ok_or("Missing records")?;
                        *r.key_overrides
                            .get_mut(index)
                            .ok_or("Invalid key override index")? = KeyOverride {
                            trigger: entry.trigger,
                            replacement: entry.replacement,
                            layers: entry.layers,
                            mods: entry.mods,
                            negative: entry.negative,
                            suppressed: entry.suppressed,
                            options: entry.options,
                        }
                        .encode()?
                        .to_vec();
                        p.key_override_names[index] = name;
                        p.key_override_descriptions[index] = description;
                    }
                    _ => unreachable!(),
                }
                self.next(p)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revisions_validation_undo_and_transfer() {
        let mut editor = Editor::default();
        editor.call(Request::New { revision: 0 }).unwrap();
        let before = editor
            .call(Request::Export {
                offset: 0,
                length: CHUNK,
            })
            .unwrap();
        assert!(editor
            .call(Request::SetLayerName {
                revision: 0,
                layer: 0,
                name: "stale".into()
            })
            .is_err());
        assert!(editor
            .call(Request::SetLayerName {
                revision: 1,
                layer: 0,
                name: "x".repeat(13)
            })
            .is_err());
        assert_eq!(editor.revision, 1);
        editor
            .call(Request::SetLayerName {
                revision: 1,
                layer: 0,
                name: "test".into(),
            })
            .unwrap();
        editor.call(Request::Undo { revision: 2 }).unwrap();
        let after = editor
            .call(Request::Export {
                offset: 0,
                length: CHUNK,
            })
            .unwrap();
        assert_eq!(before["data"], after["data"]);
        let raw = serde_json::to_vec_pretty(editor.current().unwrap()).unwrap();
        editor.call(Request::ImportStart { revision: 3 }).unwrap();
        for (i, chunk) in raw.chunks(CHUNK).enumerate() {
            editor
                .call(Request::ImportChunk {
                    revision: 3,
                    offset: i * CHUNK,
                    data: STANDARD.encode(chunk),
                })
                .unwrap();
        }
        editor.call(Request::ImportFinish { revision: 3 }).unwrap();
        let native =
            import_project(&raw, crate::app::ak820_local_project_template().unwrap()).unwrap();
        assert_eq!(raw, export_project(&native).unwrap());
    }
    #[test]
    fn rejects_unknown_and_raw_actions() {
        assert!(serde_json::from_value::<Request>(json!({"action":"status", "extra":1})).is_err());
        assert!(serde_json::from_value::<Request>(json!({"action":"set_macro", "revision":0,"index":0,"name":"","description":"","actions":[{"kind":"raw","value":[1]}]})).is_err());
    }
    #[test]
    fn edits_and_large_transfer() {
        let mut e = Editor::default();
        e.call(Request::New { revision: 0 }).unwrap();
        e.call(Request::SetKey {
            revision: 1,
            layer: 0,
            index: 0,
            keycode: 4,
        })
        .unwrap();
        e.call(Request::SetEncoder {
            revision: 2,
            layer: 0,
            index: 0,
            keycode: 4,
        })
        .unwrap();
        e.call(Request::SetMacro {
            revision: 3,
            index: 0,
            name: "macro".into(),
            description: "note".into(),
            actions: vec![MacroEdit::Text("\u{2}".repeat(8000))],
        })
        .unwrap();
        e.call(Request::SetCombo {
            revision: 4,
            index: 0,
            keys: [4, 5],
            output: 6,
            name: "combo".into(),
            description: "note".into(),
            color: 0,
        })
        .unwrap();
        e.call(Request::SetQsid {
            revision: 5,
            qsid: 2,
            value: 42,
        })
        .unwrap();
        e.call(Request::SetTapDance {
            revision: 6,
            index: 0,
            outputs: [4, 0, 0, 0],
            term: 200,
            name: "tap".into(),
            description: "note".into(),
        })
        .unwrap();
        e.call(Request::SetKeyOverride {
            revision: 7,
            index: 0,
            entry: OverrideEdit {
                trigger: 4,
                replacement: 5,
                layers: 1,
                mods: 0,
                negative: 0,
                suppressed: 0,
                options: 1,
            },
            name: "override".into(),
            description: "note".into(),
        })
        .unwrap();
        let raw = serde_json::to_vec_pretty(e.current().unwrap()).unwrap();
        assert!(raw.len() > CHUNK);
        let mut collected = Vec::new();
        while collected.len() < raw.len() {
            let response = e
                .call(Request::Export {
                    offset: collected.len(),
                    length: CHUNK,
                })
                .unwrap();
            collected.extend(STANDARD.decode(response["data"].as_str().unwrap()).unwrap());
        }
        assert_eq!(collected, raw);
        e.call(Request::ImportStart { revision: 8 }).unwrap();
        for (i, chunk) in raw.chunks(CHUNK).enumerate() {
            e.call(Request::ImportChunk {
                revision: 8,
                offset: i * CHUNK,
                data: STANDARD.encode(chunk),
            })
            .unwrap();
        }
        e.call(Request::ImportFinish { revision: 8 }).unwrap();
        assert_eq!(
            raw,
            serde_json::to_vec_pretty(e.current().unwrap()).unwrap()
        );
    }
}
