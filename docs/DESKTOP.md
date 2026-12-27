[Русский](ru/DESKTOP.md)

# Using AK Configurator

[Download, check and launch the app](INSTALL.md) before following these steps.

## Try a layout without a keyboard

Select **Open AK820 demo** on the connection screen, or launch `ak-configurator --demo-ak820`. The example runs separately. It uses the public beta.6 layout and has no access to USB, system audio or a listening OpenRGB port.

1. Click a key. Search by action or key name and choose the result. Try `Ctrl Alt Win` or `Ctrl+Alt+Super`. Search accepts `Win`, `Cmd`, `Super` and `GUI` on every platform. **Undo** reverses the last assignment. The editor filters actions for each destination.
2. Select layer **1** to see Fn. The standard Fn key holds this layer while pressed. Layer **0** is the base. A transparent key inherits from below. An empty key sends nothing.
3. Select the knob press or either turn direction. The standard turns change volume. With Fn they rewind and fast-forward.
4. Choose **Layout → Offline project → Save**. Use a new filename ending in `.ak820project.json`. **Open** loads the project. You can undo that load. Closing the demo discards unsaved work.

The file contains local assignments, layer names, macros and advanced settings. It may contain private text. Only a matching version 3 project opens. Lighting scenes have separate files. Neither file is a backup of the keyboard.

## Advanced actions

| Under Advanced | What to do |
| --- | --- |
| Macros | Enter ASCII text, taps, presses, releases and delays, then assign the macro to a key. The 16 slots share 8192 bytes. |
| Combo | Choose two distinct basic keys and the result of pressing them together. Eight slots share a 40 ms interval by default. Media actions and Caps Word can be results. |
| Tap Dance | Assign up to four actions for tap, hold, double tap and tap then hold. Assign one of the eight entries to a key. |
| Key Overrides | Choose the trigger, modifiers, layers and replacement for each of eight entries. |
| Key behavior | Edit timing, Auto Shift, Grave Escape and Caps Word. The Combo interval also changes in the Combo editor. Auto Shift starts off. |

Layer 1 and layer 2 together activate layer 3. There are six layers. **F1** opens searchable help for the editor and all 17 modules. Caps Word language controls word boundaries. Use **Config → Input language** to follow the computer's layout.

### Auto Shift

In **Advanced → Key behavior → Auto Shift**, enable **Shift on hold** and choose letters, the number row or **Tab and symbols**. A short tap types the usual character. Hold each key for 175 ms by default to type the shifted character. Enable **With modifiers** to apply this to shortcuts too.

**Key repeat** repeats the character on hold. To get just one character when you hold a key, also select **Single tap on hold**. To repeat it, press the key again quickly and hold. The **Tap or hold** interval controls how much time you have for the second press.

The two macro delays control how long a macro holds a key during a tap. Basic Caps Lock taps have their own delay. Extended taps, including Caps Lock, use the general delay. Neither setting slows down physical Auto Shift taps.

The Combo interval and the tap or hold threshold accept 0–10,000 ms. Zero leaves no time for the second Combo key. A zero One Shot timeout waits indefinitely. The Caps Word language and the Leader timeout are specific to AK820. The eight other settings appear in Vial as well.

## Connect a keyboard

On Linux, choose **Set up access** if offered on the welcome screen or under **Config → App settings → AK820 USB access**. Approve the one-time setup as an administrator. The app checks its udev rule. If setup fails, follow the message on the welcome screen or hover over the USB access row. The demo needs no USB permissions. For Flatpak, configure USB access on the host. The setup button is unavailable in the sandbox.

Connect the wired AK820 via USB. If several keyboards are listed, select the one you want. **Layout → About the keyboard** shows the verified version. The editor supports the single [beta.6 build](https://github.com/dvino/ak820/releases/tag/v0.6.0-beta.6). With beta.5 the app offers an update first. Identification uses the keyboard data as well as the version number.

Click a key or the knob to assign an action. **Advanced** contains macros, Combo, Tap Dance, Key Overrides and key behavior. The editor checks saved changes by reading them back. Let the current change finish before unplugging the keyboard.

When asked to unlock, hold **Esc and left Ctrl** together for three seconds. Releasing either key restarts the countdown. The regular editor prompt allows 15 seconds. **Stop waiting** cancels the prompt and checks that the keyboard has locked. Backup restore, factory reset and keyboard updates each request their own hold.

## Backups and factory reset

Open **Layout → Backups and reset**. Without a keyboard, **Layout → Backups** opens the local files in the main app. The separate demo has no access to this menu.

- **Save backup** reads and verifies the keyboard. Leave the files together. The folder contains private keyboard data and may contain macro text.
- **Choose backup folder…** changes the location used by the app and MCP. New copies go there. Older folders stay where they were.
- Select a date or use **Open backup…** to select a copy's `manifest.json`. **Restore backup…** compares it with the keyboard and lists the sections that will change. Only a complete copy from the same supported build can be restored.
- **Reset keyboard…** restores factory keys, knob, key behavior and lighting. It clears macros, Combo, Tap Dance and Key Overrides. It keeps the installed firmware and the settings on this computer.
- Before a change, the app saves a verified copy of the current settings. Wait for the prompt, then hold Esc and left Ctrl for three seconds. Keep the keyboard connected through verification. If everything already matches, nothing is written.
- To undo a reset or restore, select **Restore previous settings…** or choose the dated copy in the list. Review the differences and confirm again. Stopping after a write can leave partial changes. The app does not attempt an automatic rollback.
- **Delete…** removes the selected settings backup after confirmation. A full memory copy made before an update appears separately and cannot be used to transfer settings.

### If a macro upload was interrupted

Reconnect the keyboard. If the app detects an incomplete upload, it opens **Backups and reset**. The keyboard has disabled all 16 macros. Choose **Clear macros…** to keep the current layout, lighting and other settings. The app saves the full memory copy, then asks for a fresh three-second hold. Once the editor opens, use a previous settings backup to recover saved macros. Check the other differences before restoring that backup.

The memory copy from the interruption contains incomplete data. It cannot restore the old macros. No action runs automatically.

## Follow the input language

Start the app normally and open **Config → Input language**. Switch between English and Russian. The first row shows the current language even without a keyboard. If the row says **Demo**, close the demo and start the app without `--demo-ak820`.

Enable the OS light and choose each language's behavior. For example, turn it off for English and select breathing for Russian. Normal hands control back to the keyboard.

The helper reads the active Windows input thread or a supported macOS input source. On Linux it uses KDE's layout service, GNOME with IBus or X11/XKB. Wayland requires a supported desktop service. An unavailable source or another language leaves the keyboard in control once the three-second lease expires. The C and W lights work independently.

To start without a window, enable **Launch at startup** and **Start in background** in **Config → App settings**. With the indicator enabled, only the helper starts. Leave one AK820 connected. To open the editor, launch AK Configurator again. After a communication error, use **Layout → Read again** once the connection is stable.

## Lighting

Open **Config → RGB**. Preview a built-in effect, then choose **Save to keyboard** to keep its parameters. [Scenes, music and OpenRGB](RGB-PLAN.md) run on the computer. Direct colors and streamed frames are temporary.

## Updating the keyboard

1. Connect the keyboard. With beta.5 the update page opens automatically. Otherwise open **Layout → About the keyboard**. Check the version and the message about your settings.
2. Click **Update** once. The app stops playback, checks the files and saves a private copy. If the copy cannot be verified, the update stops.
3. Wait for the prompt. Hold Esc and left Ctrl together for three seconds. The keyboard reports the countdown. Releasing either key early restarts it. Keep the keyboard connected through verification.

**Beta.5 → beta.6 resets keyboard settings because there is no backward compatibility.** Computer preferences, the input language indicator settings and local projects stay in place. See [keyboard updates](KEYBOARD-UPDATE.md) for future versions, offline use and cancellation.

If a read times out, storage fails or readback differs, check the reported cause. Avoid a blind retry or reset. [Verification status](STATUS.md) distinguishes offline checks from physical behavior.

## Update the app

Open **Config → About the app**. By default the app looks for stable versions. If it says **No stable release yet**, turn on **Include prereleases** to see betas. Choose **Check for updates**. When an update is available, **Download and verify** retrieves the archive for your platform. Extract portable copies to a new folder. If you used Windows setup, open **Release details → Release notes** and download the installer ending in `-setup.exe` and its matching `.sha256` file. Verify the installer separately. Press **Ctrl+Q** (**⌘Q** on macOS) to close the editor and helper before replacing the app. See [installation](INSTALL.md).

## Closing the app

Use **Config → App settings** to choose the language and close behavior. Change the scale at the top right. At the bottom right, choose **Auto** to follow the system theme or select **Light** or **Dark**. If closing the window keeps the app in the tray, open it again from the tray or relaunch the same application. If the indicator is enabled, closing the editor can leave its helper running even without a tray icon.

The tray menu follows the app language. Choose **Quit AK Configurator** from the tray or press **Ctrl+Q** in the editor (**⌘Q** on macOS). This stops the helper as well. Quit before using [MCP](MCP.md) to change saved preferences or take control of the same keyboard.
