#!/usr/bin/env python3
"""Capture settings replies from a trusted linked beta.6 build in uCsim.

Only synthetic settings are supplied. No native reference, physical keyboard,
network, writes to the source checkout or calls to storage setters are needed.
"""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MODEL = ROOT / "assets/ak820/beta6-main.json"
VIAL = (1, 2, 3, 4, 6, 7, 18, 19)
PRIVATE = (22, 23)
VECTORS = {
    "default": dict(caps_word_language=1),
    "minimum": dict(combo=0, tapping_term=0, caps_delay=0, autoshift=0, leader=1),
    "maximum": dict(grave=15, combo=10000, tapping_term=10000, tap_delay=1000,
                    caps_delay=1000, autoshift=1000, autoshift_flags=127,
                    caps_word_language=1, oneshot_timeout=60000, leader=1000),
}


def verify_inputs(build, model):
    """Match every address source used by the linked C52 test helpers."""
    identity = model["identity"]
    for suffix in ("ihx", "map", "mem"):
        payload = (build / f"ajazz_ak820_vial.{suffix}").read_bytes()
        if hashlib.sha256(payload).hexdigest() != identity[f"{suffix}_sha256"]:
            raise ValueError(f"{suffix} differs from the bundled editor identity")

    # The MAP omits static variables. The emulator resolves those symbols
    # from every relocated listing under dce, including generated subtrees.
    report = build / "build-report.json"
    if not report.is_file():
        raise ValueError("Missing build-report.json in the main profile build")
    raw = report.read_bytes()
    if hashlib.sha256(raw).hexdigest() != identity["build_report_sha256"]:
        raise ValueError("Build report differs from the bundled editor identity")
    artifacts = json.loads(raw)["artifacts"]
    images = [PurePosixPath(a["path"]) for a in artifacts
              if PurePosixPath(a["path"]).name == "ajazz_ak820_vial.ihx"]
    if len(images) != 1:
        raise ValueError("Expected one main image in the build report")
    expected = {}
    for entry in artifacts:
        path = PurePosixPath(entry["path"])
        if path.suffix != ".rst":
            continue
        name = path.relative_to(images[0].parent / "dce").as_posix()
        if name in expected:
            raise ValueError("Duplicate relocated listing in the build report")
        expected[name] = (entry["size"], entry["sha256"])

    directory = build / "dce"
    files = {path.relative_to(directory).as_posix(): path for path in directory.rglob("*.rst")}
    if not expected or files.keys() != expected.keys():
        raise ValueError("Use the complete dce tree with all relocated .rst listings")
    for name, path in files.items():
        data = path.read_bytes()
        if (len(data), hashlib.sha256(data).hexdigest()) != expected[name]:
            raise ValueError(f"Relocated listing differs from the build report: {name}")


def capture(linked, firmware, name, values):
    record = linked.record(**values)
    trace = linked.setup(firmware, "ak-configurator-" + name, **values)
    address = firmware.address("_raw_buffer")
    commands = [(0xfe, 9, 0)]
    commands += [(0xfe, 10, i) for i in VIAL]
    commands += [(0xfd, 10, i) for i in PRIVATE]
    # The classic Vial form and the keyboard-specific getters must stay separate.
    commands += [(0xfe, 10, i) for i in PRIVATE]
    commands += [(0xfd, 10, i) for i in VIAL]
    for index, (prefix, opcode, setting) in enumerate(commands):
        packet = [prefix, opcode, setting, 0] + [0] * 28
        trace.commands += firmware.write("_raw_buffer", packet)
        trace.commands += firmware.write("_raw_hid_receive_PARM_2", [32])
        trace.commands += firmware.call("_raw_hid_receive", address)
        trace.commands += firmware.dump(f"reply-{index}", "xram", address, 32)
    log, _ = firmware.execute(trace.name, trace.commands)
    replies = []
    for index, (prefix, opcode, setting) in enumerate(commands):
        raw = bytes(firmware.extract(log, f"reply-{index}", address, 32))
        if opcode == 9:
            if raw != b"".join(i.to_bytes(2, "little") for i in VIAL).ljust(32, b"\xff"):
                raise ValueError("Unexpected query page")
        else:
            allowed = (prefix == 0xfe and setting in VIAL) or (prefix == 0xfd and setting in PRIVATE)
            if raw[0] != (0 if allowed else 255):
                raise ValueError(f"Unexpected reply status for {prefix:02x} {setting}")
        replies.append([prefix, opcode, setting, list(raw)])
    return {"name": name, "record": record, "replies": replies}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ("source", "build", "s51", "output"):
        parser.add_argument("--" + argument, required=True, type=Path)
    args = parser.parse_args()
    model = json.loads(MODEL.read_bytes())
    build = args.build.resolve(strict=True)
    verify_inputs(build, model)
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.source.resolve(strict=True) / "qmk-8051-ak820/tests/ak820_settings"))
    import linked

    with tempfile.TemporaryDirectory() as work:
        fw = linked.emitted.Firmware(build, args.s51.resolve(strict=True), Path(work))
        cases = [capture(linked, fw, name, values) for name, values in VECTORS.items()]
    if cases[0]["record"] != model["settings_defaults"]:
        raise ValueError("Default settings differ from the editor model")
    verify_inputs(build, model)
    fixture = {"ihx_sha256": model["identity"]["ihx_sha256"], "cases": cases}
    with args.output.open("x", encoding="utf-8", newline="\n") as output:
        output.write(json.dumps(fixture, separators=(",", ":"), sort_keys=True)
                     .replace("],[", "],\n[").replace("},{", "},\n{") + "\n")
    print(f"Captured {sum(len(case['replies']) for case in cases)} CPU-model replies")


if __name__ == "__main__":
    main()
