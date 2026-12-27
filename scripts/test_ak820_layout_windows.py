#!/usr/bin/env python3
"""Compare the release executable's read-only MCP reply with two Win32 windows.

LoadKeyboardLayoutW can change the input language system-wide. This probe is
restricted to disposable GitHub-hosted Windows workers. It sends no keystrokes.
"""
import argparse
from concurrent.futures import Future
from contextlib import contextmanager
import ctypes
from ctypes import wintypes as w
import os
from pathlib import Path
import queue
import threading
import time

from test_mcp_desktop import Client, VERSIONS, call


class Unavailable(Exception):
    """The runner has no interactive desktop or the requested keyboard layout."""


def hosted_windows():
    return (os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted")


def user_api():
    if not hosted_windows():
        raise RuntimeError("Requires a disposable GitHub-hosted Windows runner")
    api = ctypes.WinDLL("user32", use_last_error=True)

    def bind(name, result, *args):
        f = getattr(api, name)
        f.argtypes = args
        f.restype = result

    bind("CreateWindowExW", w.HWND, w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD,
         w.INT, w.INT, w.INT, w.INT, w.HWND, w.HMENU, w.HINSTANCE, w.LPVOID)
    bind("DestroyWindow", w.BOOL, w.HWND)
    bind("PeekMessageW", w.BOOL, w.LPMSG, w.HWND, w.UINT, w.UINT, w.UINT)
    bind("TranslateMessage", w.BOOL, w.LPMSG)
    bind("DispatchMessageW", ctypes.c_ssize_t, w.LPMSG)
    bind("SetForegroundWindow", w.BOOL, w.HWND)
    bind("GetForegroundWindow", w.HWND)
    bind("GetKeyboardLayout", w.HANDLE, w.DWORD)
    bind("GetKeyboardLayoutList", w.INT, w.INT, ctypes.POINTER(w.HANDLE))
    bind("LoadKeyboardLayoutW", w.HANDLE, w.LPCWSTR, w.UINT)
    bind("ActivateKeyboardLayout", w.HANDLE, w.HANDLE, w.UINT)
    bind("UnloadKeyboardLayout", w.BOOL, w.HANDLE)
    return api


def loaded_layouts(api):
    count = api.GetKeyboardLayoutList(0, None)
    if count <= 0:
        raise Unavailable("Windows has no loaded keyboard layouts")
    handles = (w.HANDLE * count)()
    if api.GetKeyboardLayoutList(count, handles) != count:
        raise Unavailable("Windows layout list changed before the test")
    return set(handles)


def pump(api):
    message = w.MSG()
    while api.PeekMessageW(ctypes.byref(message), None, 0, 0, 1):  # PM_REMOVE
        api.TranslateMessage(ctypes.byref(message))
        api.DispatchMessageW(ctypes.byref(message))


@contextmanager
def editor(api, name, loaded):
    """Create one visible test window on a dedicated GUI thread."""
    work = queue.Queue()
    ready = Future()
    done = Future()

    def run():
        window = api.CreateWindowExW(0, "STATIC", name, 0x10CF0000,  # visible overlapped window
                                     20, 20, 240, 90, None, None, None, None)
        if not window:
            ready.set_exception(Unavailable("Windows could not create a test window"))
            return
        original = api.GetKeyboardLayout(0)
        try:
            if not original:
                ready.set_exception(Unavailable("No initial input language"))
                return
            ready.set_result(window)
            while True:
                pump(api)
                try:
                    item = work.get(timeout=0.01)
                except queue.Empty:
                    continue
                if item is None:
                    return
                language, answer = item
                try:
                    api.SetForegroundWindow(window)
                    until = time.monotonic() + 2
                    while api.GetForegroundWindow() != window and time.monotonic() < until:
                        pump(api)
                        time.sleep(0.01)
                    if api.GetForegroundWindow() != window:
                        raise Unavailable("Windows withheld focus from the test window")
                    handle = api.LoadKeyboardLayoutW(f"{language:08X}", 1)  # KLF_ACTIVATE
                    if not handle:
                        raise Unavailable(f"Layout {language:04X} is unavailable")
                    loaded.add(handle)
                    if not api.ActivateKeyboardLayout(handle, 0):
                        raise Unavailable(f"Windows could not activate {language:04X}")
                    pump(api)
                    answer.set_result(None)
                except Exception as error:
                    answer.set_exception(error)
        finally:
            restored = not original or api.ActivateKeyboardLayout(original, 0)
            done.set_result(bool(api.DestroyWindow(window) and restored))

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    try:
        window = ready.result(timeout=5)

        def activate(language):
            result = Future()
            work.put((language, result))
            result.result(timeout=6)
            return window, thread.native_id

        yield activate
    finally:
        work.put(None)
        thread.join(timeout=5)
        if thread.is_alive() or (done.done() and not done.result()):
            raise RuntimeError("Failed to restore the test window's initial layout")


def check_reply(reply, indicator, code):
    mode = {"en": indicator["english"], "ru": indicator["russian"]}.get(code)
    expected = {"language": code, "available": code is not None, "synthetic": False,
                "enabled": indicator["enabled"], "mode": mode if indicator["enabled"] else "normal"}
    if any(reply[key] != value for key, value in expected.items()):
        raise AssertionError(f"Expected {expected}, received {reply}")


def exercise(binary):
    api = user_api()
    initial = loaded_layouts(api)
    loaded = set()
    client = Client(binary, VERSIONS[0], backend="hid", access="read-only")
    try:
        indicator = call(client, "ak820_preferences", "read")["indicator"]
        with editor(api, "AK test A", loaded) as a, editor(api, "AK test B", loaded) as b:
            for select, language, code in ((a, 0x0409, "en"), (b, 0x0419, "ru"),
                                           (a, 0x0409, "en"), (b, 0x0407, None),
                                           (a, 0x0419, "ru"), (b, 0x0409, "en")):
                window, owner = select(language)

                def verify_focus():
                    handle = api.GetKeyboardLayout(owner)
                    if api.GetForegroundWindow() != window or not handle or handle & 0xFFFF != language:
                        raise Unavailable(f"Unstable foreground or unavailable layout {language:04X}")

                verify_focus()
                reply = call(client, "ak820_preferences", "input_language")
                verify_focus()
                check_reply(reply, indicator, code)
                print(f"Foreground layout {language:04X} matched MCP ({code or 'unsupported'})")
    finally:
        try:
            for handle in loaded - initial:
                if handle in loaded_layouts(api) and not api.UnloadKeyboardLayout(handle):
                    raise RuntimeError("Could not unload a temporary keyboard layout")
        finally:
            client.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    args = parser.parse_args()
    if not hosted_windows():
        parser.error("Requires a disposable GitHub-hosted Windows runner")
    try:
        exercise(args.binary.resolve(strict=True))
    except Unavailable as error:
        print(f"::notice::Windows foreground layout check incomplete. {error}")
        return
    print("All six Windows foreground layout samples passed")


if __name__ == "__main__":
    main()
