[Русский](docs/ru/BUILD.md)

# Build AK Configurator

Use the repository root, Rust 1.97.0, Git and an updated Python 3.11 or later with tar extraction filters. Preserve `Cargo.lock`. Give concurrent builds separate `CARGO_TARGET_DIR` values and adjust the example paths accordingly. No physical keyboard is needed.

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

## Reproduce the settings replies

The Rust suite reads the included fixture. `python3 .github/scripts/test_beta6_contract.py` compares the editor with the [record of the beta.6 release](docs/session-evidence/BETA1-KEYBOARD.json) offline.

To reproduce the replies on Linux, use the [tagged source](https://github.com/dvino/ak820/tree/v0.6.0-beta.6). The [public catalog](https://github.com/dvino/ak820/releases/download/v0.6.0-beta.6/AK820-Beta6-Catalog.zip) contains the three linked files in `profiles/main/firmware` and the report in `profiles/main/reports`. In `PROFILE` the files must be named `ajazz_ak820_vial.ihx`, `ajazz_ak820_vial.map`, `ajazz_ak820_vial.mem` and `build-report.json`. The 81 matching `.rst` files must come from a build. Place them in the paths under `dce` listed in the published report. The catalog alone is insufficient.

| Variable | Required input |
| --- | --- |
| `SOURCE` | Trusted matching `dvino/ak820` checkout with the keyboard project's test helpers. |
| `PROFILE` | Complete matching beta.6 `main` build directory. Keep the IHX, MAP and MEM files, `build-report.json` and the entire `dce` tree with its relocated `.rst` listings. |
| `S51` | Path to the uCsim `s51` executable. |
| `CAPTURE` | New output file. |

The CPU model needs addresses of static variables omitted from the MAP. The script checks the hashes of the three linked files and the build report against the editor metadata. It also checks the path, size and SHA256 of each listing against the report. These checks run before and after simulation.

```sh
python3 -B scripts/capture_ak820_settings.py --source "$SOURCE" --build "$PROFILE" --s51 "$S51" --output "$CAPTURE"
cmp "$CAPTURE" tests/fixtures/ak820-beta6-vial-settings.json
```

The simulated C52 executes the linked raw HID handler for three synthetic settings records. Each case covers one query, ten valid reads and ten reads with the wrong command prefix. It uses no physical device, setters or recovery files. The Rust connection test replays the captured replies. The other replies in this settings test are synthetic.

## Check a complete session on the CPU model

Use the same trusted inputs. The command checks the [recorded session](tests/fixtures/ak820-beta6-session.json) against the linked code. Each pair holds a request and its reply with trailing zeros omitted. Both tests compare the full 32 bytes.

```sh
python3 -B scripts/check_ak820_session.py --source "$SOURCE" --build "$PROFILE" --s51 "$S51"
```

The Rust test `replay_linked_connection_rgb_restore_and_lock` starts after image verification. It reads the keyboard, changes the temporary language indicator, plays two frames, restores lighting and checks the lock. The CPU model uses the same packets with public layout defaults and synthetic storage, timing, matrix input and endpoint registers. One run starts playback in a built-in effect. The other starts in Direct with 82 distinct colors. The check stops on a storage write or an unexpected reply. No physical input, USB timing or device persistence is tested.

## Check factory reset and restore

```sh
python3 -B scripts/check_ak820_maintenance.py --source "$SOURCE" --build "$PROFILE" --s51 "$S51"
```

The same C52 simulator uses the tagged storage model and synthetic settings. The command checks the [maintenance trace](tests/fixtures/ak820-beta6-maintenance.json), including a separate hold for each operation, acknowledgements, storage health and the return to a locked state. The Rust test `replay_linked_factory_reset_and_restore_with_complete_storage` checks the actual command sequence, getter replies and the digest of all 10,240 settings bytes after each step. The final comparison includes an unused byte beyond the active macro data. No USB device or personal backup is needed.

## Verification and packages

- `--self-check` verifies the compiled editor metadata, the four embedded beta.6 update inputs and their linked defaults without starting the GUI, accessing the network or opening USB. `--demo-ak820` opens an isolated example. `--runtime-smoke` runs a separate window lifecycle check and needs a graphical desktop.
- `mcp` includes the optional [stdio server](docs/MCP.md). A plain Cargo build omits it. Use `mcp-mock` only for isolated tests. Never ship this test build.
- In an isolated test account without devices, build the test runner with `cargo +1.97.0 test --locked --features mcp-mock --bin ak-configurator --no-run`. The private PulseAudio test takes `python3 scripts/test_ak820_lighting_pulse.py --runner PATH_TO_RUNNER --binary target/audio-helper/cava` on Linux. It requires `pulseaudio`, `pactl` and `pacat`. The desktop workflow also runs the MCP checks.
- On Linux, run `bash scripts/test_ak820_lighting_x11.sh PATH_TO_RUNNER target/release/ak-configurator` in the same isolated account. Xvfb has 30 seconds to report a display. The test allows 20 seconds for each `xmessage` window. It checks the scene after focus changes, then the active XKB layout through MCP. On failure it prints the stage and the last lines of the fixture logs.
- On Linux, `python3 scripts/test_ak820_layout_dbus.py --runner "$runner"` checks synthetic KDE and GNOME/IBus layouts and the unavailable case on private D-Bus sessions. The runner is the test executable from the preceding build. No desktop service or keyboard is required.
- On macOS, `python3 scripts/test_ak820_layout_macos.py --binary target/release/ak-configurator` compares read-only MCP with the system input source without changing it. Both protocol versions must answer twice, serve another request and exit after EOF. A source outside English or Russian can only check the unavailable case.
- Only on disposable GitHub-hosted Windows workers, `python scripts/test_ak820_layout_windows.py --binary target/release/ak-configurator.exe` checks the initial foreground state where available, then compares six language selections in two test windows with read-only MCP. The initial result is separate from the switching test. Windows may change the system input language. Missing layouts or unavailable foreground focus produce an incomplete-check notice. A mismatch with stable focus fails the build.
- `scripts/package_ak820_candidate.py` bundles the application, helper, licenses, public metadata, guides and checksums. The version and platform must match the runtime check. The app includes public [keyboard update inputs](docs/KEYBOARD-UPDATE.md). It prepares the final bytes locally using the verified device. The [offline model](docs/session-evidence/KEYBOARD-UPDATE.md) checks those bytes. See [installation](docs/INSTALL.md) and [current verification](docs/STATUS.md).

Inherited Entropy packaging commands still refer to the upstream executable. Use the AK Configurator scripts for this branch.
