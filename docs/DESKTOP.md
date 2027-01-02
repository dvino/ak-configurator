[Русский](ru/DESKTOP.md)

# Using AK Configurator

This guide describes AK Configurator 0.2.0-beta.1 and wired AK820 firmware 0.7.0-beta.1 Main contract. The image was verified offline. Physical keyboard behavior remains unverified. Firmware 0.6.0 is identical to beta.7 Main; both are update sources only. Updating to 0.7.0-beta.1 resets settings without migration.

The first installation and optional file choices below describe the upcoming desktop build. Released beta.1 used an automatic private copy before updates.

[Download, check and launch the app](INSTALL.md) before following these steps.

## Try a layout without a keyboard

Select **Open AK820 demo** on the connection screen, or launch `ak-configurator --demo-ak820`. The example runs separately. It uses the built-in AK820 example layout and has no access to USB, system audio or a listening OpenRGB port.

1. Click a key. Search by action or key name and choose the result. Try `Ctrl Alt Win` or `Ctrl+Alt+Super`. Search accepts `Win`, `Cmd`, `Super` and `GUI` on every platform. **Undo** reverses the last assignment. The editor filters actions for each destination.
2. Select layer **1** to see Fn. The standard Fn key holds this layer while pressed. Layer **0** is the base. A transparent key inherits from below. An empty key sends nothing.
3. Select the knob press or either turn direction. The standard turns change volume. With Fn they rewind and fast-forward.
4. Choose **Layout → Offline project → Save**. Use a new filename ending in `.ak820project.json`. **Open** loads the project. Before confirming **Undo import**, save any edits you want to keep. Restoring the previous project discards all changes made since the import. On `desktop-dev`, closing a changed project offers to save, discard the edits or cancel. Demo lighting is saved separately. Finish the open file dialog before quitting.

On `desktop-dev`, search already has focus when the action picker opens. To assign a key by pressing it, choose **Use a physical key**. Esc returns to search. Select Esc from the list to assign Escape itself. Choose any of the six layer tabs to view its assignments. In Layout, Ctrl+Z undoes a change and Ctrl+Shift+Z redoes a key or knob assignment. Use Cmd on macOS. The history holds up to 128 assignments for this connection. The tooltip shows the affected layer and the old and new actions. A new assignment clears redo. The [scene editor](RGB-PLAN.md) has its own history.

On `desktop-dev`, type a QMK name or a hexadecimal value such as `0xC1` to find a key in the current list. Choose `KC_MEH` for Ctrl+Shift+Alt alone or `KC_HYPR` to include GUI. Right-click a paired modifier button for the right-hand keys. Additional HID keys appear at the end of **Special**. Some systems ignore these usages.

On `desktop-dev`, select a key or a knob direction to inspect it on every layer. **Where used** finds related positions, macros, combos, overrides and Tap Dance entries. The changes list keeps the original assignment for the current editing session even after older undo entries have expired. Reverting one assignment is itself undoable. On a connected keyboard this can write to the device.

Opening a project with unsupported assignments shows the number of affected positions and up to 12 examples, including knob directions. The original project stays open. Nothing is replaced automatically.

At high zoom or in a narrow window, use the section menu and the breadcrumb trail above the controls. Open **…** for hidden parent pages. On the lighting canvas, open the layer stack to edit properties and return to **Scenes** to see the keyboard.

On AK820, `0xBF` opens Control Panel and `0xC0` requests the system assistant. Mission Control and Launchpad use `0xC1` and `0xC2`. The corrected captions leave stored codes unchanged. Check assignments made using earlier labels.

On `desktop-dev`, the macro editor also recognizes Mission Control and Launchpad in tap, press and release steps. A delay step accepts 0 to 65024 ms. Add another delay step for a longer pause. Layout and RGB use the same label for the system key. It reads Win on Windows, Cmd on macOS and Super on Linux.

`DF` changes the default layer until restart. `PDF` saves it. Hold `TT` to activate a layer or tap the configured number of times to toggle it. Search for `TL_LOWR` and `TL_UPPR` for the two Tri Layer actions. Holding both activates layer 3 with the default mapping.

With a connected AK820, assigning, undoing and redoing can all write to the original layer. The app checks the selected keyboard and the previous assignment first. While the write is pending, the status line shows the proposed change. The layout keeps the previous assignment until readback on the same keyboard succeeds. If verification fails or the keyboard has changed, stop and read the keymap again. The demo keeps these edits on the computer.

The file contains local assignments, layer names, macros and advanced settings. It may contain private text. Only a project for the exact supported build opens; older projects and backups cannot be opened in the editor or migrated. Lighting scenes have separate files. Neither file is a backup of the keyboard.

Choose **Config → App settings → Interactive tour → Show tour**. Try assigning Esc to the sample Caps Lock key. The keyboard and project stay unchanged. Use the left and right arrows to move between steps and Esc to exit.

## Transfer app settings

If **Preferences not saved** appears, your edits still apply in this session. Check free disk space and write permissions, then choose **Retry saving** before quitting. The operating system may already have applied changes to autostart.

Choose **Config → App settings → Export settings** and enter a new name ending in `.entsettings`. The file includes appearance, language, scale, editor and window closing preferences, RGB scenes, the local library and groups, app rules and music settings. Rules can include executable paths. Keep the file private.

To bring these settings to another installation, stop lighting playback and choose **Import settings**. Select an AK Configurator file up to 16 MiB. The app saves the previous settings in `backups` beside its preferences file. The report shows the path. Import that copy to restore the previous settings.

If the app cannot verify the file after replacing it, the new settings remain active. Check them after restarting. Extra fields in local settings stay on this computer, even when another option in the same section changes. The export excludes these fields. When a list is replaced or reordered, the app does not copy extra fields between entries.

Startup, logging, the keyboard backup folder and input language indicator settings stay local. For the keyboard itself, use [Backups and reset](#backups-and-factory-reset).

## Test keys

In the editor or demo, choose **Config → Key tester**. Click the test area and press a key or a combination. The window displays held keys, modifiers and the last key. Press **Ctrl+Enter** or **Close** to exit. To open a separate window, run `ak-configurator --key-tester`. Use `--key-tester=en` or `--key-tester=ru` to choose a language. Choose **Clear** to clear the display and return focus to the test area.

The system can intercept shortcuts before they reach the window. Identical actions from two keyboards or an encoder look the same. The tester clears its display on loss of focus. It saves no input, sends none to MCP and makes no keyboard changes.

## Advanced actions

| Under Advanced | What to do |
| --- | --- |
| Macros | Enter ASCII text, taps, presses, releases and delays, then assign the macro to a key. The 16 slots share 4096 bytes. |
| Combo | Choose two to four distinct keys, including unmodified system, media and mouse keys, and the result of pressing them together. Knob turns cannot trigger a Combo. Eight slots share a 40 ms interval by default. Combo and Tap Dance can send layer actions, Caps Word, media and mouse actions, including modified media and mouse actions. Auto Shift changes last until restart; One Shot changes are saved; Layer Lock toggles the highest active layer. |
| Tap Dance | Assign one of eight entries to a key or a knob direction. A key supports tap, hold, double tap and tap then hold. Turn the knob one or two steps in the assigned direction for a single or double tap. |
| Key Overrides | In each of eight slots, pick the trigger and replacement in either order. A new rule applies on all six layers. Adjust layers and modifiers as needed. An ordinary key assigned to a knob direction can trigger a rule too. |
| Alternate Repeat | Assign the action to a key and choose one of eight slots. Select the last key and its replacement, then enable the rule. **Both ways** also matches the pair in reverse. **Default replacement** allows a blank source. A blank result on a matching rule suppresses the built-in alternative. |
| Key behavior | Edit timing, base layer, Auto Shift, Grave Escape and Caps Word. The Combo interval also changes in the Combo editor. Auto Shift starts off. |

Dynamic Macros are separate from the 16 saved macros. Assign DM_REC1 or DM_REC2 to start recording, DM_RSTP to stop, and DM_PLY1 or DM_PLY2 to play. A new recording replaces that slot. Both slots share space for 255 completed taps in RAM and are cleared on restart.

In Key behavior, Mouse keys, Key swaps and NKRO, and Input language, hover over the **ⓘ** next to a setting or move focus to it with Tab. Click it or press Enter to open the corresponding help article.

Layer 1 and layer 2 together activate layer 3. There are six layers. **F1** opens searchable help for the editor and all 17 modules. Caps Word language controls word boundaries. Use **Config → Input language** to follow the computer's layout.

### Auto Shift

On `desktop-dev`, expand **How to set up Auto Shift**. Move **Hold** to compare a letter, a number and punctuation at the selected threshold. The example uses the current options and does not type or write to the keyboard.

In **Advanced → Key behavior → Auto Shift**, enable **Shift on hold** and choose letters, the number row or **Tab and symbols**. A short tap types the usual character. Hold each key for 175 ms by default to type the shifted character. Enable **With modifiers** to apply this to shortcuts too.

**Key repeat** repeats the character on hold. To get just one character when you hold a key, also select **Single tap on hold**. To repeat it, press the key again quickly and hold. The **Tap or hold** interval controls how much time you have for the second press.

The two macro delays control how long a macro holds a key during a tap. Basic Caps Lock taps have their own delay. Extended taps, including Caps Lock, use the general delay. Neither setting slows down physical Auto Shift taps.

The Combo interval and the tap or hold threshold accept 0–10,000 ms. Zero leaves no time for the second Combo key. A zero One Shot timeout waits indefinitely. The keyboard exposes 26 standard Vial settings and four AK820-specific settings. The latter include the Caps Word language, Leader timeout, saved layer and One Shot. Standard Vial settings can also be edited in Vial; the AK820-specific fields use the same keyboard storage but are not standard Vial settings.

## Connect a keyboard

On Linux, choose **Set up access** if offered on the welcome screen or under **Config → App settings → AK820 USB access**. Approve the one-time setup as an administrator. The app checks its udev rule. If setup fails, follow the message on the welcome screen or hover over the USB access row. The demo needs no USB permissions. For Flatpak, configure USB access on the host. The setup button is unavailable in the sandbox.

Connect the wired AK820 via USB. If several keyboards are listed, select the one you want. **Layout → About the keyboard** shows the verified version. The editor supports only the exact 0.7.0-beta.1 Main build. Identification uses keyboard data as well as the version number. The ten beta.5 builds, beta.6 Main and 0.6.0 (identical to beta.7 Main) are update-only sources; the bundled 0.7.0-beta.1 update can be offered offline. The update resets keyboard settings because these versions are not backward compatible.

Click a key or the knob to assign an action. **Advanced** contains macros, Combo, Tap Dance, Key Overrides and key behavior. The editor checks saved changes by reading them back. Let the current change finish before unplugging the keyboard.

When asked to unlock, hold **Esc and left Ctrl** together for three seconds. Releasing either key restarts the countdown. The regular editor prompt allows 15 seconds. **Stop waiting** cancels the prompt and checks that the keyboard has locked. Backup restore, factory reset and keyboard updates each request their own hold.

### Using MCP

With MCP enabled, connect the keyboard in the editor. List devices through [MCP](MCP.md) and open a shared session. Verified MCP edits appear automatically in the editor. The About keyboard page shows “MCP · Shared editing”. MCP can edit key bindings while a desktop scene plays. Stop the scene in the editor before changing lighting through MCP.

## Backups and factory reset

Open **Layout → Backups and reset**. Without a keyboard, **Layout → Backups** opens the local files in the main app. The separate demo has no access to this menu.

- **Save backup** reads and verifies the keyboard. Leave the files together. The folder contains private keyboard data and may contain macro text.
- **Choose backup folder…** changes the location used by the app and MCP. New copies go there. Older folders stay where they were.
- Select a date or use **Open backup…** to select a copy's `manifest.json`. **Restore backup…** compares it with the keyboard and lists the sections that will change. Only a complete copy from the same supported build can be restored.
- **Reset keyboard…** restores factory keys, knob, key behavior and lighting. It clears macros, Combo, Tap Dance, Key Overrides and Alternate Repeat rules. It keeps the installed firmware and the settings on this computer.
- Before a change, the app saves a verified copy of the current settings. Wait for the prompt, then hold Esc and left Ctrl for three seconds. Keep the keyboard connected through verification. Restoring a matching backup skips the write. A factory reset always reapplies the base layer and resets temporary settings, even if the saved values already match.
- To undo a reset or restore, select **Restore previous settings…** or choose the dated copy in the list. Review the differences and confirm again. Stopping after a write can leave partial changes. The app does not attempt an automatic rollback.
- **Delete…** removes the selected settings backup after confirmation. A full memory copy from a previous update appears separately and cannot transfer settings.

### If a macro upload was interrupted

Reconnect the keyboard. If the app detects an incomplete upload, it opens **Backups and reset**. The keyboard has disabled all 16 macros. Choose **Clear macros…** to keep the current layout, lighting and other settings. The app saves the full memory copy, then asks for a fresh three-second hold. Once the editor opens, use a previous settings backup to recover saved macros. Check the other differences before restoring that backup.

The memory copy from the interruption contains incomplete data. It cannot restore the old macros. No action runs automatically.

## Follow the input language

Open **Config** in the top bar and select **Input language**. Look for the globe directly below **App Settings**. Switch between English and Russian. The first row shows the current language even without a keyboard. If the row says **Demo**, close the demo and start the app without `--demo-ak820`.

Enable **OS indicator on the keyboard**. The defaults are **LED off** for English and **LED on** for Russian. You can also choose **Slow pulse** or select **Normal** to return control to the keyboard. Leave the app or its background helper running so the light follows the input language.

The helper reads the active Windows input thread or a supported macOS input source. On Linux it uses KDE’s layout service, GNOME with IBus, X11/XKB, Sway or Hyprland. On Sway, all keyboards must report the same supported language. On Hyprland, the helper reads the keyboard marked as primary. An unavailable source or another language leaves the keyboard in control once the three-second lease expires. The C and W lights work independently.

To start without a window, enable **Launch at startup** and **Start in background** in **Config → App Settings**. With the indicator enabled, only the helper starts. Leave one AK820 connected. To open the editor, launch AK Configurator again. After a communication error, use **Layout → Read again** once the connection is stable.

The Linux editor runs natively on Wayland and X11. Neither XWayland nor a GNOME extension is required for the editor. Automatic per-app lighting uses KWin on KDE Wayland, an optional extension on GNOME Wayland, `swaymsg` on Sway and `hyprctl` on Hyprland.

While the editor is closed, the enabled helper checks for firmware updates on connection and daily. When the editor opens, it shows any failures or available updates and checks the current connection and release again before installation.

## Lighting

Open **Lighting**. Preview a built-in effect, then choose **Save to keyboard** to keep its parameters. [Scenes, music and OpenRGB](RGB-PLAN.md) run on the computer. Direct colors and streamed frames are temporary.

## Updating the firmware

**First installation.** Connect one wired keyboard with supported original firmware. Choose **Install firmware**, then **Save original firmware as…** or **Continue without a copy**. Check the target and choose **Install and reset settings**. Keep the original file private. See [first installation and recovery](KEYBOARD-UPDATE.md) before proceeding.

1. Connect the keyboard. With beta.5, beta.6 or 0.6.0 (beta.7 Main), the update page can offer the bundled 0.7.0-beta.1 build. Otherwise open **Layout → About the keyboard**. Check the version and the message about your settings.
2. Choose **Update firmware**. Before a reset, choose **Save settings as…** to save a private JSON report for reconstruction or **Continue without a copy**. Choose a new local filename. Cancelling the file picker returns to this step.
3. Wait for the prompt. Hold Esc and left Ctrl together for three seconds. The keyboard reports the countdown. Releasing either key early restarts it. Keep the keyboard connected through verification.

**Beta.5, beta.6 or 0.6.0 (beta.7 Main) → 0.7.0-beta.1 resets keyboard settings.** App preferences, input language settings, offline projects and scenes stay on the computer. The report can help you or an agent recreate compatible settings manually. It can contain private macro text. The app cannot import this report. See [keyboard updates](KEYBOARD-UPDATE.md) for details.

If a read times out, storage fails or readback differs, check the reported cause. Avoid a blind retry or reset. [Verification status](STATUS.md) distinguishes offline checks from physical behavior.

## Update the app

**App updates.** Open **Config → About the app**. By default the app looks for stable versions. If it says **No stable release yet**, turn on **Include prereleases** to see betas. Choose **Check for updates**. When an update is available, **Download and verify** retrieves the archive for your platform. Extract portable copies to a new folder. If you used Windows setup, open **Release details → Release notes** and download the installer ending in `-setup.exe` and its matching `.sha256` file. Verify the installer separately. Press **Ctrl+Q** (**⌘Q** on macOS) to close the editor and helper before replacing the app. See [installation](INSTALL.md).

**Windows in 0.2.0-beta.1.** **Download and verify** saves the `-setup.exe` in a separate `%TEMP%\AK-Configurator-…` folder. The app checks its size and SHA256 against release metadata and verifies the signed build report linking the installer to the archive for this version and architecture. Choose **Quit and install** and follow the wizard. Wait for any keyboard writes to finish first. Choose **Install for this user** or **Portable copy**. To update an extracted ZIP or convert it to an installed copy, select the folder containing its executable. See [installation](INSTALL.md).

## Startup and log output on desktop-dev

Use `ak-configurator --help` or `-h` for the available options. Choose `--help=en` or `--help=ru` to override the system language. `--version` and `-V` show the build version. These commands exit before opening preferences, windows or USB devices.

Discovery reports the first device count and subsequent changes. Enabling local diagnostics also records the next scan. Use `ak-configurator --quiet` or `-q` to keep only warnings and errors in the terminal. This leaves an enabled diagnostic file active.

The link to Entropy is in **About**. The older `show_made_by_signature` preference is preserved when transferring settings and no longer affects the footer.

## Save a technical report

Choose **Technical report** next to an error or in **Config → App settings → Troubleshooting**. Review the versions, connection checks and operation stage. Copy the text or save a new JSON file. Existing files are left untouched. The report excludes layouts, macros, key events, personal paths and log contents.

**Report an issue** opens a blank GitHub form. Attach the report and submit it manually if needed. Ordinary error messages and the separate local log may contain personal details.

## Closing the app

Use **Config → App Settings** to choose the language and close behavior. Change the scale at the top right. At the bottom right, choose **Auto** to follow the system theme or select **Light** or **Dark**. If closing the window keeps the app in the tray, open it again from the tray or relaunch the same application. If the indicator is enabled, closing the editor can leave its helper running even without a tray icon.

The tray menu follows the app language. Choose **Quit AK Configurator** from the tray or press **Ctrl+Q** in the editor (**⌘Q** on macOS). This stops the helper as well. Quit before using [MCP](MCP.md) to change saved preferences or take control of the same keyboard.
