[Русский](ru/STATUS.md)

# AK Configurator · desktop status

The desktop editor integrates [Entropy 0.10.0](https://github.com/ergohaven/entropy/commit/48c109128f7111664247f1164543fd379718fee3). [Desktop guide](DESKTOP.md) · [Lighting](RGB-PLAN.md) · [MCP](MCP.md) · [Earlier builds](https://github.com/dvino/ak-configurator/blob/34a5a23331475da8822028d51b383a177ff21001/docs/STATUS.md).

## Desktop beta.2 development

This intermediate build tests the beta.6 editor. The planned release waits for the published beta.7 keyboard package and a new verification run.

The app recognizes ten exact beta.5 images for updating only. It can install the bundled beta.6 or find a newer release. The single **Update** action and the physical hold prompt both show what will happen to settings. See [eligibility and transfer rules](KEYBOARD-UPDATE.md) and [update checks](session-evidence/KEYBOARD-UPDATE.md).

On beta.6 the desktop app and MCP support saved edits, backup, restore and factory reset. A reset changes settings without entering the loader. It clears the active macros without securely erasing unused storage. The previous configuration remains in a private local backup. Direct colors, host scenes and operating system preferences are outside the keyboard's saved settings.

**Hardware qualification is pending.** No physical installation, USB readback, long-term retention, key behavior, encoder or LED response has been established by the offline tests. Keep distribution in the beta channel until the owner tests the keyboard.

## Supported keyboard

The wired AK820 has one [beta.6 build](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.6) with 17 modules. The editor uses six layers, 83 keys including the knob press, two turn directions per layer, 82 LEDs, 16 macro slots and eight slots each for Combo, Tap Dance and Key Overrides. Version 3 projects require the current identity. Older images and files have no migration path.

| Input | SHA256 |
| --- | --- |
| Linked application, 97,048 bytes | `6b21159c2c3fc88475eea40bc872bb8d1a8be7d94a9d5a1d6d3aef48eb7fc64a` |
| Packed CODE region | `2753259a729a92f0a47745a93c7b89cd356af16fb5ee0795889411f9a4a64c00` |
| Public editor metadata | `2906dee1f52483f582df8f81be064b7e05a559d710164f9f615aabbee303ea49` |

The linked file, packed program and editor metadata serve different purposes. A full session requires an exact program match, healthy storage and a complete settings read. Device requests are bound to that connection. A local project, a matching product name or control access alone cannot authorize a write.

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

## Keyboard release check

On 27 December 2026 the [beta.6 tag](https://github.com/dvino/ak820/commit/fbcf381a96d0a611764f66a7d476fbf7837ed77a) matched the source used in the model. All 16 downloads matched the [published sizes and checksums](session-evidence/BETA1-KEYBOARD.json). The IHX and MEM files were byte-identical to the local build. The MAP matched after replacing the two build paths. All 518 input hashes and all 81 symbol listings matched the published report. The editor uses the published MAP, report and source manifest hashes.

The [installer catalog](session-evidence/BETA1-KEYBOARD.json) allows installation of the exact approved image. Its sole transfer pair is beta.6 to itself. It does not grant separate settings writes. The desktop editor uses the keyboard's [Vial protocol](https://github.com/dvino/ak820/blob/v0.6.0-beta.6/README.md) independently. Firmware update eligibility does not enable editing on a different image.

## Beta.2 checks

A build at the release path reproduced the IHX, MAP and MEM files byte for byte. Its generated build report differed. The C52 checks used the published report and compared all 81 listings with it. All 63 settings replies and both session traces matched, including 967 connection exchanges and 21 lock exchanges in each run.

The [maintenance test](../BUILD.md#check-factory-reset-and-restore) runs the linked handlers on a simulated C52. The Rust test matched five reset commands, fifteen restore commands and the SHA256 of all 10,240 settings bytes after each step. An interrupted macro transfer stayed disabled after the handlers were initialized again. A separate macro clear changed only the active length, marker and first sixteen bytes of macro storage. The full sequence produced 414 storage events in the peripheral model. These are simulated events, with synthetic input and temporary storage.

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
- [CPU model inputs](../BUILD.md#reproduce-the-settings-replies) · a separate directory with the matching build report, three linked files and 81 verified listings reproduced the settings fixture byte for byte and passed both session checks. The input tests reject missing, extra, renamed, duplicate and modified listings.
- [Desktop session on C52](../tests/fixtures/ak820-beta6-session.json) · both runs matched all 967 exchanges after image verification. Six indicator changes, two RGB frames and a restore matched 127 replies from a built-in effect and 124 from Direct. The original mode and all 82 colors were restored. Each run also matched 21 lock replies. With simulated key states, Esc alone never confirmed the hold. Releasing left Ctrl reset it. Confirmation arrived at 3,000 ms and was still absent at 2,999 ms. With no keys pressed, the second hold was still pending after 65 seconds. A lock followed by a status read confirmed the wait had ended.
- [Linux verification](https://github.com/dvino/ak-configurator/commit/a2c33728ebcd79a8a12c7fed9c94e097c0ea18ae) · Rust 1.97.0 passed 3,302 default tests with 38 skipped. With `mcp-mock`, 3,354 passed and 39 were skipped. The packaging subset passed 76 tests.
- Lighting · a focus change and return matched all 82 colors. A private audio signal produced frames, followed by darkness on silence. An independent OpenRGB client exercised controller, zone and individual LED updates over loopback.
- MCP · both supported protocol versions, read-only and control access, protected fields, preferences across processes, startup registration in a temporary directory and in a private Wine registry, SDK discovery and Inspector passed. The production executable rejected the mock backend.
- macOS input-language service · a Linux build with a simulated Russian source exercised the stdio main-thread path. Both MCP versions answered twice, served another request and exited on EOF. A separate headless run returned no language and rejected a mismatched reference. The native macOS results above cover English only.
- Platform · Linux x86_64 was exercised with a virtual display. The Windows x86_64 GNU build ran under Wine. In the demo, saving a project, changing the Combo interval from 40 to 83 ms and reopening the file restored 40 ms. The two editor views matched pixel for pixel. Wine returned the observer's input language across processes. This cannot confirm per-window language detection on Windows. Native CI results are listed above.

No physical keyboard was used. USB behavior, on-device persistence, actual LED output, key input and loader handoff remain unverified. See [independent review](REVIEW.md) and [build instructions](../BUILD.md).
