//! Optional, local stdio diagnostic entry point. No GUI or USB startup work.
mod backend;
pub(crate) mod boundary;
mod dto;
pub(crate) mod ipc;
mod keycodes;
mod lighting;
mod mock;
mod strict_input;
pub(crate) mod trace;
use rmcp::{model::*, service::RequestContext, ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::Value;

pub fn run(raw_args: &[std::ffi::OsString]) -> anyhow::Result<()> {
    let args = raw_args
        .iter()
        .map(|a| {
            a.to_str()
                .map(str::to_owned)
                .ok_or_else(|| anyhow::anyhow!("MCP arguments must be UTF-8"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    anyhow::ensure!(
        args.iter().filter(|a| a.as_str() == "--mcp-stdio").count() == 1,
        "MCP requires exactly one --mcp-stdio mode flag"
    );
    let mut mock = false;
    let mut control = false;
    let mut expose_bindings = false;
    for arg in &args {
        match arg.as_str() {
            "--mcp-stdio" | "--mcp-access=read-only" | "--mcp-backend=hid" => {}
            "--mcp-access=control" => control = true,
            "--mcp-expose-bindings" if !expose_bindings => expose_bindings = true,
            "--mcp-backend=mock" if cfg!(feature = "mcp-mock") => mock = true,
            _ => anyhow::bail!("Unsupported MCP startup argument"),
        }
    }
    if args
        .iter()
        .filter(|a| a.starts_with("--mcp-backend="))
        .count()
        > 1
    {
        anyhow::bail!("Only one MCP backend may be selected");
    }
    anyhow::ensure!(
        args.iter()
            .filter(|a| a.starts_with("--mcp-access="))
            .count()
            <= 1,
        "Only one MCP access policy may be selected"
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let router = (!mock && !crate::isolated_runtime())
        .then(|| std::sync::Arc::new(ipc::Router::new(control, expose_bindings)));
    if !control || mock {
        crate::hid::enforce_read_only_hid();
    }
    let backend = {
        let _entered = runtime.enter();
        backend::Backend::with_access(mock, control, expose_bindings)
    };
    let shutdown = backend.clone();
    let server = async move {
        let (input, output) = rmcp::transport::stdio_pipes();
        let transport = strict_input::transport(input, output);
        let server = Adapter { backend, router }.serve(transport).await?;
        server.waiting().await?;
        Ok::<(), anyhow::Error>(())
    };
    #[cfg(target_os = "macos")]
    let server = crate::qmk_hid_host::mcp_layout::serve(server);
    let result = runtime.block_on(server);
    shutdown.shutdown();
    result
}
#[derive(Clone)]
struct Adapter {
    router: Option<std::sync::Arc<ipc::Router>>,
    backend: backend::Backend,
}
// Normalize generated schemas for clients that reject type arrays, Rust-specific
// integer formats, or the equivalent boolean `true` shorthand.
fn portable_schema(value: &mut Value) {
    if let Some(object) = value.as_object_mut() {
        // Schemars uses nonstandard formats for Rust integers. Preserve their
        // numeric bounds explicitly before removing the unsupported annotation.
        let maximum = match object.get("format").and_then(Value::as_str) {
            Some("uint8") => Some(u8::MAX as u64),
            Some("uint16") => Some(u16::MAX as u64),
            Some("uint32") => Some(u32::MAX as u64),
            Some("uint64") => Some(u64::MAX),
            _ => None,
        };
        if let Some(maximum) = maximum {
            object.remove("format");
            object.entry("maximum").or_insert_with(|| maximum.into());
        }
        if let Some(Value::Array(types)) = object.get("type") {
            let branches: Vec<Value> = types
                .iter()
                .map(|kind| serde_json::json!({"type": kind}))
                .collect();
            object.remove("type");
            if object.contains_key("anyOf") {
                object
                    .entry("allOf")
                    .or_insert_with(|| serde_json::json!([]))
                    .as_array_mut()
                    .expect("generated allOf array")
                    .push(serde_json::json!({"anyOf": branches}));
            } else {
                object.insert("anyOf".into(), branches.into());
            }
        }
        for key in ["properties", "$defs", "patternProperties"] {
            if let Some(fields) = object.get_mut(key).and_then(Value::as_object_mut) {
                for schema in fields.values_mut() {
                    if *schema == Value::Bool(true) {
                        *schema = serde_json::json!({});
                    } else {
                        portable_schema(schema);
                    }
                }
            }
        }
        if let Some(items) = object.get_mut("items") {
            if *items == Value::Bool(true) {
                *items = serde_json::json!({});
            } else {
                portable_schema(items);
            }
        }
        for key in ["oneOf", "anyOf", "allOf"] {
            if let Some(branches) = object.get_mut(key).and_then(Value::as_array_mut) {
                for branch in branches {
                    portable_schema(branch);
                }
            }
        }
    }
}
fn definition<T: schemars::JsonSchema>(
    name: &'static str,
    description: &'static str,
    read_only: bool,
) -> Tool {
    let mut schema = serde_json::to_value(schemars::schema_for!(T)).expect("static schema");
    portable_schema(&mut schema);
    schema
        .as_object_mut()
        .expect("schema object")
        .insert("type".into(), Value::String("object".into()));
    let mut tool =
        Tool::new(
            name,
            description,
            schema.as_object().expect("schema object").clone(),
        )
        .with_annotations(ToolAnnotations::new().read_only(read_only).destructive(
            matches!(
                name,
                "ak820_keyboard"
                    | "ak820_update"
                    | "ak820_backup"
                    | "ak820_restore"
                    | "ak820_reset"
            ),
        ));
    let mut output = serde_json::to_value(schemars::schema_for!(dto::ResultEnvelope))
        .expect("static output schema");
    portable_schema(&mut output);
    tool.output_schema = Some(std::sync::Arc::new(
        output.as_object().expect("schema object").clone(),
    ));
    tool
}
fn tools() -> Vec<Tool> {
    cached_tools().to_vec()
}

fn cached_tools() -> &'static [Tool] {
    static TOOLS: std::sync::OnceLock<Vec<Tool>> = std::sync::OnceLock::new();
    TOOLS.get_or_init(build_tools)
}

fn build_tools() -> Vec<Tool> {
    vec![
        definition::<crate::ak820_offline_project::mcp::Request>(
            "ak820_project",
            "Edit a local 0.7.0-beta.1 project without HID. Use status, then new at revision 0. Read positions for key indices, legends, LEDs and bindings. Edit, undo, redo, import or export by revision. Read ak820://catalog for settings and units. No file paths.",
            false,
        ),
        definition::<crate::app::ak820_annotations_api::Request>(
            "ak820_annotations",
            "Read and edit desktop layer, macro and rule labels, descriptions and Combo colors. Read saved values while the desktop is open. Quit it before edits. All actions require --mcp-expose-bindings. Changes require control and the revision returned for that field. Local only. No keyboard access or paths.",
            false,
        ),
        definition::<keycodes::Request>(
            "ak820_keycodes",
            "Find assignable AK820 bindings by English or Russian words, QMK name, hex or numeric code. Target distinguishes physical key, encoder, macro event, combo, Tap Dance and Key Override. No device or project required.",
            true,
        ),
        definition::<backend::keyboard::Request>(
            "ak820_keyboard",
            "Use the session ID and generation from a full read. Read unlock state, history or Direct palette. To undo or redo a saved edit, pass the revision from history. Macro history requires --mcp-expose-bindings. With control access, request physical unlock, lock, set the OS indicator, apply one typed edit or play lighting. An rgb edit previews by default. Set save=true to persist the mode, speed, color and brightness, excluding the Direct palette. Track with ak820_operation. Never retries or automatically restores. Use follow_layout alone or with play. During playback, update_music and renew_playback take the active operation ID and playback_revision from progress. Check progress to confirm queued changes.",
            false,
        ),
        definition::<backend::maintenance::UpdateRequest>(
            "ak820_update",
            "Check the newest official release for this verified keyboard. Show the version, settings effect and reason before starting. Start requires control access, the returned offer_id and exact reset_settings value and a fresh physical hold. For a reset, explicitly choose settings_copy: choose_file opens a local save dialog for a settings report; skip starts without a report. Poll ak820_operation. No caller-supplied path, image, URL or target selection.",
            false,
        ),
        definition::<backend::maintenance::BackupInput>(
            "ak820_backup",
            "Check or create a backup with a full keyboard session. List, inspect and delete local backups with or without a session. Control access required for files. Use the exact backup_id. Delete only on explicit request with confirm_delete=true. No paths or backup bytes.",
            false,
        ),
        definition::<backend::maintenance::Restore>(
            "ak820_restore",
            "Use check, compare or start with a full control session. Compare reads the keyboard and lists sections that differ from backup_id without writing. Start rechecks the exact image and backup, saves a safety copy and requires a fresh physical hold. Poll ak820_operation.",
            false,
        ),
        definition::<backend::maintenance::Request<backend::maintenance::Reset>>(
            "ak820_reset",
            "Check or start a factory reset. Resets keys, encoder, behavior, macros and saved lighting without changing firmware. For an interrupted_macros session, clear_interrupted_macros clears only macros after saving a full memory copy. Requires full control and a fresh three-second Esc + Left Ctrl hold. Poll ak820_operation.",
            false,
        ),
        definition::<backend::maintenance::Help>(
            "ak820_help",
            "Search built-in AK820 help in English or Russian. All words must match. Leave query empty for all topics. Set tour to true to include the five steps of the desktop tour.",
            true,
        ),
        definition::<lighting::Request>(
            "ak820_lighting",
            "Edit lighting scenes, per-key colors and app rules. Preview built-ins, audio bars or OpenRGB frames. Load the desktop draft with load_desktop. Use load_app and save_app to edit a saved app scene. Saving needs control and both revisions. Only discover_apps with explicit consent reads running applications. Bind by temporary selection. No hardware writes.",
            false,
        ),
        definition::<crate::app::ak820_preferences_api::Request>(
            "ak820_preferences",
            "Read preferences or use input_language to sample the active English or Russian layout and its indicator mode. Changes require control access and the exact revision. Use backup_folder or usb_rule for status. Use export or import with confirm_file_dialog to let the user choose a local .entsettings file. Saved RGB rules can include program paths. Track dialogs and approved Linux USB rule setup with ak820_operation. gnome_focus checks window detection. install_gnome_focus installs and enables the bundled extension only with explicit user consent to share titles, app IDs and PIDs of open windows, including background windows, with other apps on the session bus.",
            false,
        ),
        definition::<crate::app::ak820_preferences_api::startup::Request>(
            "ak820_startup",
            "Read startup options. Control and the current settings revision are required to choose a unique enumerated device, clear the choice, or change launch at sign-in and minimized startup. No path or command inputs.",
            false,
        ),
        definition::<backend::application::Request>(
            "ak820_application",
            "About this desktop app and a local privacy-filtered technical report, optionally by operation_id. With control access, open or close a local key tester (no keystrokes shared), check GitHub for updates or download a newer verified package by offer_id. Track with ak820_operation. No automatic installation, keyboard access or caller-supplied URLs.",
            false,
        ),
        definition::<dto::Devices>(
            "ak820_devices",
            "Enumerate USB candidates without recognizing firmware.",
            true,
        ),
        definition::<dto::Session>(
            "ak820_session",
            "Open diagnostics or a verified full read, inspect the session or close it. Call ak820_devices after the editor connects to share its keyboard. Check data.shared in the open result. Read the affected section after EDIT_CONFLICT.",
            false,
        ),
        definition::<dto::Read>(
            "ak820_read",
            "Read live status or a verified full snapshot. Private bindings need --mcp-expose-bindings plus include_values:true. Select one layout layer or one macro slot with optional action offset.",
            true,
        ),
        definition::<dto::Tests>(
            "ak820_tests",
            "List or run bounded registered read-only protocol checks.",
            true,
        ),
        definition::<dto::Trace>(
            "ak820_trace",
            "Start, inspect or stop bounded metadata-only HID capture.",
            false,
        ),
        definition::<dto::Operation>(
            "ak820_operation",
            "Inspect or cooperatively cancel this process's operation.",
            false,
        ),
    ]
}
impl ServerHandler for Adapter {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_instructions("Enumerate candidates with ak820_devices, open one with ak820_session, then inspect the returned operation with ak820_operation. Use ak820_read for snapshots and ak820_trace for bounded metadata. Use ak820_project and ak820_lighting offline. Search actions with ak820_keycodes. See ak820://catalog for settings, limits and device permissions. Control mode cannot bypass physical confirmation or image policy. Mock evidence is simulated. Physical behavior is unqualified.")
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: tools(),
            ..Default::default()
        })
    }
    fn get_tool(&self, name: &str) -> Option<Tool> {
        cached_tools().iter().find(|t| t.name == name).cloned()
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let call = async {
            if let Some(router) = &self.router {
                router.call(&self.backend, request).await
            } else {
                let args = Value::Object(request.arguments.unwrap_or_default());
                self.backend.call(&request.name, args).await
            }
        };
        let result = tokio::select! {
            result = call => result,
            _ = context.ct.cancelled() => self.backend.cancelled_request(),
        };
        let failed = result["error"].is_object();
        Ok(if failed {
            CallToolResult::structured_error(result)
        } else {
            CallToolResult::structured(result)
        }
        .into())
    }
    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let mut resources: Vec<_> = self
            .backend
            .resources()
            .into_iter()
            .map(|(uri, name)| Resource::new(uri, name))
            .collect();
        if let Some(router) = &self.router {
            if let Some(session) = router.session().await {
                let remote = session
                    .list_resources(None)
                    .await
                    .map_err(|_| ErrorData::internal_error("Desktop connection lost", None))?;
                resources.extend(
                    remote
                        .resources
                        .into_iter()
                        .filter(|r| r.uri.starts_with("ak820://report/")),
                );
            }
        }
        Ok(ListResourcesResult {
            resources,
            ..Default::default()
        })
    }
    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let local = self.backend.resource(&request.uri);
        if local.is_none()
            && (request.uri.starts_with("ak820://report/")
                || request.uri.starts_with("ak820://trace/"))
        {
            if let Some(router) = &self.router {
                if let Some(session) = router.session().await {
                    return session
                        .read_resource(request)
                        .await
                        .map(Into::into)
                        .map_err(|_| ErrorData::invalid_params("Unknown desktop resource", None));
                }
            }
        }
        let value = local
            .ok_or_else(|| ErrorData::invalid_params("Unknown process-local resource", None))?;
        Ok(ReadResourceResult::new(vec![ResourceContents::text(
            serde_json::to_string(&value).expect("JSON"),
            request.uri,
        )])
        .into())
    }
}
#[cfg(test)]
mod schema_tests {
    use super::*;

    #[test]
    fn mcp_tool_schemas_have_object_roots_and_portable_any_values() {
        for tool in tools() {
            assert_eq!(
                tool.input_schema.get("type"),
                Some(&serde_json::json!("object"))
            );
            let output = tool.output_schema.expect("output schema");
            for key in ["data", "image"] {
                assert_eq!(output["properties"][key]["anyOf"][0]["type"], "object");
                assert_eq!(output["properties"][key]["anyOf"][1]["type"], "null");
            }
            assert_eq!(output["properties"]["verification"]["type"], "object");
            assert_eq!(
                output["$defs"]["Failure"]["properties"]["details"]["type"],
                "object"
            );
        }
    }

    #[test]
    fn tools_expose_the_shared_project_and_diagnostics() {
        let names: Vec<_> = tools()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect();
        assert_eq!(
            names,
            [
                "ak820_project",
                "ak820_annotations",
                "ak820_keycodes",
                "ak820_keyboard",
                "ak820_update",
                "ak820_backup",
                "ak820_restore",
                "ak820_reset",
                "ak820_help",
                "ak820_lighting",
                "ak820_preferences",
                "ak820_startup",
                "ak820_application",
                "ak820_devices",
                "ak820_session",
                "ak820_read",
                "ak820_tests",
                "ak820_trace",
                "ak820_operation"
            ]
        );
    }

    #[test]
    fn portable_schema_preserves_nullable_integer_constraints() {
        let mut schema = serde_json::json!({
            "type": ["integer", "null"], "format": "uint32", "minimum": 0,
            "anyOf": [{"const": 1}, {"type": "null"}]
        });
        portable_schema(&mut schema);
        assert_eq!(schema["minimum"], 0);
        assert_eq!(schema["maximum"], u32::MAX);
        assert!(schema.get("format").is_none());
        assert_eq!(
            schema["anyOf"],
            serde_json::json!([{"const": 1}, {"type": "null"}])
        );
        assert_eq!(
            schema["allOf"][0]["anyOf"],
            serde_json::json!([{"type": "integer"}, {"type": "null"}])
        );
    }

    #[test]
    fn generated_tool_schemas_preserve_integer_bounds_and_nullable_inputs() {
        let tools = tools();
        let tests = tools.iter().find(|t| t.name == "ak820_tests").unwrap();
        let run = &tests.input_schema["oneOf"][1]["properties"];
        assert_eq!(
            run["device_session_id"]["anyOf"],
            serde_json::json!([{"type": "string"}, {"type": "null"}])
        );
        assert_eq!(run["seed"]["minimum"], 0);
        assert_eq!(run["seed"]["maximum"], u32::MAX);
        let output = tests.output_schema.as_ref().unwrap();
        let generation = &output["properties"]["session_generation"];
        assert_eq!(generation["minimum"], 0);
        assert_eq!(generation["maximum"], u64::MAX);
        assert!(generation.get("format").is_none());
    }

    #[test]
    fn mcp_portable_schema_keeps_boolean_constraints() {
        let mut schema = serde_json::json!({
            "properties": {"any": true, "nested": {"items": true}},
            "additionalProperties": false,
            "required": ["any"]
        });
        portable_schema(&mut schema);
        assert_eq!(schema["properties"]["any"], serde_json::json!({}));
        assert_eq!(
            schema["properties"]["nested"]["items"],
            serde_json::json!({})
        );
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], serde_json::json!(["any"]));
    }
}
