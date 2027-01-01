[Русский](ru/RGB-PLAN.md)

# Lighting

Open **Config → RGB**. For 0.7.0-beta.1, the editor shows all 82 keyboard LEDs in their physical positions. The knob has no LED. Try the five tabs in the demo before connecting a keyboard. The demo uses an on-screen keyboard, a test signal, simulated apps and local color changes. It never starts capture or listens on a port.

## Built-in

Turn on the light, then choose Per key, Solid color, Breathing, Color cycle, Rainbow wave or On keypress. The page shows the controls relevant to the effect. Try **On keypress** by clicking the keyboard diagram. The preview uses the configured fade time and simulates the effect on screen. It does not record typing.

## Scenes

- Start from Aurora, Sunset, Tide, Rain or Game · WASD. Click a key, hold Ctrl or Cmd to add individual keys, or hold Shift to select a range. You can also choose a group. Pick a swatch or a custom color.
- Painting fixes the selected keys at that color and removes them from moving layers. Existing colors on the other keys remain. Undo and redo keep up to 32 changes.
- Open **Layers** for solid color, gradient, wave, breathing or rain on selected keys. Each scene can contain 16 layers. The period is 250 ms to 60 s. **Quiet hours** lowers the brightness limit for an interval that can cross midnight.
- Use **Files** to exchange a scene or a single palette. A scene includes layers, timing and quiet hours. A palette contains one set of colors. Loading a palette as a scene replaces its layers. Use a new filename to save. Files must identify the current AK820 LED map.

## Apps and games

1. Set the everyday scene in **Scenes**. In **Apps**, select a program or enter its process name, for example `game.exe`. If several Linux apps share an executable, select the entry with the corresponding app ID or window class.
2. Select **Game · WASD** and click **Assign**. The preset highlights WASD, arrows, modifiers and Space. Alternatively, choose **From editor** to store a snapshot of a custom scene. Save the assignment again to replace that snapshot after editing.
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
