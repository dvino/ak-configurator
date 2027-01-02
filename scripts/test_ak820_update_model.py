#!/usr/bin/env python3
"""Compare the update worker with the tagged packers in a device-free sandbox.

Linux only. Supply trusted release sources and a local native reference. No
private model, source snapshot, name, or digest is printed or stored on disk.
"""
import argparse
import binascii
import hashlib
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "assets/ak820"
# Change with the reviewed current pin and its versioned public assets.
TARGET_PREFIX = "beta0701"
TARGET_TAGS = {"beta0701": "v0.7.0-beta.1", "beta0702": "v0.7.0-beta.2"}


def target_catalog():
    require(TARGET_PREFIX in TARGET_TAGS, "Unsupported target prefix")
    catalog = json.loads((ASSETS / (TARGET_PREFIX + "-release-catalog.json")).read_bytes())
    require(catalog["tag"] == TARGET_TAGS[TARGET_PREFIX], "Unexpected target catalog")
    return catalog


def require(condition, message):
    if not condition:
        raise ValueError(message)


def packer(root):
    sys.path[:0] = [str(root / "qmk-8051-ak820/util"), str(root / "tools")]
    import pack_ak820
    return pack_ak820


def previous_images(previous, native, fd):
    # Use a separate interpreter to avoid sharing Python modules with beta.7.
    pack = packer(previous)
    pack.validate_native(native)
    catalog = json.loads((ASSETS / "beta5-release-catalog.json").read_bytes())
    for image in catalog["flashing_authorized_images"]:
        folder = ASSETS / "firmware-beta5" / image["profile"]
        ihx = folder / "application.ihx"
        code = pack.read_ihex(ihx)
        require(hashlib.sha256(ihx.read_bytes()).hexdigest() == image["ihx_sha256"],
                "Unexpected beta.5 build")
        link_map = (folder / "application.map").read_bytes()
        symbols = pack.parse_symbols_bytes(link_map)
        old = pack.empty_nvm()
        old[3] = 1
        old[24:32] = bytes([5, 65, 160, 96, 42, 255, 0, 0])
        old[0x40:0x42] = bytes([0, 4])
        old, _ = pack.migrate_vial_nvm(old, pack.BUILD_ID, target_build_id=pack.EXTENSION_BUILD_ID)
        payload = pack.pack(code, symbols, native, old, False, target_build_id=pack.EXTENSION_BUILD_ID)
        pack.verify_payload(payload, target_build_id=pack.EXTENSION_BUILD_ID)
        require(pack.digest(payload[:pack.CODE_END - pack.APP_START]) == image["code_sha256"],
                "Unexpected beta.5 packed identity")
        rom = bytearray(native)
        rom[pack.APP_START:pack.APP_END] = payload
        require(os.write(fd, rom) == 65536, "Incomplete anonymous source")


def previous_main(source, native, fd):
    # The beta.6 package is an update source only, never an editor profile.
    pack = packer(source)
    pack.validate_native(native)
    catalog = json.loads((ASSETS / "beta6-release-catalog.json").read_bytes())
    image, = catalog["flashing_authorized_images"]
    archive = (ASSETS / "beta6-firmware-bundle.zip").read_bytes()
    require(pack.digest(archive) ==
            "8b5dac4fca3b94c680a011cc39ce51f112f2a124290c190323df114dd9888193",
            "Unexpected beta.6 bundle")
    with zipfile.ZipFile(io.BytesIO(archive)) as bundle:
        ihx = bundle.read("profiles/main/firmware/application.ihx")
        link_map = bundle.read("profiles/main/firmware/application.map")
    require(pack.digest(ihx) == image["ihx_sha256"], "Unexpected beta.6 build")
    code = pack.parse_ihex_bytes(ihx)
    symbols = pack.parse_symbols_bytes(link_map)
    old = pack.empty_nvm()
    old[3] = 1
    old[24:32] = bytes([5, 65, 160, 96, 42, 255, 0, 0])
    old[0x40:0x42] = bytes([0, 4])
    old, _ = pack.nvm_for_target(old, pack.BUILD_ID, target_build_id=pack.EXTENSION_BUILD_ID,
                                 code=code, map_bytes=link_map)
    payload = pack.pack(code, symbols, native, old, False, target_build_id=pack.EXTENSION_BUILD_ID)
    pack.verify_payload(payload, target_build_id=pack.EXTENSION_BUILD_ID)
    require(pack.digest(payload[:pack.CODE_END - pack.APP_START]) == image["code_sha256"],
            "Unexpected beta.6 packed identity")
    rom = bytearray(native)
    rom[pack.APP_START:pack.APP_END] = payload
    require(os.write(fd, rom) == 65536, "Incomplete anonymous source")


def stable_source(source, native, fd):
    # Stable 0.6.0 and beta.7 Main share one packed CODE identity. Unlike
    # beta.5 and beta.6, the source already has a v4 record. Personalize it.
    pack = packer(source)
    raw = (ASSETS / 'beta7-firmware-bundle.zip').read_bytes()
    require(pack.digest(raw) == 'f1fc98596deeb942c621a84b7494b386f4fc4fa71849c8443d009f7752a2386e',
            'Unexpected stable bundle')
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        code = pack.parse_ihex_bytes(archive.read('profiles/main/firmware/application.ihx'))
        link_map = archive.read('profiles/main/firmware/application.map')
    symbols = pack.parse_symbols_bytes(link_map)
    settings = bytearray(factory_nvm(pack, code, symbols, link_map))
    require(settings[0x40:0x42] != bytes([0, 4]), 'Expected a distinct factory key')
    settings[0x40:0x42] = bytes([0, 4])
    payload = pack.pack(code, symbols, native, bytes(settings), False, target_build_id=pack.EXTENSION_BUILD_ID)
    pack.verify_payload(payload, target_build_id=pack.EXTENSION_BUILD_ID)
    require(pack.digest(payload[:pack.CODE_END - pack.APP_START]) ==
            '4e023a36d3497eef22a4be20c8324516212b5cd4ca625c29adad6341fe9e31dc', 'Unexpected 0.6.0 CODE')
    rom = bytearray(native)
    rom[pack.APP_START:pack.APP_END] = payload
    require(os.write(fd, rom) == 65536, 'Incomplete anonymous source')


def beta0701_source(source, native, fd):
    # The archived predecessor is packed by its own tagged interpreter.
    pack = packer(source)
    pack.validate_native(native)
    catalog_bytes = (ASSETS / "beta0701-release-catalog.json").read_bytes()
    require(pack.digest(catalog_bytes) ==
            "02eee4b30873dd2c1c76fcc095be21ba28d21c7b5a566a30cad77bbe3e7ce183",
            "Unexpected beta.1 catalog")
    image, = json.loads(catalog_bytes)["flashing_authorized_images"]
    raw = (ASSETS / "beta0701-firmware-bundle.zip").read_bytes()
    require(pack.digest(raw) ==
            "da9150a6de84cd186689c645581443bfcea316eb1cbfc28e58328c0e3a250bcf",
            "Unexpected beta.1 bundle")
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        ihx = archive.read("profiles/main/firmware/application.ihx")
        link_map = archive.read("profiles/main/firmware/application.map")
    require(pack.digest(ihx) == image["ihx_sha256"], "Unexpected beta.1 build")
    code = pack.parse_ihex_bytes(ihx)
    symbols = pack.parse_symbols_bytes(link_map)
    settings = bytearray(factory_nvm(pack, code, symbols, link_map))
    require(settings[0x40:0x42] != bytes([0, 4]), "Expected a distinct factory key")
    settings[0x40:0x42] = bytes([0, 4])
    payload = pack.pack(code, symbols, native, bytes(settings), False, target_build_id=pack.EXTENSION_BUILD_ID)
    pack.verify_payload(payload, target_build_id=pack.EXTENSION_BUILD_ID)
    require(pack.digest(payload[:pack.CODE_END - pack.APP_START]) == image["code_sha256"],
            "Unexpected beta.1 packed identity")
    rom = bytearray(native)
    rom[pack.APP_START:pack.APP_END] = payload
    require(os.write(fd, rom) == 65536, "Incomplete anonymous source")


def expected(current, build, native):
    pack = packer(current)
    pack.validate_native(native)
    code = pack.read_ihex(build / "ajazz_ak820_vial.ihx")
    link_map = (build / "ajazz_ak820_vial.map").read_bytes()
    symbols = pack.parse_symbols_bytes(link_map)
    with zipfile.ZipFile(ASSETS / (TARGET_PREFIX + "-firmware-bundle.zip")) as archive:
        require(link_map == archive.read("profiles/main/firmware/application.map")
                and (build / "ajazz_ak820_vial.ihx").read_bytes() ==
                archive.read("profiles/main/firmware/application.ihx"), "Unexpected target build")
    defaults = factory_nvm(pack, code, symbols, link_map)
    payload = pack.pack(code, symbols, native, defaults, False, target_build_id=pack.EXTENSION_BUILD_ID)
    pack.verify_payload(payload, target_build_id=pack.EXTENSION_BUILD_ID)
    image, = target_catalog()["flashing_authorized_images"]
    require(pack.digest((build / "ajazz_ak820_vial.ihx").read_bytes()) == image["ihx_sha256"] and
            pack.digest(payload[:pack.CODE_END - pack.APP_START]) == image["code_sha256"],
            "Unexpected exact target identity")
    return payload, synthetic_successor(pack, code, symbols, native, defaults)


def factory_nvm(pack, code, symbols, link_map):
    clean = pack.empty_nvm()
    clean[3] = 1
    clean[24:32] = bytes([5, 0, 255, 80, 96, 255, 0, 0])
    keys = struct.unpack("<256H", pack.factory_keymaps(code, symbols))
    encoder = struct.unpack("<4H", pack.code_bytes(code, symbols["_encoder_map"], 8))
    struct.pack_into(">256H", clean, 0x40, *keys)
    struct.pack_into(">4H", clean, 0x640, *encoder)
    defaults, _ = pack.initial_nvm_for_target(clean, target_build_id=pack.EXTENSION_BUILD_ID,
                                      code=code, map_bytes=link_map)
    return defaults


def synthetic_successor(pack, code, symbols, native, defaults, *, prior_ihx=None):
    """Model a later release entirely in memory. Never publish or execute it."""
    # Change a real stored default in the anonymous model. A transfer from
    # a blank record must retain the old effective value, a reset the new one.
    record = defaults[0x780:0x7b4]
    table = record[:20] + bytes(2) + record[22:50]
    matches = [pos for pos, byte in code.items() if byte == table[0] and
               all(code.get(pos + i) == val for i, val in enumerate(table))]
    require(len(matches) == 1, "Missing or ambiguous linked default table")
    start = matches[0]
    require(symbols.get("_ak820_settings_default_record", start) == start,
            "Linked default symbol points to another table")
    # Two distinct future images exercise a transfer where neither is the
    # embedded editor image. Each pair is declared separately.
    interval = 41 if prior_ihx is None else 42
    base_code = code
    address = start + 6
    require(record[6:8] == bytes((40, 0)), "Unexpected Combo default")
    code = {**code, address: interval}
    reset = bytearray(defaults)
    reset[0x786] = interval
    struct.pack_into("<H", reset, 0x7b2, binascii.crc_hqx(reset[0x780:0x7b2], 0xffff))

    personal = bytearray(defaults)
    personal[0x40:0x42] = b"\x00\x04"
    require(personal != defaults, "Model lacks a user change")
    expected = {"kept": personal, "reset": reset}
    if prior_ihx is not None:
        implicit = bytearray(personal)
        implicit[0x786] = 41
        struct.pack_into("<H", implicit, 0x7b2, binascii.crc_hqx(implicit[0x780:0x7b2], 0xffff))
        expected["implicit"] = implicit
    result = {}
    for name, nvm in expected.items():
        payload = pack.pack(code, symbols, native, nvm, False, target_build_id=pack.EXTENSION_BUILD_ID)
        pack.verify_payload(payload, target_build_id=pack.EXTENSION_BUILD_ID)
        result[name] = payload

    def metadata(data):
        return {"sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}

    def encode(data):
        return json.dumps(data, sort_keys=True).encode()

    def archive(files):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as out:
            for name, data in files.items():
                out.writestr(name, data)
        return buf.getvalue()

    prefix = "profiles/main/"
    with zipfile.ZipFile(ASSETS / (TARGET_PREFIX + "-firmware-bundle.zip")) as original:
        members = {prefix + name: original.read(prefix + name) for name in
                   ("firmware/application.ihx", "firmware/application.map", "reference/vial.json")}
        installer = json.loads(original.read(prefix + "installer-release.json"))
        approval = json.loads(original.read(prefix + "approved-release.json"))
        policy_path = "reviews/program-policy.json"
        attestation_path = "reports/build-attestation.json"
        report_path = "reports/build-report.json"
        report = json.loads(original.read(prefix + report_path))
        policy = json.loads(original.read(prefix + policy_path))
        attestation = json.loads(original.read(prefix + attestation_path))
    ihx = "firmware/application.ihx"
    lines = members[prefix + ihx].splitlines(keepends=True)
    for index, line in enumerate(lines):
        raw = bytearray.fromhex(line[1:].decode("ascii"))
        offset = address - int.from_bytes(raw[1:3], "big")
        if raw[3] == 0 and 0 <= offset < raw[0]:
            raw[4 + offset] = code[address]
            raw[-1] = -sum(raw[:-1]) % 256
            lines[index] = b":" + raw.hex().upper().encode("ascii") + b"\n"
    members[prefix + ihx] = b"".join(lines)
    require(pack.parse_ihex_bytes(members[prefix + ihx]) == code, "Modeled default change differs")
    installer["files"][ihx] = metadata(members[prefix + ihx])
    # Pin the modeled change to the same USB protocol inputs as the base.
    policy["program"]["ihx_sha256"] = installer["files"][ihx]["sha256"]
    members[prefix + policy_path] = encode(policy)
    installer["files"][policy_path] = metadata(members[prefix + policy_path])
    linked = [f for f in report["artifacts"] if f["path"].endswith("/ajazz_ak820_vial.ihx")]
    require(len(linked) == 1, "Expected a unique link result")
    linked[0].update(installer["files"][ihx])
    members[prefix + report_path] = encode(report)
    installer["files"][report_path] = metadata(members[prefix + report_path])
    attestation["build"]["build_report_sha256"] = installer["files"][report_path]["sha256"]
    attestation["policy_sha256"] = installer["files"][policy_path]["sha256"]
    attestation["build"]["ihx_sha256"] = installer["files"][ihx]["sha256"]
    members[prefix + attestation_path] = encode(attestation)
    installer["files"][attestation_path] = metadata(members[prefix + attestation_path])
    installer["release"] = approval["release"] = "offline-model"
    members[prefix + "installer-release.json"] = encode(installer)
    approval["manifest_sha256"] = metadata(encode(installer))["sha256"]
    members[prefix + "approved-release.json"] = encode(approval)
    result["firmware-bundle.zip"] = archive(members)

    def read(name):
        return json.loads((ASSETS / (TARGET_PREFIX + "-" + name)).read_bytes())

    catalog = read("release-catalog.json")
    caps = read("capability-catalog.json")
    matrix = read("firmware-matrix.json")
    # Never infer a transfer from compatibility with a different predecessor.
    del caps["images"][0]["module_storage"]["migration"]["scope"]
    fields = caps["images"][0]["module_storage"]["modules"]["qmk_settings"]["fields"]
    combo, = (field for field in fields if field["qsid"] == 2)
    require(combo["default"] == 40, "Unexpected catalog Combo default")
    combo["default"] = interval
    if prior_ihx is not None:
        # Selector IDs and storage offsets, not the order of the field list
        # or its display text, define the wire and NVM mapping.
        for module in ("qmk_settings", "ak820_settings", "ak820_header"):
            rows = caps["images"][0]["module_storage"]["modules"][module]["fields"]
            rows.reverse()
            rows[0]["description"] = "Example display text"
    del matrix["compatibility_scope"]
    # The explicit reset applies to the actual release. The simulated
    # successor below has its own directed grant to exercise transfers.
    del catalog["update_policy"]["settings_backward_compatible"]
    identity = catalog["flashing_authorized_images"][0]
    old = prior_ihx or identity["ihx_sha256"]
    identity["ihx_sha256"] = installer["files"][ihx]["sha256"]
    identity["code_sha256"] = pack.digest(result["kept"][:pack.CODE_END - pack.APP_START])
    catalog["tag"] = "v0.7.0-beta.8" if prior_ihx is None else "v0.7.0-beta.9"
    caps["images"][0]["build_identity"]["ihx_sha256"] = identity["ihx_sha256"]
    matrix["profiles"][0]["identity"]["ihx_sha256"] = identity["ihx_sha256"]
    matrix["profiles"][0]["settings_identity"].update(identity)
    matrix["settings_transitions"] = [{"source": old, "target": identity["ihx_sha256"]}]
    result["capability-catalog.json"] = encode(caps)
    result["firmware-matrix.json"] = encode(matrix)
    for name, data in {**members, **result}.items():
        if name in catalog["assets"]:
            catalog["assets"][name] = metadata(data)
    result["release-catalog.json"] = encode(catalog)
    if prior_ihx is None:
        result["next"] = synthetic_successor(pack, base_code, symbols, native, defaults,
                                             prior_ihx=identity["ihx_sha256"])
    return archive(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("runner", "previous", "beta6", "stable", "current", "build", "native-reference"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--beta0701", type=Path, help="tagged beta.1 packer; required for a beta.2 target")
    parser.add_argument("--beta0701-fd", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--sources-fd", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--main-fd", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--stable-fd", type=int, help=argparse.SUPPRESS)
    args = parser.parse_args()
    require(hasattr(os, "memfd_create") and not Path("/sys/class/hidraw").exists(),
            "Use the Linux device-free test sandbox")
    native = args.native_reference.read_bytes()
    catalog = target_catalog()
    needs_beta0701 = catalog["tag"] == "v0.7.0-beta.2"
    require(not needs_beta0701 or args.beta0701 is not None,
            "The beta.2 target requires --beta0701 tagged packer")
    if args.beta0701_fd is not None:
        require(needs_beta0701, "beta.1 is not a predecessor of itself")
        beta0701_source(args.beta0701, native, args.beta0701_fd)
        return
    if args.sources_fd is not None:
        previous_images(args.previous, native, args.sources_fd)
        return
    if args.main_fd is not None:
        previous_main(args.beta6, native, args.main_fd)
        return
    if args.stable_fd is not None:
        stable_source(args.stable, native, args.stable_fd)
        return
    sources = os.memfd_create("update-sources")
    target = os.memfd_create("update-target")
    future = os.memfd_create("update-model")
    original = os.memfd_create("factory-model")
    try:
        require(os.write(original, native) == len(native), "Incomplete anonymous original")
        subprocess.run([sys.executable, *sys.argv, "--sources-fd", str(sources)],
                       pass_fds=(sources,), check=True, timeout=60)
        subprocess.run([sys.executable, *sys.argv, "--main-fd", str(sources)],
                       pass_fds=(sources,), check=True, timeout=60)
        subprocess.run([sys.executable, *sys.argv, "--stable-fd", str(sources)],
                       pass_fds=(sources,), check=True, timeout=60)
        if needs_beta0701:
            subprocess.run([sys.executable, *sys.argv, "--beta0701-fd", str(sources)],
                           pass_fds=(sources,), check=True, timeout=60)
        payload, model = expected(args.current, args.build, native)
        require(os.write(future, model) == len(model), "Incomplete anonymous successor")
        require(os.write(target, payload) == len(payload), "Incomplete anonymous target")
        env = dict(os.environ, AK820_UPDATE_SOURCES=f"/proc/self/fd/{sources}",
                   AK820_UPDATE_TARGET=f"/proc/self/fd/{target}",
                   AK820_UPDATE_ORIGINAL=f"/proc/self/fd/{original}",
                   AK820_UPDATE_MODEL=f"/proc/self/fd/{future}")
        test = "ak820_update::discovery_tests::private_approved_updates_match_tagged_packers"
        result = subprocess.run([args.runner, "--ignored", "--exact", test], env=env,
                                pass_fds=(sources, target, future, original), stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, text=True, timeout=120, check=False)
        require(result.returncode == 0 and "test result: ok. 1 passed;" in result.stdout,
                "Update model failed or test was missing")
        print("PASS first install from factory settings and another active profile against the tagged packer")
        print("PASS 10 beta.5 sources, beta.6 Main, 0.6.0" +
              (" and beta.1" if needs_beta0701 else "") +
              " against the exact " + catalog["tag"] + " reset package")
        print("PASS two modeled successors with explicit and implicit settings, direct transfers and reset bytes")
    finally:
        os.close(sources)
        os.close(target)
        os.close(future)
        os.close(original)


if __name__ == "__main__":
    main()
