[Русский](ru/STATUS.md)

# AK Configurator · desktop status

The desktop editor integrates [Entropy 0.10.0](https://github.com/ergohaven/entropy/commit/48c109128f7111664247f1164543fd379718fee3). [Desktop guide](DESKTOP.md) · [Lighting](RGB-PLAN.md) · [MCP](MCP.md) · [Earlier builds](https://github.com/dvino/ak-configurator/blob/34a5a23331475da8822028d51b383a177ff21001/docs/STATUS.md).

## Desktop 0.1.0-beta.3

[Beta.3](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-beta.3) fixes Windows discovery when another Vial device cannot provide identity strings. The [tag run](https://github.com/dvino/ak-configurator/actions/runs/52265342675) passed on its sixth attempt and verified all six packages and Windows signing evidence. All 37 published asset sizes and SHA-256 digests matched the verified candidate. Windows x86_64 discovery and diagnostic identification were checked with an AK820 and another Vial device connected; physical input and retention were not part of this check. The beta.3 archives contain the beta.2 installation guide, including its links and command examples; use the current [installation guide](INSTALL.md) for beta.3 downloads.

## Desktop 0.1.0-beta.2

The [prerelease](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-beta.2) was published on 28 December 2026. The [publication report](session-evidence/BETA2-PUBLICATION.md) covers all six platforms, Windows signatures, all 37 files and the upgrade from beta.1.

The desktop beta.2 editor targets the single Main build of [AK820 beta.7](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.7). See the [keyboard file checksums and permissions](session-evidence/BETA2-KEYBOARD.json).

Ten beta.5 images and the single beta.6 build are recognized for updates only. Before choosing **Update**, you can see what will happen to the settings and whether you’ll need a newer app. The transfer decision is independent of editor access. See the [transfer rules](KEYBOARD-UPDATE.md) and [update checks](session-evidence/KEYBOARD-UPDATE.md).

Desktop and MCP support saved edits, backup, restore and factory reset. A reset clears active macros and reapplies the base layer even if saved values already match. It leaves the firmware in place. Unused storage can retain old data. A private local backup preserves the previous settings. Direct colors, host scenes and operating system preferences are outside the keyboard's saved settings.

**Hardware qualification is pending.** No physical installation, USB readback, long-term retention, key behavior, encoder or LED response has been established by the offline tests. Keep distribution in the beta channel until the owner tests the keyboard.

## Supported keyboard

The editor targets a single wired AK820 main build with all 17 modules. There are six layers, 83 keys including the knob press, two turn directions per layer, 82 LEDs and 16 macro slots sharing 4096 bytes. Combo, Tap Dance, Key Overrides and Alternate Repeat each have eight slots. Of the 30 key behavior settings, 26 use Vial and four use AK820 commands.

Project version 4 and storage schema `0x082004` are checked separately from build identity. Editing requires an exact program match, healthy storage and a full settings read in the current session. Older projects and backups have no migration path.

## Reports from the Windows alpha

The table distinguishes checks on a computer from observations that require a keyboard.

| Issue | Change | Evidence and remaining limit |
| --- | --- | --- |
| [#2](https://github.com/dvino/ak-configurator/issues/2) | Device identity stays visible during reads. Local projects and keyboard backups are separate. | Failed and stale reads, backup validation, reset and restore ran on models. Physical retention remains untested. |
| [#3](https://github.com/dvino/ak-configurator/issues/3) | RGB commands run off the UI thread. Pending changes collapse to the latest value. | Scripted delays, cancellation, exit and bad replies. Hardware latency is unmeasured. |
| [#4](https://github.com/dvino/ak-configurator/issues/4) and [#8](https://github.com/dvino/ak-configurator/issues/8) | Lock checks the returned state. Unlock keeps a single device owner and reports confirmation, cancellation or failure. | Tests include invalid key pairs, a restarted countdown, cancellation in the app and MCP, shutdown, stale results and failed lock checks. Physical keys were not pressed. |
| [#5](https://github.com/dvino/ak-configurator/issues/5) | The indicator shares the session with lighting and keeps the editor visible during refresh. | Repeated frame tests and ordered exchanges with injected failures. Native Windows flicker still needs observation. |
| [#6](https://github.com/dvino/ak-configurator/issues/6) | The keyboard page uses the existing menus. A single Update action appears for an eligible release. | English and Russian views with a simulated offer and hold prompt. No device update was offered or run. |
| [#7](https://github.com/dvino/ak-configurator/issues/7) and [#9](https://github.com/dvino/ak-configurator/issues/9) | The current input language and the saved light modes have separate rows. Unsupported sources leave control with the keyboard after the lease expires. | X11, virtual KWin and a private IBus daemon passed. Windows x86_64 passed all six checks across two windows. Windows ARM64 matched the initial language but withheld focus from the test window. |

## Published keyboard files

On 27 December 2026 all 16 beta.7 downloads matched the sizes and SHA-256 digests on GitHub. All 78 files in the catalog archive matched. A separate local build from [d75403b1](https://github.com/dvino/ak820/commit/d75403b13830e0f1ebcf192796b8735d31d31c98) reproduced the IHX, MAP and MEM byte for byte. All 519 source records and 81 relocated listings matched the published report.

The complete reports differ. Of 2812 artifact records, 2695 matched exactly. The other 117 cover 81 compile records, 32 syntax tree logs, three parameter spill records and the keymap generation record. The compile log digest, two spill report references and Python executable used after linking also differ. The app uses the published report digest. The release declares `ak820-wired-1`. Its installer approval applies only to the exact Main image. Editing uses the keyboard’s separate Vial access rules.

## Desktop beta.2 checks

With the published beta.7 program, the C52 model returned [174 settings replies](../tests/fixtures/ak820-beta7-vial-settings.json). Both [session scenarios](../tests/fixtures/ak820-beta7-session.json) produced 692 connection and 21 lock replies each. Lighting accounted for 127 replies in the built-in effect scenario and 124 in Direct. Both restored the mode and all 82 colors.

The [maintenance check](../tests/fixtures/ak820-beta7-maintenance.json) covered five reset commands, 43 restore commands and 818 simulated storage events. All 6144 settings bytes matched after restoration. A separate case checked macro clearing after an interrupted upload. The [keycode checks](../tests/fixtures/ak820-beta7-keycodes.json) cover every 16-bit value in ten contexts, including knob actions, generated outputs and Alternate Repeat. See [reproduction steps](../BUILD.md#reproduce-the-beta7-cpu-checks).

Local Linux x86_64 builds passed 3,459 tests without MCP and 3,540 with `mcp-mock`. The general runs skipped 40 and 49 tests respectively. Separate runs passed 13 local model checks, 84 packaging and contract tests, the Node SDK and Inspector CLI. Linux checks covered launch, navigation, the system tray, installation, upgrade and removal with user data preserved.

Both guides’ examples ran against the MCP build with both protocol versions. The client listed 19 tools and 30 settings, created a project, read 16 positions, changed and undid an assignment and requested help in both languages. A separate run with default access passed 396 local editor requests per protocol version without contacting the keyboard.

At 800 × 500, 46 interface states ran in both languages and both light and dark themes. All 184 cases rendered without device access. In a separate X11 demo at 1200 × 700, the pixels matched the four English and Russian layout and gaming light screenshots in the [app overview](../README.md).

With X11 disabled, the Linux x86_64 app submitted at least three frames from each main window in a virtual KWin 6.3.6 session and in GNOME Shell 48.7 without the extension. The checks covered normal startup without USB access, the demo and the standalone key tester in English and Russian. Separate headless checks with the kiosk shell on Weston 13.0.0 and 14.0.2 covered the demo and both tester languages. These checks traced Wayland surface commits. They do not measure display latency or physical key input.

Language checks used X11/XKB, a virtual KWin 6.3.6 session and a separate IBus 1.5.32 process. With KWin and IBus both MCP versions reported EN → RU → DE → RU → EN correctly, leaving the indicator mode unset for DE. Separate checks covered KWin focus events, X11 scene switching and PulseAudio capture. The sessions used temporary settings without USB access. Physical indicators remain untested.

A separate check on GNOME Shell 48.7 with a virtual display exercised the Entropy extension files and activation through dconf. Both MCP versions ran against a build without `mcp-mock`. The installer rejected read-only access, missing consent, stale revisions and a caller-supplied path. After signing in again, the extension reported protocol version 4, identified the focused demo window and reported focus loss when it closed. An unrelated extension setting survived. When user extensions were disabled, setup left files and settings untouched. The UI model covered cancellation by button and Esc, confirmation and feedback. With the test metadata set to GNOME 47, setup on GNOME 48.7 refreshed the version and left the script unchanged. A locally edited file stayed untouched. A separate D-Bus fixture passed 20 consecutive cycles of activation, focus changes, loss and reactivation by a new process.

On KWin 6.3.6 two different executables opened windows with the same class. Both MCP versions selected and previewed separate scenes without returning titles, paths or process IDs.

Sway 1.10.1 ran normal startup, the demo and both key tester languages without X11. A virtual keyboard in a private session supplied XKB keymaps without key events. Both MCP versions detected EN and RU. DE, conflicting keyboards and no keyboard returned unavailable. Detection resumed when a supported layout returned.

Two test programs shared one executable with distinct app IDs. Both MCP versions selected them, assigned separate scenes in the draft and previewed each rule by index. The test ran first with two Wayland windows and then with one XWayland 24.1.6 window. Replies contained no titles, process IDs or paths.

Hyprland 0.55.2 ran in a Linux x86_64 virtual machine without X11. Normal startup, the demo and both key tester languages submitted at least three frames each on the 1280 × 800 virtual display. Both MCP versions selected two apps sharing an executable, previewed separate scenes and reported EN → RU → DE → RU → EN with no indicator mode for DE. The compositor switched layouts without key events.

Private socket fixtures also covered unsupported languages, contradictory replies and disconnects in Sway and Hyprland.

The production Linux MCP build passed settings import and export with both protocols. A simulated portal on a private D-Bus session exercised file selection, cancellation, refusal to overwrite, concurrent edits and recovery from an automatic copy. This check did not run the file chooser of a particular desktop environment.

## Previous beta.6 firmware check

On 27 December 2026 the [beta.6 tag](https://github.com/dvino/ak820/commit/fbcf381a96d0a611764f66a7d476fbf7837ed77a) matched the source used in the model. All 16 downloads matched the [published sizes and checksums](session-evidence/BETA1-KEYBOARD.json). The IHX and MEM files were byte-identical to the local build. The MAP matched after replacing the two build paths. All 518 input hashes and all 81 symbol listings matched the published report. The editor uses the published MAP, report and source manifest hashes.

The [installer catalog](session-evidence/BETA1-KEYBOARD.json) allows installation of the exact approved image. Its sole transfer pair is beta.6 to itself. It does not grant separate settings writes. The desktop editor uses the keyboard's [Vial protocol](https://github.com/dvino/ak820/blob/v0.6.0-beta.6/README.md) independently. Firmware update eligibility does not enable editing on a different image.

## Desktop beta.1 publication

[0.1.0-beta.1](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-beta.1) is available for all six platforms. The [tag workflow](https://github.com/dvino/ak-configurator/actions/runs/52068896877) passed all 11 jobs. The [publication report](session-evidence/BETA1-PUBLICATION.md) covers the 37 downloads, package and desktop checks, Windows signing and the limits of these results.

## Desktop beta.1 checks

- Local beta.1 build on Linux · Rust 1.97.0 passed 3,318 tests with 38 skipped. With `mcp-mock`, 3,376 passed and 39 were skipped. All 81 Python packaging and contract tests passed. The UI check covered 11 screens at 800 × 500 in both languages and both themes.
- App updates · 21 targeted tests passed. With only preview releases on GitHub, the app and both MCP versions reported no stable release. Enabling previews checked the preview channel. A separate offline run reported a connection failure.
- [Six-platform check after the X11 fix](https://github.com/dvino/ak-configurator/actions/runs/52058323133) · all nine jobs passed. Both Linux builds passed the XKB, window focus, D-Bus and PulseAudio checks. Both macOS builds matched the English input source. Windows x86_64 passed all six language checks. Windows ARM64 matched the initial language only. The test window could not take focus.

### Earlier checks

- First package run · [GitHub Actions](https://github.com/dvino/ak-configurator/actions/runs/52034560764) passed all four Linux and macOS jobs. Both Windows jobs stopped on search and open history replacement. Each passed 3,020 tests, failed two and skipped 26. The combined six-package check did not run.
- [Second package run](https://github.com/dvino/ak-configurator/actions/runs/52040030619) · all four Linux and macOS jobs passed. Both Windows jobs passed 3,026 tests with 26 skipped, then 32 MCP tests. The Python client stopped on the Play symbol in a UTF-8 reply. It had opened a Windows-1252 pipe. The foreground-language check and package verification did not run.
- [Six-platform package run](https://github.com/dvino/ak-configurator/actions/runs/52046551671) · all nine jobs passed. Both Windows jobs passed 3,031 tests with 26 skipped, then 33 MCP tests and both stdio protocol versions. On [Windows x86_64](https://github.com/dvino/ak-configurator/actions/runs/52046551671/job/160927600433) the active thread and MCP agreed on English, Russian, English, German (unsupported), Russian and English. On [Windows ARM64](https://github.com/dvino/ak-configurator/actions/runs/52046551671/job/160927600490) Windows withheld focus. This check is incomplete. An independent download matched all six artifact digests. The release verifier accepted the 34 files, including the Windows signing evidence.
- [Language and desktop checks](https://github.com/dvino/ak-configurator/actions/runs/52053182693) · on both Windows architectures the initial English sample matched. All six changes passed on [x86_64](https://github.com/dvino/ak-configurator/actions/runs/52053182693/job/160949008100). On [ARM64](https://github.com/dvino/ak-configurator/actions/runs/52053182693/job/160949008185) Windows withheld focus again. On both macOS architectures each MCP version matched the system's English input source twice and exited on EOF. Linux ARM64 passed. Linux x86_64 stopped after D-Bus without an X11 result. The combined check did not run.
- X11 startup · after the script change the lighting and language tests passed both with an immediate start and with a 6.5-second delay. Early exit, malformed display number, failed window lookup and startup timeout all stopped the check with diagnostics.
- [Lock and cancellation](https://github.com/dvino/ak-configurator/commit/3b60a93906979221c11195c64bc64927d6356c26) · 3,369 Linux tests passed with `mcp-mock`, 39 were skipped and 76 packaging tests passed. Three private model checks ran separately. Desktop and MCP tests included a reply at the prompt deadline, request expiry during a lock, shutdown and transport failure.
- Linux · At the [integration baseline](https://github.com/dvino/ak-configurator/commit/81c104e48c4edd4d2f345b9007289d42f10e84cf) with the default features on Rust 1.97.0, 3,291 tests passed and 38 were skipped. With `mcp-mock`, 3,339 tests passed across 155 groups and 39 were skipped. Separate runs exercised the native renderer, the private keyboard model, X11 focus, D-Bus language sources and an isolated PulseAudio monitor. The packaging and build subset passed 76 Python tests.
- [Vial integration](https://github.com/dvino/ak-configurator/commit/8cd25248d0622fe63250d9220e405a2f8659d089) · the Linux suite with `mcp-mock` passed 3,353 tests with 39 skipped. The packaging subset passed 76. In a separate X11 test the Combo editor and Key behavior page both showed 10,000 ms after keyboard entry.
- Linux input language · tested real XKB group changes and reordering. In separate sessions, virtual KWin 6.3.6 and IBus 1.5.32 each reported six switches to the desktop MCP server. Russian selected breathing, English selected off and German cleared the mapping. GNOME Shell was not run. A separate X11 test opened the editor 12 times in the same process. On all 11 returns to the helper the system theme listener stopped. The final Quit ended the process. No Entropy export socket was created.
- Linux desktop · an isolated X11 session used a test StatusNotifier host. The menu switched from Russian to English and back while the app was open. Show restored the editor and Quit ended it with exit code 0. Simulated USB setup refusal changed the welcome screen in both languages. The test did not install a system rule.
- Beta.6 · the editor metadata matches the [verified release files](session-evidence/BETA1-KEYBOARD.json). Three private offline tests checked program identity, settings decoding and byte-for-byte agreement with the reference packer. No recovery data is distributed.
- Vial · two independent runs of the C52 simulator returned the same [63 replies](../tests/fixtures/ak820-beta6-vial-settings.json). The connection loader checked the eight standard settings and two AK820 values at defaults and at both limits. Each incorrect namespace failed in the model and was refused before I/O by the app. A separate fault injection showed that two equal values could mask a stale byte ID. The loader now checks this ID and the unused bytes.
- [CPU model inputs](https://github.com/dvino/ak-configurator/blob/v0.1.0-beta.1/BUILD.md#reproduce-the-settings-replies) · a separate directory with the matching build report, three linked files and 81 verified listings reproduced the settings fixture byte for byte and passed both session checks. The input tests reject missing, extra, renamed, duplicate and modified listings.
- [Desktop session on C52](../tests/fixtures/ak820-beta6-session.json) · both runs matched all 967 exchanges after image verification. Six indicator changes, two RGB frames and a restore matched 127 replies from a built-in effect and 124 from Direct. The original mode and all 82 colors were restored. Each run also matched 21 lock replies. With simulated key states, Esc alone never confirmed the hold. Releasing left Ctrl reset it. Confirmation arrived at 3,000 ms and was still absent at 2,999 ms. With no keys pressed, the second hold was still pending after 65 seconds. A lock followed by a status read confirmed the wait had ended.
- [Linux verification](https://github.com/dvino/ak-configurator/commit/a2c33728ebcd79a8a12c7fed9c94e097c0ea18ae) · Rust 1.97.0 passed 3,302 default tests with 38 skipped. With `mcp-mock`, 3,354 passed and 39 were skipped. The packaging subset passed 76 tests.
- Lighting · a focus change and return matched all 82 colors. A private audio signal produced frames, followed by darkness on silence. An independent OpenRGB client exercised controller, zone and individual LED updates over loopback.
- MCP · both supported protocol versions, read-only and control access, protected fields, preferences across processes, startup registration in a temporary directory and in a private Wine registry, SDK discovery and Inspector passed. The production executable rejected the mock backend.
- macOS input-language service · a Linux build with a simulated Russian source exercised the stdio main-thread path. Both MCP versions answered twice, served another request and exited on EOF. A separate headless run returned no language and rejected a mismatched reference. The native macOS results above cover English only.
- Platform · Linux x86_64 was exercised with a virtual display. The Windows x86_64 GNU build ran under Wine. In the demo, saving a project, changing the Combo interval from 40 to 83 ms and reopening the file restored 40 ms. The two editor views matched pixel for pixel. Wine returned the observer's input language across processes. This cannot confirm per-window language detection on Windows. Native CI results are listed above.

No physical keyboard was used. USB behavior, on-device persistence, actual LED output, key input and loader handoff remain unverified. See [independent review](REVIEW.md) and [build instructions](../BUILD.md).
