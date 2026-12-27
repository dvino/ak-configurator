[Русский](ru/MCP.md)

# AK Configurator over MCP

The desktop executable can run a local MCP server. A single process holds the working project, lighting draft and device session. There is no MCP network listener. Use a separate process for each client.

## Connect

1. Use the absolute path to the executable from the [desktop archive](INSTALL.md) or [build with MCP](../BUILD.md). Keep the audio helper beside it in `audio`.
2. Set the client arguments to `["--mcp-stdio"]`. This starts in read-only mode. Discovery of tools and resources opens no keyboard. In-memory edits and previews are available immediately.
3. To change desktop preferences or control a device, explicitly launch with `["--mcp-stdio", "--mcp-access=control"]`. Use **Quit** in the desktop app before writing preferences or taking ownership of the same keyboard. Closing the window can leave the indicator helper running. Reopen it by launching the app again. Access cannot be elevated in a running process.

Give control only to a trusted client. It can change local preferences, sign-in settings and logging, check GitHub for updates, use audio capture and start a local OpenRGB listener. It can also access private backup files and request keyboard operations. [Device checks](DESKTOP.md) and physical confirmation still apply. The MCP client cannot supply a raw packet, binary, address, path, unlock override or alternate target.

`--mcp-expose-bindings` is a separate, optional flag in either mode. A client with this flag can request personal key assignments and macro contents. Only add it for a private session. Local project data supplied by the client, desktop preferences and saved application rules can also contain private information.

## Try it without USB

Call `ak820_project` three times with these arguments in order. The first call creates the standard beta.6 project. The next one reads 16 positions. The last one sets the Combo interval to 42 ms.

```json
{"action":"new","revision":0}
{"action":"read","section":"positions","offset":0,"limit":16}
{"action":"set_qsid","revision":1,"qsid":2,"value":42}
```

Read `data.revision` after each change. An out-of-date revision fails without replacing the draft. `status` returns the current revision. `undo` reverts the last project change. Export before closing the process to retain the project.

| Local tool | Use |
| --- | --- |
| `ak820_help` | Set `language` to `en` or `ru`. The optional `query` matches all words. |
| `ak820_keycodes` | Search by QMK name, hex, number or English/Russian words. Use `target` for keys, knob, macro events, Combo, Tap Dance or Key Overrides. Up to 48 results per page. |
| `ak820_project` | Edit layers, keys, encoder, macros, RGB, combos, key behavior, Tap Dance and overrides. Read 1–16 records at a time. `positions` lists all 83 positions with factory legends, current bindings, coordinates and LED indices. The encoder press has no LED. |
| `ak820_lighting` | Edit a scene or palette, set effects, colors, brightness, quiet hours and app rules, undo or redo, import, export and render previews. |
| `ak820_preferences` | `read` returns desktop options and the revision. `input_language` reads the current input language without opening the editor. It returns `en`, `ru` or `null` and the corresponding indicator mode. A missing sample sets `available` to `false`. `set` needs control and the revision. It can change language, theme, scale, close behavior and indicator choices. Set `theme` to `system`, `light` or `dark`. |
| `ak820_startup` | Read startup preferences, choose or clear a preferred keyboard and change launch at sign-in. |
| `ak820_application` | Read the running version, check the app release channel and download a verified desktop package. |

For a large project use `export` with byte `offset` and `length` of up to 16384. Decode `data` as base64 and continue to `total`. Upload with `import_start`, consecutive `import_chunk` calls with byte offsets and base64 data, then `import_finish`. Use the same revision throughout the upload. The project limit is 2 MiB. Only a matching version 3 project is accepted. An oversized record can be read via chunked export.

For lighting, start with `read`. Call `bind_app` with the current `revision`, `executable: "example.exe"` and `preset: "game"`. Try `preview_app` with the new revision, `elapsed_ms: 730`, `local_minute: 765` and the same executable. Omit the executable to preview the desktop. `load_desktop` replaces the draft with saved data. `save_desktop` needs control, the draft revision and the current `preferences_revision`. See [lighting](RGB-PLAN.md) for all five modes and the limits on local services.

### Key behavior

Read `settings` in `ak820://catalog`. Each entry gives the ID, namespace, range and default. Vial exposes 1, 2, 3, 4, 6, 7, 18 and 19. AK820 exposes 22 for Caps Word language (0 English, 1 Russian) and 23 for Leader timeout (1–1000 ms). In a local project, call `ak820_project` with `{"action":"set_qsid","revision":1,"qsid":2,"value":65}` to set a 65 ms Combo interval. Replace `1` with the current project revision.

For Auto Shift, `qsid` 3 holds the full bit mask. Add the values of the desired flags. Enable is 1, modifiers 2, exclude Tab and symbols 4, exclude numbers 8, exclude letters 16, repeat 32 and single tap on hold 64. For letters alone with Auto Shift on, use 13. Set the hold time in milliseconds with `qsid` 4. Editing the project leaves device memory unchanged.

## Desktop controls

Read `ak820_preferences` before `set`. Include the current `revision` and only the fields to change. For example, `{"action":"set","revision":"…","theme":"system","accent":"teal"}` uses the system theme and a teal accent. Other accents are `rose`, `violet`, `blue`, `amber` and `copper`. For bilingual legends use `"key_legend_layout":{"layout":"ru","order":"english_first"}`. Alternatives are `ru-engineering`, `ru-typewriter` and `secondary_first`. English-only `en` uses `english_first`. The schema also lists switches for shifted number symbols, hover previews, middle click, the footer and guides. `diagnostics_enabled` changes local desktop logging on the next launch. Logs stay on the computer.

`ak820_startup` uses the same revision. `read` returns the saved options. `set_device` requires the `device_id` of a unique candidate from `ak820_devices`. `clear_device` returns to manual selection when multiple boards are present. `set_launch` requires both `launch_at_startup` and `launch_minimized`. It changes the current user's sign-in registration for the desktop app. These operations never open a keyboard.

`ak820_application` with `action: "about"` reads local version information. In control mode, `check` queries GitHub. When only previews are published, a stable check returns `update_available: false` and `prereleases_only: true`. It provides no download offer. Set `include_prereleases: true` to include previews.

The check reads up to ten pages of 20 releases, with a 2 MiB limit per page. After a full page it checks the next page even if the pagination link is missing. A full tenth page, an incomplete response, an invalid release identity or a repeated published tag stops the check with an error.

If `update_available` is true, call `download` with the returned `offer_id`. Poll `ak820_operation` for both jobs. The app checks the release again and saves the file under `ak-configurator/app-updates` in the application cache. SHA256 is checked against the release metadata. This does not establish publisher identity. Installation is manual.

After a successful download, read `release_url` and `install_hint` in `data.result.data` of the `ak820_operation` status response. For an installation made with Windows setup, download the new `-setup.exe` and its `.sha256` file from that release. [Verify the installer](INSTALL.md) separately. This tool cannot update a keyboard.

## Work with a keyboard

| Tool | Actions |
| --- | --- |
| `ak820_devices` | Set `refresh` to `true` to enumerate USB candidates. A match here does not identify a build. |
| `ak820_session` | `open` takes a returned `device_id` and `load` set to `diagnostics` or `full`. Keep the final `device_session_id` and `session_generation`. Use the ID for `status` and `close`. |
| `ak820_operation` | For an accepted operation, call `status` with `data.operation_id` until the state is terminal. Check the nested `result`. Use `cancel` only while cancellable. |
| `ak820_read` | Supply the session ID and `section`. Read identity, capabilities, storage or connection. A full session adds settings, RGB, layout, macros, combos, Tap Dance and overrides. |
| `ak820_keyboard` | In a full session read the lock state or Direct palette. Control adds lock, physical unlock, indicator, layout tracking, typed edits, frames, palettes, playback, lights off and effect restoration. |
| `ak820_update` | `check` returns the selected version and effect on settings. `start` requires control, both session fields, `offer_id` and `reset_settings`. |
| `ak820_backup` | `check` or `create` on a keyboard. Use `list`, `inspect` and `delete` to manage local copies. |
| `ak820_restore` | `check` for availability. Use `compare` or `start` with the exact `backup_id` for this image. |
| `ak820_reset` | `check` describes what resets. `start` restores factory settings without changing the firmware. |
| `ak820_tests` | `list` or `run` with `suite_id: "protocol.smoke"`. The mock also provides `protocol.errors`. |
| `ak820_trace` | `start` in `metadata` mode, `status` and `stop`. At most 60 seconds and 8 MiB. No payloads. Pages hold up to 128 records. |

A full read checks the image and storage. Private sections return counts or lengths by default. To read values, start with `--mcp-expose-bindings` and add `include_values: true` to the individual `ak820_read` call. For `layout` select one `layer` from 0 to 5. For `macros` select one `slot` from 0 to 15 and follow the action offset, up to 64 actions per page. For `combos`, `tap_dance` and `key_overrides` omit the selectors.

Pass both session fields to each keyboard operation. For example, a `command` of `{"action":"unlock_status"}` reads the lock. `play` takes a lighting revision, a `source` with `kind` set to `scene`, `applications`, `spectrum_test`, `system_audio` or `open_rgb`, and a `duration_ms` of 100–3600000. Set `follow_layout` to `true` for the configured OS indicator during playback. The separate `follow_layout` action runs it alone. Stopping can leave a frame visible. Use `restore_effect` for an explicit verified return.

The `unlock` prompt lasts up to 60 seconds. Hold Esc and left Ctrl together for three seconds when prompted. On cancellation, EOF or expiry the server ends its own pending hold on the same connection. It allows up to five extra seconds for one lock command and one status read. A USB timeout or invalid reply stops the session without a retry.

### Saving settings

Use a `full` session on beta.6 with control access. Read the live capabilities for `writes`, `backup`, `restore` and `factory_reset`. They report supported operations. Check `unlock_status` separately. The installer catalog's `settings_writes_authorized` stays false. The desktop editor uses Vial on the verified keyboard.

1. For a saved edit, request `{"action":"unlock"}` in the `command` field of `ak820_keyboard` and wait for confirmation. A request on a locked keyboard returns `DEVICE_LOCKED`.
2. Send `command` with `action: "apply"` and an `edit` of kind `key`, `encoder`, `macros`, `combo`, `tap_dance`, `key_override`, `qsid` or `rgb`. For example, `{"action":"apply","edit":{"kind":"qsid","id":2,"value":65}}` sets the Combo interval to 65 ms. A macro edit supplies all 16 slots.
3. For RGB, omitting `save` or setting it to false previews the effect and needs no unlock. Set `save: true` to store the built-in mode and parameters. Direct colors and streamed frames remain temporary.
4. Check the operation result and readback. Use `{"action":"lock"}` when done.

### Backups and factory reset

- Use control access. `ak820_backup` with `action: "list"` returns `backups` with IDs and dates. `update_copies` contains dates of pre-update memory copies. The app keeps these safety copies locally. They cannot be selected for settings restore. No paths or backup bytes cross MCP.
- `inspect` and `delete` require a unique `backup_id` from the configured desktop folder. Delete only at the user's request with `confirm_delete: true`. For the three file actions either pass both session fields or omit both. An incomplete or stale session fails.
- Use `create` with a full session to save and verify the current keyboard settings. Call `ak820_restore` with `action: "compare"` to get `different` and the affected `sections`, without sending a setter.
- Ask before starting a restore or reset. Send `action: "start"` with the session fields and, for restore only, the selected `backup_id`. The app checks the keyboard again and saves its current settings before any change. An exact match returns `changed: false` without a write.
- Follow `ak820_operation`. Both procedures require a new three-second hold even when already unlocked. On success check `verification.nvm_readback` and retain `data.safety_backup_id` to return to the previous settings. Stopping after a write can leave partial changes. Reopen a stopped session and inspect the keyboard before continuing.

If a full read reports `state: "interrupted_macros"`, all 16 macros are disabled. `ak820_reset` with `action: "check"` reports the reason and the `repair` option. Ordinary `start` cannot clear this state. With the user's agreement, send `action: "clear_interrupted_macros"` and both session fields in control mode. The server verifies and saves the full memory, requests a fresh hold and clears only the macros. Poll `ak820_operation` until the session is ready again. A successful result has `memory_copy: true` and `factory_reset: false`. The optional `interrupted_macro_copies` list contains dates of these snapshots. They cannot restore interrupted data.

## Keyboard updates

A verified beta.5 connection returns `state: "update_only"`. It allows diagnostics and the [update flow](KEYBOARD-UPDATE.md). Upgrade before editing or saving the keyboard settings. The static `ak820://catalog` describes the bundled release. Check the live session for current permissions.

1. Call `ak820_update` with `action: "check"`, `device_session_id` and `session_generation`. The real keyboard can be opened with either load mode. The check is read-only. When `available` is false, report `reason` and `message`. Only `current` means there is no newer build. The same build republished under a new number can also return `current`. The reason `ambiguous_image` indicates conflicting records for the same program.
2. When available, show `release`, `target`, `message` or `message_ru`, `offline`, `release_notes_url` and `target_editor_supported`. For beta.5 → beta.6, `settings_reason` is `no_backward_compatibility` and `reset_settings` is true. Do not start without the user's decision.
3. In a control session send `action: "start"` with both session fields and the exact `offer_id` and boolean `reset_settings` returned by the check. A missing or mismatched offer requires another check. A new check replaces the old result. A new session always needs its own check.
4. Poll `ak820_operation`. The update saves its own private snapshot. No backup path, file or private contents are exchanged. Close a stopped session before opening another. The mock backend has no installable offer.

For a live start, `verification.installer` gives the number of control requests to the helper, whether handoff and erase were requested and how many blocks the helper accepted. `setters_sent` includes those control requests, including failed attempts. It cannot prove a USB transfer. Only `full_rom_readback: "verified"` confirms the resulting image. Cancelling before handoff retires the session without requiring recovery.

An authorized update requires a fresh hold of Esc and left Ctrl for three seconds on the same keyboard. Follow the operation prompt. During physical confirmation, `progress.hold.remaining_ms` reports the keyboard’s remaining time in 100 ms steps. It is `null` before the first sample. The separate `unlock` command returns `progress.remaining_ms` while the keys are held. Releasing either key early restarts the countdown. A previous unlock does not count. Once the loader handoff starts, cancellation is unavailable. On a timeout, device change, storage fault or bad readback, stop and inspect the error. Never automatically retry, reset or restore.

## Client reference

- Use `tools/list` for the exact closed schemas. `ak820://server` describes access and privacy. `ak820://catalog` lists the single build, settings, ranges, modes and permissions. `ak820://inputs` is empty. Reports use `ak820://report/{id}` and trace pages use `ak820://trace/{id}/page/{n}`, starting at zero.
- Use newline-delimited UTF-8 JSON. Keep each request below 65536 bytes. Duplicate arguments in a request with an unambiguous ID yield an invalid request error. Oversized, unparseable or incomplete input can be discarded. Bound client wait times.
- Inspect `status`, `error.code`, `data` and `verification` in the structured result. A stale session needs a new explicit open. An image policy refusal cannot be cleared by switching access mode.
- Production uses `rmcp 3.8.0` over standard input and output. A separate `mcp-mock` build accepts `--mcp-backend=mock` for isolated tests. Simulated results make no device claims. See [status](STATUS.md) for client and platform coverage.
