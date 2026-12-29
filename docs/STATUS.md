[Русский](ru/STATUS.md)

# Supported hardware and compatibility

AK Configurator 0.1.0 supports the **wired AJAZZ AK820** with the Main image of [AK820 firmware 0.6.0](https://github.com/dvino/ak820/releases/tag/v0.6.0), which is identical to beta.7. The project owner has tested the firmware and application together on a physical keyboard.

- Six layers, 83 keys including the knob press, two knob directions per layer.
- 82 LEDs, 16 macro slots sharing 4096 bytes, eight slots each for Combo, Tap Dance, Key Overrides and Alternate Repeat.
- 30 key behavior settings, saved and temporary RGB modes, local scenes, input language indication, backup, restore and reset.
- Windows, Linux and macOS packages for x86_64 and ARM64. See [installation](INSTALL.md) for certificate and platform requirements.

The editor verifies the exact program image and settings format before enabling writes. Projects use format 4 and storage schema `0x082004`. Existing compatible beta.7 projects and backups still work; changing the firmware release label does not change the stored settings. [Firmware identity and checksums](session-evidence/BETA2-KEYBOARD.json) record the exact beta.7 image.

The ten beta.5 images and single beta.6 image are recognized for firmware updates only. Their settings cannot be transferred to 0.6.0. See [keyboard updates](KEYBOARD-UPDATE.md).

Check the [desktop guide](DESKTOP.md), [lighting guide](RGB-PLAN.md), and [MCP guide](MCP.md) for details. Build and automated verification instructions are in [BUILD.md](../BUILD.md).

[Historical beta release reports](https://github.com/dvino/ak-configurator/blob/v0.1.0-beta.3/docs/STATUS.md) are retained for developers.
