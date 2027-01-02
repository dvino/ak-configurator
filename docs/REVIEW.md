[Русский](ru/REVIEW.md)

# Important operating notes

- Use the exact supported wired AK820 image. Its release number is not a substitute for image verification.
- In 0.2.0-beta.1, updates from recognized older images to 0.7.0-beta.1 reset settings without transfer. Old projects and backups cannot be imported or migrated. Installing the configurator does not change the keyboard.
- On `desktop-dev`, check existing assignments of `0xBF` and `0xC0`. On AK820 these mean Control Panel and Assistant. For Mission Control and Launchpad, choose `0xC1` and `0xC2`. Correcting labels leaves saved codes unchanged.
- If a project contains different macro steps and bytes, opening it fails. Keep the original file and check the macro in the app that saved it. The current project stays open.
- Saved keyboard changes require the device to be unlocked. Firmware update from Vial, restore and reset require fresh physical confirmation. First installation from original firmware uses separate confirmation in the app.
- Undo and redo can write assignments to the connected keyboard. Stop if a read fails, the keyboard changes or storage reports a fault. Read the device state again before another edit.
- Scenes, groups and app rules stay on the computer. Editing a playing scene can change the lighting immediately. The eyedropper samples the keyboard diagram in the app.
- Keep ROM copies, settings reports and backups private. Choose a new local file before installation or a reset update, or explicitly continue without one. See [firmware updates and recovery](KEYBOARD-UPDATE.md).
- The demo is local and does not access USB, capture audio or listen on OpenRGB.

See [compatibility](STATUS.md), [desktop guide](DESKTOP.md) and [keyboard updates](KEYBOARD-UPDATE.md) for details. The [historical development review](https://github.com/dvino/ak-configurator/blob/v0.1.0-beta.3/docs/REVIEW.md) is available separately.
- On `desktop-dev`, a linked lighting scene can affect multiple app rules. Review the list before updating it. Choose a copy for independent changes.
- Previewing mixed layers uses simulated inputs. Check the requested audio source and local OpenRGB port before starting live playback.
