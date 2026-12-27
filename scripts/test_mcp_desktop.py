#!/usr/bin/env python3
"""Check restart and revision handling in a disposable Linux preferences directory.

No keyboard operations are sent. The test uses only local desktop preferences and lighting.
"""
import argparse
import json
import os
from pathlib import Path
import sys
import tempfile
from unittest.mock import patch

from test_mcp_stdio import Client, VERSIONS


def call(client, tool, action, error=None, **values):
    reply = client.request("tools/call", {"name": tool, "arguments": {"action": action, **values}})
    envelope = reply["structuredContent"]
    assert envelope["backend"] == "hid" and envelope["verification"]["setters_sent"] == 0
    if error:
        assert reply["isError"] and envelope["error"]["code"] == error, envelope.get("error")
        return
    assert not reply.get("isError"), envelope.get("error")
    return envelope["data"]


def check_indicator_reply(reply, indicator, code):
    mode = {"en": indicator["english"], "ru": indicator["russian"]}.get(code)
    expected = {"language": code, "available": code is not None, "synthetic": False,
                "enabled": indicator["enabled"], "mode": mode if indicator["enabled"] else "normal"}
    if any(reply[key] != value for key, value in expected.items()):
        raise AssertionError(f"Expected {expected}, received {reply}")


def exercise(binary):
    settings = "ak820_preferences"
    lighting = "ak820_lighting"
    first = Client(binary, VERSIONS[0], backend="hid", access="control")
    try:
        local = "ak820_backup"
        assert call(first, local, "list") == {"backups": [], "update_copies": []}
        call(first, local, "list", "INVALID_ARGUMENT", device_session_id="incomplete")
        call(first, local, "list", "INVALID_ARGUMENT", session_generation=1)
        call(first, local, "list", "INVALID_ARGUMENT", path="/ignored")
        call(first, local, "list", "SESSION_STALE", device_session_id="expired", session_generation=99)
        call(first, local, "inspect", "BACKUP_UNAVAILABLE", backup_id="a" * 64)
        call(first, local, "delete", "INVALID_ARGUMENT", backup_id="a" * 64, confirm_delete=False)
        call(first, local, "delete", "BACKUP_UNAVAILABLE", backup_id="a" * 64, confirm_delete=True)
        call(first, local, "create", "INVALID_ARGUMENT")
        initial = call(first, settings, "read")
        loaded = call(first, lighting, "load_desktop", revision=0)
        assert loaded["preferences_revision"] == initial["revision"] and loaded["app_count"] == 0
        changed = call(first, settings, "set", revision=initial["revision"], language="russian",
                       theme="system", accent="rose", guided_settings_enabled=False,
                       key_legend_layout={"layout":"ru", "order":"english_first"},
                       indicator_enabled=True, indicator_english="off", indicator_russian="breathing")
        call(first, lighting, "set_preset", revision=1, preset="tide")
        call(first, lighting, "bind_app", revision=2, executable="example.exe", preset="game")
        call(first, lighting, "save_desktop", "INVALID_LIGHTING", revision=3,
             preferences_revision=initial["revision"])
        saved = call(first, lighting, "save_desktop", revision=3,
                     preferences_revision=changed["revision"], music={"colors": "ice", "display": "pulse"})
        assert saved["saved"]
        expected = call(first, lighting, "read")["preset"]
    finally:
        first.close()

    second = Client(binary, VERSIONS[1], backend="hid")
    try:
        reloaded = call(second, lighting, "load_desktop", revision=0)
        assert reloaded["preferences_revision"] == saved["preferences_revision"]
        assert reloaded["music"]["display"] == "pulse" and reloaded["music"]["colors"] == "ice"
        assert call(second, lighting, "read")["preset"] == expected
        assert call(second, lighting, "apps")["apps"] == [{"index": 0, "executable": "example.exe", "preset": "game"}]
        prefs = call(second, settings, "read")
        assert prefs["indicator"]["russian"] == "breathing" and prefs["theme"] == "system"
        assert not prefs["guided_settings_enabled"] and prefs["accent"] == "rose"
        assert prefs["key_legend_layout"] == {"layout":"ru", "order":"english_first"}
        startup = call(second, "ak820_startup", "read")
        assert startup["revision"] == prefs["revision"] and not startup["preferred_device_set"]
        call(second, lighting, "save_desktop", "authorization_denied", revision=1,
             preferences_revision=saved["preferences_revision"])
    finally:
        second.close()
    print("MCP desktop scene, app, music and language indicator persisted across two processes")


def exercise_linux_startup(binary, root):
    """Check the real .desktop writer under this test's temporary XDG root."""
    assert sys.platform.startswith("linux") and Path(os.environ["XDG_CONFIG_HOME"]) == root
    folder = root / "autostart"
    folder.mkdir()
    other = folder / "entropy.desktop"
    other.write_text("unchanged")
    entry = folder / "ak-configurator.desktop"
    image = root / "AK Configurator 100%.AppImage"
    with patch.dict(os.environ, {"APPIMAGE": str(image)}):
        client = Client(binary, VERSIONS[0], backend="hid", access="control")
        try:
            settings = call(client, "ak820_startup", "read")
            assert not settings["launch_at_startup"]
            for enabled, minimized in [(True, False), (True, True), (False, False)]:
                settings = call(client, "ak820_startup", "set_launch", revision=settings["revision"],
                                launch_at_startup=enabled, launch_minimized=minimized)
                assert settings["launch_at_startup"] == enabled
                assert settings["launch_minimized"] == minimized
                assert other.read_text() == "unchanged"
                if enabled:
                    command = 'Exec="' + str(image).replace("%", "%%") + '"'
                    if minimized:
                        command += " --minimized"
                    assert [line for line in entry.read_text().splitlines() if line.startswith("Exec=")] == [command]
                else:
                    assert not entry.exists()
            assert list(folder.iterdir()) == [other]
        finally:
            client.close()
    print("MCP startup created, changed and removed only the test AK Configurator login entry")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    binary = parser.parse_args().binary.resolve(strict=True)
    if not sys.platform.startswith("linux"):
        parser.error("this test uses Linux XDG isolation")
    with tempfile.TemporaryDirectory(prefix="ak820-mcp-prefs-") as directory:
        root = Path(directory)
        with patch.dict(os.environ, {"HOME": directory, "XDG_CONFIG_HOME": directory,
                                    "XDG_RUNTIME_DIR": directory, "XDG_DATA_HOME": directory,
                                    "XDG_CACHE_HOME": directory, "XDG_STATE_HOME": directory}):
            exercise(binary)
            exercise_linux_startup(binary, root)
        files = list(root.rglob("app_settings.json"))
        assert len(files) == 1
        data = json.loads(files[0].read_text())
        assert data["ak820_music"]["colors"] == "ice" and "example.exe" in json.dumps(data["ak820_lighting"])
        # A previous desktop version may not have saved all newer optional preferences.
        for key in ("ak820_release_observation", "ak820_os_indicator", "reduce_guided_motion"):
            data.pop(key, None)
        data["future_setting"] = {"color": "teal"}
        files[0].write_text(json.dumps(data))
        with patch.dict(os.environ, {"HOME": directory, "XDG_CONFIG_HOME": directory,
                                    "XDG_RUNTIME_DIR": directory, "XDG_DATA_HOME": directory,
                                    "XDG_CACHE_HOME": directory, "XDG_STATE_HOME": directory}):
            client = Client(binary, VERSIONS[0], backend="hid", access="control")
            try:
                current = call(client, "ak820_preferences", "read")
                assert current["indicator"] == {"enabled": False, "english": "off", "russian": "on"}
                assert call(client, "ak820_lighting", "load_desktop", revision=0)["app_count"] == 1
                call(client, "ak820_preferences", "set", revision=current["revision"],
                     indicator_enabled=True, indicator_russian="breathing")
            finally:
                client.close()
        saved = json.loads(files[0].read_text())
        assert saved["future_setting"] == data["future_setting"]
        assert saved["ak820_os_indicator"]["layouts"] == {"en": "off", "ru": "breathing"}
        assert "ak820_release_observation" not in saved


if __name__ == "__main__":
    main()
