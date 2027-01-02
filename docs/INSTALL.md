[Русский](ru/INSTALL.md)

# Download and run AK Configurator

Installing the app leaves the keyboard unchanged. **Upgrading the firmware to 0.7.0-beta.1 resets keyboard settings.** Record the assignments you need first. Try the demo without connecting a keyboard.

## Stable version 0.1.0

Open the [0.1.0 release](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0). Pick your operating system and processor. A typical Intel or AMD PC uses `x86_64`. Choose `arm64` for Apple silicon or a Windows or Linux PC with an ARM64 processor.

Update AK Configurator first if your keyboard is already on beta.7. Firmware 0.6.0 contains the identical Main image; no reflash or settings reset is needed. The beta.7 contract and existing compatible local projects and backups are preserved.

| System | Intel / AMD · x86_64 | ARM64 |
| --- | --- | --- |
| Windows · installer | [EXE](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64-setup.exe) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64-setup.exe.sha256) | [EXE](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64-setup.exe) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64-setup.exe.sha256) |
| Windows · portable | [ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-x86_64.zip.sha256) | [ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-windows-arm64.zip.sha256) |
| Linux | [TAR.GZ](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-x86_64.tar.gz) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-x86_64.tar.gz.sha256) | [TAR.GZ](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-arm64.tar.gz) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-linux-arm64.tar.gz.sha256) |
| macOS | [APP.ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-x86_64.app.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-x86_64.app.zip.sha256) | [APP.ZIP](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-arm64.app.zip) · [SHA256](https://github.com/dvino/ak-configurator/releases/download/v0.1.0/ak-configurator-0.1.0-macos-arm64.app.zip.sha256) |

Each filename starts with `ak-configurator-0.1.0-`. Download **one package and its matching `.sha256` file** from the release. Save both in a new empty directory. Keep their original names. Run the commands for your system there, changing the architecture if needed. Stop on any error. A matching checksum detects corruption but cannot establish publisher identity.

Before replacing an installed copy, quit the application and its background helper. Use **Ctrl+Q** in the editor (**⌘Q** on macOS) or **Quit AK Configurator** in the tray. Keep your projects outside the application directory.

After installation, both English and Russian guides are available offline. Open `DESKTOP.en.md` for the editor or `MCP.en.md` for MCP. On Windows, look next to `ak-configurator.exe`. On Linux, the default directory is `~/.local/share/ak-configurator/current/`. On macOS, choose **Show Package Contents** for `AK-Configurator.app` and open `Contents/Resources/`. Links to GitHub require an internet connection.


## 0.2.0-beta.1 packages

Once 0.2.0-beta.1 appears in [Releases](https://github.com/dvino/ak-configurator/releases), open that entry and select the package and matching `.sha256` for your system and architecture. The examples below describe the published 0.1.0 release; for the beta substitute its exact package name and verify its own checksum. Do not mix versions.

| System | x86_64 | arm64 |
| --- | --- | --- |
| Windows installer | `ak-configurator-0.2.0-beta.1-windows-x86_64-setup.exe` | `ak-configurator-0.2.0-beta.1-windows-arm64-setup.exe` |
| Windows portable | `ak-configurator-0.2.0-beta.1-windows-x86_64.zip` | `ak-configurator-0.2.0-beta.1-windows-arm64.zip` |
| Linux | `ak-configurator-0.2.0-beta.1-linux-x86_64.tar.gz` | `ak-configurator-0.2.0-beta.1-linux-arm64.tar.gz` |
| macOS | `ak-configurator-0.2.0-beta.1-macos-x86_64.app.zip` | `ak-configurator-0.2.0-beta.1-macos-arm64.app.zip` |

The beta editor supports only the exact 0.7.0-beta.1 Main image. The ten beta.5 images, beta.6 Main and 0.6.0 (identical to beta.7 Main) are update sources only. Updating any of them resets keyboard settings; old projects and backups cannot be imported or migrated. Record your layout first. The image was verified offline. Physical keyboard behavior remains unverified.

On Windows, 0.1.0 downloads a portable ZIP. If you installed the app using Setup, download the new `-setup.exe` and its `.sha256` from the release page. Check the installer checksum before running it. Starting with 0.2.0-beta.1, the app downloads and verifies the installer. MCP saves it for manual launch.

Wait for keyboard writes to finish and quit with **Ctrl+Q**. Choose **Portable copy** in Setup to update an extracted ZIP in place, or **Install for this user** for a registered installation. Both modes use the same user settings.

## Windows

### Installer

For a release with Windows setup, download the installer ending in `-setup.exe` for your architecture and its matching `.sha256` file from the same release. Verification of the portable archive does not cover the separate installer. For ARM64, replace `x86_64` with `arm64` in the example.

Use the installer for a Start menu shortcut and a per-user installation. Windows ARM64 setup requires Windows 11. The installer and application use the project’s local development certificate. Windows may show a trust warning. Follow your computer’s software policy. Do not change trust settings to silence a warning.

Open PowerShell in the download directory and run the following commands.

```powershell
$ErrorActionPreference = 'Stop'
$file = 'ak-configurator-0.1.0-windows-x86_64-setup.exe'
$expected = ((Get-Content -LiteralPath "$file.sha256" -Raw) -split '\s+')[0]
if ($expected -notmatch '^[a-fA-F0-9]{64}$') { throw 'Invalid checksum' }
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw 'Installer mismatch' }
Start-Process -FilePath ".\$file" -Wait
```

The default location is `%LOCALAPPDATA%\Programs\AK Configurator`. An earlier installation made with this installer can be updated in place. If setup reports a conflict, choose an empty directory. Start **AK Configurator** from the Start menu and choose **Open AK820 demo** for a first look. To remove an installer-based copy, use Windows **Installed apps**.

**Windows setup in 0.2.0-beta.1.** Wait for keyboard writes to finish, quit with **Ctrl+Q** and close any separate MCP server. Run the new `-setup.exe` manually or launch it from the app. Choose the installation mode before selecting the destination.

- **Install for this user** updates a registered installation in its original folder. Select an extracted ZIP folder to convert it to an installed copy with a Start menu shortcut and a Windows uninstaller.
- **Portable copy** updates an extracted ZIP in place or creates a new copy. It adds no shortcut or uninstaller. Choose a separate folder if you already have a registered copy. Both modes use settings in the current user's profile.

For an in-place ZIP update, choose the directory containing `ak-configurator.exe`, `manifest.json` and `SHA256SUMS`. Setup recognizes the matching architecture of the published 0.1.0 alpha.1, beta.1–3 and stable ZIPs, plus the ZIP used to build this installer. Setup in 0.2.0-beta.2 also recognizes the 0.2.0-beta.1 ZIP. If the check fails, keep the old copy and choose a new empty directory.

### Portable ZIP

```powershell
$ErrorActionPreference = 'Stop'
$name = 'ak-configurator-0.1.0-windows-x86_64'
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

Start `ak-configurator.exe` without arguments for normal use. To keep it portable, keep the full directory, including `audio`. If a previous copy was installed using `install-user.ps1`, run `.\install-user.ps1` from the verified, extracted ZIP after quitting the demo. This script only upgrades copies it manages. Remove such a copy with `.\uninstall-user.ps1`. For a graphical installation, keep using the setup executable.

## Linux

Use a graphical desktop with GTK 3, OpenGL, D-Bus and udev. Music uses the default PulseAudio output or the PipeWire PulseAudio service. For a trial without USB, verify the archive and its contents, then start the demo.

```sh
name=ak-configurator-0.1.0-linux-x86_64
sha256sum -c "$name.tar.gz.sha256" &&
test ! -e "$name" &&
tar -xzf "$name.tar.gz" &&
cd "$name" &&
sha256sum -c SHA256SUMS &&
./ak-configurator --demo-ak820
```

After quitting, run `./ak-configurator` normally or use `sh ./install-user.sh` for a per-user launcher. For a managed installation, use `sh ./uninstall-user.sh` to remove it. Music needs the bundled `audio` directory. Keep it with the app.

To connect the wired AK820, click **Set up access** if prompted. Installing the udev rule needs administrator approval. Run the app as a regular user. See [desktop help](DESKTOP.md) for access and input language support.

## macOS

Use Terminal in the download directory. The app is not notarized. Respect the system’s security prompts. Music requires macOS 14.2 or newer and permission to capture system audio.

```sh
name=ak-configurator-0.1.0-macos-arm64
shasum -a 256 -c "$name.app.zip.sha256" &&
test ! -e "$name" &&
ditto -x -k "$name.app.zip" . &&
cd "$name" &&
shasum -a 256 -c SHA256SUMS &&
open -n AK-Configurator.app --args --demo-ak820
```

For normal use, open `AK-Configurator.app`. For a per-user installation, quit and run `sh ./install-user.sh` from the extracted directory. The script manages `~/Applications/AK-Configurator.app`. Use `sh ./uninstall-user.sh` to remove that copy.

## First use and updates

To check the [input language](DESKTOP.md#follow-the-input-language), launch the app normally without `--demo-ak820`. The connection screen works for this check, even without the keyboard.

Try the standard and Fn layers, [lighting](RGB-PLAN.md) and **F1**. Python and a separate CAVA installation are unnecessary. [MCP](MCP.md) starts only with explicit launch arguments.

App update checks are optional. Open **Config → About the app** in the regular application, enable **Include prereleases** for betas and click **Check for updates**. A downloaded archive is verified before use. Quit and follow the instructions for your installation type. For portable copies, extract into a fresh directory. Do not mix builds. Remove a portable copy by deleting only its extracted directory after quitting.

The 0.1.0 editor supports the single wired AK820 [0.6.0 Main build (beta.7)](https://github.com/dvino/ak820/releases/tag/v0.6.0). Projects and backups from incompatible firmware cannot be opened. See [compatibility](STATUS.md) or [build from source](../BUILD.md).
