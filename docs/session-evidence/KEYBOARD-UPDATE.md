[Русский](../ru/session-evidence/KEYBOARD-UPDATE.md)

# Keyboard update checks · 28 December 2026

Checks for desktop beta.2 used Linux x86_64, Rust 1.97.0 and Python 3.13.5. The [earlier app beta.1](BETA1-PUBLICATION.md) predates the [keyboard update flow](../KEYBOARD-UPDATE.md). The tests used no physical device.

## AK820 beta.7

The [published Main image](BETA2-KEYBOARD.json) matches a local build from the [release tag](https://github.com/dvino/ak820/tree/v0.6.0-beta.7). The [comparison](../STATUS.md#published-keyboard-files) distinguishes the linked program from the compiler logs and reports. The release declares `ak820-wired-1`. Its catalog allows this exact target and rules out settings transfer from the eleven earlier builds. For each source, the local update model reproduced the output of the tagged beta.7 packer.

Two simulated successors use separate default tables and direct transfer declarations in memory. The second catalog reverses all three field lists. The default Combo intervals are 40 ms in beta.7, then 41 and 42 ms. The first transfer keeps 40 ms. A reset uses 41 ms. On the second transfer an explicit record keeps 40 ms, while a record filled with zero or `FF` keeps the effective 41 ms. The resulting payloads matched the reference packer. In a separate case, the catalog specified 43 ms while the only linked table contained 41 ms. Preparation stopped before any write, both for installation of this build and for transfer from it with a blank record. A verified target without a protocol declaration can be installed but needs a newer app for subsequent updates.

The anonymous GitHub response for `per_page=20&page=1` on 27 December 2026 at 23:56 UTC contained 11 published releases, 342734 bytes, SHA-256 `e64d506638e4eade1f4f135670a31153e34ea508a84c9df3cc7dec0b409958e8`. For all eleven source images the app selected the same package and reset as offline. It identified beta.7 as current. Separate cases covered HTTP 403 and a known withdrawal blocking installation.

## Previous beta.6 firmware checks

The results below refer to earlier builds, including the former source hash checks. See [current update rules](../KEYBOARD-UPDATE.md) for beta.7.

### Published inputs

The GitHub list for [dvino/ak820](https://github.com/dvino/ak820/releases) contained ten published releases. An offline replay selected [beta.6](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.6) from [beta.5](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.5). The four files embedded under `assets/ak820/beta6-*` matched the downloaded bytes, GitHub sizes and digests and the [public record](BETA1-KEYBOARD.json).

| Filename in beta.6 | Bytes | SHA-256 |
| --- | ---: | --- |
| `release-catalog.json` | 9,511 | `0e37842b92d6b09868824395505d824d652899e622e0acda6d604ae2477e9eef` |
| `capability-catalog.json` | 8,363 | `4e57c1b1b8ab7d305f1466fe8766903b6489e8cec029164d3d9b633a8b661e0e` |
| `firmware-matrix.json` | 107,424 | `e345072be66a7e2a976132540e67522f97ee0fced1071197cefbc4686fd7ccf1` |
| `firmware-bundle.zip` | 310,654 | `8b5dac4fca3b94c680a011cc39ce51f112f2a124290c190323df114dd9888193` |

### Results and limits

- All ten published beta.5 CODE and IHX pairs were recognized for updates only. Both releases use schema `0x082003`. Beta.6 limits migration to its own image. The app warned of a reset and the 51,136 prepared bytes matched the tagged reference packer for every source.
- A simulated successor changed unused program padding and used a modified key assignment in the source. Independent packing reproduced both outcomes for the 10,240 bytes of settings. A direct, supported transfer kept them. A release that disallowed transfer replaced them with the new defaults. The simulation was created in memory and has no release or hardware approval.
- The model exercised the parent and helper command sequence, including the backup boundary, a fresh confirmation, one erase, 799 data blocks, checksum, restart and comparison of all 65,536 bytes. Fourteen fault cases covered address, source, storage, lock, timing, ordering, data blocks, checksum and readback. The model substitutes the USB endpoints and clock. The protocol checks cannot establish electrical behavior or the physical hold.
- Independent source review found missed prereleases, ambiguous release identity when CODE was reused, and insufficient evidence for the update protocol on future devices. Regression checks cover numeric prerelease order through stable, rejection of duplicate program identities and a supported protocol declaration or matching public program policy. The desktop and MCP share the offer, settings decision and installation checks.

### Additional checks

- A separate Linux build called the native HTTPS client through a temporary entry point with no HID access or user files. It read ten public releases, verified the four beta.6 files and parsed the package. Discovery and preflight agreed on a reset for beta.5. Beta.6 returned no update. This was a live public network check with known source identities, separate from the offline replay.
- The desktop and MCP connection paths read the manifest and all CODE bytes for ten beta.5 sources and the single beta.6 on the model. Recognizing beta.5 did not enable the editor, ordinary unlock or the language indicator.
- An unchanged promotion from rc to stable skipped the rewrite and allowed the next update. An explicit conflict with a known earlier label survived renaming and removal of that tag. A later publication using the same CODE with different rules conflicted with the recorded identity.
- Tests covered an incomplete intermediate release, a changed target file, lost network access and a corrupted cache. Modified, truncated and colliding cache entries still require the current size and SHA-256.
- Native screens were inspected in Russian and English at 800 × 500 using isolated X11. Connection, hold and result states used a model. System notifications were left disabled.
- Further review found that unchanged computer utilities could mask changes on the keyboard. Checking seven direct source files also missed dependencies such as the matrix and timer. The revised check covers the attested build report, configuration, 518 input paths and 81 compiled object paths of beta.6. A change to the matrix, timer, debounce, board controls, USB, key configuration or compiler flags prevented automatic recognition of the old protocol. Review also identified persistent settings writes in the board renderer. Changed source or object hashes for this renderer now require a protocol declaration. Only isolated color conversion and brightness table changes still matched. These tests changed public metadata in memory. They cannot verify a publisher’s claims about the source or physical behavior.

### Linux checks

The [tested source](https://github.com/dvino/ak-configurator/commit/4c6c7feff4075e8a19556045660b42c2795cc10b) passed the full local suites with one test thread per process. Each run used a separate executable in an isolated environment without USB or network access.

| Build | Passed | Skipped by default |
| --- | ---: | ---: |
| Default | 3,364 | 40 |
| `mcp-mock` | 3,424 | 41 |

The 206 focused checks overlap the full suites. The four additional cases ran separately with the saved release list, tagged packers, private diagnostic reference and isolated X11 display. All ten states in each language matched the previous captures byte for byte.

For MCP versions `2025-11-25` and `2026-07-28`, the stdio checks covered simulated device operations in the mock build and metadata only in the production build. The production binary refused the mock backend and its offline self-check matched the embedded identities. All 81 packaging checks passed against a fixed copy of the source. Clippy completed with warnings.

### Release producer and configurator

The catalog promotion code from [AK820 beta.6](https://github.com/dvino/ak820/blob/v0.6.0-beta.6/ci/beta41_catalog.py) matched the published source hash. Its five tests passed. A separate device-free test used the same code in a temporary directory. Only the test process changed the expected tag to a synthetic successor. The published tag and files stayed unchanged.

For a new release, the producer can put this field in the release catalog before computing the manifest when the [wired protocol](../KEYBOARD-UPDATE.md#for-release-maintainers) is unchanged.

```json
{"update_policy":{"update_protocol":"ak820-wired-1"}}
```

The declaration covers the update protocol only. It leaves installation approval, settings transfers and physical confirmation independent. It is absent from the published beta.6 catalog. The test supplied it explicitly. The current AK820 release script does not add it automatically.

| Modeled successor | Configurator result |
| --- | --- |
| Direct beta.6 pair, beta.5 explicitly blocked | Kept beta.6 settings. Rejected beta.5. |
| Explicit prohibition on transfers despite the direct pair | Warned of a reset due to missing backward compatibility. |
| No transfer information | Warned of a reset due to unconfirmed compatibility. |
| Blocked beta.6 source | No update from beta.6. |
| Higher minimum app version | Required an app update. |
| Different wired protocol | Required an app update. |

For all six cases the standalone files, catalog inside the archive and manifest digests agreed. The unmodified configurator selection and preparation code ran through an additional temporary test case. For each of the three allowed cases the parent and helper reproduced the expected bytes from the tagged packer. This test covered catalog promotion and consumption. No public successor was built or installed.

The fallback check uses the attested source inventory, compilation settings, tool hashes and objects before optimization. It does not rebuild the program or replay compiler and linker commands. The beta.6 builder derives the memory ranges for the linker and the report from the same arguments. Publisher review and hardware qualification remain separate.

### Desktop packages

All nine jobs in [the six-platform build](https://github.com/dvino/ak-configurator/actions/runs/52115889628) passed for `0.1.0-beta.1.dev.1`. The builds are development artifacts. Windows signatures use the local development certificate. The macOS apps are not notarized.

| Native runners | Checks |
| --- | --- |
| [Linux x86_64](https://github.com/dvino/ak-configurator/actions/runs/52115889628/job/161149479233) and [ARM64](https://github.com/dvino/ak-configurator/actions/runs/52115889628/job/161149479283) | 3,364 passed and 40 skipped on each. Both ran 39 additional MCP tests, both stdio protocol versions, private D-Bus layout fixtures, X11 lighting and synthetic audio checks. |
| [Windows x86_64](https://github.com/dvino/ak-configurator/actions/runs/52115889628/job/161149479214) and [ARM64](https://github.com/dvino/ak-configurator/actions/runs/52115889628/job/161149479263) | 3,092 passed and 28 skipped on each, plus 39 MCP tests and both stdio protocol versions. On x86_64 all six foreground language samples agreed with MCP. ARM64 withheld focus, so the foreground language check is incomplete. |
| [macOS x86_64](https://github.com/dvino/ak-configurator/actions/runs/52115889628/job/161149479234) and [ARM64](https://github.com/dvino/ak-configurator/actions/runs/52115889628/job/161149479212) | Eight selected filesystem, ownership and USB metadata checks on each. Both MCP protocol versions matched English twice. No language switch was verified. |

After the run, all six downloaded artifacts matched the sizes and SHA-256 digests in GitHub Actions. The [package identities](KEYBOARD-UPDATE-BUILDS.json) include the six desktop archives and two Windows installers. The release verifier checked the 34 files against the source commit, including the two Windows signing reports. The artifacts have a limited retention period.

The downloaded Linux x86_64 package also passed a separate offline install, upgrade, self-check and uninstall. User data survived. The same executable passed the X11 window, RGB navigation, settings and tray checks under Xvfb. The local MCP tests verified metadata access, mock backend rejection, and preference persistence across two processes with temporary settings.

## Reproducing the model

Use an isolated Linux environment without host devices or network and a populated Cargo cache. Run the test binary printed by Cargo as `TEST_BINARY`. The three reference roots contain the tagged beta.5, beta.6 and beta.7 keyboard sources, including `tools` and `qmk-8051-ak820/util`. `BETA7_BUILD` contains the exact beta.7 `ajazz_ak820_vial.ihx` and `.map` files. `INDEX` is the recorded public releases response for `per_page=20&page=1`. A later index may select another release. The last check requires a separate private local reference. Keep it outside the repository.

```sh
cargo test --locked --offline --features mcp-mock --no-run
"$TEST_BINARY" --test-threads=1 ak820_update:: app::ak820_install:: ak820_install_executor::
AK820_PUBLIC_RELEASES="$INDEX" "$TEST_BINARY" --ignored --exact \
  ak820_update::discovery_tests::published_release_api_replay_matches_embedded_beta7_and_native_assets
python3 scripts/test_ak820_update_model.py --runner "$TEST_BINARY" \
  --previous "$BETA5_ROOT" --beta6 "$BETA6_ROOT" --current "$BETA7_ROOT" --build "$BETA7_BUILD" \
  --native-reference "$LOCAL_REFERENCE"
```

No live USB connection, unlock, bootloader handoff, write, power interruption, settings retention or keyboard input was tested. The real device and later published releases need separate verification.
