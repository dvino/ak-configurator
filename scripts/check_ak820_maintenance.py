#!/usr/bin/env python3
"""Compare settings reset and restore with the public 0.7.0-beta.1 C52 image.

Only public defaults and synthetic edits enter this test. The tagged keyboard
project supplies the CPU fixture and the CH555 storage peripheral model. It
runs the linked handlers, with modeled USB endpoints, matrix and clock.
"""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import tempfile

from capture_ak820_settings import MODEL, ROOT, verify_inputs
from test_ak820_update_model import factory_nvm

TRACE = ROOT / "tests/fixtures/ak820-beta0701-maintenance.json"
BEGIN = 0xD700
SIZE = 0x1800


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(bytes(data)).hexdigest()


def read_settings(board):
    return bytes(board.read("rom", BEGIN, SIZE))


def changed_settings(codec):
    values = codec.decode_settings(codec.settings_record(version=4, default_leader=300), version=4)
    for key, value in values.items():
        maximum = 1 if key in codec.V4_BITS else codec.V4_FIELDS[key][3]
        values[key] = maximum if maximum != value else 0
    values.update({"1": 7, "ak820_22": 0, "ak820_23": 950})
    return values


def setting_writes(codec):
    values = changed_settings(codec)
    for key in [*sorted((k for k in values if k.isdecimal()), key=int), "ak820_22", "ak820_23"]:
        prefix = 0xFD if key.startswith("ak820_") else 0xFE
        yield [prefix, 11, int(key.split("_")[-1]), 0, *values[key].to_bytes(2, "little")]


    yield [0xFD, 11, 24, 0, 32, 0]
    yield [0xFD, 11, 25, 0, 0, 0]


def sample(codec):
    """Populate every editable region, including a multi-packet text macro."""
    changes = {
        3: [32], 5: [0x10], 24: [25, 42, 38, 92, 27], 40: [1],
        # Stored CW / CCW. Vial reads and writes CCW first.
        0x40: [0, 4], 0x640: [0x57, 6, 0x57, 7],
        0x780: list(codec.settings_record(changed_settings(codec), version=4)),
        0x754: [4, 0, 5, 0, 1, 0, 1, 0, 0, 7],
        0x7EA: [4, 0, 5, 0, 3, 10],
        0x7F1: [58, 0], 0x800: [120] * 42 + [0] * 16, 0x865: [126],
    }
    for i in range(8):
        changes[0x6C4 + i * 10] = [0] * 8 + [200, 0]
    # Four Combo inputs and both ends of the unmodified Mouse Keys range.
    changes[0x658] = [4, 0, 5, 0, 7, 0, 8, 0, 0xDF, 0]
    changes[0x700] = [4, 0, 0xCD, 0, 5, 0, 0, 0, 150, 0]
    return sorted(changes.items())


def packet(board, request):
    require(0 < len(request) <= 32, "Invalid request length")
    reply = board.packet(request)
    require(board.ack(), f"No endpoint reply for {request[:3]}")
    require(reply == board.read("xram", 0x10C0, 32), "Endpoint and report buffer disagree")
    return reply


def lock(board):
    packet(board, [0xFE, 8])
    require(packet(board, [0xFE, 5])[:2] == [0, 0], "Lock not confirmed")


def hold(board, start):
    def tick(elapsed, row):
        board.console.command(board.fw.clock(start + elapsed))
        board.write("_matrix", [row] + [0] * 15)
        board.call("_vial_unlock_task")

    tick(0, 0)
    lock(board)
    packet(board, [0xFE, 6])
    tick(10, 0)
    require(packet(board, [0xFE, 7])[:2] == [0, 1], "Hold not pending")
    tick(50, 33)  # Simulated Esc and left Ctrl on the debounced matrix.
    tick(3049, 33)
    require(packet(board, [0xFE, 7])[:2] == [0, 1], "Early confirmation")
    tick(3050, 33)
    require(packet(board, [0xFE, 7])[:2] == [1, 0], "Hold not confirmed")
    tick(3100, 0)
    require(packet(board, [0xFE, 5])[:2] == [1, 0], "Expected unlocked status")


def getters(request):
    """The getter list comes from the keyboard command set, not the Rust replay."""
    op = request[0]
    if op == 3:
        return [[2, 2]]
    if op == 5:
        return [[4] + request[1:4]]
    if request[:2] == [254, 4]:
        return [[254, 3] + request[2:4]]
    if op in (253, 254) and request[1] == 11:
        return [[op, 10] + request[2:4]]
    if request[:2] == [254, 13]:
        return [[254, 13, request[2] - 1, request[3]]]
    if op == 7:
        return [[8, 65]]
    if op == 9:
        return [[8, 65], [253, 0, 0xD7, 24, 8]]
    require(op in (6, 15, 16), "Unexpected setter")
    return []


def full(request):
    return bytes(request).ljust(32, b"\0").hex()


def execute(board, requests):
    records = []
    for request in requests:
        require(packet(board, [0xFE, 5])[:2] == [1, 0], "Lost unlock")
        require(board.healthy(), "Unhealthy storage before command")
        reply = packet(board, request)
        if request[0] in (253, 254) and request[1] in (11, 13):
            require(reply[0] == 0, f"Setter rejected for {request[:3]}")
        else:
            require(full(reply) == full(request), f"Invalid echo for {request[:3]}")
        require(board.healthy(), f"Storage stopped after {request[:3]}")
        require(not any(board.read("rom", 0xEF40, 64)), "Unexpected pending journal")
        status = packet(board, [0xFD, 1])
        require(status[:4] == [0xFD, 1, 1, 0xA8] and status[17:19] == [1, 0],
                "Storage control or lock state changed")
        checks = [(full(q), full(packet(board, q))) for q in getters(request)]
        records.append(dict(request=full(request), reply=full(reply), getters=checks,
                            nvm_sha256=digest(read_settings(board))))
    lock(board)
    return records


def interrupted_macros(board, before):
    """Stop a multi-packet edit after the first chunk and restart the handlers."""
    hold(board, 11000)
    partial = execute(board, [[15, 0, 0, 28] + [121] * 28])
    expected = bytearray(before)
    expected[0x7F0] = 1
    expected[0x800:0x81C] = bytes([121] * 28)
    require(read_settings(board) == expected, "Unexpected partial macro write")
    for symbol in ("_eeprom_driver_init", "_ak820_oneshot_init", "_via_init", "_vial_init", "_rgb_matrix_init"):
        board.call(symbol)
    require(board.healthy() and read_settings(board) == expected,
            "Unexpected change to the interrupted upload on reinitialization")
    getter = [14, 0, 0, 28]
    reply = packet(board, getter)
    require(reply == getter + [0] * 28, "Incomplete macro data was exposed")
    hold(board, 15500)
    clear = execute(board, [[16]])
    expected[0x7F0:0x7F3] = bytes([0, 16, 0])
    expected[0x800:0x810] = bytes(16)
    board.call("_eeprom_driver_init")
    require(board.healthy() and read_settings(board) == expected,
            "Macro reset changed unexpected data")
    require(packet(board, getter) == reply, "Macro data is still active")
    return dict(partial=partial[0], disabled=[full(getter), full(reply)], clear=clear[0])


def run(build, simulator, work, linked, pack, iap):
    board = iap.Fixture(build, simulator, work, "ak820-maintenance")
    try:
        link_map = (build / "ajazz_ak820_vial.map").read_bytes()
        defaults = factory_nvm(pack, board.fw.code, pack.parse_symbols_bytes(link_map), link_map)
        import ak820_extension_settings as codec
        patches = sample(codec)
        before = bytearray(defaults)
        for offset, data in patches:
            before[offset:offset + len(data)] = bytes(data)
        pack.validate_image_nvm(before, pack.EXTENSION_BUILD_ID)
        for offset in range(0, SIZE, 48):
            board.console.command(iap.emitted.memory("rom", BEGIN + offset, before[offset:offset + 48]))
        for symbol in ("_eeprom_driver_init", "_ak820_oneshot_init", "_via_init", "_vial_init", "_rgb_matrix_init"):
            board.call(symbol)
        require(read_settings(board) == before and not board.operations, "Boot changed input")
        require(packet(board, [0xFD, 10, 24])[:3] == [0, 32, 24], "Default layer differs")
        require(packet(board, [0xFD, 10, 25])[:3] == [0, 0, 25], "One Shot state differs")
        for selector, value in ((24, 1), (25, 1)):
            require(packet(board, [0xFD, 11, selector, 0, value])[0] == 255, "Locked setter allowed")
        require(read_settings(board) == before and not board.operations, "Locked setter changed storage")
        hold(board, 2000)
        reset = execute(board, [[6], [16], [3, 2], [7, 65, 2, 0, 96, 0, 255, 80], [9]])
        require(packet(board, [8, 65])[2:8] == [2, 0, 96, 0, 255, 80], "Reset effect differs")
        require(packet(board, [0xFD, 10, 24])[:3] == [0, 1, 24], "Reset left a saved layer")
        require(packet(board, [0xFD, 10, 25])[:3] == [0, 1, 25], "Reset left One Shot disabled")
        hold(board, 6500)
        restore = execute(board, [
            [5, 0, 0, 0, 0, 4], [254, 4, 0, 0, 0, 0x57, 7], [254, 4, 0, 0, 1, 0x57, 6],
            [3, 2, 0, 0, 0, 1],
            [15, 0, 0, 28] + [120] * 28, [15, 0, 28, 2, 120, 120],
            [15, 0, 30, 28] + [120] * 12 + [0] * 16,
            [7, 65, 31, 0, 27, 42, 38, 92], [9],
            [254, 13, 4, 0, 4, 0, 5, 0, 7, 0, 8, 0, 0xDF, 0],
            *setting_writes(codec),
            [254, 13, 2, 6, 4, 0, 0xCD, 0, 5, 0, 0, 0, 150, 0],
            [254, 13, 6, 6, 4, 0, 5, 0, 1, 0, 1, 0, 0, 7],
            [254, 13, 8, 7, 4, 0, 5, 0, 3, 10],
        ])
        board.call("_eeprom_driver_init")
        require(board.healthy(), "Storage fault on reinitialization")
        actual = read_settings(board)
        differences = [(hex(i), old, new) for i, (old, new) in enumerate(zip(before, actual))
                       if old != new]
        require(not differences, f"Restored settings differ at {len(differences)} bytes: {differences[:25]}")
        require(packet(board, [8, 65])[2:8] == [31, 0, 27, 42, 38, 92], "Restored effect differs")
        return dict(defaults_sha256=digest(defaults), patches=patches, before_sha256=digest(before),
                    reset=reset, restore=restore, interrupted=interrupted_macros(board, before),
                    storage_events=len(board.operations))
    finally:
        board.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("source", "build", "s51"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--output", type=Path, help="Record a new fixture in a new file")
    args = parser.parse_args()
    require(__debug__, "Keep assertions enabled for the tagged simulator")
    model = json.loads(MODEL.read_bytes())
    build = args.build.resolve(strict=True)
    verify_inputs(build, model)
    sys.dont_write_bytecode = True
    tests = args.source.resolve(strict=True) / "qmk-8051-ak820/tests"
    sys.path.insert(0, str(tests / "ak820_settings"))
    import linked
    import pack_ak820
    spec = importlib.util.spec_from_file_location("ak820_iap", tests / "ak820_iap/run.py")
    iap = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(iap)
    with tempfile.TemporaryDirectory() as work:
        result = run(build, args.s51.resolve(strict=True), Path(work), linked, pack_ak820, iap)
    verify_inputs(build, model)
    raw = json.dumps(result, indent=2) + "\n"
    if args.output:
        with args.output.open("x", encoding="utf-8") as output:
            output.write(raw)
    else:
        require(raw == TRACE.read_text(encoding="utf-8"), "CPU maintenance responses differ")
    print(f"C52 reset {len(result['reset'])}, restore {len(result['restore'])}, "
          f"{result['storage_events']} modeled storage events, complete NVM restored, "
          "interrupted macro clearing verified")


if __name__ == "__main__":
    main()
