[Русский](ru/KEYBOARD-UPDATE.md)

# Keyboard updates

Use a test build of the configurator from `desktop-dev`. The published application **0.1.0-beta.1** cannot install keyboard updates.

GitHub Actions retains the [Windows, Linux and macOS builds](https://github.com/dvino/ak-configurator/actions/runs/52115889628) of `0.1.0-beta.1.dev.1` for a limited time. Extract the GitHub archive and check the package name, size and [SHA-256 digest](https://github.com/dvino/ak-configurator/blob/desktop-dev/docs/session-evidence/KEYBOARD-UPDATE-BUILDS.json). Tests simulated the update over USB. Testing on a physical keyboard is still pending.

1. Connect the wired AK820. The update page opens automatically on beta.5. In the editor, a dot beside **Layout** marks an available update. Choose **Layout → About the keyboard**. Check the new version and the message about settings. When online, click the new version number for release notes in your browser.
2. Click **Update**. The app stops the active lighting scene, verifies the files and saves a local copy of the keyboard data.
3. At the prompt, hold **Esc and left Ctrl for three seconds**. Releasing either key early restarts the countdown. Keep the keyboard connected until you see the result.

## What happens to your settings

| Situation | Result |
| --- | --- |
| [Beta.5](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.5) → [beta.6](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.6) or an explicit transfer restriction | **No backward compatibility. Keyboard settings will be reset.** |
| The release permits transfer between these exact builds and the app supports both formats | Your keyboard settings will be kept. |
| Compatibility is unknown | You can install the release. A warning says compatibility is unconfirmed and keyboard settings will be reset. |
| Transfer is permitted but the app lacks support for these settings | A separate warning explains why the settings will be reset. |
| The app offered to keep settings but a data check failed | The update stops before writing. |

A reset applies the new release defaults, including key and knob assignments, macros and lighting. Local projects, app preferences and input language indicator settings stay on the computer.

Before confirmation the app reads back the full backup and verifies its contents. It may contain private data. The file `ak820-install-before-<timestamp>/before-full-rom.bin` stays in the selected backup folder. The default is `ak-configurator/backups` under the user's configuration directory. [MCP](MCP.md) uses the default folder. This copy cannot restore incompatible settings.

## How the app selects a release

The app checks [public AK820 releases](https://github.com/dvino/ak820/releases) on connection and daily. A network error or incomplete publication schedules another check in 15 minutes. Requests contain no serial number, device hash, keyboard data or local paths.

- Selection uses semantic version order, including public prereleases. For example, beta.10 follows beta.9. A release candidate follows the betas and precedes the stable release with the same three numbers. A newer beta in the next series is also eligible.
- You can skip releases. Keeping settings requires a direct match between the installed and target builds. A chain through intermediate releases cannot establish compatibility.
- The ten published beta.5 images allow updates only. There is no profile picker. The editor supports beta.6 and later approved builds with the same capabilities and data format.
- Offline, beta.5 can use the bundled beta.6 unless a withdrawal or replacement is known. The app identifies the source on screen. After installation the running app remembers the verified image. On a fresh launch, versions newer than the bundle require access to the release index.
- If a release candidate becomes stable without any change to the build or the update rules, the same image is already installed. No rewrite is offered. A later update can still be installed.
- A conflict, withdrawal, changed file or incomplete target release stops installation. Conflicting records for the same program also stop installation. The app never silently substitutes another version. If a newer configurator is required, open **About the app**. Updating the app leaves the keyboard unchanged.

The app caches up to 16 MiB of public catalogs. Reuse requires a matching size and digest from a fresh GitHub response. The cache cannot authorize installation. The app records known withdrawals and asset replacements separately.

## If something goes wrong

Choose **Cancel** before the bootloader handoff. Once the handoff starts, wait for verification. All necessary files are already on the computer. If the release or transfer terms change before confirmation, review the new offer.

Lack of space for a backup, a read error, a device change, a timeout or a verification mismatch stops the operation. Keep the local copy and check the cause. The app never retries a write, resets or restores automatically.

## For release maintainers

The app checks `release-catalog.json`, `firmware-matrix.json`, `capability-catalog.json` and `firmware-bundle.zip`. Sizes and SHA-256 digests are checked against GitHub and release metadata. The `main` build needs installation approval, a matching model and an exact packed CODE hash. Archive scripts never run.

A directed pair of IHX hashes in the target release's `settings_transitions` specifies a transfer. The restriction `module_storage.migration.scope = exact-current-image-only` rules out transfers from other builds. A shared schema number alone is insufficient.

A transfer pair in the current format has only `source` and `target`. Extra conditions may require a converter. In that case the app warns of a reset. Repeating the same pair is a release error.

Use canonical tags such as `v0.6.0-rc.1` and `v0.6.0` without build metadata. Each packed CODE hash must identify a single build and linked IHX. Reusing an image under a new label requires identical catalog contents except for `tag` and `status`. A conflict with any known label of that build applies to all its labels.

The release catalog can optionally include `update_policy`. Beta.6 has no such field. The app recognizes `blocked_sources` with exact tags or CODE and IHX hashes, `minimum_configurator` with a minimum application version and `settings_backward_compatible: false` to rule out transfer. Setting it to `true` alone does not permit transfer.

A release that maintains the wired update protocol can declare `update_policy.update_protocol = "ak820-wired-1"`. This covers FD00 reads, FD01 v1 storage and lock status, VIA 9, Vial 6 with the AK820 UID, a fresh three-second Esc and left Ctrl hold and the protected 0x0B handoff. An explicitly different protocol requires a newer app.

Without the declaration, the app verifies the program policy, build report and attestation against the approved installer manifest and catalog. The records must refer to the exact IHX, map and source inputs. The app compares the build configuration, toolchain, generated files, sources and compiled objects with beta.6. This covers the matrix scan, debounce, interrupt handling, timer, USB, VIA, Vial and bootloader entry.

Only the two standalone units for color conversion and brightness tables can change under this check. The board renderer also saves settings, so its inputs remain covered along with shared lighting code and USB commands. When other build inputs change but the protocol stays the same, declare it in the new catalog. No configurator release is needed for that declaration. Matching computer utilities alone cannot establish compatibility.

The protocol is checked again on the device. A reported unlock without a preceding wait or before three seconds never starts installation.

See the [verification report](session-evidence/KEYBOARD-UPDATE.md) for test limits.
