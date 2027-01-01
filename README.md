Русский перевод: [AK Configurator](docs/ru/README.md).

# AK Configurator

<img src="assets/ak-configurator-logo.png" alt="AK Configurator logo" width="160">

AK Configurator is a desktop editor for the wired AK820, built on [Entropy](https://github.com/ergohaven/entropy). Try a layout without a keyboard, edit keys and the encoder, and configure built-in lighting or scenes that run on the computer.

[Download 0.1.0](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0) · [Install](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/INSTALL.md) · [Desktop guide](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/DESKTOP.md) · [Changes](CHANGELOG.md)

| Base layout | Game lighting |
| --- | --- |
| [![AK820 layout in the offline editor](docs/images/ak820-layout-en.png)](docs/images/ak820-layout-en.png) | [![Game lighting preview with WASD, arrows and modifiers](docs/images/ak820-game-en.png)](docs/images/ak820-game-en.png) |

## Try it

1. Open the example from the welcome screen or launch `ak-configurator --demo-ak820`.
2. Click a key and choose its action. Use **Layout → Offline project** to save or reopen a local project.
3. Open **Config → RGB** to preview built-in effects or edit a scene. The demo does not access USB, capture audio, or open an OpenRGB listener.
4. Press **F1** for built-in help. To [show the input language on the keyboard](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/DESKTOP.md#follow-the-input-language), launch the app without `--demo-ak820`. Open **Config → Input language** and enable **OS indicator on the keyboard**. The current language appears even without a keyboard. The demo displays **Demo**.

## Desktop beta 0.2.0-beta.1

[Find 0.2.0-beta.1 after publication](https://github.com/dvino/ak-configurator/releases) · [Desktop guide](docs/DESKTOP.md) · [MCP](docs/MCP.md)

The editor targets only the exact Main image of [AK820 0.7.0-beta.1](https://github.com/dvino/ak820/releases/tag/v0.7.0-beta.1). The image was verified offline. Physical keyboard behavior remains unverified. The ten beta.5 images, beta.6 Main and 0.6.0 (identical to beta.7 Main) are update sources only. Updating any of these to 0.7.0-beta.1 resets keyboard settings. Old projects and backups cannot be imported or migrated. Record your layout before updating.

This beta adds undo and redo for supported edits and conflict detection when the editor and MCP share a connection. See [changes](CHANGELOG.md) and [installation](docs/INSTALL.md).

## Published desktop 0.1.0

Tested on the project owner’s physical wired AK820. The stable firmware 0.6.0 is a repackaged, byte-identical beta.7 Main image: if you already use beta.7, update the configurator only. No keyboard reflash is required, and your existing beta.7 projects and backups remain compatible.

The editor supports the single Main build of [AK820 0.6.0](https://github.com/dvino/ak820/releases/tag/v0.6.0). Configure six layers, keys and knob actions, macros, Combo, Tap Dance, Key Overrides, Alternate Repeat and 30 key behavior settings. Save a backup, restore it or reset to factory settings from **Layout → Backups and reset**. The same operations are available through [MCP](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/MCP.md).

**Updating a keyboard from beta.5 or beta.6 to 0.6.0 (beta.7) resets keyboard settings.** The app can install the bundled update offline. It explains the incompatibility and saves a private copy before asking for confirmation. Projects and backups from incompatible firmware are not importable. See [keyboard updates](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/KEYBOARD-UPDATE.md) and [compatibility](https://github.com/dvino/ak-configurator/blob/v0.1.0/docs/STATUS.md).

Firmware development stays in [dvino/ak820](https://github.com/dvino/ak820). OEM ROM and recovery data stay local. Entropy history, copyright notices and the [GPL-3.0-or-later license](LICENSE) are preserved.
