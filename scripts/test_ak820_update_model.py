#!/usr/bin/env python3
"""Compare the update worker with both tagged packers in a device-free sandbox.

Linux only. Supply trusted release sources and a local native reference. No
private model, source snapshot, name, or digest is printed or stored on disk.
"""
import argparse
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


def require(condition, message):
    if not condition:
        raise ValueError(message)


def packer(root):
    sys.path[:0] = [str(root / "qmk-8051-ak820/util"), str(root / "tools")]
    import pack_ak820
    return pack_ak820


def previous_images(previous, native, fd):
    # Use a separate interpreter to avoid sharing Python modules with beta.6.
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


def expected(current, build, native):
    pack = packer(current)
    pack.validate_native(native)
    code = pack.read_ihex(build / "ajazz_ak820_vial.ihx")
    link_map = (build / "ajazz_ak820_vial.map").read_bytes()
    symbols = pack.parse_symbols_bytes(link_map)
    with zipfile.ZipFile(ASSETS / "beta6-firmware-bundle.zip") as archive:
        require(link_map == archive.read("profiles/main/firmware/application.map")
                and (build / "ajazz_ak820_vial.ihx").read_bytes() ==
                archive.read("profiles/main/firmware/application.ihx"), "Unexpected beta.6 build")
    defaults = factory_nvm(pack, code, symbols, link_map)
    payload = pack.pack(code, symbols, native, defaults, False, target_build_id=pack.EXTENSION_BUILD_ID)
    pack.verify_payload(payload, target_build_id=pack.EXTENSION_BUILD_ID)
    return payload, synthetic_successor(pack, code, symbols, native, defaults)


def factory_nvm(pack, code, symbols, link_map):
    clean = pack.empty_nvm()
    clean[3] = 1
    clean[24:32] = bytes([5, 0, 255, 80, 96, 255, 0, 0])
    keys = struct.unpack("<256H", pack.factory_keymaps(code, symbols))
    encoder = struct.unpack("<4H", pack.code_bytes(code, symbols["_encoder_map"], 8))
    struct.pack_into(">256H", clean, 0x40, *keys)
    struct.pack_into(">4H", clean, 0x640, *encoder)
    defaults, _ = pack.nvm_for_target(clean, pack.BUILD_ID, target_build_id=pack.EXTENSION_BUILD_ID,
                                      code=code, map_bytes=link_map)
    return defaults


def synthetic_successor(pack, code, symbols, native, defaults):
    """Model a later release entirely in memory. Never publish or execute it."""
    # The new packed CODE must differ from beta.6 to exercise the forward path.
    # A tag in unused padding leaves all linked instructions and defaults alone.
    require(0xC6FF not in code, "Test padding is no longer free")
    record = bytes.fromhex("01 C6 FF 00 A5")
    marker = b":" + (record + bytes([-sum(record) % 256])).hex().upper().encode() + b"\n"
    code = {**code, 0xC6FF: 0xA5}
    personal = bytearray(defaults)
    personal[0x40:0x42] = b"\x00\x04"
    require(personal != defaults, "Model lacks a user change")
    result = {}
    for name, nvm in (("kept", personal), ("reset", defaults)):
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
    with zipfile.ZipFile(ASSETS / "beta6-firmware-bundle.zip") as original:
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
    members[prefix + ihx] = marker + members[prefix + ihx]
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
        return json.loads((ASSETS / ("beta6-" + name)).read_bytes())

    catalog = read("release-catalog.json")
    caps = read("capability-catalog.json")
    matrix = read("firmware-matrix.json")
    # Only the synthetic successor declares a transition from beta.6.
    del caps["images"][0]["module_storage"]["migration"]["scope"]
    del matrix["compatibility_scope"]
    identity = catalog["flashing_authorized_images"][0]
    old = identity["ihx_sha256"]
    identity["ihx_sha256"] = installer["files"][ihx]["sha256"]
    identity["code_sha256"] = pack.digest(result["kept"][:pack.CODE_END - pack.APP_START])
    catalog["tag"] = "v0.6.0-beta.7"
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
    return archive(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("runner", "previous", "current", "build", "native-reference"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--sources-fd", type=int, help=argparse.SUPPRESS)
    args = parser.parse_args()
    require(hasattr(os, "memfd_create") and not Path("/sys/class/hidraw").exists(),
            "Use the Linux device-free test sandbox")
    native = args.native_reference.read_bytes()
    if args.sources_fd is not None:
        previous_images(args.previous, native, args.sources_fd)
        return
    sources = os.memfd_create("update-sources")
    target = os.memfd_create("update-target")
    future = os.memfd_create("update-model")
    try:
        subprocess.run([sys.executable, *sys.argv, "--sources-fd", str(sources)],
                       pass_fds=(sources,), check=True, timeout=60)
        payload, model = expected(args.current, args.build, native)
        require(os.write(future, model) == len(model), "Incomplete anonymous successor")
        require(os.write(target, payload) == len(payload), "Incomplete anonymous target")
        env = dict(os.environ, AK820_UPDATE_SOURCES=f"/proc/self/fd/{sources}",
                   AK820_UPDATE_TARGET=f"/proc/self/fd/{target}",
                   AK820_UPDATE_MODEL=f"/proc/self/fd/{future}")
        test = "ak820_update::discovery_tests::private_approved_updates_match_tagged_packers"
        result = subprocess.run([args.runner, "--ignored", "--exact", test], env=env,
                                pass_fds=(sources, target, future), stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, text=True, timeout=120, check=False)
        require(result.returncode == 0 and "test result: ok. 1 passed;" in result.stdout,
                "Update model failed or test was missing")
        print("PASS 10 published beta.5 sources and the exact beta.6 reset package")
        print("PASS modeled successor with independent settings preservation and reset bytes")
    finally:
        os.close(sources)
        os.close(target)
        os.close(future)


if __name__ == "__main__":
    main()
