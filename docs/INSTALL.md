[Русский](ru/INSTALL.md)

# Download and run AK Configurator

The **0.1.0-alpha.2-dev** trial has no public release URL. Local portable builds are unsigned. GitHub Actions also prepares Windows installers for distribution. The [published Windows alpha.1](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-alpha.1) is an earlier application. Check the [status](STATUS.md) for builds actually available and tested.

Download the archive and its matching `.sha256` file from the same trusted delivery. Put them in a new empty directory. Keep the original names. Checksums detect damaged files. They do not authenticate the publisher. If either check fails, stop. Do not mix extracted files from different builds.

| Platform | Archive ending |
| --- | --- |
| Windows | `windows-x86_64.zip` or `windows-arm64.zip` |
| Linux | `linux-x86_64.tar.gz` or `linux-arm64.tar.gz` |
| macOS | `macos-arm64.app.zip` or `macos-x86_64.app.zip` |

Use the architecture of the downloaded archive in the examples. The commands verify the archive, extract it, verify the internal `SHA256SUMS` and open the demo without connecting to USB. Use the complete directory. In particular, keep `audio` next to the executable. Running the app does not require Python or a separate CAVA installation.

Before replacing an installed copy, quit the application and its background helper. Use **Ctrl+Q** in the editor (**⌘Q** on macOS) or **Quit AK Configurator** in the tray. Keep your projects outside the application directory.

## Windows

### Installer

The update steps below apply to releases with an installer. Example names use the version in the source tree. Substitute the version and architecture you downloaded.

For a release with Windows setup, download the installer ending in `-setup.exe` for your architecture and its matching `.sha256` file from the same release. Verification of the portable archive does not cover the separate installer. For ARM64, replace `x86_64` with `arm64` in the example.

Use the installer for a Start menu shortcut and a per-user installation. Windows ARM64 setup requires Windows 11. The installer and application use the project’s local development certificate. Windows may show a trust warning. Follow your computer’s software policy. Do not change trust settings to silence a warning.

Open PowerShell in the download directory and run the following commands.

```powershell
$ErrorActionPreference = 'Stop'
$file = 'ak-configurator-0.1.0-alpha.2-dev-windows-x86_64-setup.exe'
$expected = ((Get-Content -LiteralPath "$file.sha256" -Raw) -split '\s+')[0]
if ($expected -notmatch '^[a-fA-F0-9]{64}$') { throw 'Invalid checksum' }
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw 'Installer mismatch' }
Start-Process -FilePath ".\$file" -Wait
```

The default location is `%LOCALAPPDATA%\Programs\AK Configurator`. An earlier installation made with this installer can be updated in place. If setup reports a conflict, choose an empty directory. Start **AK Configurator** from the Start menu and choose **Open AK820 demo** for a first look. To remove an installer-based copy, use Windows **Installed apps**.

### Portable ZIP

Open PowerShell in the download directory. Use a fresh directory, separate from any installed copy. If Windows blocks this unsigned trial, follow the computer's software policy.

```powershell
$ErrorActionPreference = 'Stop'
$name = 'ak-configurator-0.1.0-alpha.2-dev-windows-x86_64'
$archive = "$name.zip"
$expected = ((Get-Content -LiteralPath "$archive.sha256" -Raw) -split '\s+')[0]
if ($expected -notmatch '^[a-fA-F0-9]{64}$') { throw 'Invalid checksum' }
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $expected) { throw 'Archive mismatch' }
if (Test-Path -LiteralPath $name) { throw 'Choose an empty directory' }
Expand-Archive -LiteralPath $archive -DestinationPath .
Set-Location -LiteralPath $name
Get-Content -LiteralPath SHA256SUMS | ForEach-Object {
    $expectedHash, $file = $_ -split '  ', 2
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expectedHash) { throw "Mismatch $file" }
}
Start-Process -FilePath .\ak-configurator.exe -ArgumentList '--demo-ak820'
```

To start normally, quit the demo and open `ak-configurator.exe`. No administrator account is required for the portable application.

## Linux

Run from a graphical desktop with the required system libraries. Music uses the default PulseAudio output or the PipeWire PulseAudio service. The layout detector needs a supported session. See [desktop help](DESKTOP.md).

```sh
name=ak-configurator-0.1.0-alpha.2-dev-linux-x86_64
sha256sum -c "$name.tar.gz.sha256" &&
test ! -e "$name" &&
tar -xzf "$name.tar.gz" &&
cd "$name" &&
sha256sum -c SHA256SUMS &&
./ak-configurator --demo-ak820
```

To start normally, run `./ak-configurator` from the extracted directory.

## macOS

Use these commands when a matching package is available. The trial has no notarization claim. Respect macOS security prompts. Music needs macOS 14.2 or newer and permission to record system audio.

```sh
name=ak-configurator-0.1.0-alpha.2-dev-macos-arm64
shasum -a 256 -c "$name.app.zip.sha256" &&
test ! -e "$name" &&
ditto -x -k "$name.app.zip" . &&
cd "$name" &&
shasum -a 256 -c SHA256SUMS &&
open -n AK-Configurator.app --args --demo-ak820
```

To start normally, open `AK-Configurator.app`.

## First use

Try the standard and Fn layers, [lighting](RGB-PLAN.md) and **F1**. The [MCP server](MCP.md) starts only with explicit arguments. This package targets one exact beta.6 build. It contains no installable keyboard image. Older projects and backups cannot be opened. No device write, unlock or reset is part of installation.

**Quit** ends the program even if closing its window normally leaves it in the tray. To remove the portable copy, quit and remove its extracted directory. Keep personal projects and settings. For a source build see [build instructions](../BUILD.md).
