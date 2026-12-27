[Русский](ru/PLAN.md)

# AK Configurator · native desktop

The first desktop beta uses Entropy 0.10.0 [48c10912](https://github.com/ergohaven/entropy/commit/48c109128f7111664247f1164543fd379718fee3) with one wired AK820 beta.6 build containing all 17 modules. Development continues in `desktop-dev`. Release preparation uses `desktop`. Do not select, import or migrate older images, projects or device backups. Keep existing private files untouched.

## Current work

Desktop beta.2 stays in development until the keyboard project publishes beta.7. The beta.6 editor, device backups, reset and recovery commands form an intermediate test baseline. Qualify beta.7 against the published assets before tagging the app. Keep the public release in the beta channel until the owner has tested it on the keyboard.

- Adapt the editor, local projects, MCP, backup, restore, reset and update packaging to the new settings format. Cover both namespaces, tapping, mouse keys, modifier swaps and Alternate Repeat.
- Keep one editor target. Recognize verified beta.5 and beta.6 keyboards as update sources. Use the actual transfer declarations of the target and explain any reset before installation.
- Repeat the C52, private model and six-platform checks on the final release inputs. Document the effective capabilities and limits in both languages.

| Area | Implemented | Acceptance check |
| --- | --- | --- |
| Navigation | Layout, Advanced and Config use the native menu bar. Device details contain the update action. | Russian and English, Auto, Light and Dark, 800 × 500 and larger. No second toolbar, profile choice, installation plan or duplicate device selection. |
| Keyboard updates | Beta.5 is an update source only. Discovery runs on connection and daily. The version and settings effect precede installation. [Checks](session-evidence/KEYBOARD-UPDATE.md) cover skipped releases, resets and transfers, replacement, withdrawal, cancellation and faults. | Recheck the package and protocol for each new release. Qualify confirmation, installation, reconnection and data retention separately on hardware. |
| Vial | Eight standard settings and two AK820 settings share one editor. The [release files](session-evidence/BETA1-KEYBOARD.json) match the editor. | Replay the full C52 connection, lighting restore and lock sequence. Check all ten ranges via MCP. Repeat the file check if the supported build changes. |
| Editor | Standard and Fn assignments, six layers, knob, macros, Combo, Tap Dance, Key Overrides, timing, file exchange and undo. | Compare with compiled defaults. Check each assignment destination, a project round trip, stale dialogs and incompatible files. |
| Connection | Check image and storage before exposing the editor. Keep the owner during input-language refreshes and explicit operations. | Deliberate disconnect, failure, stale generation, lock readback, cancellation of a pending hold, indicator lease and stable repaint checks. |
| Lighting | Built-in effects, scenes, per-key colors, groups, quiet hours, music, OpenRGB and application switching. | Match all LEDs and return to the desktop scene after leaving the app. Check startup, stop, explicit restore, faults and exit. See [lighting](RGB-PLAN.md). |
| MCP | Local editors, preferences, discovery, diagnostics and the same device gates as the desktop. | Check both protocol versions with independent clients. Exercise denied actions, privacy boundaries, physical confirmation and stale sessions. See [MCP](MCP.md). |
| Distribution | Desktop builds with MCP, an isolated demo and a separate audio helper. | Check locked builds, self-check, package contents, startup, tray behavior and checksums. Keep unsigned test builds distinct from published packages. |
| Backup and reset | Inspect local copies offline. Capture the current settings before restore or factory reset. Desktop and MCP use the same verified operations. | Check cancellation, fresh confirmation, the lock and all settings bytes after each write. Compare a reset and restore with the linked C52 handlers. |

## Release checks

[Desktop beta.1](session-evidence/BETA1-PUBLICATION.md) is published. Repeat the checks below for each release. The remaining device checks require access to a wired AK820 with beta.6. Windows ARM64 still needs a foreground language switch and macOS needs a non-English source.

1. Reconcile the final beta.6 identity, capabilities, public defaults and permissions with the keyboard project. Regenerate the public metadata and repeat the independent byte comparison if any input changes.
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
