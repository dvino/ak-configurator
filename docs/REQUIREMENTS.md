Русский перевод: [Требования](ru/REQUIREMENTS.md).

# AK Configurator Requirements

**Status:** agreed requirements for future work

**Version** 1.1

**Date** 2026-12-27

This document sets requirements for AK Configurator, maintained in the separate `dvino/ak-configurator` repository. It reuses Entropy, whose pinned upstream source is [48c109128f7111664247f1164543fd379718fee3](https://github.com/ergohaven/entropy/tree/48c109128f7111664247f1164543fd379718fee3). AK820 firmware remains in `dvino/ak820`. It does not confirm that these features have been implemented or authorize operations on a physical keyboard. Current source files, built artifacts, and installed firmware are checked separately.

The native desktop configurator is the first milestone. No browser client is implemented in this milestone. Browser requirements marked **Web** apply to a later stage that starts after the desktop editor is reasonably working. Standalone application requirements are marked **Desktop**. Each acceptance criterion is checked against the exact target image and stated keyboard model.

The approved target for the 0.2.0-beta.1 editor is the exact wired AK820 0.7.0-beta.1 Main image with all 17 modules. The ten exact beta.5 images, beta.6 Main and 0.6.0 (identical to beta.7 Main) are update sources only. Updates from these images to 0.7.0-beta.1 reset settings without transfer; old projects and backups cannot be imported or migrated. [Keyboard updates](KEYBOARD-UPDATE.md) have a separate admission policy. The desktop development branch adds first installation on supported original firmware. Browser support and factory recovery are separate work. See [status](STATUS.md) for verified scope.

## 1. Goal and scope

**AKW-001 · Web.** Users can configure a supported keyboard and install firmware directly from the website. A separate installer does not replace browser-based flashing. The first version includes all user-facing firmware features already implemented: layers, key and encoder mappings, macros, Combo, lighting, and other supported settings.

**Acceptance:** all user settings and mappings for supported features are available in the editor. Actions that cannot be configured and relevant limits are described in the help. A build or release is blocked if a user-facing feature implemented in the firmware is missing from the editor and help.

**AKW-002 · Web/Desktop.** The current target is the wired AK820 keyboard with the VS11K28A controller in explicitly confirmed revisions. Other project-owned models may be added later after separate checks. A general Vial/QMK editor, bootloader replacement, and writes to protected areas outside the permitted image are out of scope.

**Acceptance:** flashing is available only for the listed model and a confirmed revision. An unknown device or protected area blocks the write and explains why.

**AKW-003 · Web/Desktop.** Use the exact wired AK820 0.7.0-beta.1 Main build with all 17 modules. Do not offer profile selection, custom builds, import of old projects or restoration of incompatible backups. Recognize the ten exact beta.5 images, beta.6 Main and 0.6.0 (identical to beta.7 Main) as update sources only; reset settings without transfer. Allow later approved `main` builds in the editor only with a matching contract. A name or version string alone grants no permissions.

**Acceptance** Check public defaults, limits and modules against the exact compiled source. Track identity, release status, runtime commands, saved writes, backup, restore, installation and physical tests separately. Unknown identity or a missing permission blocks the corresponding operation.

**AKW-004 · Foundation.** Reuse Entropy as the foundation in the separate configurator repository. Develop and stabilize its native Rust application first. Begin browser/WebAssembly feasibility and implementation only after the desktop editor is reasonably working. Demonstrate browser feasibility before promising browser flashing. Keep any alternative as a separate future decision if Entropy cannot meet a required need; do not silently switch foundations.

**Acceptance:** record the pinned upstream revision, local changes, license, feature coverage, and evidence for native and browser feasibility.

**AKW-005 · Interface.** Use Entropy menus, keyboard diagram, editors and visual style. Avoid duplicate controls, profile selection and manual installation planning. Put one **Update** action in device details when an approved update is available. All features and help are available in Russian and English.

**Acceptance:** switching RU/EN changes all user-facing labels and help, and the selection is remembered. On first launch, the browser or operating-system language selects the language for its target.

## 2. Connection and firmware capabilities

**AKW-010 · Web.** The website uses a desktop Chromium browser with WebHID for direct connection. If the API is unavailable, the site explains the requirement; help remains available. A desktop application is also offered after release.

**Acceptance:** the supported browser, missing WebHID, and access denial are checked. None of these failures starts a write.

**AKW-011 · Web/Desktop.** The user selects a device. Reconnection is automatic only when permission is saved and the match is unambiguous; otherwise, the configurator asks the user to select a device. Selecting again after entering the bootloader is allowed. An ambiguous device receives no write commands.

**Acceptance:** identity and permission are checked before each write operation. If there is any doubt, the operation is blocked.

**AKW-012 · Web/Desktop.** Capabilities are determined from the exact installed image. Features for missing modules are hidden. A new feature in an already enabled module is marked “Available after update” and has an update button. A release's capabilities are not attributed to an older or custom build.

**Acceptance:** the interface, help, and available actions match the catalog entry for the current image. Unknown firmware blocks setting changes; unknown capabilities in a custom build also block the editor.

**AKW-013 · Web/Desktop.** Only one configurator instance, browser tab or helper can own an operation on the device at a time. Other instances say that it is busy. If Vial or another application blocks the connection, the configurator explains why and suggests closing it; the user retries the connection with a button.

**Acceptance:** a busy device receives no parallel commands, and retries do not happen automatically.

**AKW-014 · Web/Desktop.** A disconnect during an operation stops it. After reconnection, the state is checked again. Erase, write, and flash operations are never retried automatically.

**Acceptance:** after a disconnect, the interface does not show success or continue without a new check and confirmation.

**AKW-015 · Image contract.** Bind the 0.7.0-beta.1 capabilities, matrix and bilingual help by stable IDs and exact IHX identity. Preserve the configuration, schema `0x082004`, settings record v4, modules, table counts, active settings IDs, action restrictions and explicit transition policy. The capability catalog’s `code_identity` covers two linked CODE ranges, `[0x28A0, 0x3000)` and `[0x3027, 0xD700)`. Independently verify `code_sha256` over the entire packed CODE range `[0x2800, 0xD700)` against the manifest and release catalog. Image identity requires the exact packed CODE digest; the approved older-image transitions do not transfer settings.

**Acceptance** Reject mismatches, duplicate and unknown fields, missing identity, unsupported modules and invalid transitions. The offline example opens without a device and cannot change the active image.

## 3. Settings and help

**AKW-020 · Web/Desktop.** A setting change is applied immediately, then read back and compared with the expected value. An error or mismatch stops further changes. “Read settings again” shows the actual state; editing is available after a successful read. Writes are not retried automatically.

**Acceptance:** successful readback, an error, timeout, readback mismatch, and a second manual read are checked.

**AKW-021 · Web/Desktop.** Users can undo the last key or encoder mapping (both directions and the press action), restore the previous lighting, reset the current firmware's settings with confirmation and a prior backup, and test keypresses received by the page without writing to firmware.

**Acceptance:** an undone mapping is read back. The test clearly explains that the browser intercepts some key combinations and that the test does not prove all physical keys or both encoder directions work.

**AKW-022 · Web/Desktop.** A setting's ⓘ icon shows a short tooltip on hover; clicking it opens the related help section. Tooltips are keyboard-accessible. Help explains actions, examples, and module limits.

**Acceptance:** every visible feature has current help. Missing QMK Settings is not described as a connection error; support for NKRO reports is not described as NKRO control; temporary RGB state in RAM is not described as a saved setting.

**AKW-023 · Web.** After the first load, the site can use settings, local backups, and saved help offline. New releases are downloaded from the network; firmware can be selected from a local file.

**Acceptance:** after caching, the editor and help open offline. Availability of a new release offline is not promised.

**AKW-024 · Editors.** Expose all supported actions for six layers, 83 positions, both knob directions, 16 macros and RGB. Provide eight entries each for Combo, Tap Dance, Key Overrides and Alternate Repeat, 26 classic Vial settings and four AK820-specific settings (30 settings fields total). Validate actions for their destination. Allow `LT(layer, MCn)` on physical keys only. Allow Tap Dance on knob directions too. Save partial Combo rows. A working Combo requires two to four distinct ordinary keys and an output. Allow supported media actions, Caps Word and unmodified Mouse Keys as Combo and Tap Dance outputs.

**Acceptance** Validate ranges, reserved bytes, CRC, defaults and per-entry terms before writing. Require acknowledgment, getter and full NVM readback including neighbors for persistent setters. Preserve blank storage for unchanged effective defaults. Mark session modes, Dynamic Macros and Direct colors as temporary. Reserved storage never enables a control.

**AKW-025 · Desktop RGB.** Provide a [lighting editor](RGB-PLAN.md) on the keyboard diagram, per-key and group painting, local scenes, built-in effects, quiet hours, foreground app rules with a gaming preset, music and optional local OpenRGB control. Reuse an existing audio analyzer. Start capture and listening only on request. The game workflow must work with a normal application and return to the desktop scene on focus loss or exit. No game-specific events are required for this workflow.

**Acceptance** Verify 82 LEDs, exclude the encoder press and bound HSV V to 160. Read up to seven and write up to eight LEDs per chunk under one HID owner. Check the volatile full-frame commit by readback. Never save a frame to NVM. Keep presets, RAM palettes and persistent settings distinct. Stop on invalid input or device failure.

## 4. Releases and image compatibility

**AKW-030 · Web/Desktop.** Look for newer official keyboard releases in the background. Include published prereleases and show their full versions. Use the newest version by semantic version order. Never install during a check.

**Acceptance:** user-visible changes and their effect on settings are shown separately before installation. Installation starts only after a user action.

**AKW-031 · Web/Desktop.** Reject downgrades, same-image rewrites, unrecognized sources, explicit conflicts and withdrawn targets. Remember known withdrawals and replacement of published files. Do not infer incompatibility from the absence of a settings transfer rule.

**Acceptance:** a revoked file cannot be installed. Offline status is not presented as a current revocation check.

**AKW-032 · Web/Desktop.** Choose the single approved target internally. Do not accept custom images, paths or unchecked packages from the user or a client. Verify format, model, addresses, hashes and protected areas.

**Acceptance** Verify the measured source, approved target and exact package before any destructive step. An explicit device conflict stops installation. A settings incompatibility requires a visible reset warning.

**AKW-033 · Web/Desktop.** All files needed for flashing are fully downloaded and checked before erase. No internet connection is needed to finish afterward. IHX, CODE, full ROM, and package hashes remain separate values; IHX is not presented as a ready ROM.

**Acceptance:** before erase begins, the actual bytes, target image, and required files are checked. Losing the network after that point does not prevent completion.

**AKW-034 · Catalog.** The editor, help, backup checks, compatibility checks, and release process use one catalog. It contains a registry of features and modules, plus a catalog of exact images with model, confirmed revision, settings schema, features, compatible transitions, release status, and file hashes. Stability, project verification, and revocation are separate properties.

**Acceptance** Check the catalog against the actual release files and compiled policy. A moving tag or manifest cannot replace verification of the actual CODE.

## 5. Settings backups and OEM firmware

**AKW-040 · Web/Desktop.** The website and application use one backup format containing all supported, saveable settings: key and encoder mappings, macros, Combo, lighting, and required extensions. RAM-only state is not described as saveable. The file records the format version, source image, and data needed to check compatibility.

**Acceptance:** before applying, the file is checked for format, ranges, mappings, and compatibility. Incompatibility is explained along with the required version.

**AKW-041 · Web/Desktop.** A settings backup can be downloaded, imported from a local file, viewed, restored or deleted. Before import, summarize the changes and back up the current state. Undo must restore and verify the previous configuration. Show the date and reason for automatic copies created before reset, restore or import. Preserve earlier pre-update copies.

**Acceptance** Stop a restore, reset or import on a required backup or read failure. Preserve incompatible data without silently truncating it. Optional exports for installation and update follow AKW-042 and AKW-043.

**AKW-042 · Web/Desktop.** Verify the keyboard and preserve any existing local backups before an update. For updates from the recognized older images to 0.7.0-beta.1, use the new release defaults without transferring settings. Show the reset warning before the user clicks Update and again at confirmation. Offer a local JSON report before every reset update. Let the user choose a new file, explicitly skip the report or cancel. Explain the limits of manual or agent-assisted reconstruction and keep the report private.

**Acceptance** Distinguish incompatible, unknown and unsupported transfers. Never switch from promised retention to reset on error. Keep any selected copy and verify the resulting image including settings. A failed export is never implicit consent to proceed. Dismissing a chooser returns to the choice.

**AKW-043 · Web/Desktop.** Before the first installation from OEM firmware, the site attempts to read, check, and save the factory image locally in the browser and as a separate file. Saving this backup is optional for installation. If it is missing, a warning that return to stock firmware will not be possible is shown before selection and again at confirmation. Updates do not overwrite this backup, and deleting it requires separate confirmation and an offer to download the file. On desktop use the verified live OEM image, offer a separate file at a user-selected path or explicit skip and require final confirmation of replacement and reset. The desktop app does not import untrusted recovery files.

**Acceptance:** an unverified OEM file cannot be used for rollback. If the browser copy is missing, the selected file is opened and checked before use. The user is told that local browser data may be lost.

**AKW-044 · Web/Desktop.** Even without a saved factory backup, the packer must read and check required device-specific data and prepare a safe image. The absence of an archived backup alone does not block installation; inability to prepare the image safely blocks it with a specific reason. ROM and recovery session data stay local.

**Acceptance:** all required device-specific data and protected areas are checked before writing; an archived file does not replace these checks.

**AKW-045 · Backup compatibility.** Use the exact `ak820-settings-backup-3` contract in Rust with the exact target schema and image identity. Preserve all typed storage, including inactive values. Restore requires a complete match and separate permission. Earlier backup formats and cross-version backup migration are excluded.

**Acceptance** Compare bytes, defaults and invalid cases with the reference. Reject duplicate, unknown or missing fields, inaccessible data and unsupported values before the first write. An offline project or a partial layout is insufficient for recovery.

## 6. Firmware installation and OEM rollback

**AKW-050 · Web.** The complete first-version workflow runs on the website. A separate installer does not satisfy this requirement. Browser flashing is not considered ready unless a safe path through the factory bootloader has been confirmed.

**AKW-051 · Web/Desktop.** Before requesting confirmation, verify the device, transition, revocation status and files, finish the optional copy decision, prepare the final bytes, and show the effect on settings. Warn against disconnection. Pause competing work and check the same device again before handoff. After writing, reconnect and verify the image and transferred settings by readback.

**Acceptance:** success is shown only after checking the image and selected settings. A bootloader checksum alone does not prove successful installation.

**AKW-052 · Confirmation.** For updates from Vial require a fresh three-second Esc and left Ctrl hold for the specific update. Show progress. A previous unlock, typed text, separate Vial session or manual loader transition cannot substitute for this hold. Apply the same rule to MCP. Factory firmware has no Vial unlock. Its separate on-screen confirmation is valid only for the current prepared installation.

**Acceptance:** confirmation applies to the displayed image and action. Changing the image requires new confirmation.

**AKW-053 · Web/Desktop.** Allow cancellation until the loader handoff starts. Block ordinary closing during irreversible work. Stop on timeout, disconnect, storage error or readback mismatch without blind restore, automatic retry, reset or continuation. The web page warns against closing or reloading.

**Acceptance:** each failure leaves the state clearly unknown or failed and never shows success. A new action is possible only after checking the state and obtaining any required confirmation.

**AKW-054 · Web/Desktop.** OEM rollback uses a factory dump saved in the browser or selected manually. Its ownership by the connected keyboard must be confirmed; the filename and VID/PID are not enough. Only permitted areas are written; the bootloader is not overwritten and project firmware settings are not applied. Project settings backups are kept.

**Acceptance:** rollback is blocked unless dump ownership is proven; success is checked after reconnection.

## 7. Standalone application and system helper

**AKW-060 · Desktop.** Target native Windows, Linux and macOS on x86_64 and ARM64. Stabilize the Entropy editor and shared Rust model first. Browser readiness is independent. Include the current public metadata and help. Offline installation or recovery requires separate release and device eligibility.

Development trials may cover a subset of platforms. Record each tested OS, architecture, toolchain and environment. Emulated tests are separate from native acceptance.

**Acceptance:** record minimum supported OS versions, Linux package/runtime dependencies and X11/Wayland limits before release. Build, USB connection, memory use, startup speed, and required features are confirmed separately for each OS/CPU pair; a build on one target does not confirm another. A CI runner label alone does not define OS compatibility.

**AKW-061 · Desktop.** Offer application updates separately. Only the user starts them. They preserve helper settings and never start a keyboard update. Offer to update the application first when required. An eligible bundled keyboard update remains available offline unless a withdrawal or replacement is known.

**Acceptance:** an application update sends no commands to the keyboard.

**AKW-062 · Desktop.** A small helper runs in the background. The full interface is created when opened and released when closed. The layout helper shows the active window's system keyboard layout, including when different applications use different layouts. The helper and its autostart can be enabled or disabled.

**Acceptance:** helper settings (layout mappings, enabled state, and autostart) are stored separately from the keyboard and survive its firmware reset or update.

**AKW-063 · Desktop.** Users map system keyboard layouts to three OS LED states: off, on, and slow breathing. One state may be assigned to several layouts. The helper sends the state; firmware performs the breathing effect. If the helper stops, the connection is lost, or the layout cannot be determined, firmware returns the LED to its normal behavior; the menu shows the reason.

**Acceptance:** all three states, connection loss, and an unknown layout are checked. The helper periodically confirms that it is connected.

**AKW-064 · Desktop.** The helper pauses device access while firmware is flashed or rolled back from the application or website. After the operation is checked, it resumes indication. After an ordinary USB reconnection, it resumes without opening the configurator.

**Acceptance:** while an operation is in progress, the helper does not compete for the device or send commands.

**AKW-065 · Desktop MCP.** Expose all supported keyboard editing, lighting, language indicator, preference, help, maintenance and diagnostic workflows over local MCP. Apply the same identity, ownership, authorization, readback and physical confirmation checks as the desktop. Provide safe previews without a keyboard.

**Acceptance** Read-only mode is the default. Device control and access to private bindings are separate opt-ins. Test stale sessions and edits, denial before any disallowed command, progress, cancellation and terminal errors with independent clients. No raw device or arbitrary file interface.

## 8. Privacy and diagnostics

**AKW-070 · Web/Desktop.** There is no analytics, telemetry, hidden collection, or automatic error reporting. Settings, macros, and backups stay local by default; core features do not require an account or cloud service. Optional cloud features are off by default and enabled only by an explicit choice after explaining their purpose, recipient, and data. OEM ROM and recovery session data are never sent to the cloud.

**Acceptance:** no data is sent unless a feature is enabled. Each connected provider is checked separately for its terms and data handling. Encryption and provider security are not promised before verification.

**AKW-071 · Web/Desktop.** External connections without cloud features are limited to release, catalog, help and application update services. The optional OpenRGB listener is loopback-only and requires an explicit start. MCP uses standard streams. No client-side secrets or silent uploads.

**Acceptance:** incoming files and the absence of client-side secrets are checked; published firmware is tied to a verified catalog.

**AKW-072 · Web/Desktop.** An error gives a short reason and lets the user download a technical report with versions, operation stage, checks, and details. The report contains no macros, keyboard layout, factory dump, tokens, or personal paths. An issue link opens for manual submission; the site does not publish anything.

**Acceptance:** the report is checked for the listed data; submission requires a separate user action.

## 9. Checks, CI, and release

**AKW-080 · CI.** A feature ships with configurator support and help. CI checks consistency among the catalog, files, documentation, commands, final image memory use, backups and compatibility, revocations, transport errors, and packaging. A packer port requires bit-for-bit comparisons on identical inputs and matching failures on invalid data.

**Acceptance:** inconsistencies block release. A feature is not ready until the configurator and help are ready. Memory checks use complete final images, not estimates of feature costs in the interface.

**AKW-081 · Checks.** Static checks, builds, CPU/host models, protocol checks, and device tests are tracked separately. Host tests do not prove bootloader behavior, physical input, durable storage, or both encoder directions. Default test commands are offline or read-only; changing settings requires an explicit run option and separate authorization. A timeout, storage error, or bad readback is a failure that stops the operation, with no blind restore, retry, or reset.

**Acceptance:** reports name skipped checks and physical behavior the tests did not confirm. No CI result is presented as a device test. Readback errors are reported as a mismatch between expected and actual values.

**AKW-082 · Foundation check.** Confirm reuse of Entropy at pinned revision `48c109128f7111664247f1164543fd379718fee3`. Test the AK820 editor and readback through a fake transport, and separately demonstrate a browser/Wasm build. Check WebHID, loader, and OEM paths separately; entering the loader, reset, erase, and writes on a physical device require separate authorization.

**Acceptance:** record the source revision, licenses, feature gaps, native and browser feasibility evidence, and untested conditions. A launching interface alone does not prove an operation works.

**AKW-083 · Release.** Before a commit, obtain an independent review of code, documentation, and verification evidence. Close findings and recheck substantive fixes. Keep the desktop release on the beta channel until the owner has completed physical keyboard testing; do not publish a stable release before that test. The standalone firmware installer is a temporary path while the companion is being implemented; retire it after the companion can safely select, validate, install and verify the supported target. Companion builds target Windows and Linux x86_64 and arm64, and macOS arm64 and x86_64, with SHA256 files and RU/EN instructions. Instructions explain package selection and download, checksum verification, extraction and launch.

**Acceptance:** instructions match the actual packages and commands. The site offers a button to reload an updated version. It does not reload the page during a write, firmware installation, or rollback.

**AKW-084 · Hosting and branches.** AK Configurator source lives in the separate `dvino/ak-configurator` repository, with Rust sources under `src/` and browser platform adapters alongside the native platform code. `main` is the shared baseline, `desktop-dev` carries native development, `desktop` prepares native releases, and `web-dev` carries browser work in the configurator repository. The `dvino/ak820` repository remains the firmware source.

**Acceptance:** CI checks shared model, protocol, format, help, and exact firmware compatibility across both targets. A coordinated release uses common metadata and compatibility identifiers and tests both targets; hardware qualification remains separate. Native releases are not blocked by website readiness.

**AKW-085 · Offline completion.** Cover the one supported build, editors, codecs, backup validation, release and revocation policy, packer parity, operation state machines, localized help, negative fixtures and six-target packaging without requiring a physical keyboard. Use controlled transports and non-sensitive fixtures. Never substitute invented identity evidence for unavailable private inputs.

**Acceptance:** the report maps every applicable requirement to code and tests with passed, failed, missing, skipped or hardware-gated status. Cover complete successful image verification through full settings loading, both encoder mappings, every capability/source context and failure at every mutation stage. Hardware-only gates name the exact remaining operation: identity/USB behavior, fresh unlock, flash/readback, physical input or persistence. Offline preparation is not blocked merely because hardware qualification remains open.

Use [the plan](PLAN.md) and [status](STATUS.md) to track acceptance by platform. Exercise successful paths and safe stops for damaged files, incompatible data, wrong identity, revoked releases, timeouts and readback mismatches. Distinguish future browser and OEM recovery requirements from the single 0.7.0-beta.1 editor target and older update-only images.
