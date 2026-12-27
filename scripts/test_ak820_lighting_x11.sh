#!/bin/bash
# Run only inside a disposable desktop with no devices. A fresh Xvfb owns
# the fixture windows. No focus change is sent to the user's display.
set -euo pipefail
runner="${1:?pass the Rust test executable}"
root="$(mktemp -d)"
cleanup_lighting_display() {
    for pid in "${game:-}" "${desk:-}" "${server:-}"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    done
    wait || true
    if [[ -d "$root" ]]; then
        rm -- "$root"/{display,xvfb.log,game.log,desk.log} 2>/dev/null || true
        rmdir "$root"
    fi
}
trap cleanup_lighting_display EXIT
Xvfb -displayfd 3 -screen 0 1280x720x24 -noreset -nolisten tcp 3>"$root/display" >"$root/xvfb.log" 2>&1 &
server=$!
for ((i=0;i<100;i++)); do
    if [[ -s "$root/display" ]]; then break; fi
    sleep 0.05
done
display_number="$(cat "$root/display")"
[[ "$display_number" =~ ^[0-9]+$ ]]
export DISPLAY=":$display_number"
xmessage -name GameView -title "AK_Test_Game_Private" -buttons ok:0 -geometry 470x150+30+40 Game >"$root/game.log" 2>&1 &
game=$!
xmessage -name EditorView -title "AK_Test_Desk_Private" -buttons ok:0 -geometry 470x150+530+40 Editor >"$root/desk.log" 2>&1 &
desk=$!
AK820_XVFB_GAME="$(timeout 5 xdotool search --onlyvisible --sync --name '^AK_Test_Game_Private$' | tail -1)"
AK820_XVFB_EDITOR="$(timeout 5 xdotool search --onlyvisible --sync --name '^AK_Test_Desk_Private$' | tail -1)"
export AK820_XVFB_GAME AK820_XVFB_EDITOR
xdotool set_window --class GameExample --classname GameExample "$AK820_XVFB_GAME"
xdotool set_window --class DeskExample --classname DeskExample "$AK820_XVFB_EDITOR"
result="$("$runner" --ignored --test-threads=1 --exact app_discovery::tests::lighting_follows_x11_focus_and_returns_to_the_same_desktop_scene)" || {
    printf '%s\n' "$result" >&2
    exit 1
}
printf '%s\n' "$result"
[[ "$result" == *"test result: ok. 1 passed;"* ]]

if [[ -n "${2:-}" ]]; then
    # Change XKB state only on the nested X server created here.
    kill -0 "$server"
    script_dir="$(cd -- "$(dirname -- "$0")" && pwd)"
    PYTHONPATH="$script_dir" python3 -B - "$2" <<'PY'
import ctypes
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch

from test_mcp_desktop import Client, VERSIONS, call

with tempfile.TemporaryDirectory() as home:
    with patch.dict(os.environ, {"HOME": home, "XDG_DATA_HOME": home, "XDG_CONFIG_HOME": home,
                                "XDG_CACHE_HOME": home, "XDG_RUNTIME_DIR": home,
                                "XDG_STATE_HOME": home, "XDG_SESSION_TYPE": "x11",
                                "DBUS_SESSION_BUS_ADDRESS": "unix:path=/nonexistent-ak820-test-bus",
                                "WAYLAND_DISPLAY": ""}):
        subprocess.run(["setxkbmap", "-layout", "us,ru"], check=True)
        client = Client(Path(sys.argv[1]).resolve(strict=True), VERSIONS[0], backend="hid", access="control")
        x11 = ctypes.CDLL("libX11.so.6")
        x11.XOpenDisplay.restype = ctypes.c_void_p
        display = ctypes.c_void_p(x11.XOpenDisplay(None))
        assert display
        try:
            revision = call(client, "ak820_preferences", "read")["revision"]
            call(client, "ak820_preferences", "set", revision=revision, indicator_enabled=True,
                 indicator_english="off", indicator_russian="breathing")
            def verify(language, mode):
                result = call(client, "ak820_preferences", "input_language")
                assert result == {"language": language, "available": language is not None, "mode": mode,
                                  "enabled": True, "synthetic": False}, result
            for index, language, mode in [(0, "en", "off"), (1, "ru", "breathing"), (0, "en", "off")]:
                assert x11.XkbLockGroup(display, 0x100, index) == 1
                x11.XSync(display, 0)
                verify(language, mode)
            subprocess.run(["setxkbmap", "-layout", "ru,us"], check=True)
            verify("ru", "breathing")
            subprocess.run(["setxkbmap", "-layout", "de"], check=True)
            verify(None, None)
        finally:
            client.close()
            x11.XCloseDisplay(display)
print("MCP XKB input language passed on the disposable X server")
PY
fi
