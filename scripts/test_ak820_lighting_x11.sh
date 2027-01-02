#!/bin/bash
# Run only inside a disposable desktop with no devices. A fresh Xvfb owns
# the fixture windows. No focus change is sent to the user's display.
set -euo pipefail
runner="${1:?pass the Rust test executable}"
root="$(mktemp -d)"
stage="starting Xvfb"
cleanup_lighting_display() {
    local status=$? pid file
    for pid in "${game:-}" "${desk:-}" "${server:-}"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    done
    wait || true
    if (( status != 0 )); then
        printf 'X11 check failed while %s (exit %d)\n' "$stage" "$status" >&2
        for file in "$root"/{xvfb,game,desk}.log; do
            if [[ -s "$file" ]]; then
                printf '%s\n' "${file##*/}" >&2
                tail -n 12 -- "$file" >&2
            fi
        done
    fi
    if [[ -d "$root" ]]; then
        rm -- "$root"/{xvfb.log,game.log,desk.log} 2>/dev/null || true
        rmdir "$root"
    fi
}
trap cleanup_lighting_display EXIT
# Read Xvfb's readiness line directly. An early exit closes the pipe immediately.
exec 3< <(exec Xvfb -displayfd 1 -screen 0 1280x720x24 -noreset -nolisten tcp 2>"$root/xvfb.log")
server=$!
if ! IFS= read -r -t 30 -u 3 display_number; then
    echo "Xvfb exited or did not report a display within 30 seconds" >&2
    exit 1
fi
exec 3<&-
[[ "$display_number" =~ ^[0-9]+$ ]]
kill -0 "$server"
export DISPLAY=":$display_number"
stage="opening the test windows"
xmessage -name GameView -title "AK_Test_Game_Private" -buttons ok:0 -geometry 470x150+30+40 Game >"$root/game.log" 2>&1 &
game=$!
xmessage -name EditorView -title "AK_Test_Desk_Private" -buttons ok:0 -geometry 470x150+530+40 Editor >"$root/desk.log" 2>&1 &
desk=$!
stage="waiting for the game window"
AK820_XVFB_GAME="$(timeout 20 xdotool search --onlyvisible --sync --name '^AK_Test_Game_Private$' | tail -1)"
stage="waiting for the editor window"
AK820_XVFB_EDITOR="$(timeout 20 xdotool search --onlyvisible --sync --name '^AK_Test_Desk_Private$' | tail -1)"
export AK820_XVFB_GAME AK820_XVFB_EDITOR
stage="setting the test window classes"
xdotool set_window --class GameExample --classname GameExample "$AK820_XVFB_GAME"
xdotool set_window --class DeskExample --classname DeskExample "$AK820_XVFB_EDITOR"
stage="checking lighting after focus changes"
result="$("$runner" --ignored --test-threads=1 --exact app_discovery::tests::lighting_follows_x11_focus_and_returns_to_the_same_desktop_scene)" || {
    printf '%s\n' "$result" >&2
    exit 1
}
printf '%s\n' "$result"
[[ "$result" == *"test result: ok. 1 passed;"* ]]

if [[ -n "${2:-}" ]]; then
    # Change XKB state only on the nested X server created here.
    stage="checking input languages through MCP"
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
    with patch.dict(os.environ, {"HOME": home, "TMPDIR": home, "XDG_DATA_HOME": home, "XDG_CONFIG_HOME": home,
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
            initial = call(client, "ak820_preferences", "read")
            supported = initial["sync_caps_word_supported"]
            assert type(supported) is bool and initial["sync_caps_word"] is False
            changed = call(client, "ak820_preferences", "set", revision=initial["revision"],
                           indicator_enabled=True, indicator_english="off", indicator_russian="breathing")

            def verify(language, mode, *, enabled=True, sync=False):
                result = call(client, "ak820_preferences", "input_language")
                assert result == {"language": language, "available": language is not None, "mode": mode,
                                  "enabled": enabled, "synthetic": False, "sync_caps_word": sync,
                                  "sync_caps_word_supported": supported}, result
                assert result["sync_caps_word"] is sync and result["sync_caps_word_supported"] is supported

            for index, language, mode in [(0, "en", "off"), (1, "ru", "breathing"), (0, "en", "off")]:
                assert x11.XkbLockGroup(display, 0x100, index) == 1
                x11.XSync(display, 0)
                verify(language, mode)
            subprocess.run(["setxkbmap", "-layout", "ru,us"], check=True)
            verify("ru", "breathing")
            subprocess.run(["setxkbmap", "-layout", "de"], check=True)
            verify(None, None)
            if supported:
                # Read only the desktop language. No keyboard session or follow_layout.
                call(client, "ak820_preferences", "set", revision=changed["revision"],
                     indicator_enabled=False, sync_caps_word=True)
                verify(None, "normal", enabled=False, sync=True)
                subprocess.run(["setxkbmap", "-layout", "ru"], check=True)
                verify("ru", "normal", enabled=False, sync=True)
        finally:
            client.close()
            x11.XCloseDisplay(display)
        # Verify the separate tester on this session only. The client can
        # start and stop the window but never receives input from it.
        import time
        os.environ.pop("WAYLAND_DISPLAY", None)
        os.environ["WINIT_UNIX_BACKEND"] = "x11"
        subprocess.run(["setxkbmap", "-layout", "us"], check=True)
        for version, language in zip(VERSIONS, ("english", "russian"), strict=True):
            client = Client(Path(sys.argv[1]).resolve(strict=True), version, backend="hid", access="control")
            try:
                def action(name, error=None, **values):
                    operation = call(client, "ak820_application", name, **values)["operation_id"]
                    end = time.monotonic() + 25
                    while time.monotonic() < end:
                        status = call(client, "ak820_operation", "status", operation_id=operation)
                        if status["state"] == "running":
                            time.sleep(0.025)
                            continue
                        report = call(client, "ak820_application", "report", operation_id=operation)
                        assert report["operation"]["stage"] == "key_tester"
                        assert operation not in str(report) and "AK_Test_" not in str(report)
                        result = status["result"]
                        assert result["evidence"] == "local_application"
                        assert result["verification"]["setters_sent"] == 0
                        if error:
                            assert result["error"]["code"] == error, result
                            return
                        assert status["state"] == "completed", result
                        assert result["data"] == {"window_open": name == "open_key_tester",
                                                  "synthetic": False, "input_exposed": False}
                        return
                    raise AssertionError("Tester did not finish in time")

                action("open_key_tester", confirm_open_window=True, language=language)
                window = subprocess.check_output(["xdotool", "search", "--onlyvisible", "--sync",
                                                  "--name", "^AK820"], timeout=8, text=True).splitlines()
                assert len(window) == 1
                window_id = window[0]
                before = call(client, "ak820_application", "report")
                subprocess.run(["xdotool", "windowfocus", "--sync", window_id, "key", "--window",
                                window_id, "ctrl+q", "F1", "a"], check=True, timeout=5)
                assert call(client, "ak820_application", "report") == before
                action("open_key_tester", "OPERATION_BUSY", confirm_open_window=True)
                roots = list(Path(home).glob("ak820-test-window-*"))
                assert len(roots) == 1 and len(list(roots[0].glob("ak-configurator-offline-*"))) == 1
                action("close_key_tester")
                assert not roots[0].exists()
                assert subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^AK820"],
                                      capture_output=True, timeout=4).returncode == 1
                action("open_key_tester", confirm_open_window=True, language=language)
                assert len(list(Path(home).glob("ak820-test-window-*"))) == 1
            finally:
                client.close()
            assert not list(Path(home).glob("ak820-test-window-*"))
            assert not list(Path(home).glob("ak-configurator-offline-*"))
            assert subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^AK820"],
                                  capture_output=True, timeout=4).returncode == 1
            print("Isolated MCP key tester, redacted report, explicit close and EOF passed", version)
print("MCP XKB input language passed on the disposable X server")
PY
fi
