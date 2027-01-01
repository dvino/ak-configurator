#!/usr/bin/env python3
"""Replay the desktop connection and temporary controls on a linked C52 model.

Use a trusted source tree, matching main build with relocated listings and s51.
The fixture has public defaults, synthetic storage and no physical USB captures.
"""
import argparse
import json
from pathlib import Path
import re
import sys
import tempfile

from capture_ak820_settings import MODEL, ROOT, verify_inputs

TRACE = ROOT / "tests/fixtures/ak820-beta0701-session.json"
ENDPOINT = 0x10C0

# Milliseconds from the start of the lock test, debounced row 0 and expected
# Vial operation. Esc alone, interrupted hold, 2999/3000 ms, lock and cancel.
LOCK_STEPS = (
    (0, 0, 5), (100, 0, 6), (110, 0, 5), (200, 0, 7), (250, 1, 7), (3250, 1, 7),
    (3300, 33, 7), (4780, 33, 7), (4790, 1, 7), (4800, 33, 7), (6300, 33, 7),
    (7799, 33, 7), (7800, 33, 7), (7900, 0, 5), (8000, 0, 8), (8010, 0, 5),
    # An abandoned wait still suppresses input after 65 seconds with no keys.
    (8100, 0, 6), (8200, 0, 7), (73100, 0, 5), (73200, 0, 8), (73300, 0, 5),
)


def packet(data):
    if (not isinstance(data, list) or len(data) > 32 or data[-1:] == [0] or
            any(type(n) is not int or not 0 <= n < 256 for n in data)):
        raise ValueError("Invalid shortened packet")
    return data + [0] * (32 - len(data))


def permitted(p, lighting):
    kind, op, sub = p[:3]
    if p == [0xFD, 1] + [0] * 30:
        return True
    if lighting:
        return ((kind == 7 and op in (0x41, 0x43, 0x44, 0x45)) or
                (kind == 8 and op in (0x41, 0x45, 0x46, 0x47)) or
                (p[:4] == [0xFD, 2, 1, 1] and p[4] <= 3 and not any(p[5:])))
    if kind == 0xFD:
        if op == 0:
            addr = int.from_bytes(bytes(p[2:4]), "big")
            return 0xD700 <= addr < addr + p[4] <= 0xEF00 and p[4] <= 27 and not any(p[5:])
        return op == 10 and sub in (22, 23, 24, 25) and not any(p[3:])
    if kind == 0xFE:
        return op in (0, 1, 2, 3, 5, 9, 10) or (op == 13 and sub in (0, 1, 3, 5, 7))
    return kind in (1, 12, 13, 14, 17, 18) or (kind == 8 and 0x40 <= op <= 0x44)


def synthetic_storage(fw, build, model, pack):
    schema = model["configuration"]["nvm_schema"]
    raw, _ = pack.initial_nvm_for_target(
        pack.empty_nvm(), target_build_id=schema, code=fw.code,
        map_bytes=(build / "ajazz_ak820_vial.map").read_bytes(),
    )
    nvm = bytearray(raw)
    if (pack.NVM_START != 0xD700 or len(nvm) != 0x1800 or
            nvm[0x780:0x7B4] != bytes(model["settings_defaults"])):
        raise ValueError("Unexpected storage schema or defaults")
    nvm[24:32] = bytes([5, 0, 255, 80, 96, 255, 0, 0])
    for i, layer in enumerate(model["default_layers"]):
        start = 0x40 + i * 256
        nvm[start:start + 256] = b"".join(v.to_bytes(2, "big") for v in layer)
    for i, directions in enumerate(model["default_encoders"]):
        start = 0x640 + i * 4
        nvm[start:start + 4] = b"".join(v.to_bytes(2, "big") for v in reversed(directions))
    pack.validate_image_nvm(nvm, schema)
    return nvm


def check(fw, memory, nvm, fixture, name, capture=False):
    commands = fw.initialize()
    commands += [memory("rom", 0xD700 + i, nvm[i:i + 48]) for i in range(0, len(nvm), 48)]
    for symbol in ("_ak820_flash_erase", "_ak820_flash_program", "_ak820_flash_program_page"):
        commands.append(f"break {fw.address(symbol):#x}")
    for symbol in ("_eeprom_driver_init", "_ak820_oneshot_init", "_via_init", "_vial_init", "_rgb_matrix_init"):
        commands += fw.call(symbol)
    commands.append(memory("sfr", 0xA8, [0]))
    connection = fixture["connection"]
    pairs = connection + fixture[name] + fixture["lock"]
    observations = []
    config = [5, 0, 255, 80, 96, 255, 0, 0]
    palette = [0] * 246
    if name == "direct":
        config[0] = 21
        palette = [v for i in range(82) for v in (i * 3, 33 + i, 159 - i)]
    for i, (request, response) in enumerate(pairs):
        q, reply = packet(request), packet(response)
        index = i - len(connection)
        lock = index - len(fixture[name])
        if lock >= 0:
            when, row, op = LOCK_STEPS[lock]
            if q != [0xFE, op] + [0] * 30:
                raise ValueError(f"{name} unexpected lock command {lock}")
            commands += fw.clock(2000 + when) + fw.write("_matrix", [row] + [0] * 15)
            commands += fw.call("_vial_unlock_task")
        elif not permitted(q, index >= 0):
            raise ValueError(f"{name} packet {i} outside the allowed operations")
        if index == 0:
            # The second run starts playback on a pre-existing, nonuniform palette.
            if name == "direct":
                commands += fw.write("_rgb_matrix_config", config)
                commands += fw.write("_g_direct_mode_colors", palette)
            commands += fw.dump_symbol("start-mode", "_rgb_matrix_config", len(config))
            commands += fw.dump_symbol("start-hsv", "_g_direct_mode_colors", len(palette))
        if 0 <= index < len(fixture[name]):
            commands += fw.clock(index * 6)
        commands += fw.write("_raw_buffer", q) + fw.write("_raw_state", [2])
        commands += [memory("xram", 0x2203, [0x12]), memory("xram", ENDPOINT, [0x55] * 32)]
        commands += fw.call("_ak820_usb_raw_task")
        commands += fw.dump_symbol(f"state-{i}", "_raw_state", 1)
        commands += fw.dump(f"reply-{i}", "xram", ENDPOINT, 32)
        observations += [(f"state-{i}", fw.address("_raw_state"), [5]),
                         (f"reply-{i}", ENDPOINT, reply)]
        if q[:2] == [7, 0x45]:
            for _ in range(12):
                commands += fw.call("_rgb_matrix_task")
            for row in range(16):
                commands += [memory("sfr", 0xA6, [(row - 1) & 15])] + fw.call("_ak820_led_irq")
    commands += fw.dump_symbol("end-mode", "_rgb_matrix_config", len(config))
    commands += fw.dump_symbol("end-hsv", "_g_direct_mode_colors", len(palette))
    for moment in ("start", "end"):
        observations += [(moment + "-mode", fw.address("_rgb_matrix_config"), config),
                         (moment + "-hsv", fw.address("_g_direct_mode_colors"), palette)]
    log, _ = fw.execute("session-" + name, commands)
    stops = [int(s, 16) for s in re.findall(r"^Stop at (0x[0-9a-f]+):", log, re.M)]
    calls = sum(s.startswith("run ") for s in commands)
    if stops != [fw.address("_main")] + [0x2700] * (calls - 1):
        raise ValueError(f"{name} unexpected simulator stop or storage operation")
    # Keep extraction linear even with several thousand labeled memory dumps.
    offsets = {}
    for match in re.finditer(r"^@@([a-z0-9-]+)$", log, re.M):
        label = match.group(1)
        if label in offsets:
            raise ValueError(f"Repeated observation {label}")
        offsets[label] = match.start()
    for label, address, expected in observations:
        start = offsets[label]
        raw = fw.extract(log[start:start + 480 + len(expected) * 25], label, address, len(expected))
        if capture and label.startswith("reply-"):
            index = int(label[6:])
            # Connection and lock responses must be identical across the two
            # independent target resets. Keep the first pass for comparison.
            if name == "built_in" or len(connection) <= index < len(connection) + len(fixture[name]):
                pairs[index][1] = list(bytes(raw).rstrip(b"\0"))
                continue
            expected = packet(pairs[index][1])
        if raw != expected:
            raise ValueError(f"{name} mismatch at {label}")
    print(f"{name}: {len(connection)} connection, {len(fixture[name])} lighting, "
          f"{len(LOCK_STEPS)} lock replies, "
          "mode and all 82 colors restored")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for argument in ("source", "build", "s51"):
        parser.add_argument("--" + argument, required=True, type=Path)
    parser.add_argument("--output", type=Path, help="Record a fresh set of CPU replies to the checked requests")
    args = parser.parse_args()
    model = json.loads(MODEL.read_bytes())
    fixture = json.loads(TRACE.read_bytes())
    if args.output:
        fixture["ihx_sha256"] = model["identity"]["ihx_sha256"]
    if (fixture["ihx_sha256"] != model["identity"]["ihx_sha256"] or
            len(fixture["lock"]) != len(LOCK_STEPS) or
            [len(fixture[key]) for key in ("connection", "built_in", "direct")] != [692, 127, 124]):
        raise ValueError("Unexpected session identity or size")
    build = args.build.resolve(strict=True)
    verify_inputs(build, model)
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(args.source.resolve(strict=True) / "qmk-8051-ak820/tests/ak820_settings"))
    import linked
    import pack_ak820

    with tempfile.TemporaryDirectory() as work:
        fw = linked.emitted.Firmware(build, args.s51.resolve(strict=True), Path(work))
        nvm = synthetic_storage(fw, build, model, pack_ak820)
        for name in ("built_in", "direct"):
            check(fw, linked.emitted.memory, nvm, fixture, name, bool(args.output))
    verify_inputs(build, model)
    if args.output:
        with args.output.open("x", encoding="utf-8") as output:
            output.write(json.dumps(fixture, separators=(",", ":"), sort_keys=True)
                         .replace("]],[[", "]],\n[[" ) + "\n")


if __name__ == "__main__":
    main()
