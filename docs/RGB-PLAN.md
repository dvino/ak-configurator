[Русский](ru/RGB-PLAN.md)

# Lighting

Open **Config → RGB**. On `desktop-dev`, you can also click **RGB** next to Layout. For 0.7.0-beta.1, the editor shows all 82 keyboard LEDs in their physical positions. The knob has no LED. Try the five tabs in the demo before connecting a keyboard. The demo uses an on-screen keyboard, a test signal, simulated apps and local color changes. It never starts capture or listens on a port.

## Built-in

Turn on the light, then choose Per key, Solid color, Breathing, Color cycle, Rainbow wave or On keypress. The page shows the controls relevant to the effect. Try **On keypress** by clicking the keyboard diagram. The preview uses the configured fade time and simulates the effect on screen. It does not record typing.

## Scenes in desktop-dev

The following controls are in the development branch. In 0.2.0-beta.1, a swatch pins the selected keys by removing them from effect layers. Save the editable scene before changing colors in that version.

1. Choose **Game · WASD** and click **W**. The first selector shows the selected keys. The second shows the highest visible layer for that key. Choose **WASD** in the group selector to select all four keys. Ctrl or Cmd adds or removes individual keys. Shift selects a range in physical row order.
2. To recolor the whole layer, choose a swatch or a custom color. This changes its first color and preserves the effect and its keys. To fix just one key above the effect, select the key, click **Pin color**, then choose the new color. Pinning adds a solid layer and leaves the layers below intact. If a group has no matching visible layer, the second selector shows **For pinning**. Pick a color and pin it, or select a specific layer to edit. In an empty scene the selector shows **New layer**.
3. Open **Layers** to select a layer's keys or replace its membership with the current selection. The last layer drawn is first in the selector. Move it up or down, turn it off, rename it or adjust opacity. Choose a solid color, gradient, wave, breathing or rain. A scene holds up to 16 layers. The period is 250 ms to 60 s. **Quiet hours** can cross midnight.
4. Use the curved arrows, Ctrl+Z and Ctrl+Shift+Z to undo and redo up to 32 scene edits. On macOS use Cmd. Text fields keep their editing shortcuts. While PC playback is on, edits to the playing scene also update the keyboard.

### Paint, sample and organize

- Drag a rectangle in **Layers → Select**. **Add** and **Remove** change the keys in the active lighting layer. One drag makes one entry in scene history. **Duplicate** places a copy above the selected layer.
- To copy the color of Shift to the WASD layer, click W, then the eyedropper and Shift on the diagram. W stays selected. Esc cancels the eyedropper. To sample just one key without recoloring the layer, pin that key first. At zero brightness there is no color to sample.
- The palette icon opens HEX entry and the six most recent colors. Enter six digits, for example `#32D1BF`. The eyedropper accounts for brightness. Different source colors can give the same displayed value after dimming.
- The timer opens the preview timeline. Scrub within the current cycle to pause the preview. **Rewind** goes to the start. **Selected layer and base only** isolates a layer, even if it is turned off. This affects the preview and **Visible frame** export. Scene files always keep all layers. Leave this view before streaming.
- Under **Blending and effect options**, choose Normal, Additive, Multiply or Screen. A gradient accepts up to three intermediate colors. Adjust the wave direction and phase, rain lanes and trail length, or breathing attack and hold. Release uses the rest of the cycle. Changing the effect clears its extra options and keeps the blend mode.
- In **Library**, save up to 16 groups and 12 scenes. A name must be unique within its list and fit in 48 UTF-8 bytes. Starred scenes come first. Select a saved scene to compare all 82 colors with the current frame at the same time. Click **Open in editor** to replace the current scene. You can undo that edit.

Ordinary scenes use format 2. Advanced parameters require format 3. Both can be opened in this version. Static palettes keep format 1. Each scene file is limited to 64 KiB.

### Preview Fn

With playback stopped, click **Preview Fn**. The base is layer 0. Layer 1 starts selected. Combine keymap layers 1–5 to try other assignments. The highest selected layer with an explicit assignment wins. Transparent keys inherit, blocked keys go dark and keys inherited from the base keep a dim version of the scene. Cyan indicates system and media controls, magenta indicates RGB and white indicates other assignments. Hover to see the source layer and action.

This view uses the edited keymap. It does not evaluate macro output or listen for physical key events. It is local and is excluded from saved scenes. Click **Hide Fn** before starting playback. Automatic switching needs future firmware support.

### Files

| Option | Contents |
| --- | --- |
| Scene with effects | Editable base, layers, timing and quiet hours |
| Base colors only | Colors beneath the layers and the base brightness. The base can be black even in a bright scene. |
| Visible frame | One static palette after effects, brightness and any Fn preview. Open it as **Base colors only**. |
| Direct in RAM | The last palette read from a verified keyboard. Applying it requires a separate action on that connection. |

Save to a new name. The file must match the AK820 LED map. Stop playback to import. Review the changed colors, layer count, brightness and quiet hours before replacing a scene. Loading a palette removes the effect layers. An existing night limit stays enabled by default. Clear **Keep quiet hours** to reproduce a snapshot without dimming it again. Opening a file sends no colors to the keyboard.

## Apps and games

1. Set the everyday scene in **Scenes**. In **Apps**, select a program or enter its process name, for example `game.exe`. If several Linux apps share an executable, select the entry with the corresponding app ID or window class.
2. Select **Game · WASD** and click **Assign**. The preset highlights WASD, arrows, modifiers and Space. For a custom scene, choose **From editor** or select a snapshot from **Library**. The rule stores an independent copy. Before deleting a library scene, review the matching desktop and app copies. They remain available after deletion. Save the assignment again to replace that snapshot after editing.
3. Compare **In the app** and **Desktop**. With a verified device, click **Start**, then switch to the assigned window. Switching away or closing it returns to the ordinary desktop scene. A missing or ambiguous match uses the same fallback.

Up to 16 applications can be assigned. Rules are local and identify the program without storing window titles. The same procedure works with an editor or browser. It needs no game plug-in and reads no in-game events. The desktop brightness and quiet-hours limits still apply.

On GNOME Wayland, automatic switching needs the Entropy extension. Open **Set up GNOME** in **Apps**. The extension lets other apps on your session bus read the titles, application IDs and process IDs of open windows, including windows in the background. To allow this, choose **Install and enable**. Sign out and back in if prompted. Editing scenes and using the input language indicator do not require the extension.

If user extensions are off, allow them in GNOME Extensions first. You can also disable **Entropy application focus** there. After a GNOME upgrade, repeat setup. For an unmodified installation with the same bundled script, the app updates only the GNOME version in the extension metadata. For a different installation, save any local changes before removing the old copy in GNOME Extensions and repeating setup. This also affects Entropy if it uses the same extension. You can also check and install the extension through [MCP](MCP.md#desktop-controls).

## Music

Choose Spectrum, Pulse or Bass and a single color, Aurora, Fire or Ice. Start with the test signal. Lower smoothing for sharper beats and adjust sensitivity or use auto gain. Selecting the page does not capture sound. To use live audio, select system audio and click **Start**. **Stop** ends capture. Changing colors does not require restarting the audio source.

The bundled [CAVA helper](THIRD-PARTY-AUDIO.md) supplies 16 levels from the playback device. Audio is neither stored nor uploaded. If levels stop arriving, check the selected output and system permission. A missing helper or failed source stops playback.

## OpenRGB

Click **Receive colors**, then point an OpenRGB SDK client on this computer to `127.0.0.1` and the displayed port, normally `6742`. Choose another free port from 1024 through 65535 if necessary. Only start the listener when local programs can be trusted. The endpoint accepts one client without authentication. **Stop** closes the port.

The bridge supports the SDK v0/v1 lighting subset and negotiates up to v1. The client sees one 82-LED controller and one matrix zone. It can change the entire keyboard, the zone or a single LED. In the demo, **Send color** and individual clicks emulate these actions locally.

## What stays on the keyboard

Built-in effects run on the keyboard. In the 0.7.0-beta.1 editor, they preview immediately; **Save to keyboard** stores the selected mode and its parameters after unlock and readback. Host scenes, app rules, music and OpenRGB are separate computer-side features and do not become saved keyboard settings. The keyboard can keep Direct mode but loses its per-key palette when power is removed. Save a palette or a scene on the computer to reuse the colors.

Scene playback needs the application. **Stop** ends the stream and can leave the last frame visible. **Stop and restore effect** returns to the preceding built-in effect when it can be verified on the same connection. No automatic restore follows a fault or disconnect.

The OS light can follow input language changes during playback. It updates between complete frames on the same connection. Changing the built-in effect during a language check waits for that check to finish.

One source owns playback. Brightness is capped at 160. The sender keeps only the latest frame, with at least 100 ms between scheduled frames. Each complete Direct frame uses eleven chunks, one commit and a readback check. This limit describes the sender. [Status](STATUS.md) records what has actually been tested. [MCP](MCP.md) uses the same models, limits and device checks.
