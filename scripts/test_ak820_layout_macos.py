#!/usr/bin/env python3
"""Compare read-only stdio queries with the active macOS input source.

Use the main thread of this separate client as the reference. Never switch
the input source, send keys, request device discovery or open a keyboard.
"""
import argparse
import ctypes
from pathlib import Path
import sys
import time

from test_mcp_desktop import Client, VERSIONS, call, check_indicator_reply


def current_source():
    pointer = ctypes.c_void_p
    index = ctypes.c_long
    carbon = ctypes.CDLL("/System/Library/Frameworks/Carbon.framework/Carbon")
    core = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")

    def bind(library, name, result, *args):
        method = getattr(library, name)
        method.argtypes = args
        method.restype = result
        return method

    current = bind(carbon, "TISCopyCurrentKeyboardInputSource", pointer)
    source_property = bind(carbon, "TISGetInputSourceProperty", pointer, pointer, pointer)
    languages = pointer.in_dll(carbon, "kTISPropertyInputSourceLanguages")
    count = bind(core, "CFArrayGetCount", index, pointer)
    value = bind(core, "CFArrayGetValueAtIndex", pointer, pointer, index)
    copy = bind(core, "CFStringGetCString", ctypes.c_bool, pointer, pointer, index, ctypes.c_uint32)
    release = bind(core, "CFRelease", None, pointer)
    source = current()
    if not source:
        return None
    try:
        values = source_property(source, languages)
        if not values or count(values) <= 0:
            return None
        language = value(values, 0)
        data = ctypes.create_string_buffer(256)
        if not language or not copy(language, data, len(data), 0x08000100):
            raise RuntimeError("Cannot read the active macOS keyboard language")
        return data.value.decode("utf-8").replace("_", "-").split("-")[0].lower()
    finally:
        release(source)


def exercise(binary, read_source=current_source):
    for version in VERSIONS:
        client = Client(binary, version, backend="hid", access="read-only")
        try:
            indicator = call(client, "ak820_preferences", "read")["indicator"]
            for attempt in (1, 2):
                before = read_source()
                start = time.monotonic()
                reply = call(client, "ak820_preferences", "input_language")
                elapsed_ms = (time.monotonic() - start) * 1000
                after = read_source()
                print(f"{version} input language query {attempt} took {elapsed_ms:.1f} ms",
                      flush=True)
                if before != after:
                    raise RuntimeError("Input source changed during the reference check")
                language = before if before in ("en", "ru") else None
                check_indicator_reply(reply, indicator, language)
            call(client, "ak820_preferences", "read")
        finally:
            client.close()
        if language is None:
            print(f"::notice::{version} returned no supported input language. "
                  "Repeated requests and EOF passed. No English/Russian check.")
        else:
            print(f"{version} matched the macOS input language twice ({language}) and exited on EOF")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires macOS")
    exercise(args.binary.resolve(strict=True))


if __name__ == "__main__":
    main()
