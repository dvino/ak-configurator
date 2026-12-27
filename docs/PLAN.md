[Русский](ru/PLAN.md)

# AK Configurator · native desktop

The active branch is `desktop-dev`. Integrate Entropy 0.10.0 [48c10912](https://github.com/ergohaven/entropy/commit/48c109128f7111664247f1164543fd379718fee3) with the wired AK820. The owner selected one beta.6 build with all 17 modules. Do not select, import or migrate older images, projects or device backups. Keep existing private files untouched.

## Current work

| Area | Implemented | Acceptance check |
| --- | --- | --- |
| Navigation | Layout, Advanced and Config use the native menu bar. Device details contain the update action. | Russian and English, Auto, Light and Dark, 800 × 500 and larger. No second toolbar, profile choice, installation plan or duplicate device selection. |
| Editor | Standard and Fn assignments, six layers, knob, macros, Combo, Tap Dance, Key Overrides, timing, file exchange and undo. | Compare with compiled defaults. Check each assignment destination, a project round trip, stale dialogs and incompatible files. |
| Connection | Check image and storage before exposing the editor. Keep the owner during input-language refreshes and explicit operations. | Deliberate disconnect, failure, stale generation, lock, unlock, indicator lease and stable repaint checks. |
| Lighting | Built-in effects, scenes, per-key colors, groups, quiet hours, music, OpenRGB and application switching. | Match all LEDs and return to the desktop scene after leaving the app. Check startup, stop, explicit restore, faults and exit. See [lighting](RGB-PLAN.md). |
| MCP | Local editors, preferences, discovery, diagnostics and the same device gates as the desktop. | Check both protocol versions with independent clients. Exercise denied actions, privacy boundaries, physical confirmation and stale sessions. See [MCP](MCP.md). |
| Distribution | Desktop builds with MCP, an isolated demo and a separate audio helper. | Check locked builds, self-check, package contents, startup, tray behavior and checksums. Keep unsigned test builds distinct from published packages. |

## Before a release

1. Reconcile the final beta.6 identity, capabilities, public defaults and permissions with the keyboard project. Regenerate the public metadata and repeat the independent byte comparison if any input changes.
2. Run the offline suites and review the integrated code, guides and evidence independently. Resolve findings and repeat affected checks. Record results in [status](STATUS.md) and [review](REVIEW.md).
3. Verify the app on native Windows, Linux and macOS, including ARM64. Test the input language in different windows and system audio on each supported platform.
4. Qualify physical behavior separately. Device operations need explicit authorization. A real update also needs a permitted exact transition, protected data, fresh physical confirmation and successful readback. A test fixture cannot enable it.

Browser work follows a usable native milestone. The [previous plan](https://github.com/dvino/ak-configurator/blob/34a5a23331475da8822028d51b383a177ff21001/docs/PLAN.md) and earlier execution records describe past builds.
