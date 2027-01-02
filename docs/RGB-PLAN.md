[Русский перевод](ru/RGB-PLAN.md)

# Lighting

This guide describes the native lighting editor on `desktop-dev`. It does not change the published
0.2.0-beta.1 guide or its behavior: that release keeps its earlier RGB page and color controls. The
0.2.0-beta.1 editor remains pinned to the exact 0.7.0-beta.1 Main image. Current source and
[status](STATUS.md) describe development checks; they do not establish physical keyboard behavior.

Open **Lighting** from the app navigation. The page has **Built-in**, **Scenes**, **Music**,
**OpenRGB**, and **Apps**. At a narrow window or high display zoom, use the section menu beside the
breadcrumb. The breadcrumb shows the current section, scene, layer or detail page. Its status says
where the changes live and whether the preview is simulated. The question-mark button opens lighting
help. Icon-only controls have hover labels; use those labels to identify actions.

For 0.7.0-beta.1, the diagram shows the 82 keyboard LEDs in physical positions. The knob has no LED.
The demo uses an on-screen keyboard, test audio, simulated app focus and local frames. It does not
capture audio or open the OpenRGB port. Demo edits exist in memory only until exit; export a scene
or app settings file to keep them.

## Built-in

Choose **Built-in**, turn on the light, then select a supported mode: **Per key**, **Solid color**,
**Breathing**, **Color cycle**, **Rainbow wave**, or **On keypress**. The visible controls depend on
that effect. **On keypress** is a preview; clicking the diagram simulates input and does not record
typing. A built-in effect is saved to the keyboard only with the separate save action after unlock
and readback. Scenes and host playback are separate from these keyboard settings.

## Scenes

Choose **Scenes** and select a starting scene, such as **Game · WASD**, **Polar Night**, **Reading
Room**, or **Music + OpenRGB** (**Studio** in the source). The first two named ambience scenes are
local examples. **Music + OpenRGB** needs those live sources when played; its name does not start
either one. In the editor, click keys or choose a group. Ctrl/Cmd adds or removes individual keys;
Shift selects a physical range.

The color target selector chooses the selected key's top visible layer. A group selects a layer only
when its key mask matches the whole group. If there is no match, the color is prepared for a new
pin; choose a specific layer to edit it instead. A swatch changes the target layer's color and keeps
its effect and membership.

Use **Pin color** to add a solid layer above the existing layers. Use **Paint base…** to change the
base colors and remove the selected keys from layer masks. Review its confirmation: it lists
affected layers and keys before applying. These actions have different results; the base is
underneath every layer. Undo restores either edit.

Open **Layers** to select, add, duplicate, reorder, rename, hide or adjust opacity. In **Select**,
drag a rectangle around keys; **Add** and **Remove** change the active layer membership. A drag is
one undoable edit. A scene supports up to 16 layers. Each layer can use a solid color, gradient,
wave, breathing, rain or OpenRGB input. Choose a blend mode under **Blending and effect options**.
Gradients support up to three intermediate colors. Wave direction and phase, rain lanes and trail,
and breathing attack and hold are adjustable. Changing an effect clears its extra options and keeps
the blend mode. Layer periods range from 250 ms to 60 s. **Quiet hours** can cross midnight.

The icon shortcuts beside the color controls include the eyedropper, palette/HEX entry, timeline,
undo and redo. The eyedropper samples the visible frame after brightness; it is unavailable at zero
brightness. The timer opens the preview timeline. Scrub within a cycle or rewind; **Selected layer
and base only** isolates one layer for preview and visible-frame export. It does not remove layers
from a scene file. Leave solo preview before playback. Undo and redo retain up to 32 scene edits;
text fields keep their editing shortcuts.

## Library and files

**Library** stores up to 16 groups and 12 scenes. Names are unique within each list and limited to
48 UTF-8 bytes. Starred scenes appear first. Compare a saved scene with the editor at the same time,
then choose **Open in editor** to replace the draft; undo can restore it.

The desktop keeps a separate snapshot. An app rule can use a **linked scene** from the library
or keep a copy. Saving changes to a library scene updates the linked apps. Before you save or
delete it, the confirmation lists linked apps separately from matching copies. Deleting a scene
turns the links into independent copies. Existing copies stay the same.

In **Files**, export **Scene with effects**, **Base colors only**, or **Visible frame** to a new
local file. Scene files keep the base, layers, timing and quiet hours; palettes store one frame. A
visible-frame export includes effects, current brightness and live inputs. It can be opened as base
colors. Scene files are limited to 64 KiB and must match the AK820 LED map. Opening a file only
changes the editor after review and confirmation; it does not send colors to the keyboard. Importing
a palette removes effect layers. Review the change summary and whether quiet hours will remain
enabled.

**Direct in RAM** is a separate read/export of the last verified keyboard palette. Applying it
requires a separate action in the same connection and lasts only until disconnect or power loss.
This is not a persistent keyboard-settings backup.

To transfer app preferences, use **Settings → App settings → Export settings** and choose a new
`.entsettings` file. It includes appearance, language, scale, editor preferences, local scenes,
library groups, app rules and music preferences. App rules can contain executable names or paths
that identify programs, so the file may reveal private locations. Store and share it accordingly.
This export is separate from the lighting scene and Direct palette files.

## Apps

Set the everyday scene in **Scenes**. In **Apps**, choose a running program or enter its process
name, choose a scene, then select **Assign** or **Save**. Linux applications with a shared
executable can be distinguished by app ID or window class. You can save up to 16 local rules.
The system can provide window titles during discovery. Lighting rules do not store titles or
use them to match applications. The app does not read in-game events. Switching to an unmatched
window, closing the matched program or losing the foreground match restores the desktop scene. If the system cannot report the active window, rules can still be edited and previewed, but
automatic switching is unavailable.

GNOME Wayland automatic switching requires the Entropy extension. It allows apps on the session bus
to read open-window titles, app IDs and process IDs, including background windows. If user
extensions are disabled, allow them in GNOME Extensions first. Install and enable Entropy only if
that access is acceptable; sign out and back in if prompted. Repeat setup after a GNOME upgrade.
Editing scenes and the input-language indicator do not require the extension.

## Music and OpenRGB

Selecting **Music** or **OpenRGB** does not start a live source. Use the test signal for audio
preview. To capture playback audio, select system audio and start playback. The bundled CAVA helper
reads the selected playback device and supplies 16 levels; audio is not recorded or uploaded. Under
**Sensitivity**, auto gain, sensitivity (1–300%) and smoothing (0–95%) can be adjusted. Lower
smoothing for a sharper response. OpenRGB listens only after **Receive colors** is started. It
supports the OpenRGB SDK v0/v1 lighting subset, negotiates up to v1, and accepts one unauthenticated
local client at `127.0.0.1` on the displayed port, normally `6742`. Choose a free port from 1024
through 65535 if needed. Start the listener only when local programs can be trusted. Stop it to
close the listener.

A scene may combine audio and OpenRGB layers. Before playback, the app asks for confirmation of the
exact inputs it will use. Confirming starts only those sources. The demo uses simulated inputs and
does not request live-source consent. Audio helper failure, missing audio frames, OpenRGB disconnect
or protocol error stops playback; the app does not silently substitute test data. Check the selected
output, system permission, helper and local port before starting again.

## Playback and limits

One source owns keyboard playback. Brightness is capped at 160. The sender retains only the newest
frame and schedules frames at least 100 ms apart. A complete Direct frame uses eleven chunks, one
commit and a readback check. These are sender limits, not measurements of keyboard latency.

**Stop** ends playback and can leave the last frame on the keyboard. **Stop and restore effect** is
a separate explicit action; it restores the prior built-in effect only when it can be verified on
the same connection. A fault or disconnect stops playback without automatic restore or retry.

**Preview Fn** is a local simulation using the edited keymap. It combines keymap layers 1–5, shows
the highest explicit assignment, and does not process macro output or listen for physical key
events. It is not firmware behavior. Automatic Fn switching remains firmware-gated; there is no
public activation for it. Hide the preview before playback.

[Status](STATUS.md) records development verification and its limits. The published 0.2.0-beta.1 image and guide remain distinct from these `desktop-dev` controls.
