Русский перевод — [AK Configurator](docs/ru/README.md).

# AK Configurator

<img src="assets/ak-configurator-logo.png" alt="AK Configurator logo" width="160">

AK Configurator is a desktop editor for the wired AK820 built on [Entropy](https://github.com/ergohaven/entropy). Try a layout without a keyboard, edit individual keys and the encoder, or preview lighting on the keyboard diagram.

[Download 0.1.0-beta.1](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-beta.1) · [Install](docs/INSTALL.md) · [Desktop guide](docs/DESKTOP.md) · [Changes](CHANGELOG.md)

| Base layout | Game lighting |
| --- | --- |
| [![AK820 layout in the offline editor](docs/images/ak820-layout-en.png)](docs/images/ak820-layout-en.png) | [![Game lighting preview with WASD, arrows and modifiers](docs/images/ak820-game-en.png)](docs/images/ak820-game-en.png) |

## Try it

1. Open the example from the welcome screen or launch `ak-configurator --demo-ak820`.
2. Click a key and choose its action. Use **Layout → Offline project** to save or reopen a project on this computer.
3. Open lighting settings. Try the game scene, paint a group of keys or compare the app and desktop views. The example runs without USB, sound capture or a listening network port.
4. Open **Config → Input language** to see how the OS light can follow the active layout. Press **F1** for the built-in guide.

## First desktop beta

The published app **0.1.0-beta.1** reads the wired [AK820 beta.6](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.6), with all 17 modules in one build. It can show the input language and run temporary lighting. Edits are saved in a project on this computer. The published app cannot update the keyboard.

## Connect the keyboard in desktop-dev

The editor supports the wired [AK820 with beta.6](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.6). All 17 modules are in one build. Click a key or the knob to edit its action. **Advanced** includes macros, Combo, Tap Dance, Key Overrides and key behavior. You can try lighting effects and save the one you want to the keyboard.

On beta.5 the [update page](docs/KEYBOARD-UPDATE.md) opens first. **Moving to beta.6 resets keyboard settings because there is no backward compatibility.** Review the warning, click **Update** and wait for the prompt to hold Esc and left Ctrl for three seconds. The app finds newer releases automatically.

Open **Layout → Backups and reset** to save a copy, restore a previous one or reset the keyboard to factory settings. The app saves the current settings before a reset or restore and asks you to confirm on the keyboard. These operations have been tested on models. Verification on a physical keyboard is pending.

The optional [MCP interface](docs/MCP.md) shares the editor and device policies. It starts read-only. Control requires a separate launch option.

See [verification and limits](docs/STATUS.md) and [build instructions](BUILD.md).

Firmware development stays in [dvino/ak820](https://github.com/dvino/ak820). OEM ROM and recovery data stay local. Entropy history, copyright notices and the [GPL-3.0-or-later license](LICENSE) are preserved.
