#!/usr/bin/env python3
"""Exercise the production MCP file dialogs with a disposable Linux desktop portal."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

from test_mcp_stdio import Client, VERSIONS

DESTINATION = "org.freedesktop.portal.Desktop"
INTERFACE = "org.freedesktop.portal.FileChooser"
PORTAL = "/org/freedesktop/portal/desktop"
PREFERENCES = "ak820_preferences"
XML = f"""<node><interface name="{INTERFACE}">
    <property name="version" type="u" access="read"/>
    <method name="OpenFile">
      <arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="a{{sv}}" direction="in"/><arg type="o" direction="out"/>
    </method>
    <method name="SaveFile">
      <arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="a{{sv}}" direction="in"/><arg type="o" direction="out"/>
    </method>
</interface></node>"""


class Portal:
    def __init__(self, root):
        # Never publish a portal to an inherited login session.
        if not os.environ["DBUS_SESSION_BUS_ADDRESS"].startswith(f"unix:path={root}/bus,"):
            raise RuntimeError("The test requires its own private session bus")
        from gi.repository import Gio, GLib

        self.glib = GLib
        self.loop = GLib.MainLoop()
        self.thread = threading.Thread(target=self.loop.run, daemon=True)
        self.selection = None
        self.before_reply = None
        self.requests = []
        self.info = Gio.DBusNodeInfo.new_for_xml(XML)
        self.connection = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.registration = self.connection.register_object(
            PORTAL, self.info.interfaces[0], self.handle,
            lambda *_: GLib.Variant("u", 4), None)
        owner = self.connection.call_sync(
            "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
            GLib.Variant("(su)", (DESTINATION, 4)), GLib.VariantType.new("(u)"),
            Gio.DBusCallFlags.NONE, 3000, None)
        assert owner.unpack() == (1,)
        self.thread.start()

    def handle(self, connection, sender, path, interface, method, params, invocation):
        options = params.unpack()[2]
        token = options["handle_token"]
        request = f"{PORTAL}/request/{sender[1:].replace('.', '_')}/{token}"
        self.requests.append((method, options.get("directory", False)))
        if self.before_reply:
            self.before_reply()
        selection = self.selection
        invocation.return_value(self.glib.Variant("(o)", (request,)))

        def reply():
            results = {} if selection is None else {"uris": self.glib.Variant("as", [selection.as_uri()])}
            connection.emit_signal(sender, request, "org.freedesktop.portal.Request", "Response",
                                   self.glib.Variant("(ua{sv})", (int(selection is None), results)))
            return False

        self.glib.idle_add(reply)

    def close(self):
        self.loop.quit()
        self.thread.join(timeout=3)
        assert not self.thread.is_alive()
        self.connection.unregister_object(self.registration)


def resolve(client, request, expected=None):
    operation = request["data"]["operation_id"]
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        status = client.tool("ak820_operation", {"action": "status", "operation_id": operation})["data"]
        if status["state"] == "running":
            time.sleep(0.01)
            continue
        result = status["result"]
        assert result["evidence"] == "local_preferences"
        assert not result["verification"]["setters_sent"]
        assert "private" not in json.dumps(result) and ".entsettings" not in json.dumps(result["data"])
        if expected:
            assert result["error"]["code"] == expected, result
        else:
            assert status["state"] == "completed" and not result["error"], result
        return result["data"]
    raise AssertionError("The settings dialog did not complete")


def exercise(binary, version, root, portal):
    client = Client(binary, version, backend="hid", access="control")

    def read():
        return client.tool(PREFERENCES, {"action": "read"})["data"]

    def change(**updates):
        return client.tool(PREFERENCES, {"action": "set", "revision": read()["revision"], **updates})["data"]

    def dialog(action, selection, error=None):
        portal.selection = selection
        count = len(portal.requests)
        flag = "confirm_folder_dialog" if action == "choose_backup_folder" else "confirm_file_dialog"
        pending = client.tool(PREFERENCES, {"action": action, "revision": read()["revision"], flag: True})
        result = resolve(client, pending, error)
        assert portal.requests[count:] == [("SaveFile" if action == "export" else "OpenFile",
                                            action == "choose_backup_folder")]
        return result

    def interrupt(path, *, eof):
        # Hold the reply while the client cancels. Answering the chooser
        # afterwards must never write the selected file.
        arrived = threading.Event()
        release = threading.Event()

        def hold():
            arrived.set()
            assert release.wait(15)

        portal.before_reply = hold
        portal.selection = path
        pending = client.tool(PREFERENCES, {"action": "export", "revision": read()["revision"],
                                             "confirm_file_dialog": True})
        try:
            assert arrived.wait(5)
            if eof:
                client.close()
            else:
                status = client.tool("ak820_operation", {"action": "cancel",
                                     "operation_id": pending["data"]["operation_id"]})["data"]
                assert status["cancel_requested"]
                resolve(client, pending, "CANCELLED")
        finally:
            portal.before_reply = None
            release.set()
        assert not path.exists()

    try:
        file = root / f"private-{version}-тест.entsettings"
        folder = root / f"private-backups-{version}"
        folder.mkdir()
        original = change(language="russian", theme="dark", diagnostics_enabled=False)
        assert dialog("export", None) == {"cancelled": True, "synthetic": False}
        assert dialog("export", file) == {"cancelled": False, "synthetic": False,
                                          "backup_created": False, "revision": original["revision"]}
        exported = file.read_bytes()
        assert "diagnostics_enabled" not in json.loads(exported)["settings"]
        change(language="english", theme="light")
        dialog("export", file, "PREFERENCES_UNAVAILABLE")
        assert file.read_bytes() == exported
        folder_result = dialog("choose_backup_folder", folder)
        assert folder_result["custom"] and "private" not in json.dumps(folder_result)
        modified = read()
        assert dialog("import", None)["cancelled"]
        assert read() == modified
        (prefs,) = root.rglob("app_settings.json")
        directory = prefs.parent / "backups"
        previous = set(directory.glob("*.entsettings"))
        malformed = root / f"private-invalid-{version}.entsettings"
        malformed.write_text("{}", encoding="utf-8")
        dialog("import", malformed, "PREFERENCES_UNAVAILABLE")
        assert read() == modified and set(directory.glob("*.entsettings")) == previous

        def concurrent_save():
            local = json.loads(prefs.read_bytes())
            local["future"] = {"private": version}
            prefs.write_text(json.dumps(local), encoding="utf-8")

        portal.before_reply = concurrent_save
        dialog("import", file, "PREFERENCES_UNAVAILABLE")
        portal.before_reply = None
        assert read()["language"] == "english"
        assert set(directory.glob("*.entsettings")) == previous
        result = dialog("import", file)
        restored = read()
        assert result == {"cancelled": False, "synthetic": False, "backup_created": True,
                          "revision": restored["revision"]}
        assert restored["theme"] == "dark" and restored["language"] == "russian"
        local = json.loads(prefs.read_bytes())
        assert local["future"] == {"private": version} and local["ak820_backup_folder"] == str(folder)
        (backup,) = set(directory.glob("*.entsettings")) - previous
        assert "private" not in backup.read_text(encoding="utf-8")
        assert dialog("import", backup)["backup_created"]
        assert read()["theme"] == "light" and read()["language"] == "english"
        interrupt(root / f"private-cancel-{version}.entsettings", eof=False)
        assert read()["language"] == "english"
        interrupt(root / f"private-eof-{version}.entsettings", eof=True)
        print(f"Production MCP preferences and file chooser passed on a private portal ({version})")
    finally:
        client.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--private-root", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    if args.private_root is not None:
        portal = Portal(args.private_root)
        try:
            for version in VERSIONS:
                exercise(binary, version, args.private_root, portal)
        finally:
            portal.close()
        return
    with tempfile.TemporaryDirectory(prefix="ak820-files-", dir="/tmp") as directory:
        root = Path(directory)
        config = root / "bus.conf"
        config.write_text(f"""<busconfig>
          <type>session</type><listen>unix:path={root}/bus</listen><auth>EXTERNAL</auth>
          <policy context="default">
            <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
          </policy>
        </busconfig>""", encoding="utf-8")
        env = {name: directory for name in ("HOME", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME",
                                             "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME")}
        env.update(PATH="/usr/bin:/bin", LANG="C.UTF-8", PYTHONDONTWRITEBYTECODE="1")
        subprocess.run(["dbus-run-session", f"--config-file={config}", "--",
                        sys.executable, "-B", __file__, "--binary", str(binary),
                        "--private-root", directory], env=env, check=True, timeout=60)


if __name__ == "__main__":
    main()
