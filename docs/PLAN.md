[Русский](ru/PLAN.md)

# AK Configurator · native desktop

The desktop editor uses Entropy 0.10.0 [48c10912](https://github.com/ergohaven/entropy/commit/48c109128f7111664247f1164543fd379718fee3). Development continues in `desktop-dev`. Release preparation uses `desktop`. Older projects and device backups stay private. The app does not import them.

## Current work

Desktop beta.3 targets the one wired AK820 `main` build in [firmware beta.7](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.7) with all 17 modules. The [published files, C52 model and local builds](STATUS.md) have been checked. Keep the app in the beta channel until the owner tests the keyboard.

- The editor, projects, MCP, backups, restore and reset use the beta.7 format. Checks cover all 30 settings, both command families and boundary values.
- The ten beta.5 builds and the single beta.6 build are update sources only. Tests cover a direct transfer between compatible builds, different defaults and the reset warning. Editor access and the update protocol are checked separately.
- GNOME Wayland scene switching can use an optional extension installed through the app or MCP after consent to share window details. Tests ran in a separate GNOME Shell session.
- Native Wayland windows ran in GNOME, KWin, Sway, Hyprland and Weston. Layout detection and app scene selection passed in Sway and Hyprland. Ambiguous replies leave the indicator mode unset.
- The desktop and MCP transfer editor preferences and lighting through a local file dialog. Checks covered cancellation, retention of local permissions, reimporting safety copies and the bilingual walkthrough.
- MCP now supports undo and redo, local labels, app and scene selection, music adjustments during playback, choosing the backup folder, Linux USB rule installation, technical reports and the key tester. Physical and OS confirmations remain in place. Both protocols were tested with the Linux x86_64 package and the Windows x86_64 package under Wine.
- [Version 0.1.0-beta.2](session-evidence/BETA2-PUBLICATION.md) was published as a prerelease. Checks covered all six platforms, Windows signatures, installation and application updates. All 37 downloads without authentication matched the verified files.

| Area | Implemented | Acceptance check |
| --- | --- | --- |
| Navigation | Layout, Advanced and Config use the native menu bar. Device details contain the update action. | Russian and English, Auto, Light and Dark, 800 × 500 and larger. No second toolbar, profile choice, installation plan or duplicate device selection. |
| Keyboard updates | Beta.5 and beta.6 are update sources only. Discovery runs on connection and daily. The version and settings effect precede installation. [Checks](session-evidence/KEYBOARD-UPDATE.md) cover skipped releases, resets and transfers, replacement, withdrawal, cancellation and faults. | Recheck the package and protocol for each new release. Qualify confirmation, installation, reconnection and data retention separately on hardware. |
| Vial | The editor supports 26 standard and four AK820 settings. FE and FD assign different meanings to overlapping identifiers. | Check all 30 settings in the editor and MCP, reselecting the saved layer after DF, the 4096-byte macro limit and faults on the shared Tap Dance and Key Override page. Replay connection, lighting restore and lock on C52. |
| Editor | Standard and Fn assignments, six layers, knob, macros, Combo, Tap Dance, Key Overrides, Alternate Repeat, timing, file exchange and undo. | Compare with compiled defaults. Check each assignment destination, a project round trip, stale dialogs and incompatible files. |
| Connection | Check image and storage before exposing the editor. Keep the owner during input-language refreshes and explicit operations. | Deliberate disconnect, failure, stale generation, lock readback, cancellation of a pending hold, indicator lease and stable repaint checks. |
| Lighting | Built-in effects, scenes, per-key colors, groups, quiet hours, music, OpenRGB and application switching. | Match all LEDs and return to the desktop scene after leaving the app. Check startup, stop, explicit restore, faults and exit. See [lighting](RGB-PLAN.md). |
| MCP | Local editors, preferences, discovery, diagnostics and the same device gates as the desktop. | Check both protocol versions with independent clients. Exercise denied actions, privacy boundaries, physical confirmation and stale sessions. See [MCP](MCP.md). |
| Distribution | Desktop builds with MCP, an isolated demo and a separate audio helper. | Check locked builds, self-check, package contents, startup, tray behavior and checksums. Keep unsigned test builds distinct from published packages. |
| Backup and reset | Inspect local copies offline. Capture the current settings before restore or factory reset. Desktop and MCP use the same verified operations. | Check cancellation, fresh confirmation, the lock and all settings bytes after each write. Compare a reset and restore with the linked C52 handlers. |

## Release checks

The runner-wait workflow starts on future version-tag pushes and watches the tagged candidate for up to 5 hours 45 minutes. It retries only an isolated macOS ARM64 cancellation when GitHub confirms that no hosted runner was acquired, up to eight times with backoff. Other failures stop for inspection. Re-running that job also re-runs dependent verification. The watcher does not publish releases. For an existing tag, dispatch it from a branch containing the watcher and supply the tag separately; old tags do not contain the new script.

Repeat the checks below for each release. The remaining device checks require access to a wired AK820 with beta.7. Windows ARM64 still needs a foreground language switch and macOS needs a non-English source.

1. Reconcile the final beta.7 identity, capabilities, public defaults and permissions with the keyboard project. Regenerate the public metadata and repeat the independent byte comparison if any input changes.
2. Run the offline suites and review the integrated code, guides and evidence independently. Resolve findings and repeat affected checks. Record results in [status](STATUS.md) and [review](REVIEW.md).
3. Verify the app on native Windows, Linux and macOS, including ARM64. Test the input language in different windows and system audio on each supported platform.
4. Qualify physical behavior separately. Device operations need explicit authorization. A real update also needs a permitted exact transition, protected data, fresh physical confirmation and successful readback. A test fixture cannot enable it.

## Web editor after the first desktop beta

Use `web-dev` for browser work. Keep the Rust editor, project format, validators and packet codecs shared with the desktop app. Serve static files over HTTPS. No account, local server or second UI toolkit is needed for the editor.

A separate Chromium experiment ran the existing RGB compositor, frame scheduler and scene format through `eframe::WebRunner` and WebAssembly. A wave covered 82 LEDs. Four clicks set four LEDs to the same orange. All four kept that color after the preset was encoded and decoded. The test used a small canvas view without USB. The complete desktop binary still depends on native startup, HID, threads and OS services.

1. **Offline demo.** Add a browser entry point with [WebRunner](../vendor/eframe/src/web/web_runner.rs). Start with the same keyboard, layers, key picker, undo and RGB preview. Open and download a project locally. Verify that projects round-trip between desktop and browser, invalid files are rejected and both languages fit at 800 × 500.
2. **Connect.** Start in desktop Chrome and Edge. Call [WebHID](https://developer.chrome.com/docs/capabilities/hid) only on a user action. Keep demo and help available without access. Verify the exact keyboard image and storage health before enabling device actions. Test denied access, timeouts, two identical devices, unplug and stale replies with recorded traffic first.
3. **Edit.** Once the device policy permits writes, check one assignment end to end with deliberate unlock and readback. Stop on any mismatch. Extend the same queue to the other editors. Test real writes separately with explicit permission. Keep system-wide input language and foreground app detection in the desktop helper.
4. **Update separately.** The [browser device interface](https://developer.mozilla.org/en-US/docs/Web/API/HIDDevice) exposes no physical USB port path. Prove that the same keyboard can be identified across mode changes. Require an approved image pair, protected data checks, a fresh physical hold and verification. Keep browser updates unavailable until these checks pass.

With a stable protocol and test hardware, allow one developer 3–5 working days for the offline demo and 2–3 weeks in total for basic connected editing. Update work is outside this estimate.

The [previous plan](https://github.com/dvino/ak-configurator/blob/34a5a23331475da8822028d51b383a177ff21001/docs/PLAN.md) and earlier execution records describe past builds.
