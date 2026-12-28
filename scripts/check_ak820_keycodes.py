#!/usr/bin/env python3
"""Regenerate the current keyboard's keycode oracle in a device-free sandbox.

Use a trusted checkout of the matching tag. The input is the public candidate
produced by derive_ak820_candidate.py. No device or private data is needed.
Each digest covers 65536 boolean bytes, ordered by unsigned keycode.
"""
import argparse
import hashlib
import json
from pathlib import Path
import struct
import sys


def accepted(check, *args):
    try:
        check(*args)
        return True
    except ValueError:
        return False


def derive(source, candidate):
    sys.path[:0] = [str(source / "tools"), str(source / "qmk-8051-ak820/util")]
    from installer import settings_backup as reference
    import ak820_extension_settings as extensions

    identity = json.loads(candidate.read_bytes())["settings_identity"]
    identity["supported_keycodes"] = frozenset(identity["supported_keycodes"])
    result = {}

    def record(name, admit):
        values = bytes(admit(code) for code in range(65536))
        result[name] = {"accepted": sum(values), "sha256": hashlib.sha256(values).hexdigest()}

    for context in ("matrix", "encoder", "macro", "macro-tap", "macro-down", "macro-up"):
        record(context, lambda code: reference.image_keycode_supported(code, identity, context=context))
    record("generated-output", extensions.generated_output_valid)
    record("alt-repeat", lambda code: accepted(
        extensions.validate_alt_repeat, struct.pack("<HHBB", code, code, 0, 0)))
    record("override-trigger", lambda code: accepted(
        extensions.validate_entry, "key_overrides", struct.pack("<HHHBBBB", code, 4, 63, 1, 0, 0, 7)))
    record("override-output", lambda code: accepted(
        extensions.validate_entry, "key_overrides", struct.pack("<HHHBBBB", 4, code, 63, 1, 0, 0, 7)))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    checks = derive(args.source.resolve(), args.candidate)
    args.output.write_text(json.dumps(checks, sort_keys=True, indent=2) + "\n", encoding="utf-8")
    print("Compared contexts", {key: value["accepted"] for key, value in checks.items()})


if __name__ == "__main__":
    main()
