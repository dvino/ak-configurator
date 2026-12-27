Русский перевод — [AK Configurator](docs/ru/README.md).

# AK Configurator

<img src="assets/ak-configurator-logo.png" alt="AK Configurator logo" width="160">

AK Configurator is a desktop editor for the wired AK820 built on [Entropy](https://github.com/ergohaven/entropy). Try a layout without a keyboard, edit individual keys and the encoder, or preview lighting on the keyboard diagram.

| Base layout | Game lighting |
| --- | --- |
| [![AK820 layout in the offline editor](docs/images/ak820-layout-en.png)](docs/images/ak820-layout-en.png) | [![Game lighting preview with WASD, arrows and modifiers](docs/images/ak820-game-en.png)](docs/images/ak820-game-en.png) |

## Try it

1. Open the example from the welcome screen or launch `ak-configurator --demo-ak820`.
2. Click a key and choose its action. Use **Layout → Offline project** to save or reopen a project on this computer.
3. Open lighting settings. Try the game scene, paint a group of keys or compare the app and desktop views. The example runs without USB, sound capture or a listening network port.
4. Open **Config → Input language** to see how the OS light can follow the active layout. Press **F1** for the built-in guide.

## Development build

`desktop-dev` targets one exact **beta.6** candidate with all 17 modules. Older images, projects and backups are unsupported. Device recognition, temporary lighting and the layout indicator have offline coverage. Physical operation is unverified. Saving to the keyboard, device backups, restore and installation are unavailable for this candidate. An eligible update uses **Update** and a fresh three-second hold of Esc and left Ctrl.

The optional [MCP interface](docs/MCP.md) shares the editor and device policies. It starts read-only. Control requires a separate launch option.

The [published Windows preview](https://github.com/dvino/ak-configurator/releases/tag/v0.1.0-alpha.1) predates this redesign. For this branch see [build instructions](BUILD.md), [installation](docs/INSTALL.md), [desktop guide](docs/DESKTOP.md), [verification status](docs/STATUS.md) and [changes](CHANGELOG.md).

Firmware development stays in [dvino/ak820](https://github.com/dvino/ak820). OEM ROM and recovery data stay local. Entropy history, copyright notices and the [GPL-3.0-or-later license](LICENSE) are preserved.
