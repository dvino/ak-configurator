[Русский](ru/MCP.md)

# AK Configurator over MCP

This guide covers `desktop-dev`, including changes since 0.2.0-beta.1. See the [published MCP guide](https://github.com/dvino/ak-configurator/blob/v0.2.0-beta.1/docs/MCP.md) for the earlier binary. The firmware contract was verified offline. Physical keyboard behavior remains untested.

The server supports only the exact 0.7.0-beta.1 Main build. The editor checks the full packed CODE hash. A matching layout or settings format alone cannot identify the image. See [compatibility](STATUS.md).

The desktop executable can run a local MCP server with 19 tools. A single process holds the working project, lighting draft and device session. There is no MCP network listener. Use a separate process for each client.

## Connect

1. Use the absolute path to the executable from the [desktop archive](INSTALL.md) or [build with MCP](../BUILD.md). Keep the audio helper beside it in `audio`.
2. Set the client arguments to `["--mcp-stdio"]`. This starts in read-only mode. Discovery of tools and resources opens no keyboard. In-memory edits and previews are available immediately.
3. To change desktop preferences or control a device, explicitly launch with `["--mcp-stdio", "--mcp-access=control"]`. Use **Quit** before writing desktop preferences. In 0.1.0, also quit before taking ownership of the same keyboard. Closing the window can leave the indicator helper running. Reopen it by launching the app again. Access cannot be elevated in a running process.

Give control only to a trusted client. It can change local preferences, sign-in settings and logging, check GitHub for updates, use audio capture and start a local OpenRGB listener. It can also access private backup files and request keyboard operations. [Device checks](DESKTOP.md) and physical confirmation still apply. The MCP client cannot supply a raw packet, binary, address, path, unlock override or alternate target.

`--mcp-expose-bindings` is a separate, optional flag in either mode. A client with this flag can request personal key assignments and macro contents. Only add it for a private session. Local project data supplied by the client, desktop preferences and saved application rules can also contain private information.

### Running MCP alongside the editor on desktop-dev

In 0.2.0-beta.1, keep the server and editor open together. Keycode search, help, local projects and reading saved preferences need no keyboard connection. The server cannot see unsaved changes in the window.

1. Start MCP and the editor under the same account in either order. Select the keyboard in the editor and wait for settings to load.
2. Call `ak820_devices`. Use `ak820_session` with `action: "open"` and `load: "full"` for the selected keyboard. Check the operation result for `data.shared: true`.
3. After editing in the window, call `ak820_read` for the changed section. Verified MCP writes appear automatically in the editor. Closing the MCP session leaves the editor connected.

The editor keeps the USB connection. The processes use a local socket on Linux and macOS or a named pipe on Windows. The startup permissions for private reads and control still apply. Physical confirmation is still required. For `DEVICE_BUSY`, wait for the pending operation or stop lighting playback. After a keyboard reconnect, close the stale session and select the device again.

During desktop playback, MCP reads settings and edits bindings between frames. The next frame may be delayed while an operation runs. Stop desktop playback before changing lighting through MCP, creating or restoring a backup, resetting the keyboard or installing firmware. Both `show_frame` and `play` use the requested revision of the MCP draft. For `INVALID_LIGHTING`, check the revision and the scene source.

When MCP starts playback, the editor regains access between frames. Playback stops if the editor is busy, the device changes or another source takes over lighting. Check the state before restarting. The `restore_effect` command verifies ownership of the last frame even after a settings read.

If standalone MCP already opened this keyboard, the editor asks the server for ownership. MCP closes an idle session and confirms the helper has exited. The editor verifies the firmware again. A handoff does not interrupt a write, physical confirmation or playback. Wait for any active operation to finish.

After a handoff or a lost connection, call `ak820_devices` again and open a fresh session. The old ID is invalid. Project and lighting drafts stay in the MCP process. If the connection dropped, verify the last operation before writing again. MCP never replays writes. Quit both processes before updating the application.

## Try it without USB

Call `ak820_project` three times with these arguments in order. The first call creates the standard 0.7.0-beta.1 project contract in the local draft. The next one reads 16 positions. The last one sets the Combo interval to 42 ms.

```json
{"action":"new","revision":0}
{"action":"read","section":"positions","offset":0,"limit":16}
{"action":"set_qsid","revision":1,"qsid":2,"value":42}
```

Read `data.revision` after each change. An out-of-date revision fails without replacing the draft. `status` returns the current revision and undo/redo depths. `undo` and `redo` replay the last local project change and each advance the revision; the history holds up to 64 changes. Export before closing the process to retain the project.

| Local tool | Use |
| --- | --- |
| `ak820_help` | Set `language` to `en` or `ru`. The optional `query` matches all words. Set `"tour":true` to include the five steps of the desktop tour in `tour`. |
| `ak820_keycodes` | Search by QMK name, hex, number or English/Russian words. Use `target` for keys, knob, macro events, Combo, Tap Dance, Alternate Repeat or Key Overrides. Up to 48 results per page. |
| `ak820_project` | Edit layers, keys, encoder, macros, RGB, combos, key behavior, Tap Dance, Alternate Repeat and overrides. Read 1–16 records at a time. `positions` lists all 83 positions with factory legends, current bindings, coordinates and LED indices. The encoder press has no LED. |
| `ak820_annotations` | Read or edit local labels, descriptions and Combo colors. Requires `--mcp-expose-bindings`; changes also require control and the field's current revision. It never accesses the keyboard or accepts paths. |
| `ak820_lighting` | Edit a scene or palette, set effects, colors, brightness, quiet hours and app rules, undo or redo, import, export and render previews. |
| `ak820_preferences` | `read` returns desktop options and the revision. `input_language` reads the current input language without opening the editor. It returns `en`, `ru` or `null` and the corresponding indicator mode. A missing sample sets `available` to `false`. `set` needs control and the revision. It can change language, theme, scale, close behavior and indicator choices. Set `theme` to `system`, `light` or `dark`. |
| `ak820_startup` | Read startup preferences, choose or clear a preferred keyboard and change launch at sign-in. |
| `ak820_application` | App details, local technical report, separate key tester window and application update checks and downloads. |

For a large project use `export` with byte `offset` and `length` of up to 16384. Decode `data` as base64 and continue to `total`. Upload with `import_start`, consecutive `import_chunk` calls with byte offsets and base64 data, then `import_finish`. Use the same revision throughout the upload. The project limit is 2 MiB. Only a project for the exact supported build is accepted. An oversized record can be read via chunked export.

For lighting, start with `read`. Call `bind_app` with the current `revision`, `executable: "example.exe"` and `preset: "game"`. Try `preview_app` with the new revision, `elapsed_ms: 730`, `local_minute: 765` and the same executable. Omit the executable to preview the desktop. `load_desktop` replaces the draft with saved data. `save_desktop` needs control, the draft revision and the current `preferences_revision`. See [lighting](RGB-PLAN.md) for all five modes and the limits on local services.

`export` returns the complete local scene preset; `export_palette` returns only its base palette. `export_frame` returns a flat palette for the requested preview time. If enabled layers use audio or OpenRGB, previews and frame exports use synthetic inputs and return `synthetic_inputs: true`; they do not start a helper, contact OpenRGB or access a keyboard. `import` replaces the scene from a bounded AK820 scene preset. `import_palette` replaces the base palette and removes all layers. These preset operations do not include application rules or shared-scene links.

For saved per-app scenes, use `load_app` with the rule `index`, edit the scene, then call `save_app` with the current lighting and `preferences_revision` values. Saving requires control. `discover_apps` needs control mode and `opt_in: true`. It returns an application name and a temporary selection token valid for 60 seconds. Bind with `bind_discovered_app` before expiry. Paths, window titles, process IDs and application contents are not returned. Discovery does not run until explicitly requested.

`load_app` resolves the selected rule, including a linked shared scene, into the local draft. Saving an edited linked scene through `save_app` is rejected while that application remains linked; detach the shared scene in the desktop app first. Exporting and importing a scene preset copies scene data only and does not recreate or alter shared-scene links.

On Linux the name can include an application ID or window class to distinguish programs that use the same executable. On KDE, discovery pairs each window class with the executable verified locally for its process. Windows with no verifiable executable are skipped. Neither paths nor process IDs are returned to the MCP client. `apps` returns the `index` of each rule and an optional descriptive `name`. To preview that exact scene, pass its `index` to `preview_app` in place of `executable`. Omit both fields to preview the desktop.

`ak820_annotations` supports `layer`, `macro`, `tap_dance`, `combo`, `key_override` and `alt_repeat` labels/descriptions, plus `combo` colors. In 0.2.0-beta.1, saved annotations can be read with the editor open. Quit before editing them. Read a target and field, then use its returned revision for `set_text`, `set_color` or `clear`. Values remain local. All annotation reads and changes require `--mcp-expose-bindings`; changes also need control access. These values can reveal personal configuration.

### Key behavior

Read `settings` in `ak820://catalog`. The 0.7.0-beta.1 contract has 30 settings: the Vial namespace (`FE`) has IDs `1–7` and `9–27` (26 entries); the AK820 namespace (`FD`) has IDs `22–25` (4 entries). IDs 22–25 exist in both namespaces and have different meanings, so always pass `namespace` for those IDs. For example, `{"action":"set_qsid","revision":1,"namespace":"ak820","qsid":22,"value":1}` selects Russian Caps Word, while `{"action":"set_qsid","revision":1,"namespace":"vial","qsid":22,"value":1}` enables Vial's permissive hold. To set the Combo interval to 65 ms, use `{"action":"set_qsid","revision":1,"qsid":2,"value":65}`. Replace the revision with the current project revision. Catalog ranges and defaults are authoritative.

For Auto Shift, `qsid` 3 holds the full bit mask. Add the values of the desired flags. Enable is 1, modifiers 2, exclude Tab and symbols 4, exclude numbers 8, exclude letters 16, repeat 32 and single tap on hold 64. For letters alone with Auto Shift on, use 13. Set the hold time in milliseconds with `qsid` 4. Editing the project leaves device memory unchanged.

### Scene parameters in desktop-dev

`ak820_lighting` accepts a `layer.advanced` object in `set_layer`. Omit it for the original behavior. A wave can use `{"wave_phase":128,"wave_reverse":true,"blend":"screen"}`. Only use options matching the effect. The editor applies blending and opacity before the final brightness cap.

| Field | Accepted values |
| --- | --- |
| `blend` | `normal`, `additive`, `multiply`, `screen` |
| `wave_phase`, `wave_reverse` | 0–511 in units of 1/512 of a cycle, and a Boolean |
| `wave_angle`, `wave_width` | Rotation −180–180 degrees and wavelength 25–400 percent of the original |
| `gradient_positions`, `gradient_colors` | Up to three intermediate RGB stops (channels 0–255); optional strictly increasing positions 1–254 must match the stop count |
| `rain_density`, `rain_trail`, `rain_fade` | 1–16 lanes, trail length 1–255 in units of 1/256 of the axis, and fade curvature 1–100 percent |
| `breathing` | Three integers for attack, hold and release totaling 255. Attack and release must be positive. |

An empty or all-default object is invalid. The scene exporter uses version 3 when a layer uses version-3 controls and version 2 otherwise. The decoder rejects version-3 controls in version 2 and files over 64 KiB. Static palettes keep their original format. Local preview time and layer isolation stay out of device streams. Rendering applies the final brightness cap of 160 after layer composition and opacity.

`set_colors` edits the base palette when the scene has no layers. With layers present, it adds a removable solid top layer named `Pinned color`; it does not overwrite the base palette or existing effects. The scene supports at most 16 layers, so a color edit that would need a seventeenth layer fails without changing the draft. LED indices are 0–81; the encoder press has no LED.

For example, `{"action":"set_colors","revision":4,"indices":[0,1],"color":[255,0,0]}` edits the base palette in a scene with no layers. In a layered scene, the same request adds a top color layer instead. A version-3 wave can use `layer.advanced` set to `{"wave_phase":128,"wave_reverse":true,"blend":"screen"}`; export then uses scene version 3.

On `desktop-dev`, `ak820_keycodes` uses the AK820 meanings of `KC_CPNL` (0xBF), `KC_ASST` (0xC0), `KC_MCTL` (0xC1) and `KC_LPAD` (0xC2). The names `TL_LOWR` and `TL_UPPR` find the two Tri Layer actions. `KC_MEH` and `KC_HYPR` are modifier combinations without a following key. Set the destination before searching. A result for a key may be unavailable as a trigger.

### Macro steps in desktop-dev

The `tap`, `down` and `up` steps preserve `KC_MCTL` and `KC_LPAD` on readback and in undo history. Submit the keycode itself, such as `0x5200` (20992 in JSON). The encoder handles the reserved `FFxx` byte pattern. Code `0` ends a slot and cannot be a macro operand. One `delay` step accepts 0 to 65024 ms. Split a longer pause across several steps.

When opening a local project, the editor compares each macro’s steps with its saved bytes. If they differ, `import_finish` returns `INVALID_PROJECT` and keeps the open project and its revision. The same check applies to files opened in the desktop app.

## Desktop controls

Read `ak820_preferences` before `set`. Include the current `revision` and only the fields to change. For example, `{"action":"set","revision":"…","theme":"system","accent":"teal"}` uses the system theme and a teal accent. Other accents are `rose`, `violet`, `blue`, `amber` and `copper`. For bilingual legends use `"key_legend_layout":{"layout":"ru","order":"english_first"}`. Alternatives are `ru-engineering`, `ru-typewriter` and `secondary_first`. English-only `en` uses `english_first`. The schema also lists switches for shifted number symbols, hover previews, middle click, the footer and guides. `diagnostics_enabled` changes local desktop logging on the next launch. Logs stay on the computer.

The legacy field `show_made_by_signature` round-trips with preferences. The footer ignores its value. About retains the upstream credit.

To transfer [app preferences](DESKTOP.md#transfer-app-settings), quit the desktop editor and use control access. Call `ak820_preferences` with `{"action":"export","revision":"…","confirm_file_dialog":true}`. For import, use `"action":"import"`. The user chooses an `.entsettings` file in the system dialog. Export requires a new file name. Local files may contain program names and paths. The MCP client cannot supply a path or read the file contents.

Check the result with `ak820_operation`. Dismissing the dialog returns `cancelled: true`. If preferences changed while the dialog was open, call `read` again. Import saves a separate copy first. A successful import returns `backup_created: true` and the new `revision`. Cancelling before the write or closing the client discards any later file selection. Close the system dialog if it remains visible. Once the write begins, `cancellable_now` is `false`.

`backup_folder` reports whether a custom folder is set without returning its path. `choose_backup_folder` opens a local operating-system folder picker only after `confirm_folder_dialog: true`; `reset_backup_folder` restores the default. Both need control and the current revision. The caller cannot supply a path, and the result does not disclose the selected path. `usb_rule` reports Linux USB rule status. `install_usb_rule` is Linux-only and requires control, the current revision and `confirm_usb_rule: true`; the operating system may ask for authorization. Poll `ak820_operation` for either interactive action. Neither action opens or writes a keyboard.

On Sway and Hyprland, `input_language` reads the layout through the compositor’s local socket. Sway keyboards must agree on one language. Hyprland must identify a single primary keyboard. An unavailable compositor, ambiguous result or unsupported language returns `available: false`. No keystrokes are read.

On GNOME Wayland, call `ak820_preferences` with `{"action":"gnome_focus"}` to check window detection. The `shares_on_session_bus` field lists what the enabled extension shares with other apps in the session. These are window titles, application IDs and process IDs. The field `includes_background_windows: true` means other apps can request details of background windows too. The response itself contains no window details. Get explicit user consent before installation. In control mode call `{"action":"install_gnome_focus","revision":"…","confirm_session_window_details":true}` with the current preferences revision. Only the bundled extension can be installed. After upgrading GNOME, repeat setup to [refresh the extension metadata](RGB-PLAN.md#apps). If GNOME disallows user extensions, installation fails without changing GNOME files or settings. If `restart_required: true`, sign out and back in. Check `active` with `gnome_focus` again. IBus language detection works without the extension.

`ak820_startup` uses the same revision. `read` returns the saved options. `set_device` requires the `device_id` of a unique candidate from `ak820_devices`. `clear_device` returns to manual selection when multiple boards are present. `set_launch` requires both `launch_at_startup` and `launch_minimized`. It changes the current user's sign-in registration for the desktop app. These operations never open a keyboard.

In read-only mode, `ak820_application` accepts `{"action":"report"}`. It returns an `ak820-support-1` snapshot of this process, the current session checks and the latest tracked operation. Supply `operation_id` to select an earlier operation. Unknown details are `null`. The report excludes error text, session IDs, keystrokes, bindings, macros, files and personal paths. `issue_url` points to a blank GitHub form. Nothing is submitted automatically.

With control access, `{"action":"open_key_tester","confirm_open_window":true,"language":"english"}` opens a separate local window. Choose `russian` for Russian or omit `language` to use the system language. `close_key_tester` closes that window. Track both with `ak820_operation`. The window also closes on server exit. MCP only receives the window state. Keystrokes in this window or the editor stay private. The tester needs no keyboard connection or USB permission.

`ak820_application` with `action: "about"` reads local version information. In control mode, `check` queries GitHub. When only previews are published, a stable check returns `update_available: false` and `prereleases_only: true`. It provides no download offer. Set `include_prereleases: true` to include previews.

The check reads up to ten pages of 20 releases, with a 2 MiB limit per page. After a full page it checks the next page even if the pagination link is missing. A full tenth page, an incomplete response, an invalid release identity or a repeated published tag stops the check with an error.

**App updates.** If `update_available` is true, call `download` with the returned `offer_id`. Poll `ak820_operation` for both jobs. The app checks the release again and verifies SHA256 against release metadata. Read `release_url`, `cache_hint` and `install_hint` in `data.result.data`. MCP does not start installation or update keyboard firmware with this action.

On Windows, 0.2.0-beta.1 verifies the signed build report and saves the `-setup.exe` in a separate folder under `%TEMP%`. Find the path in `cache_hint`. Wait for keyboard writes to finish, quit the app with **Ctrl+Q**, stop any standalone MCP server and run the downloaded file. On Linux and macOS the archive goes into `ak-configurator/app-updates` in the application cache. See [installation](INSTALL.md).

## Work with a keyboard

| Tool | Actions |
| --- | --- |
| `ak820_devices` | Set `refresh` to `true` to enumerate USB candidates. A match here does not identify a build. |
| `ak820_session` | `open` takes a returned `device_id` and `load` set to `diagnostics` or `full`. Keep the final `device_session_id` and `session_generation`. Use the ID for `status` and `close`. |
| `ak820_operation` | For an accepted operation, call `status` with `data.operation_id` until the state is terminal. Check the nested `result`. Use `cancel` only while cancellable. |
| `ak820_read` | Supply the session ID and `section`. Read identity, capabilities, storage or connection. A full session adds settings, RGB, layout, macros, combos, Tap Dance, Alternate Repeat and overrides. |
| `ak820_keyboard` | In a full session read the lock state, edit history or Direct palette. Control adds lock, physical unlock, indicator, layout tracking, typed edits, history undo/redo, frames, palettes, playback, lights off and effect restoration. |
| `ak820_update` | `check` returns the selected version and effect on settings. `start` requires control, both session fields, `offer_id` and `reset_settings`. |
| `ak820_backup` | `check` or `create` on a keyboard. Use `list`, `inspect` and `delete` to manage local copies. |
| `ak820_restore` | `check` for availability. Use `compare` or `start` with the exact `backup_id` for this image. |
| `ak820_reset` | `check` describes what resets. `start` restores factory settings without changing the firmware. |
| `ak820_tests` | `list` or `run` with `suite_id: "protocol.smoke"`. The mock also provides `protocol.errors`. |
| `ak820_trace` | `start` in `metadata` mode, `status` and `stop`. At most 60 seconds and 8 MiB. No payloads. Pages hold up to 128 records. |

A full read checks the image and storage. Private sections return counts or lengths by default. To read values, start with `--mcp-expose-bindings` and add `include_values: true` to the individual `ak820_read` call. For `layout` select one `layer` from 0 to 5. For `macros` select one `slot` from 0 to 15 and follow the action offset, up to 64 actions per page. For `combos`, `tap_dance`, `key_overrides` and `alt_repeat` omit the selectors.

Pass both session fields to each keyboard operation. For example, a `command` of `{"action":"unlock_status"}` reads the lock. `play` takes a lighting revision, a `source` with `kind` set to `scene`, `applications`, `layered`, `spectrum_test`, `system_audio` or `open_rgb`, and a `duration_ms` of 100–3600000. For a mixed scene with explicitly granted audio capture, use `{"kind":"layered","audio":{}}`; add `"applications":true` and/or `"openrgb_port":6742` only when those inputs are used. Set `follow_layout` to `true` for the configured OS indicator during playback. The separate `follow_layout` action runs it alone. Stopping can leave a frame visible. Use `restore_effect` for an explicit verified return.

For live audio playback, `update_music` takes the active playback `operation_id` and `playback_revision` from operation progress, plus updated display and color values. `renew_playback` uses the same identifiers and a new duration of 100–3600000 ms. Both return whether the change was queued; poll `ak820_operation` to confirm it was applied. A stale revision or inactive operation fails. These actions update the running playback and do not start a second capture.

On `desktop-dev`, a saved `apply` checks the target against the session snapshot before writing. If the target changed, `EDIT_CONFLICT` clears the undo and redo history and leaves the keyboard unchanged. Read the affected section with `ak820_read` and review the change before submitting a new edit. Reading a private layout layer updates the comparison for that layer only. A macro edit replaces all slots. Lighting edits compare saved settings and ignore temporary previews.

`history` returns only the history revision and undo/redo depths, not prior values. `undo` and `redo` require control, the current history revision and an unlocked, verified 0.7.0-beta.1 session. Each checks that the current keyboard value still matches the expected history entry, applies one inverse or forward edit, then reads settings back before advancing history. A mismatch clears stale history and returns an error. Macro values are never included in history results; macro edits are undoable only with `--mcp-expose-bindings`. The same flag is required to read macro values.

The `unlock` prompt lasts up to 60 seconds. Hold Esc and left Ctrl together for three seconds when prompted. On cancellation, EOF or expiry the server ends its own pending hold on the same connection. It allows up to five extra seconds for one lock command and one status read. A USB timeout or invalid reply stops the session without a retry.

The `applications` source uses the desktop scene when the active window is unavailable. On GNOME Wayland, automatic switching needs the [Entropy extension](RGB-PLAN.md#apps). App discovery still requires control access and `opt_in: true` on each `discover_apps` request; loading or previewing a scene does not run discovery.

The packaged audio helper starts only when a playback request explicitly supplies `system_audio` or an `audio` grant in a `layered` source. The helper is stopped when the playback ends. Keep it in the executable's `audio` directory. Missing or failed helper startup fails that playback; it does not switch to another source. OpenRGB starts only for an explicitly selected `open_rgb` source or a `layered` request with `openrgb_port`.

`layered` playback can combine the desktop scene, application rules, audio and OpenRGB. Pass `applications: true` to include application rules, `audio` with its complete options object to grant audio capture, and `openrgb_port` to grant the local listener. The request must grant exactly the external inputs used by enabled scene layers; an omitted, extra or invalid grant fails. A scene or saved application rule cannot start a helper or listener by itself. The permissions apply to this playback only. Legacy `system_audio` and `open_rgb` source kinds remain available as explicit single-source requests. Future source types remain unavailable until added to the closed MCP schema.

### Saving settings

Use a `full` session with control access and inspect the live image and capabilities first. The exact editor is available only when the full packed CODE hash and settings schema identify pinned 0.7.0-beta.1. A beta.5, beta.6 or 0.6.0 (beta.7 Main) recognized older image is `update_only`: diagnostics and eligible update checks only, no settings editor, saved setting writes, backup, restore or factory reset. An unknown image remains blocked. The source catalog currently reports `hardware_validated: false`, `settings_writes_authorized: false`, `backup_authorized: false` and `restore_authorized: false`; these catalog flags do not grant or deny the separate desktop Vial session methods. Read the session's `writes`, `backup`, `restore`, `factory_reset`, `update` and `physical_behavior_validated` values for live permissions. Source-level support is not proof of device behavior.

1. For a saved edit, request `{"action":"unlock"}` in the `command` field of `ak820_keyboard` and complete the fresh physical confirmation: hold Esc and left Ctrl together for three seconds when prompted. A previous unlock does not count. A request on a locked keyboard returns `DEVICE_LOCKED`.
2. Send `command` with `action: "apply"` and an `edit` of kind `key`, `encoder`, `macros`, `combo`, `tap_dance`, `key_override`, `alt_repeat`, `qsid` or `rgb`. For example, `{"action":"apply","edit":{"kind":"qsid","id":2,"value":65}}` sets the Combo interval to 65 ms. A macro edit supplies all 16 slots. Their encoded data shares a 4096-byte area; reject an edit that exceeds it.
3. For RGB, omitting `save` or setting it to false previews the effect and needs no unlock. Set `save: true` to store the built-in mode and parameters. Direct colors and streamed frames remain temporary.
4. Check the operation result and readback. Use `{"action":"lock"}` when done.

`direct_v1` in session capabilities refers to the stable Direct palette format used by `read_palette` and `load_palette`. It is separate from local scene presets and does not authorize saved setting writes. In the mock backend, volatile keyboard lighting results report `scope: "simulation"`, `readback: "model_only"` and `synthetic: true`; they do not establish device behavior. Scene previews and exports use `synthetic_inputs` to identify substituted external inputs.

### Dynamic records

The full session exposes eight Combo entries, eight Tap Dance entries, eight Key Override entries and eight Alternate Repeat entries. Reads return these records only for an exact editable 0.7.0-beta.1 image. Use `--mcp-expose-bindings` plus `include_values: true` when reading private values.

A Combo uses two to four distinct keys, including unmodified system, media and mouse keys. Fill unused positions with `0`. Partial rows are valid during editing. Tap Dance has four actions and a tapping term. All eight slots (`0x5700–0x5707`) can be assigned to knob directions. Macro steps cannot invoke Tap Dance.

Knob turns cannot trigger Combo. Combo and Tap Dance outputs include layer actions, Caps Word and modified media and mouse actions. Auto Shift changes last until restart; One Shot changes are saved; Layer Lock toggles the highest active layer. Dynamic Macros use two RAM slots sharing 255 completed taps; recording replaces the slot and restart clears both. They are separate from the 16 saved macros. This local project command sets a Combo that toggles Caps Word (`31859`, or `0x7c73`) — `{"action":"set_combo","revision":1,"index":0,"keys":[4,5,0,0],"output":31859,"name":"","description":"","color":0}`. The next command assigns A on tap and a mouse action (`205`, or `0x00cd`) on hold — `{"action":"set_tap_dance","revision":2,"index":0,"outputs":[4,205,0,0],"term":200,"name":"","description":""}`. Both calls change only the project.

Use `ak820_keycodes` with `target: "alt_repeat"` to find Alternate Repeat actions. An enabled two-way A/B rule looks like `{"action":"set_alt_repeat","revision":3,"index":0,"keycode":4,"alt_keycode":5,"allowed_mods":3,"options":10,"name":"","description":""}`. A default rule can have source `0`. A matching rule with output `0` suppresses the built-in alternative. To change the keyboard, use `ak820_keyboard` with `apply`. The same session and image checks apply as for other persistent edits.

### Backups and factory reset

- Use control access. The list returned by `ak820_backup` includes settings backups with IDs and dates. `update_copies` lists historical pre-update memory copies. These copies cannot restore settings. Neither user-selected settings reports nor OEM files are added to the list. No backup path or data is sent.
- `inspect` and `delete` require a unique `backup_id` from the configured desktop folder. Delete only at the user's request with `confirm_delete: true`. For the three file actions either pass both session fields or omit both. An incomplete or stale session fails.
- Use `create` with a full session to save and verify the current keyboard settings. Cancel while `cancellable_now` is `true`. Once the archive starts saving, wait for the final result. Call `ak820_restore` with `action: "compare"` to get `different` and the affected `sections`, without sending a setter.
- Ask before starting a restore or reset. Send `action: "start"` with the session fields and, for restore only, the selected `backup_id`. The app checks the keyboard again and saves its current settings before any change. A restore that exactly matches the keyboard returns `changed: false` without a write. A factory reset always reapplies the base layer and session settings, even when saved values already match the defaults.
- Follow `ak820_operation`. Both procedures require a new three-second hold even when already unlocked. On success check `verification.nvm_readback` and retain `data.safety_backup_id` to return to the previous settings. Stopping after a write can leave partial changes. Reopen a stopped session and inspect the keyboard before continuing.

If a full read reports `state: "interrupted_macros"`, all 16 macros are disabled. `ak820_reset` with `action: "check"` reports the reason and the `repair` option. Ordinary `start` cannot clear this state. With the user's agreement, send `action: "clear_interrupted_macros"` and both session fields in control mode. The server verifies and saves the full memory, requests a fresh hold and clears only the macros. Poll `ak820_operation` until the session is ready again. A successful result has `memory_copy: true` and `factory_reset: false`. The optional `interrupted_macro_copies` list contains dates of these snapshots. They cannot restore interrupted data.

## Keyboard updates

A recognized beta.5, beta.6 or 0.6.0 (beta.7 Main) image returns `state: "update_only"`: diagnostics and eligible update checks are available, but settings editing is blocked. Check the live session and offer for current permissions. Unknown images remain blocked.

1. Call `ak820_update` with `action: "check"`, `device_session_id` and `session_generation`. The real keyboard can be opened with either load mode. The check is read-only. When `available` is false, report `reason` and `message`. Only `current` means there is no newer build. The same build republished under a new number can also return `current`. The reason `ambiguous_image` indicates conflicting records for the same program.
2. When available, show `release`, `target`, `message` or `message_ru`, `offline`, `release_notes_url`, `target_editor_supported` and `target_update_source_supported`. A false value for the first support flag means the editor requires a newer app. A false value for the second means a newer app is needed for subsequent firmware updates. The current offer can still be installed. The exact `settings_reason` and `reset_settings` values come from the returned offer. Do not assume compatibility or reset behavior from a version label, and do not start an offer until it is published and verified. Do not start without the user's decision.
3. In a control session send `action: "start"` with both session fields and the exact `offer_id` and boolean `reset_settings` returned by the check. A missing or mismatched offer requires another check. A new check replaces the old result. A new session always needs its own check. When `reset_settings` is true, the check returns `settings_copy_choices` with `choose_file` and `skip`. Ask which to use. Supply the selected value as `settings_copy` on start. The first opens a local Save As dialog for a private JSON report. Cancelling it stops the request. If saving fails, stop and check again before any new attempt. The caller cannot supply a path. If settings are retained, the list is empty and the field must be omitted.
4. Follow `ak820_operation`. Close a stopped session before opening another. The report stays local and may contain private macro text. It can help reconstruct compatible settings after a reset. Review actions with the user before writing anything. The mock backend has no installable offer. First installation from OEM is available only in the desktop app.

For a live start, `verification.installer` gives the number of control requests to the helper, whether handoff and erase were requested and how many blocks the helper accepted. `setters_sent` includes those control requests, including failed attempts. It cannot prove a USB transfer. Only `full_rom_readback: "verified"` confirms the resulting image. This workflow has been tested with models only. Cancelling before handoff retires the session without requiring recovery.

An eligible update requires a fresh hold of Esc and left Ctrl for three seconds on the same keyboard. Follow the operation prompt. During physical confirmation, `progress.hold.remaining_ms` reports the keyboard’s remaining time in 100 ms steps. It is `null` before the first sample. The separate `unlock` command returns `progress.remaining_ms` while the keys are held. Releasing either key early restarts the countdown. A previous unlock does not count. Once the loader handoff starts, cancellation is unavailable. On a timeout, device change, storage fault or bad readback, stop and inspect the error. Never automatically retry, reset or restore.

## Client reference

- Use `tools/list` for the exact closed schemas and the 19 tool entries' annotations. `ak820://server` describes access and privacy. `ak820://catalog` lists the single build, settings, ranges, modes and permissions. `ak820://inputs` is empty. Reports use `ak820://report/{id}` and trace pages use `ak820://trace/{id}/page/{n}`, starting at zero.
- Use newline-delimited UTF-8 JSON. Keep each request below 65536 bytes. Duplicate arguments in a request with an unambiguous ID yield an invalid request error. Oversized, unparseable or incomplete input can be discarded. Bound client wait times.
- Inspect `status`, `error.code`, `data` and `verification` in the structured result. A stale session needs a new explicit open. An image policy refusal cannot be cleared by switching access mode.
- Production uses `rmcp 3.8.0` over standard input and output and does not include the mock backend; it rejects `--mcp-backend=mock`. Only a development build with `mcp-mock` accepts that flag for isolated tests. Simulated results make no device claims. See [status](STATUS.md) for client and platform coverage.
