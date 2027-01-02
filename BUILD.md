[Русский](docs/ru/BUILD.md)

# Build AK Configurator

Use the repository root, Rust 1.97.0, Git and an updated Python 3.11 or later with tar extraction filters. Preserve `Cargo.lock`. Give concurrent builds separate `CARGO_TARGET_DIR` values and adjust the example paths accordingly. No physical keyboard is needed.

The approved target for the 0.2.0-beta.1 editor is the exact wired AK820 0.7.0-beta.1 Main image with all 17 modules. The ten beta.5 images, beta.6 Main and 0.6.0 (identical to beta.7 Main) are update sources only; updates from those images to 0.7.0-beta.1 reset settings without transfer. Old projects and backups cannot be imported or migrated. This build produces a desktop application.

## Linux and macOS

Linux needs a C/C++ toolchain, make, pkg-config, udev, GTK 3, D-Bus, XCB render/shape/xfixes, xkbcommon and OpenGL development files. The music helper also needs the PulseAudio client development package. X11 checks use Xvfb, xdotool, XKB utilities and a private D-Bus session. On macOS use native Xcode command line tools and the appropriate Rust target. The build matrix is in `.github/workflows/desktop-dev.yml`.

```sh
cargo +1.97.0 build --locked --release --features mcp
./target/release/ak-configurator --self-check
python3 scripts/test_mcp_production_metadata.py --binary target/release/ak-configurator
```

Build the helper separately. The script verifies the bundled dependency archives, builds FFTW and iniparser, then links the native capture backend. The test feeds generated PCM through a FIFO.

```sh
python3 scripts/build_cava_helper.py --output-dir target/audio-helper
python3 scripts/test_cava_helper.py --binary target/audio-helper/cava
mkdir -p target/release/audio
cp target/audio-helper/cava target/release/audio/cava
```

## Windows

Use native MSVC x86_64 or ARM64, C++ build tools and the Windows SDK. Keep the static CRT flags in `.cargo/config.toml`. Do not override them with environment-specific Rust flags for packaged MSVC builds.

```powershell
cargo +1.97.0 build --locked --release --features mcp
.\target\release\ak-configurator.exe --self-check
python scripts/test_mcp_production_metadata.py --binary .\target\release\ak-configurator.exe
```

For the helper, initialize the pinned vcpkg checkout, set `VCPKG_ROOT` and follow the [audio build instructions](docs/THIRD-PARTY-AUDIO.md). Place `cava.exe` in `target\release\audio` or pass the original helper directory's executable to the packager. Keep its dependency source archive alongside it.

## Interface icons

The repository includes the icon atlas and its index. Building the app requires no Node.js installation. Reference new icons by name, for example `Icon::Pipette`. The generator scans Rust files in `src` and creates 16 and 32 pixel variants. See `assets/LUCIDE-LICENSE.txt` for notices. The display pictogram library is separate.

The atlas was generated with Node.js 24.22.2, `lucide@1.8.0` and `sharp@0.35.5` with libvips 8.18.7. Point `NODE_PATH` at the `node_modules` directory containing those packages. The first command updates the files. The second checks them without writing.

```sh
node tools/generate_ui_icons.cjs
node tools/generate_ui_icons.cjs --check
```

## Check the 0.7.0-beta.1 contract

Run `python3 -B scripts/test_ak820_next_contract.py --candidate MAIN_JSON --linked-build BUILD` with the derived definition and qualified public CI build profile. Both arguments are required for linked C52 predicate checks; `--output domains.json` also records domain counts and digests. The public IHX SHA-256 is `812c84353b2756f1739bf905368555fb204f5fa1821d396c11d1138e93cef82b`; packed CODE SHA-256 is `653a3e11c7df702fe675c20e0b6f3240b8e215ceb5851f3fd543b6d719164f26`. Firmware source commit `167a845a36d6c03f8dfd7f439cc2be2d829335a9` and [CI run 53177305034](https://github.com/dvino/ak820/actions/runs/53177305034) identify the release evidence. Model checks do not prove device behavior.

## Reproduce the C52 checks

Run `python3 .github/scripts/test_beta7_contract.py` to check the editor against the published assets offline. The Rust suite reads four 0.7.0-beta.1 fixtures. The commands below regenerate them without a keyboard. These checks cover source and modeled behavior. USB timing, persistence, installation and physical input require a keyboard.

Use the [firmware checkout](https://github.com/dvino/ak820/tree/v0.7.0-beta.1) in the adjacent `../ak820` directory. Extract `profile-main.tar.gz` from the `ak820-qualified-profile-main` artifact of the CI run above. Use its `qmk-8051-ak820/.build/ci-profiles/main` directory. The firmware update archive omits the relocated `.rst` listings.

The `stage_ak820_cpu_profile.py` command creates a separate `PROFILE` directory inside `OUT` and prints its path. It copies the local IHX, MAP, MEM and `dce` listings and adds the published `build-report.json` from the verified 0.7.0-beta.1 bundle in this repository. The local build stays intact. The digests of the three linked files, the published report and all 81 listings must match. Stop and check the source and build environment on any discrepancy.

The first three checks verify inputs before and after each simulation. The fourth compares keycodes with the firmware sources and two linked functions running on the C52 model.

| Variable | Required input |
| --- | --- |
| `SOURCE` | Trusted checkout of the exact published 0.7.0-beta.1 source, including the keyboard project's test helpers. |
| `LOCAL_BUILD` | Local `main` build directory with IHX, MAP, MEM and every relocated `.rst` listing under `dce`. |
| `S51` | Path to the uCsim `s51` executable. |
| `CANDIDATE` | Checked `assets/ak820/beta0701-main.json` derived from the exact published and locally built inputs. |
| `OUT` | New temporary output directory for regenerated fixtures. |

The simulator needs addresses of static variables omitted from the MAP. The settings capture runs three synthetic settings records (default, minimum and maximum) through the linked Raw HID handler. It checks the classic Vial settings IDs separately from the four AK820-specific IDs, including unsupported prefixes and header fields. The supported settings total 30: 26 classic Vial settings and four AK820 settings. The command writes a new file and refuses to overwrite an existing one.

```sh
set -eu
mkdir -p "$OUT"
PROFILE="$(python3 -B scripts/stage_ak820_cpu_profile.py --local-build "$LOCAL_BUILD" --output-root "$OUT")"
python3 -B scripts/capture_ak820_settings.py --source "$SOURCE" --build "$PROFILE" --s51 "$S51" --output "$OUT/ak820-beta0701-vial-settings.json"
cmp "$OUT/ak820-beta0701-vial-settings.json" tests/fixtures/ak820-beta0701-vial-settings.json
python3 -B scripts/check_ak820_session.py --source "$SOURCE" --build "$PROFILE" --s51 "$S51" --output "$OUT/ak820-beta0701-session.json"
cmp "$OUT/ak820-beta0701-session.json" tests/fixtures/ak820-beta0701-session.json
python3 -B scripts/check_ak820_maintenance.py --source "$SOURCE" --build "$PROFILE" --s51 "$S51" --output "$OUT/ak820-beta0701-maintenance.json"
cmp "$OUT/ak820-beta0701-maintenance.json" tests/fixtures/ak820-beta0701-maintenance.json
python3 -B scripts/test_ak820_next_contract.py --linked-build "$LOCAL_BUILD" --candidate "$CANDIDATE" --output "$OUT/ak820-beta0701-keycodes.json"
cmp "$OUT/ak820-beta0701-keycodes.json" tests/fixtures/ak820-beta0701-keycodes.json
```

The session check compares full 32-byte replies against the recorded requests. It covers the 692-packet connection sequence, 127 built-in-lighting exchanges, 124 Direct-lighting exchanges and lock-confirmation sequence. The Direct case starts with 82 distinct synthetic LED colors and checks restoration. The maintenance check exercises reset, restore, interrupted macro handling, storage health, all 6,144 NVM bytes and return to a locked state. The keycode oracle hashes acceptance over all 65,536 values for each supported context. All four commands use the linked CPU model or public metadata and synthetic state; none opens USB or uses a personal backup.

## Verification and packages

- `--self-check` verifies the compiled editor metadata, the embedded update inputs and their linked defaults without starting the GUI, accessing the network or opening USB. `--demo-ak820` opens an isolated example. `--runtime-smoke` runs a separate window lifecycle check and needs a graphical desktop.
- `mcp` includes the optional [stdio server](docs/MCP.md). A plain Cargo build omits it. Use `mcp-mock` only for isolated tests. Never ship this test build.
- In an isolated test account without devices, build the test runner with `cargo +1.97.0 test --locked --features mcp-mock --bin ak-configurator --no-run`. The private PulseAudio test takes `python3 scripts/test_ak820_lighting_pulse.py --runner PATH_TO_RUNNER --binary target/audio-helper/cava` on Linux. It requires `pulseaudio`, `pactl` and `pacat`. The desktop workflow also runs the MCP checks.
- On Linux, run `bash scripts/test_ak820_lighting_x11.sh PATH_TO_RUNNER target/release/ak-configurator` in the same isolated account. Xvfb has 30 seconds to report a display. The test allows 20 seconds for each `xmessage` window. It checks the scene after focus changes and reads the active XKB layout through MCP. It also checks that Caps Word language sync is off by default. When the firmware supports it, the test enables sync with the indicator off and samples Russian and an unsupported layout without opening a keyboard session. On failure it prints the stage and the last lines of the fixture logs.
- With `python3-gi` and `dbus-run-session` installed on Linux, run `/usr/bin/python3 -B scripts/test_ak820_preferences_portal.py --binary target/release/ak-configurator`. It uses the production MCP build with a simulated file chooser on a private D-Bus session and temporary preferences.
- On Linux with Weston installed, run `python3 scripts/test_ak820_wayland.py --binary target/release/ak-configurator`. The test starts Weston in headless mode with `kiosk-shell.so` and software rendering and checks that the demo and both languages of the key tester each submit three frames over Wayland without X11. The same command checks MCP layout queries against private Sway and Hyprland socket fixtures. Neither compositor needs to be installed.
- On Linux, `python3 scripts/test_ak820_layout_dbus.py --runner "$runner"` checks synthetic KDE and GNOME/IBus layouts and the unavailable case on private D-Bus sessions. The GNOME fixture also exercises focus changes, extension removal and activation by a new process. The runner is the test executable from the preceding build. No desktop service or keyboard is required.
- On macOS, `python3 scripts/test_ak820_layout_macos.py --binary target/release/ak-configurator` compares read-only MCP with the system input source without changing it. Both protocol versions must answer twice, serve another request and exit after EOF. The test reports each request duration. A one-off stdio query waits up to four seconds for a fresh sample on the main thread. Live indicator sampling keeps its 500 ms limit. A source outside English or Russian can only check the unavailable case.
- Only on disposable GitHub-hosted Windows workers, `python scripts/test_ak820_layout_windows.py --binary target/release/ak-configurator.exe` checks the initial foreground state where available, then compares six language selections in two test windows with read-only MCP. The initial result is separate from the switching test. Windows may change the system input language. Missing layouts or unavailable foreground focus produce an incomplete-check notice. A mismatch with stable focus fails the build.
- Before building each Windows installer, CI runs `python scripts/test_windows_installer.py PATH_TO_ZIP`. The test verifies the original archive and its `.sha256` file before checking rejection of modified copies on both architectures.
- On disposable GitHub-hosted Windows runners, the upgrade test checks the sizes and SHA256 hashes of the published 0.1.0 and 0.2.0-beta.1 installers and ZIPs before use. It tests a registered upgrade, a portable update and installation over an extracted ZIP. It creates a synthetic `app_settings.json` only if that file is absent in the app’s RoamingAppData directory and checks that its bytes stay unchanged. Both source versions must pass on each architecture.
- `scripts/package_ak820_candidate.py` bundles the application, helper, licenses, public metadata, guides and checksums. Links between guides work offline after installation. Tests compare all 20 documents, the audio rebuild guide and the license notices against the package’s `SHA256SUMS` after installation and upgrade. Links to other source files open the exact build revision on GitHub. The version and platform must match the runtime check. The app includes public [keyboard update inputs](docs/KEYBOARD-UPDATE.md). It prepares the final bytes locally using the verified device. The [offline model](docs/session-evidence/KEYBOARD-UPDATE.md) checks those bytes. See [installation](docs/INSTALL.md) and [current verification](docs/STATUS.md).

Inherited Entropy packaging commands still refer to the upstream executable. Use the AK Configurator scripts for this branch.

## Comparing startup time

Use two trusted builds with `--runtime-smoke` and startup phase reporting on the same graphical desktop. On Windows, run this command from the project root.

```powershell
python scripts/benchmark_ak820_startup.py --baseline before/ak-configurator.exe --candidate after/ak-configurator.exe --pairs 20 --output startup.json
```

On pushes to `desktop-dev`, Windows CI compares each native architecture with the SHA-256-pinned 0.1.0 release. The `startup-windows-*` artifacts contain the first pair and 20 measured pairs. Both executables run beside the same Mesa software OpenGL DLL. The runner does not independently confirm driver selection. These measurements do not establish cold startup time on a hardware GPU.

On Linux use a private D-Bus session and Xvfb with `AK820_RUNTIME_SMOKE_TRAY_FIXTURE=1`. Every launch uses temporary preferences. The first pair is recorded separately. Subsequent pairs alternate launch order. The report includes SHA-256 digests, phase durations in milliseconds, the median paired difference and its 95% bootstrap interval. Negative differences indicate faster startup. Supply the same executable twice to estimate noise. Use a new report file for each run.

Timing ends at editor frame submission. It excludes screen presentation, loader time before process entry and real keyboard connection. The script leaves system and shader caches intact.
