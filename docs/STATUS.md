[Русский](ru/STATUS.md)

# Supported hardware and compatibility

## Previously published 0.1.0

AK Configurator 0.1.0 supports the **wired AJAZZ AK820** with the Main image of [AK820 firmware 0.6.0](https://github.com/dvino/ak820/releases/tag/v0.6.0), which is identical to beta.7. The project owner has tested the firmware and application together on a physical keyboard.

- Six layers, 83 keys including the knob press, two knob directions per layer.
- 82 LEDs, 16 macro slots sharing 4096 bytes, eight slots each for Combo, Tap Dance, Key Overrides and Alternate Repeat.
- 30 key behavior settings, saved and temporary RGB modes, local scenes, input language indication, backup, restore and reset.
- Windows, Linux and macOS packages for x86_64 and ARM64. See [installation](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/INSTALL.md) for certificate and platform requirements.

The editor verifies the exact program image and settings format before enabling writes. Projects use format 4 and storage schema `0x082004`. Existing compatible beta.7 projects and backups still work; changing the firmware release label does not change the stored settings. [Firmware identity and checksums](session-evidence/BETA2-KEYBOARD.json) record the exact beta.7 image.

The ten beta.5 images and single beta.6 image are recognized for firmware updates only. Their settings cannot be transferred to 0.6.0. See [keyboard updates](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/KEYBOARD-UPDATE.md).

Check the [desktop guide](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/DESKTOP.md), [lighting guide](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/RGB-PLAN.md), and [MCP guide](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/MCP.md) for details. Build and automated verification instructions are in [BUILD.md](../BUILD.md).

[Historical beta release reports](https://github.com/dvino/ak-configurator/blob/v0.1.0-beta.3/docs/STATUS.md) are retained for developers.

## Desktop beta 0.2.0-beta.1

The 0.2.0-beta.1 editor and MCP accept only the exact Main build of [firmware 0.7.0-beta.1](https://github.com/dvino/ak820/releases/tag/v0.7.0-beta.1). The ten beta.5 builds, one beta.6 and 0.6.0 (beta.7 Main) are update sources only. **Upgrading resets keyboard settings.** The schema remains `0x082004`, but the accepted actions have changed. Old projects and backups cannot be transferred.

The candidate model was checked separately from the editor. Run `python3 -B scripts/test_ak820_next_contract.py` from the repository root with the firmware sources and build audit in the adjacent `../ak820` checkout. To check a specific build, add `--candidate main.json --linked-build BUILD` with its derived definition and the corresponding build directory. Add `--output domains.json` to save counts and SHA-256 digests for every set. Each of 13 checks covered 65,536 codes for the 17-module candidate. Combo and Tap Dance outputs accept 7,255 values, each Alt Repeat field accepts 14,400 and Key Override replacements accept 5,431. Each of the four Combo inputs accepts 211 values. New inputs include unmodified system, media and mouse keys. Knob turns cannot trigger a Combo. Counts include empty values. For the candidate with IHX SHA-256 `812c84353b2756f1739bf905368555fb204f5fa1821d396c11d1138e93cef82b`, the C52 simulator checked all 65,536 values against each of the two linked functions for generated actions and Key Override replacements. The encoder accepts 15,772 values. Run `python3 -B scripts/test_prepare_ak820_beta0701.py` to check the importer with test data. Import requires both an explicit false settings compatibility flag and a migration policy restricted to the same image. The importer repacks the bundled IHX and map in memory with the trusted local packer and a private reference. An offline test reproduced the beta.7 CODE digest and rejected a different digest even when all supplied pins agreed on it.

The public files matched the [qualified build](https://github.com/dvino/ak820/actions/runs/53177305034). Repacking produced CODE SHA-256 `653a3e11c7df702fe675c20e0b6f3240b8e215ceb5851f3fd543b6d719164f26`. The [image receipt](session-evidence/BETA0701-KEYBOARD.json) records offline checks. Physical keyboard behavior remains unverified.

## Editor and MCP on desktop-dev

On 1 January 2027, an isolated Linux x86_64 session under Xvfb ran the editor and a separate MCP process together with protocols 2025-11-25 and 2026-07-28. While the editor held its lock, the server read preferences, searched keycodes and returned saved annotations only with `--mcp-expose-bindings`. Annotation writes were blocked. Search results matched the previous implementation in 572 cases.

On Linux x86_64, two processes exchanged MCP requests over a local socket. With the beta.7 model, read-only access rejected a write. After a desktop edit the server rejected a stale write, read the new binding and saved the next edit. The editor received the verified result. Physical hardware, Windows and macOS remain untested in this scenario. See the [MCP guide](MCP.md).

With desktop playback active in the model, MCP changed a key binding. A frame from a stale draft returned `INVALID_LIGHTING` and a frame from the current revision returned `DEVICE_BUSY`. A separate test checked that revalidating settings between frames preserved Direct ownership. After reconnecting, MCP played the retained draft. Between frames the editor regained the keyboard and displayed Direct mode. After a settings read, MCP restored the original effect and the editor displayed it.

A separate run started the built `--mcp-stdio` executable before the model editor. After a local connection drop, a fresh session preserved the project draft. The old ID was rejected and no write was replayed. The transport module alone passed cross-target compilation checks for Windows x86_64 and ARM64 and macOS x86_64 and ARM64. Those checks did not build or run the full app on those platforms.

The idle standalone session yielded to the editor in a model. A busy session and a mismatched keyboard rejected the request. A separate child process test verified that handoff waits for helper exit. Xvfb rendered the English and Russian About keyboard pages. These checks do not establish physical USB handoff.

## Editor startup on desktop-dev

On Linux x86_64 with Xvfb and software rendering, 20 paired starts per shader cache condition measured the time until a sampled line of the editor display stabilized. The median fell from 265 to 254 ms with an empty cache and from 166 to 155 ms with a warm cache. Peak resident memory rose by about 0.6%. Measurements preceded integration with version 0.1.0. This Linux measurement does not cover Windows or macOS.

In two later Linux runs of 20 pairs per cache condition, loading settings while drawing the splash reduced the median interval between the first and last changes to the sampled line by 2.5–3.0 ms. Peak resident memory rose by about 1.1%. With an empty shader cache, the 95th percentile for the full startup increased in both runs. The stabilized editor matched pixel for pixel at 100%, 125% and 150% scaling.

[Windows CI](https://github.com/dvino/ak-configurator/actions/runs/53165990263) compared 0.1.0 with `ce84ea84` before background settings loading. Each architecture ran 20 alternating pairs in isolated demo mode with fresh settings. The first pair was recorded separately. Median time from process entry to submission of the first editor frame fell from 302 to 274 ms on x86_64 and from 371 to 341 ms on ARM64. The interval between splash and editor submissions fell from 131 to 123 ms and from 181 to 170 ms respectively. CI provided Mesa alongside the executable. The active driver, cold OS caches, physical GPU and actual screen presentation were not verified.

A [later Windows x86_64 run](https://github.com/dvino/ak-configurator/actions/runs/53173082482) compared 0.1.0 with `b7ad1136` including background preference loading. Across 20 pairs, the median time to submit the editor frame fell from 246 to 209 ms and the splash interval from 105 to 86 ms. The paired median difference for the splash interval was −19 ms (95% interval −21 to −17 ms). These timings cover the two builds on that runner. They do not isolate the effect of loading preferences or measure screen presentation.

## Key labels on desktop-dev

In a Linux x86_64 egui 0.37 test with 82 labels, median time for the UI pass fell from 48.84 to 31.08 µs. The paired median reduction was 36% (95% bootstrap interval 34.47–38.72%, 30 pairs). The renderer reuses the measured text layout when it fits and borrows label segments. Shapes matched in 36 combinations of size, scale, rotation and theme. The measurement excludes tessellation, display and keyboard communication.

In the isolated Linux demo, sharing a clip rectangle across each row reduced main thread CPU time by a paired median of 6.3% during pointer movement (12 pairs, 95% bootstrap interval 1.8–9.3%). Long or rotated labels retain their own clipping. Six Xvfb screenshots matched at 100%, 125% and 150% in English and Russian. These software-rendered measurements do not establish an improvement on Windows.

For an 82-key layout with eight active Combos, the editor resolves each key once when calculating marker colors. In a Linux x86_64 release-mode benchmark with 30 pairs of 250 iterations, median calculation time fell from 19.1 to 13.5 µs on the base layer and from 21.2 to 13.6 µs on a transparent layer. The benchmark excludes drawing.

## Help search

The editor and MCP share search over the same help topics. An empty query returns all topics without processing their text. The first nonempty query prepares lowercase text for the selected language. In a Linux x86_64 test with 38 topics and 30 pairs, median time for a repeated two-word search fell from 398 to 3.3 µs in Russian and from 73 to 1.6 µs in English. These timings exclude display and MCP message processing.

## Local pictogram library

On first launch the app writes compact JSON for the local library. User exports keep their indentation. Both forms use the same schema and preserve pixel data and origin. With 189 stock icons the file shrank from 367,882 to 90,217 bytes. In 30 alternating pairs on Linux x86_64, median serialization time fell from 1.21 to 0.67 ms and parsing from 0.94 to 0.68 ms. These measurements exclude disk access and window startup.

## Lighting on desktop-dev

The 1–2 January 2027 comparison used the 0.2.0-beta.1 source at `19e27c61` and the first lighting changes on `desktop-dev`. Both Linux x86_64 demo builds used Rust 1.97.0, optimization level 2, 16 codegen units, no LTO and software rendering on a private Xvfb display. Eight paired runs alternated the launch order. Large updates count XDamage rectangles of at least 1000×600 pixels separated by more than 3 ms in a 1200×700 window.

The static Game · WASD scene produced 52–53 large updates in four seconds before the change and none after it. The median process CPU load during that interval went from 48.9% of one logical CPU to below the 10 ms counter resolution. Both versions recorded 26 large updates in two seconds of animation and none in two seconds on pause. Animation CPU medians were 49.5% and 50.25%. These measurements do not show a reduction in the overall cost of rendering moving scenes.

In a separate CPU benchmark, all 82 colors matched for each of 40,960 frames across ten workloads, including quiet hours. After warmup, 22 alternating pairs of 3,000 frames per workload measured composition with validation and brightness. The paired median time fell by 28.5% for Polar Night, 42.3% for Reading Room and 22.9% for eight overlapping waves at opacity 127. The largest absolute median change when comparing the baseline with itself was 0.41%. The benchmark excludes window rendering and USB.

The offline test binary passed 3,598 tests and skipped 49. Separate fixtures checked focus changes and desktop-scene recovery on X11, language and focus on private D-Bus sessions, and a synthetic audio source. The production self-check and MCP metadata check passed. The English and Russian demo showed the editor in both themes at 800×500 and 1200×700. Pixel samples checked the WASD color, pinning W and E, undo and redo. After typing `esc` in the action picker, choosing Esc and undoing the assignment restored the original screenshot.

The [firmware experiment](PLAN.md#firmware-decision) used a separate simulator and a test-only request adapter. A clean rebuild reproduced all eleven linked variants, including the control. The model checked all 64 layer masks, the previous status request and unlock rejection. Eight Direct exchanges per reporting variant reproduced the committed HSV bytes on readback. The editor still targets the exact 0.7.0-beta.1 Main image at this checkpoint. The tests do not establish device latency, physical input or retention. These lighting measurements cover Linux only.

## Editor and Direct before beta.2 firmware qualification

On 2 January 2027 the next desktop checkpoint still used the exact 0.7.0-beta.1 Main image. The offline suite passed 3,652 tests with 49 skipped. The production self-check, MCP metadata, X11, private D-Bus and synthetic audio checks passed separately. The application also compiled without MCP. These Linux checks used an isolated environment with no physical keyboard access.

The native demo ran in English and Russian at 800×500 and 1200×700. Sampling Shift changed the four WASD keys and left E unchanged. Undo restored the previous colors. In the English dark theme, redo reproduced the sampled screenshot exactly. One brush stroke from Tab through Y added six keys and left U untouched. One undo restored all eight sampled positions. The 88 interface icons use a 32,111-byte atlas. The text and symbols on selected action-picker buttons met a 4.5:1 contrast threshold for 5,832 tested accent colors.

With the modeled keyboard already displaying a verified frame, the next identical playback frame required five reads. Changing one LED required 35 requests including readback. An explicit one-frame command still performed all 35 requests. Tests for key and knob edits rejected stale data, echoed requests and failed verification. The live layer mask was disabled at this checkpoint.

Both CPU benchmarks used the same compiler and optimization settings as the first comparison. For format 2, all 40,960 frames matched the beta.1 renderer. The paired median time fell by 32.3% for Polar Night, 44.7% for Reading Room and 24.9% for eight overlapping waves. For format 3, 46,620 frames matched the initial implementation of the new effects. Across five effects with eight layers, the median reduction ranged from 11.0% to 52.3%. Each workload used 22 measured pairs after warmup, with 3,000 frames per run for format 2 and 1,000 for format 3. The largest absolute paired median differences in the controls were 0.29% and 1.22%, respectively. Neither benchmark included USB or window rendering.

A second eight-pair window comparison used the same beta.1 baseline and settings. In the static game scene, 52–53 large updates in four seconds fell to zero. The median process load fell from 48.9% of one logical CPU to below the 10 ms counter resolution. Both versions recorded 26 large updates in two seconds of animation and none while paused. During animation, median load rose from 49.5% to 52.25% on this software renderer. Faster color calculation did not translate into a faster animated window.

## RGB key outlines

The 2 January checkpoint above included a shadow under each RGB key. In a separate diagnostic build, grouping icons reduced the number of drawing commands but did not reduce total CPU time. Removing the extra shadow under each key reduced median CPU time per large update by 25.3% over six paired runs. The normal build keeps the icon order and draws a single outline with each key.

Another eight alternating pairs compared the normal development build with 0.2.0-beta.1 on the same Linux software display. Median process load during animation fell from 49.25% to 40.75% of one logical CPU. Both builds recorded a median of 26 large updates in two seconds. In the static game scene, 52–53 large updates in four seconds fell to zero. Median load fell from 48.375% to below the 10 ms counter resolution. Neither build registered a tick while paused. These measurements do not establish GPU performance or USB latency.

The offline suite passed 3,654 tests and skipped 50. X11, D-Bus, synthetic audio, MCP metadata, the build without MCP and the production self-check passed separately. The demo checks covered both languages, both themes, the eyedropper, brush, undo and redo. All twelve older update sources passed the reset model for the exact 0.7.0-beta.1 target. A separate repack confirmed the identity of beta.1 as a future source. An isolated model checked the extended layer reply and rejected invalid replies without an extra USB request. No new firmware image was authorized by these checks.

## AK820 action search

On 2 January 2027, checks covered editor and MCP labels, hexadecimal search and the right-hand choice on paired keys. The control build already had the corrected labels. The next build cached rows and search text and skipped painting fully covered background items. Results stayed visible after resizing to 800 × 500. After returning to 1200 × 700, the screenshot matched the original.

Eight paired demo runs on Linux x86_64 with software rendering under Xvfb alternated the order of the builds. Each build switched between `0xB` and `0xBF` 256 times. From sending the X11 event to matching the expected result pixels, the median fell from 37.2 to 20.2 ms and the 95th percentile from 48.7 to 28.8 ms. This includes reading the pixels. Physical keyboard and display latency were not measured.

Over six seconds of typing ten queries, median main thread CPU time fell from 1,080 to 495 ms and process CPU time from 5,645 to 5,580 ms. During six seconds of pointer movement, the main thread used 1,510 and 1,065 ms and the process used 7,860 and 8,000 ms. The median number of large window updates during movement rose from 105.5 to 155. CPU time across threads can exceed elapsed time.

A separate run passed 114 focused tests. The full offline suite passed 3,662 tests and skipped 50. Separate checks covered X11, D-Bus, synthetic audio and both MCP protocols. At this checkpoint the editor still accepted only the exact 0.7.0-beta.1 image.

## Preparing Windows upgrade tests

On 2 January 2027, sizes and SHA256 hashes for eight Windows packages from 0.1.0 and 0.2.0-beta.1 were checked against public release metadata. For 0.2.0-beta.1 both installers and all 48 listed files in each ZIP were also verified. Setup now recognizes the digest of each internal checksum list on the matching architecture.

On Linux, 19 offline checks of the Windows scripts passed. Six checks require Windows, including PowerShell and signing tests. No installers ran at this checkpoint. The CI upgrade trials check that a synthetic settings file survives in the disposable account’s profile. Reading those settings in the new app is a separate check.

## Macro checks before the firmware change

The AK820 picker accepted Mission Control and Launchpad, but the generic Vial decoder left their short commands unrecognized. Both MCP protocols also accepted a local project that displayed A and stored B. After the fix, the editor, local project and MCP share one encoder. The checks covered tap, press and release for every allowed keycode, all 256 short operands per operation, the 4096-byte limit, undo and redo. Both protocols rejected the inconsistent project and reserved keycodes `0xFF01` and `0xFF52` without changing the open project.

The Linux x86_64 package of 0.2.0-beta.1 saved synthetic desktop settings. The development build read the scene, app rule, music settings and language indicator in a separate process. The demo and the English and Russian key tester each submitted three buffers to a private Wayland compositor. The file chooser used a test portal. These tests did not open a keyboard, migrate a keyboard project or exercise Windows or macOS.

A paste of 65025 ms used to put a zero byte at the end of the delay. The device would read it as the end of the slot. The English and Russian editor tests now check that 65024 ms survives and a larger value leaves the previous step intact. At this checkpoint, the Linux x86_64 test build with `mcp-mock` passed 3671 tests and skipped 50. The separate build without MCP passed 3571 tests and skipped 41. Both still used the beta.1 image policy.

The allocation comparison used two debug builds with the shared encoder, before and after removing extra copies from the editor. Each of six synthetic cases ran in an egui window of 1100 × 900 with 16 Vial slots. After eight warm-up frames, the counter recorded 32 frames per case. With 1360 tap steps and the clipboard ready to paste, the UI thread requested a median of 375175 bytes per frame before the change and 275485 after it. With 4080 text bytes and the same check, the figures were 93248 and 72374. Shape counts, text and bounds matched. A second run in reverse order gave identical measurements. The counter includes reallocation requests. The comparison does not measure resident memory, pixel equality or elapsed time.

## Adaptive editor checks before the firmware change

The 2 January 2027 comparison build for Linux x86_64 still used the 0.7.0-beta.1 Main identity. The X11 demo ran in English and Russian, including 800 × 500 at 100–200% zoom. It exercised the layer stack, lighting breadcrumbs, Auto Shift example, appearance, action picker and project navigation. In a separate run the app showed the import report and accepted Escape at 200%. Closing a changed demo opened the save prompt. The previous demo had exited without a prompt.

The production binary passed the offline self-check, CLI checks, MCP metadata and rejection of the mock backend. Six valid and six invalid console requests exited without writing preference files. The demo and key tester ran under headless Weston. The settings file chooser used a private test portal. A 0.2.0-beta.1 process saved app preferences and the development build reopened them. This checks app preferences only.

Changes based on [Entropy](https://github.com/ergohaven/entropy/compare/48c109128f7111664247f1164543fd379718fee3...ecfde4f253a59bfa9c8ff9c48c9c6eb18f6b08b2) and its proposals cover [scan messages](https://github.com/ergohaven/entropy/pull/319), [incompatible assignments](https://github.com/ergohaven/entropy/pull/320), [icon sizes](https://github.com/ergohaven/entropy/pull/312) and [indicator activity](https://github.com/ergohaven/entropy/issues/318). Replacing a device without changing the count still updates the complete inventory. A matrix worker test dispatched 256 tasks on the same thread. These tests do not measure macOS CPU use or long-term Windows memory use.

A separate dispatch benchmark alternated one thread per frame and one worker per playback over eight pairs of 256 frames per method. All 4,096 replies matched the 82 input colors. The median of run medians fell from 61.578 to 25.296 µs. The median of per-run 95th percentiles fell from 88.799 to 33.506 µs. This measures queueing and an in-memory echo on Linux, excluding the compositor, USB and display latency. The previous dispatch model follows commit `658f4d01`. No physical input, device update or firmware retention was tested.

## Installation checks before the firmware change

The 2 January 2027 rehearsal used the published 0.7.0-beta.1 target. The upstream packer and the desktop packer produced identical first-install payloads for a local reference with factory profile 0 or 1. The reference stayed in anonymous memory during the comparison. The same test checked the 12 approved earlier images against the tagged reset package. This result applies to that target only.

The synthetic transport sent the same 799 blocks with or without a saved original. Verification covered all 65,536 bytes including the complete marker page. Unexpected or duplicate bootloader collections, a changed source, malformed replies, disconnection, cancellation and readback mismatches were tested separately. The app does not infer a right to restore the original firmware from a port or name.

The Linux x86_64 suite with the MCP mock passed 3,796 tests and skipped 50. The default build passed 3,689 tests and skipped 41. The stdio checks covered MCP 2025-11-25 and 2026-07-28. After the recovery link was corrected, 212 targeted tests passed and six were skipped. These included offline recovery instructions and links to the correct guide in both languages. The production binary passed its offline self-check and MCP metadata checks. Test windows at 800 × 500 used English and Russian, a simulated device and a separate approval prompt. No device writes, reboots or physical keyboard checks took place.

Review found different historical settings limits, derived defaults missing for older records, duplicate Combo inputs, uncertain action validity, unsupported destination paths and incomplete checks of bootloader collections. The fixes add source-specific bounds and defaults, mark unverified records, explain file locations and check the whole loader inventory. Independent source review after these changes found no outstanding issues in those paths. See [installation and recovery](KEYBOARD-UPDATE.md) for user choices and limits.
