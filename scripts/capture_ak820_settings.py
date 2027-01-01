#!/usr/bin/env python3
"""Capture settings replies from a trusted linked 0.7.0-beta.1 build in uCsim.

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
MODEL = ROOT / "assets/ak820/beta0701-main.json"
VIAL = (*range(1, 8), *range(9, 28))
PRIVATE = (22, 23, 24, 25)


def records(codec, leader):
    defaults = codec.settings_record(version=4, default_leader=leader)
    yield "default", list(defaults)
    for name, pos in (("minimum", 2), ("maximum", 3)):
        fields = {key: field[pos] for key, field in codec.V4_FIELDS.items()}
        fields.update({key: int(name == "maximum") for key in codec.V4_BITS})
        yield name, list(codec.settings_record(fields, version=4))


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


def capture(linked, firmware, name, record):
    trace = linked.tapping.Trace(firmware, "ak-configurator-" + name)
    trace.commands += [linked.emitted.memory("rom", 0xD700 + 0x780, record)]
    layer = 32 if name == "maximum" else 1
    enabled = int(name != "minimum")
    trace.commands += [linked.emitted.memory("rom", 0xD703, [layer, 0, 0x10 | (enabled << 2)])]
    trace.commands += firmware.call("_ak820_settings_init")
    trace.commands += firmware.call("_ak820_oneshot_init")
    address = firmware.address("_raw_buffer")
    commands = [(0xfe, 9, i) for i in (0, VIAL[15], VIAL[-1])]
    commands += [(0xfe, 10, i) for i in VIAL]
    commands += [(0xfd, 10, i) for i in PRIVATE]
    # The classic Vial form and the keyboard-specific getters must stay separate.
    commands += [(0xfe, 10, i) for i in (0, 8, 28)]
    commands += [(0xfd, 10, i) for i in VIAL if i not in PRIVATE]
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
            if raw != b"".join(i.to_bytes(2, "little") for i in VIAL if i > setting)[:32].ljust(32, b"\xff"):
                raise ValueError("Unexpected query page")
        else:
            allowed = (prefix == 0xfe and setting in VIAL) or (prefix == 0xfd and setting in PRIVATE)
            if raw[0] != (0 if allowed else 255):
                raise ValueError(f"Unexpected reply status for {prefix:02x} {setting}")
        if prefix == 0xfd and setting in (24, 25):
            expected = bytes((0, layer if setting == 24 else enabled, setting)).ljust(32, b"\0")
            if raw != expected:
                raise ValueError(f"Unexpected header getter for {setting}")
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
    import ak820_extension_settings as codec

    with tempfile.TemporaryDirectory() as work:
        fw = linked.emitted.Firmware(build, args.s51.resolve(strict=True), Path(work))
        cases = [capture(linked, fw, name, record) for name, record in
                 records(codec, model["settings_identity"]["leader_default"]["milliseconds"])]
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
