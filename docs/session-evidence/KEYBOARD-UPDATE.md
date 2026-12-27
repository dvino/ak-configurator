[Русский](../ru/session-evidence/KEYBOARD-UPDATE.md)

# Keyboard update checks · 27 December 2026

Development source `0.1.0-beta.1.dev.1` on Linux x86_64 with Rust 1.97.0 and Python 3.13.5. The [published desktop beta.1](BETA1-PUBLICATION.md) predates the [keyboard update flow](../KEYBOARD-UPDATE.md). No new release or device operation is recorded here.

## Published inputs

The GitHub list for [dvino/ak820](https://github.com/dvino/ak820/releases) contained ten published releases. An offline replay selected [beta.6](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.6) from [beta.5](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.5). The four files embedded under `assets/ak820/beta6-*` matched the downloaded bytes, GitHub sizes and digests and the [public record](BETA1-KEYBOARD.json).

| Filename in beta.6 | Bytes | SHA-256 |
| --- | ---: | --- |
| `release-catalog.json` | 9,511 | `0e37842b92d6b09868824395505d824d652899e622e0acda6d604ae2477e9eef` |
| `capability-catalog.json` | 8,363 | `4e57c1b1b8ab7d305f1466fe8766903b6489e8cec029164d3d9b633a8b661e0e` |
| `firmware-matrix.json` | 107,424 | `e345072be66a7e2a976132540e67522f97ee0fced1071197cefbc4686fd7ccf1` |
| `firmware-bundle.zip` | 310,654 | `8b5dac4fca3b94c680a011cc39ce51f112f2a124290c190323df114dd9888193` |

## Results and limits

- All ten published beta.5 CODE and IHX pairs were recognized for updates only. Both releases use schema `0x082003`. Beta.6 limits migration to its own image. The app warned of a reset and the 51,136 prepared bytes matched the tagged reference packer for every source.
- A simulated successor changed unused program padding and used a modified key assignment in the source. Independent packing reproduced both outcomes for the 10,240 bytes of settings. A direct, supported transfer kept them. A release that disallowed transfer replaced them with the new defaults. The simulation was created in memory and has no release or hardware approval.
- The model exercised the parent and helper command sequence, including the backup boundary, a fresh confirmation, one erase, 799 data blocks, checksum, restart and comparison of all 65,536 bytes. Fourteen fault cases covered address, source, storage, lock, timing, ordering, data blocks, checksum and readback. The model substitutes the USB endpoints and clock. The protocol checks cannot establish electrical behavior or the physical hold.
- Independent source review found missed prereleases, ambiguous release identity when CODE was reused, and insufficient evidence for the update protocol on future devices. Regression checks cover numeric prerelease order through stable, rejection of duplicate program identities and a supported protocol declaration or matching public program policy. The desktop and MCP share the offer, settings decision and installation checks.

## Additional checks

- A separate Linux build called the native HTTPS client through a temporary entry point with no HID access or user files. It read ten public releases, verified the four beta.6 files and parsed the package. Discovery and preflight agreed on a reset for beta.5. Beta.6 returned no update. This was a live public network check with known source identities, separate from the offline replay.
- The desktop and MCP connection paths read the manifest and all CODE bytes for ten beta.5 sources and the single beta.6 on the model. Recognizing beta.5 did not enable the editor, ordinary unlock or the language indicator.
- An unchanged promotion from rc to stable skipped the rewrite and allowed the next update. An explicit conflict with a known earlier label survived renaming and removal of that tag. A later publication using the same CODE with different rules conflicted with the recorded identity.
- Tests covered an incomplete intermediate release, a changed target file, lost network access and a corrupted cache. Modified, truncated and colliding cache entries still require the current size and SHA-256.
- Native screens were inspected in Russian and English at 800 × 500 using isolated X11. Connection, hold and result states used a model. System notifications were left disabled.
- Further review found that unchanged computer utilities could mask changes on the keyboard. Checking seven direct source files also missed dependencies such as the matrix and timer. The revised check covers the attested build report, configuration, 518 input paths and 81 compiled object paths of beta.6. A change to the matrix, timer, debounce, board controls, USB, key configuration or compiler flags prevented automatic recognition of the old protocol. Review also identified persistent settings writes in the board renderer. Changed source or object hashes for this renderer now require a protocol declaration. Only isolated color conversion and brightness table changes still matched. These tests changed public metadata in memory. They cannot verify a publisher’s claims about the source or physical behavior.

## Reproducing the model

Use an isolated Linux environment without host devices or network and a populated Cargo cache. Run the test binary printed by Cargo as `TEST_BINARY`. The two reference roots contain the tagged keyboard sources, including `tools` and `qmk-8051-ak820/util`. `BETA6_BUILD` contains the exact beta.6 `ajazz_ak820_vial.ihx` and `.map` files. `INDEX` is the recorded public releases response for `per_page=20&page=1`. A later index may select another release. The last check requires a separate private local reference. Keep it outside the repository.

```sh
cargo test --locked --offline --features mcp-mock --no-run
"$TEST_BINARY" --test-threads=1 ak820_update:: app::ak820_install:: ak820_install_executor::
AK820_PUBLIC_RELEASES="$INDEX" "$TEST_BINARY" --ignored --exact \
  ak820_update::discovery_tests::published_release_api_replay_matches_embedded_beta6_and_native_assets
python3 scripts/test_ak820_update_model.py --runner "$TEST_BINARY" \
  --previous "$BETA5_ROOT" --current "$BETA6_ROOT" --build "$BETA6_BUILD" \
  --native-reference "$LOCAL_REFERENCE"
```

No live USB connection, unlock, bootloader handoff, write, power interruption, settings retention or keyboard input was tested. The real device and later published releases need separate verification.
