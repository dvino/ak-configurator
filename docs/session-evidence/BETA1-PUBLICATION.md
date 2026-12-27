[Русский](../ru/session-evidence/BETA1-PUBLICATION.md)

# AK Configurator 0.1.0-beta.1

[Published on 27 December 2026 at 07:32 UTC](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-beta.1) as a prerelease from [36e25330](https://github.com/dvino/ak-configurator/commit/36e253303e34d2d5ddb00729a3a1e9031a2cccff). The [installation guide](../INSTALL.md) links to the eight packages and their checksums. The [publication record](BETA1-PUBLICATION.json) lists byte counts, SHA256 values, CI jobs and test results. The [keyboard record](BETA1-KEYBOARD.json) identifies the supported AK820 beta.6 build.

## Distribution

- All nine [desktop jobs](https://github.com/dvino/ak-configurator/actions/runs/52063003811) and all eleven [tag jobs](https://github.com/dvino/ak-configurator/actions/runs/52068896877) passed. The six platform archives from the tag workflow and the combined archive matched their GitHub digests. The 34 files matched byte for byte. Running the verifier again on the tagged source reproduced the release manifest and app update index.
- Independent review covered the package list, checksums, release notes, download links and issue replies. The draft and published release matched all 37 sizes and SHA256 values. A separate download without signing in matched all 271,063,891 bytes. The [combined checksum file](https://github.com/dvino/ak-configurator/releases/download/v0.1.0-beta.1/SHA256SUMS) covers the other 36 files.
- All six platforms passed user installation, upgrade and removal tests with test data preserved. The 32 GUI checks covered launch, RGB, settings, tray and rendering after navigation. Linux also tested losing the tray host. Windows used software rendering in CI.
- On both Windows architectures, the signatures on the app, CAVA, two PowerShell scripts and installer verified against the project's local development certificate. This does not establish public trust. The macOS app has no Apple notarization. The checks do not establish reproducible builds or behavior on every clean computer.

## Input language

| System | Result |
| --- | --- |
| [Windows x86_64](https://github.com/dvino/ak-configurator/actions/runs/52068896877/job/160999751179) | The active window and MCP agreed on English, Russian, English, German (unsupported), Russian and English. |
| [Windows ARM64](https://github.com/dvino/ak-configurator/actions/runs/52068896877/job/160999751196) | The initial English sample matched. Windows withheld focus from the test window. Switching remains unverified. |
| Linux x86_64 and ARM64 | X11/XKB, private D-Bus tests, focus changes and audio tests passed in CI. A separate x86_64 run switched languages in virtual KWin and a private IBus session. A complete GNOME desktop was not tested. |
| macOS x86_64 and ARM64 | Each MCP version matched the English input source twice and exited when the client closed the stream. Other input languages remain unverified. |

In an isolated Linux x86_64 session, 180 captures of the connection screen stayed identical during 18 changes. Across 25 further switches, 250 captures of the input language page differed only in the current value and the hint for an unsupported language. The demo stayed unchanged. The helper opened the editor 12 times, returned to the background 11 times and exited on Ctrl+Q.

## Local checks and limits

Both the Linux x86_64 package and the Windows x86_64 package under Wine exposed 17 MCP tools. Each passed 176 local editor calls per protocol version. Startup options were checked in temporary Linux directories and a private Wine registry.

On Linux x86_64, build `0.1.0-alpha.2-dev` found the public beta with previews enabled and downloaded the archive without installing it. Its 33,385,436 bytes and SHA256 matched. The beta itself reported no newer preview. A stable-only check reported that no stable version was available.

[Issues #2 through #9](../STATUS.md#reports-from-the-windows-alpha) were closed with individual test limits. Restoring an older backup is outside current support. No physical keyboard was used. The tests do not confirm physical keys, LEDs, USB timing or device updates. Saved changes, backup, restore, reset and keyboard installation remain unavailable in the app and MCP.
