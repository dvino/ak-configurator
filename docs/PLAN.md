[Русский](ru/PLAN.md)

# Maintenance

The published 0.1.0 desktop release targets firmware 0.6.0 (the exact beta.7 Main image). For 0.2.0-beta.1, the approved editor target is the exact wired 0.7.0-beta.1 Main image. Keep the six-platform build and packaging checks and prioritize reproducible user-reported issues.

See [requirements](REQUIREMENTS.md), [compatibility](STATUS.md) and [build instructions](../BUILD.md). [Earlier development plans](https://github.com/dvino/ak-configurator/blob/v0.1.0-beta.3/docs/PLAN.md) remain available.

## Current work

- Keep first installation on a wired AK820 available from verified OEM firmware. Offer a separate local factory copy at a path chosen by the user. Skipping it must not block installation. Require a fresh read of the supported board and all inputs, prepare the permanent image with factory settings, and verify it after writing. Do not infer ownership of a recovery file from the USB port.
- Before a reset-only update, explain the loss of settings. Offer a readable, local settings report for manual or agent-assisted reconstruction. Let the user choose a new file, cancel, or explicitly continue without saving. Keep the report distinct from an importable project and an exact-image recovery archive. Do not send it to an agent automatically.
- The first-install model and the reset report passed an offline rehearsal against the previous target. See [status](STATUS.md). Repeat them against the exact published beta.2 image, including a reset from beta.1.
- Retest the changes adapted from [Entropy](https://github.com/ergohaven/entropy), including discovery output, CLI help, Auto Shift, project diagnostics, icon preparation and the layout indicator. Keep the credit in About. Recheck the macOS window and Windows terminal on their respective platforms.

- Prepare the 0.2.0-beta.2 prerelease. Coordinate Vial-QMK actions, Direct and settings with firmware 0.7.0-beta.2. Verify the exact image, editor and MCP support and each authorized transition. Matching schemas alone cannot authorize transfer. Build and verify all six packages, instructions, checksums and the update index.
- Check Windows upgrades from 0.1.0 and 0.2.0-beta.1 on both architectures. For each version cover registered upgrades, in-place ZIP updates, conversion to an installed copy, settings file preservation and rejection of changed files and links. Review instructions and manual steps separately before publication.
- Check automatic handoff from standalone MCP on hardware. Linux models cover both startup orders, edit conflicts, editing between lighting frames and recovery after a dropped connection. Windows and macOS still need runtime checks.
- On `desktop-dev` the editor and MCP share one keyboard connection. The server reads saved annotations, caches search results for pagination and verifies firmware on a fresh connection. The editor coalesces connection progress messages. Scan and connection workers request a repaint when results are ready. Test ownership transfer in both directions and input language indicator recovery on hardware.
- In `desktop-dev`, the build prepares launch images. While the graphics driver renders the splash screen, a worker loads preferences. Closing the window waits for any settings migration to finish. Startup skips extra rules when text expansion is off. During animation, the editor checks for a second launch at most ten times per second. MCP reuses tool schemas and looks up exact codes without building the full catalog. Before release, measure cold starts on Windows and test the in-app installer handoff on x86_64 and ARM64, including cancellation, locked files and retry.

## Layout, lighting and responsiveness

The 1 January 2027 review used the Linux demo at `19e27c61` (0.2.0-beta.1). Recoloring WASD removed four keys from both the WASD and background effects. A base-only export of a bright scene could contain 82 black colors. Typing `esc` immediately after choosing a key could assign E. The static game scene produced 52–53 large window updates in four seconds even when consecutive screenshots matched.

### In desktop-dev

- The RGB shortcut, six keymap layer buttons and focused action search reduce the steps needed to find an assignment. Physical input requires a separate action. Layout undo and scene history have separate scopes. Text fields keep their editing shortcuts.
- A swatch changes the selected lighting layer. If no layer matches a selected group, the color is held for pinning. Pinning adds a solid layer on top. Inspect its keys, move or disable the layer, undo or redo edits. The keyboard stays visible while properties scroll. Save an editable scene, its base colors or the visible frame. Review changes before opening a scene or a palette. Read and apply Direct RAM separately.
- Preview a combination of keymap layers on the computer. Resolve the edited assignments from highest to lowest, fall through transparent keys and honor blocked keys. The preview groups system and media controls, RGB and other actions. The default Fn layer has 11 system/media and nine RGB positions. The app does not receive live layer state from the approved 0.7.0-beta.1 Main image.
- Static previews no longer request animation ticks. Changes and effective quiet-hours boundaries trigger redraws. Avoid copying the undo history per frame, reuse the fixed LED map and compute effect timing once per layer. See [measurements and limits](STATUS.md#lighting-on-desktop-dev).

### Beta.2 integration on desktop-dev

- Keys and knob directions support undo and redo. Pending writes show the proposed action. The layout and history change only after verification on the same keyboard. Menus, tabs and controls share icons with labels or tooltips.
- Brush and eraser change layer membership. Undo reverses a whole stroke. Select keys with a rectangle, duplicate a layer, sample a color without changing the selection, enter HEX or reuse one of six recent colors. Scrubbing and solo affect only the preview.
- The local library holds 16 groups and 12 scenes. Mark favorites, compare all 82 colors and see matching app rules before deletion. By default, each rule keeps its own copy. A rule can also link to a shared scene. Ordinary scenes keep format 2. Advanced effects use format 3 with validation in the editor and MCP.
- Require the exact final firmware before enabling automatic hints. Reuse the status read before sending a frame. When a frame matches the last verified one, check ownership, mode and generation before skipping the upload. A stalled input, invalid response or lost ownership stops the stream. Verify those cases separately from physical timing.
- Draw each RGB key and its outline together. Keep the existing order for icons. Compare static, moving and paused scenes after the change. See [the window measurements](STATUS.md#rgb-key-outlines).
- Check all twelve older update sources on beta.1 and repack beta.1 separately as the next reset source. Require the exact new target for the thirteenth transition. Keep the positive Direct transport test separate until that image is qualified.
- Use AK820 labels for the four final consumer usages, Tri Layer, matrix presets and session controls. Offer modifier-only combinations and the remaining keyboard usages. Match exact hexadecimal searches to visible actions. Reuse tab rows and index their text once per picker state.
- Use the same macro encoding in the editor, saved projects and MCP. Reject a difference between the steps and stored bytes before replacing a project. Check every allowed tap, press and release, the 16 slot terminators and the 4096-byte limit. Keep the delay within the two-byte range. Avoid extra copies of the edited slot and the entire macro buffer when checking a paste.
- Skip background painting only where the opaque part of the current picker covers it. Check search and return to the layout after resizing to 800 × 500. Measure the delay until results appear separately from CPU load.
- Follow the English or Russian input layout for Caps Word with a separate opt-in. Reuse the background helper and the existing FD02 timer. Test all LED modes, unsupported layouts, timeouts and the keyboard's local language. Enable the tagged v2 command only for the exact qualified successor.
- Verify all 50 proposed macro taps and seven additional Space Cadet outputs for combos and Tap Dance against the final image. Keep the existing press and release limits. The trial maps grant no device access.
- Check that the layout, lighting, action picker and settings reflow on window resize and zoom. At 800 × 500 and 100–200%, keep every command reachable. Preserve the active layer and draft when the properties panel opens or collapses.

### Original mockup checklist

Use this list to check the packaged desktop app in English and Russian. A local demo proves only the controls it exercises. Track measurements and pending device checks separately in STATUS.

| Area | Acceptance check |
| --- | --- |
| Visual style | Keep the keyboard in focus. Use one configured accent for selected layers, sliders, tabs and controls. Match icons, spacing, focus and disabled states in both themes at 800 × 500 and 1200 × 700. |
| Navigation | Open the parent section from the breadcrumbs with the pointer and keyboard. Cover nested Advanced and Settings pages, the scene library and selected layer. Test a long name and the collapsed path. A navigation click must preserve edits. |
| Offline project | Check Save, Discard and Cancel on close and replacement. Revert to the original assignment. Keep the project open after a failed or cancelled save or when newer edits arrive. Do not start a Windows upgrade over unsaved work. |
| Assignment references | Find an action across layers and in the related editors. Keep physical positions separate. Check a single restore, undo after restore and the initial value after 130 edits. Invalidate stale history after a bulk change, reconnect or import. |
| Playback and export | Distinguish the editable desktop scene, the current application rule and the last confirmed device frame. Show the effective brightness, the reason for switching and which file each export writes. Cover single steps, no input, disconnect and a single OpenRGB frame. |
| Examples | Include Polar Night, Reading Room and Music + OpenRGB. Test the original format 2 files, local previews, a shared update, a detached copy and a restart with saved preferences. |
| Layout | Open RGB directly. Jump to six named layers. Inspect a key or knob direction on the other layers, distinguish inherited, blocked and unread entries. Show pending edits separately from confirmed changes. Check undo, redo, search and explicit key capture. |
| Where changes apply | Distinguish files and scenes on the computer, temporary playback and verified keyboard settings. Keep the scope visible at the action, including in the demo. |
| Layer editor | Hide, reorder, duplicate and blend layers, adjust opacity, brush, erase and select a rectangle. Verify the eyedropper, HEX, groups and one undo per stroke. Recolor WASD without losing any underlying mask. |
| Effects and files | Test gradient stops, wave direction, rain trail and fade, breathing phases, pause, scrub and solo. Export the visible 82 colors separately from the base palette, including when the base is black. |
| Library | Show thumbnails and favorites. Keep the default independent copy. Offer a shared scene, show affected apps on update, preserve copies on change and avoid dangling links on delete or import. |
| Live sources | Mix a spectrum on F1–F12, bass on Space and OpenRGB on the arrows with the rest of the scene. Require deliberate activation for system audio and the local listener. The preview and the demo use synthetic data. Apply brightness and the night cap once. |
| Active layers | Verify local Fn preview, continuous Direct and built-in lighting. Let only one side draw the hints. Avoid per-layer palettes. Individual Direct colors remain volatile, including after saving the mode. |
| Performance | Measure idle and animated redraws, frame composition, picker search, allocation and repeated-frame suppression. Check reuse of the transport thread and single ownership of the handle, including stop, source failure and reconnect. |

### Firmware decision

For a future qualified image, use the existing Direct status read (`08 47`) in the PC lighting stream. Request byte 11 (zero-based) would be `01`. The response would contain `80 | ((active | default) & 3f)` in hexadecimal at the same offset. A six-bit mask covers simultaneous layers. A single layer number loses transparent fallbacks. Old requests keep the original reply. No additional device palette, storage write or command is needed while sending frames.

The following deltas are from isolated assembly experiments after relinking the same optimized Main build (`bit-borrow`, control IHX SHA-256 `b4b212e0e0a5854b1799eb5d627cdab4b9f55e4553e5566f00f6c2c1838dbd05`). They do not measure free space in the released firmware.

| Option | Total CODE, bytes | Added bytes | Free in main CODE window |
| --- | ---: | ---: | ---: |
| Control | 43,814 | 0 | 755 |
| Mask in Direct status | 43,835 | 21 | 734 |
| Separate layer query | 43,929 | 115 | 640 |
| Fixed standalone hints only | 43,999 | 185 | 570 |
| Mask and standalone hints | 44,020 | 206 | 549 |

The firmware project now owns integration, optimization and qualification against its latest build. The table uses consecutive one-byte default and active layer states. Both the assembly and the final link map must confirm that order. With independent addresses, the mask cost 23 bytes, the separate query 117, standalone hints 188 and the mask plus hints 211. Changes in code placement can change these costs.

Develop and optimize both modes in the firmware project. The PC uses the mask in Direct mode. Built-in effects can show assignments without a connected application. Only one side draws the hints at a time. Allocated XRAM stayed at 2,943 of 3,008 bytes. The stack bound stayed at 164 of 176 bytes including interrupts. The model added 22 cycles to a requested status and six to a legacy status. Rendering a solid frame stayed at 17,689 cycles. Standalone hints with five active non-base layers cost 43,722 cycles per frame. For standalone operation, reduce repeated keymap reads while preserving remaps, transparent fallbacks and blocked keys. Measure the worst-case delay to the next scan.

- Verify a future exact image and negotiate support before requesting the byte. Reject echoed and malformed replies, including a rejected unlock request. While a frame is being published, wait for a ready reply with the expected generation. Discard intermediate samples. Stop on timeout or a changed connection. Use a matching keymap and one keyboard owner. Apply the mask after the ready check, before HSV conversion and upload. A transition during upload belongs to the next sample. The offline replay used eight simulated scenarios, including a moved Fn key, multiple layers and a release during upload. All 246 HSV bytes per frame matched on readback.
- The scheduler waits at least 100 ms after completion. A short press between samples can be missed. During playback, continue checking status before skipping a duplicate upload. Measure USB load, missed presses and response time on a real device. Validate suspend, disconnect, input priority, ownership loss and bad readback. Stop on failure without automatically repeating writes. The experiment adds no supported image, active protocol extension or device setter to the app.

### Further work

1. Repeat shortcut, icon and layout checks on the packaged builds. The Linux demo already covers both languages, both themes, 800×500 and 1200×700.
2. Match the final firmware build to the model, lighting contract and accepted assignments. Confirm exact images and transition rules. No full per-layer palettes are planned.
3. Measure input latency, CPU, composition, repainting, resume after clock changes and USB wait separately. Distinguish tests with hardware acceleration and real keyboards from software models.
