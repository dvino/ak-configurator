[Русский](../ru/session-evidence/BETA2-PUBLICATION.md)

# AK Configurator 0.1.0-beta.2

[Published on 28 December 2026 at 08:00 UTC](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-beta.2) as a prerelease from [8a4edd35](https://github.com/dvino/ak-configurator/commit/8a4edd35c2cb92e9aeb6d646142a9b6d8f5d6d14). The [installation guide](../INSTALL.md) links to the six archives, two Windows installers and their checksums. The [publication record](BETA2-PUBLICATION.json) lists file sizes, SHA256 digests, CI jobs and test results.

**Updating the application leaves the keyboard unchanged.** The editor supports the single wired AK820 [beta.7 Main build](BETA2-KEYBOARD.json). A [firmware update](../KEYBOARD-UPDATE.md) from beta.5 or beta.6 to beta.7 resets the keyboard settings. Older projects and backups cannot be imported.

## Distribution

- All nine jobs passed on [desktop-dev](https://github.com/dvino/ak-configurator/actions/runs/52230766875) and [desktop](https://github.com/dvino/ak-configurator/actions/runs/52230879003). Both runs needed a second attempt after GitHub failed to allocate a macOS ARM64 runner. All eleven [tag jobs](https://github.com/dvino/ak-configurator/actions/runs/52242475338) passed on the first attempt.
- The six platform artifacts and their combined archive matched the GitHub digests. All 34 files from the platform jobs matched their combined copies. Running the verifier again on the tagged source reproduced the release manifest and application update index byte for byte.
- Independent review covered the draft, its English and Russian notes, links, checksums and test evidence. All 37 downloads matched the verified files both in the draft and after publication. Downloading without signing in reproduced all 280,854,153 bytes. [SHA256SUMS](https://github.com/dvino/ak-configurator/releases/download/v0.1.0-beta.2/SHA256SUMS) covers the other 36 files.
- All six platforms passed user installation, upgrade and removal tests with test data preserved. The 32 GUI checks covered launch, navigation, lighting, settings and the tray. The 20 documents in each archive and both macOS app bundles matched the source after the packaging step adjusted their links. Installation and upgrade checks covered the guides and license notices.
- On both Windows architectures the application, CAVA, two PowerShell scripts and installer passed Authenticode verification against the project’s development certificate. Timestamp signatures and the timestamp authority’s revocation list were checked. This does not establish public trust. The macOS application has no Apple notarization. The separate Inno compiler argument test was skipped. Both actual installers were built and exercised on Windows.

## Input language and native windows

| Platform | Result |
| --- | --- |
| [Windows x86_64](https://github.com/dvino/ak-configurator/actions/runs/52242475338/job/161556080039) | Two foreground windows and MCP agreed on English, Russian, English, German (unsupported), Russian and English. |
| [Windows ARM64](https://github.com/dvino/ak-configurator/actions/runs/52242475338/job/161556080040) | The initial English sample matched. Windows withheld focus from the test window. Switching remains unverified. |
| Linux x86_64 and ARM64 | The demo and the English and Russian key tester submitted at least three native Wayland frames each without X11. Private socket tests covered Sway and Hyprland. X11 was tested separately. |
| macOS x86_64 and ARM64 | Both MCP versions matched the English input source twice and exited when the client closed the stream. Other input languages remain unverified. |

In separate virtual Linux x86_64 sessions the packaged editor, demo and both tester languages ran without X11 in GNOME Shell, KWin, Sway and Hyprland. Weston 13 and 14 ran the demo and both tester languages. The four English and Russian screenshots of the layout and gaming lights matched the [overview](../../README.md) pixel for pixel.

With USB unavailable, the published Linux x86_64 app opened [Input language](../DESKTOP.md#follow-the-input-language) in both interface languages. Enabling the OS indicator showed the current language, English and Russian settings and a prompt to connect the AK820.

## MCP and updates

On Linux x86_64 and Windows x86_64 under Wine 10, each package exposed 19 tools and passed 396 local editor requests per protocol version (`2025-11-25` and `2026-07-28`). Production builds rejected the mock backend. Examples from both language editions of the [MCP guide](../MCP.md) passed on the Linux package. A private file chooser test covered transfer of application settings.

A separate installation over beta.1 preserved language, theme, accent, scale and indicator settings on Linux x86_64 and in Wine. The Windows installation directory contained spaces and Cyrillic characters. All 49 files from the portable archive matched the installed copies. Removing the application preserved the settings.

The first online runs returned `UPDATE_CHECK_FAILED` for the preview channel in beta.1 and the stable channel in beta.2. Both checks passed on subsequent runs of the same binaries.

On Linux x86_64, the public beta.1 found beta.2 with prereleases enabled and downloaded the archive without installing it. Its 34,687,623 bytes and SHA256 matched. Beta.2 itself offered no further update. Neither version found a stable release. A separate offline run of both update parsers checked all six published archives and rejected modified data.

## Hardware

No physical keyboard was used. [Offline tests](../STATUS.md#desktop-beta2-checks) cover the firmware model and command sequences. USB behavior, physical confirmation, writing and retaining settings, flashing, keys, encoder and LEDs still need separate testing on the keyboard.
