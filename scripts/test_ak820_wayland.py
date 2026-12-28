#!/usr/bin/env python3
"""Prove native window submission on a private headless Wayland display.

Start only the offline demo, the standalone key tester and read-only MCP.
Layout checks use private IPC fixtures. No X server, device, hardware input,
real user session or desktop extension is required.
"""
import argparse
import contextlib
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import selectors
import socket
import struct
import subprocess
import tempfile
import time
from unittest.mock import patch

from test_mcp_desktop import Client, VERSIONS, call


@contextlib.contextmanager
def process(args, env, **kwargs):
    child = subprocess.Popen(args, env=env, stdout=subprocess.DEVNULL, **kwargs)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
        if child.stderr is not None:
            child.stderr.close()


def wait_for_display(server, path):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if server.poll() is not None:
            raise RuntimeError("The headless compositor stopped before opening its socket")
        with socket.socket(socket.AF_UNIX) as probe:
            probe.settimeout(1)
            try:
                probe.connect(str(path))
                return
            except (FileNotFoundError, ConnectionRefusedError):
                time.sleep(0.05)
    raise TimeoutError("The headless Wayland display did not start")


def verify_frames(child, expected, server):
    # libwayland uses @ or # for object IDs depending on its version.
    # Trace the titled toplevel back to its own wl_surface, excluding
    # decoration and cursor surfaces. Discard all trace data after each run.
    surfaces, roles = {}, {}
    root = None
    attached = False
    commits = 0
    pending = b""
    deadline = time.monotonic() + 30
    with selectors.DefaultSelector() as selector:
        selector.register(child.stderr, selectors.EVENT_READ)
        while selector.select(max(0, deadline - time.monotonic())):
            chunk = os.read(child.stderr.fileno(), 65536)
            if not chunk or time.monotonic() >= deadline:
                break
            lines = (pending + chunk).split(b"\n")
            pending = lines.pop()
            if len(pending) > 1024 * 1024:
                raise RuntimeError("Unexpected Wayland trace line size")
            for raw in lines:
                line = raw.decode("utf-8", errors="replace")
                if match := re.search(r"get_xdg_surface\(new id (xdg_surface[@#]\d+), (wl_surface[@#]\d+)", line):
                    surfaces[match[1]] = match[2]
                elif match := re.search(r"(xdg_surface[@#]\d+)\.get_toplevel\(new id (xdg_toplevel[@#]\d+)", line):
                    roles[match[2]] = match[1]
                elif match := re.search(r'(xdg_toplevel[@#]\d+)\.set_title\("([^"]*)"', line):
                    if expected in match[2]:
                        root = surfaces[roles[match[1]]]
                if not root:
                    continue
                if f"{root}.attach(wl_buffer" in line:
                    attached = True
                elif attached and f"{root}.commit()" in line:
                    commits += 1
                    attached = False
                    if commits == 3:
                        if server.poll() is not None or child.poll() is not None:
                            raise RuntimeError(f"Weston or {expected} exited while drawing the window")
                        return
    raise RuntimeError(
        f"Native {expected} window submitted {commits} buffers, expected at least three "
        f"(Weston exit status {server.poll()}, client exit status {child.poll()})"
    )


def reply_to_query(server, sway, names):
    # The helper may request keyboard metadata only. In particular, do not
    # accept any commands that would change layout or focus.
    header = struct.Struct("=6sII")
    request = header.pack(b"i3-ipc", 0, 100) if sway else b"j/devices"
    with server.accept()[0] as peer:
        peer.settimeout(3)
        assert peer.recv(len(request), socket.MSG_WAITALL) == request
        if sway:
            body = json.dumps([{"type": "keyboard", "xkb_active_layout_name": name}
                               for name in names]).encode()
            peer.sendall(header.pack(b"i3-ipc", len(body), 100) + body)
        else:
            body = {"keyboards": [{"active_keymap": name, "main": True} for name in names]}
            peer.sendall(json.dumps(body).encode())


def check_layout(binary, desktop):
    sway = desktop == "sway"
    with tempfile.TemporaryDirectory(prefix="ak820-ipc-", dir="/tmp") as directory:
        root = Path(directory)
        env = {"HOME": directory, "PATH": os.environ["PATH"], "XDG_RUNTIME_DIR": directory,
               "XDG_CONFIG_HOME": directory, "XDG_DATA_HOME": directory, "XDG_CACHE_HOME": directory,
               "XDG_CURRENT_DESKTOP": desktop, "XDG_SESSION_TYPE": "wayland",
               "DBUS_SESSION_BUS_ADDRESS": f"unix:path={root}/no-bus", "LANG": "C.UTF-8"}
        if "LD_LIBRARY_PATH" in os.environ:
            env["LD_LIBRARY_PATH"] = os.environ["LD_LIBRARY_PATH"]
        if sway:
            path = root / "sway.sock"
            env["SWAYSOCK"] = str(path)
            env["HYPRLAND_INSTANCE_SIGNATURE"] = "stale"
        else:
            path = root / "hypr" / "test_1_2" / ".socket.sock"
            path.parent.mkdir(parents=True)
            env["HYPRLAND_INSTANCE_SIGNATURE"] = "test_1_2"
            env["SWAYSOCK"] = str(root / "stale")

        for version in VERSIONS:
            with patch.dict(os.environ, env, clear=True):
                client = Client(binary, version, backend="hid", access="read-only")
            try:
                with socket.socket(socket.AF_UNIX) as server, ThreadPoolExecutor(max_workers=1) as pool:
                    server.settimeout(5)
                    server.bind(str(path))
                    server.listen()
                    for names, language in [
                        (["English (US)"], "en"), (["Russian"], "ru"), (["German"], None),
                        (["Russian", "English (US)"], None), ([], None), (["English (UK)"], "en"),
                    ]:
                        reply = pool.submit(reply_to_query, server, sway, names)
                        sample = call(client, "ak820_preferences", "input_language")
                        reply.result(timeout=6)
                        assert sample["available"] == (language is not None)
                        assert sample["language"] == language and sample["synthetic"] is False
                path.unlink()
                sample = call(client, "ak820_preferences", "input_language")
                assert not sample["available"] and sample["language"] is None
            finally:
                client.close()
            print(f"{desktop} private layout socket passed for {version}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    binary = parser.parse_args().binary.resolve(strict=True)
    for desktop in ("sway", "Hyprland"):
        check_layout(binary, desktop)
    with tempfile.TemporaryDirectory(prefix="ak820-wayland-") as root:
        env = {key: os.environ[key] for key in ("PATH", "LD_LIBRARY_PATH") if key in os.environ}
        for key in ("HOME", "TMPDIR", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR",
                    "XDG_CACHE_HOME", "XDG_STATE_HOME"):
            env[key] = root
        env.update(LANG="C.UTF-8", XDG_SESSION_TYPE="wayland", LIBGL_ALWAYS_SOFTWARE="1",
                   DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent-ak820-test-bus")
        display = "wayland-ak820"
        # On headless Weston 13 the desktop shell can exit during a window
        # transition. The kiosk shell maps one test client at a time.
        args = ["weston", "--backend=headless-backend.so", "--shell=kiosk-shell.so",
                "--use-pixman", "--no-config",
                "--width=1280", "--height=800", "--idle-time=0", f"--socket={display}"]
        with process(args, env, stdin=subprocess.DEVNULL) as server:
            wait_for_display(server, Path(root) / display)
            client = dict(env, WAYLAND_DISPLAY=display, WAYLAND_DEBUG="client")
            for flag, title in (("--demo-ak820", "AK Configurator"), ("--key-tester=en", "Key tester"),
                                ("--key-tester=ru", "Проверка клавиш")):
                with process([binary, flag], client, stdin=subprocess.DEVNULL, stderr=subprocess.PIPE) as window:
                    verify_frames(window, title, server)
                    print(f"Native Wayland {flag} passed with three buffer commits and no X display")


if __name__ == "__main__":
    main()
