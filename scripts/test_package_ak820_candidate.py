"""Offline package boundary tests; synthetic headers are not runnable builds."""
import hashlib
import json
from pathlib import Path
import struct
import re
import tempfile
import tarfile
import tomllib
import unittest
from unittest.mock import patch
import zipfile
import shutil
from urllib.parse import urlsplit

import ak820_package_metadata as metadata
import package_ak820_candidate as candidate
from ak820_package_metadata import public_inputs, runtime_identity
from test_ak820_installed_candidate import guard_windows_smoke_paths


def header(platform):
    kind, machine = candidate.PLATFORMS[platform]
    data = bytearray(512)
    if kind == "elf":
        data[:6] = b"\x7fELF\x02\x01"
        struct.pack_into("<H", data, 18, machine)
    elif kind == "pe":
        data[:2] = b"MZ"
        struct.pack_into("<I", data, 0x3C, 128)
        data[128:132] = b"PE\0\0"
        struct.pack_into("<H", data, 132, machine)
        struct.pack_into("<H", data, 152, 0x20B)
    else:
        data[:4] = b"\xcf\xfa\xed\xfe"
        struct.pack_into("<I", data, 4, machine)
    return bytes(data)


class CandidateTests(unittest.TestCase):
    def test_installer_permission_cannot_come_from_the_editor(self):
        check = Path("docs/session-evidence/BETA0701-KEYBOARD.json")
        receipt = json.loads((metadata.ROOT / check).read_bytes())
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / check).parent.mkdir(parents=True)
            with patch.object(metadata, "ROOT", root):
                for key in ("editor_grants_installation", "flashing_authorized", "release_approved",
                            "settings_writes_authorized", "physical_check"):
                    for value in (not receipt[key], None, int(receipt[key])):
                        with self.subTest(field=key, bad=value):
                            (root / check).write_text(json.dumps({**receipt, key: value}), encoding="utf-8")
                            with self.assertRaisesRegex(ValueError, "receipt or permissions"):
                                metadata.embedded_update()

    def test_missing_document_link_stops_packaging(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "guide.md").write_text("[missing](missing.md)", encoding="utf-8")
            with patch.object(candidate, "ROOT", root), patch.object(candidate, "DOCUMENTS", {"guide.md": "guide.md"}):
                with self.assertRaisesRegex(ValueError, "Broken documentation link"):
                    candidate.package_document("guide.md", "unused")
                (root / "missing.md").write_text("Public source", encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "Invalid source commit"):
                    candidate.package_document("guide.md", "unused")
                commit = "a" * 40
                (root / "guide.md").write_text("[report](data%20file.md#record)", encoding="utf-8")
                (root / "data file.md").write_text("## Record", encoding="utf-8")
                self.assertEqual(candidate.package_document("guide.md", commit).decode(),
                                 f"[report](https://github.com/dvino/ak-configurator/blob/{commit}/data%20file.md#record)")

    def test_windows_smoke_paths_must_stay_in_fresh_root(self):
        with tempfile.TemporaryDirectory() as directory, tempfile.TemporaryDirectory() as outside:
            root = Path(directory)
            local = root / "home/AppData/Local"
            roaming = root / "home/AppData/Roaming"
            guard_windows_smoke_paths(root, local, roaming)
            with self.assertRaisesRegex(ValueError, "escapes temporary root"):
                guard_windows_smoke_paths(root, Path(outside), roaming)
            with self.assertRaisesRegex(ValueError, "escapes temporary root"):
                guard_windows_smoke_paths(root, local, Path(outside))

    def test_public_inputs_reject_tampering(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            target = root / "assets/ak820"
            target.mkdir(parents=True)
            metadata = target / "beta0701-main.json"
            original = (candidate.ROOT / "assets/ak820/beta0701-main.json").read_bytes()
            metadata.write_bytes(original)
            self.assertEqual(public_inputs(root), {"offline/beta0701-main.json": original})
            for bad in (original[:-1], bytes([original[0] ^ 1]) + original[1:]):
                metadata.write_bytes(bad)
                with self.assertRaises(ValueError):
                    public_inputs(root)

    def test_runtime_identity_is_required_and_bound_to_inputs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "synthetic"
            binary.write_bytes(header("linux-x86_64"))
            runtime = root / "runtime.json"
            report = {"format": "ak-configurator-self-check-2", "platform": "linux-x86_64", "status": "passed",
                      "hardware_access": False, "network_access": False,
                      "application_version": tomllib.loads((candidate.ROOT / "Cargo.toml").read_text())["package"]["version"],
                      **runtime_identity()}
            for field in runtime_identity():
                runtime.write_text(json.dumps({**report, field: "0" * 64}))
                with self.assertRaisesRegex(ValueError, "Runtime self-check"):
                    candidate.build_package(binary, "linux-x86_64", root / "out", allow_dirty=True, runtime_check=runtime, cava_helper=binary)
            runtime.write_text(json.dumps(report))
            archive = candidate.build_package(binary, "linux-x86_64", root / "out", allow_dirty=True, runtime_check=runtime, cava_helper=binary)
            with tarfile.open(archive) as package:
                files = {x.name.split("/", 1)[1]: package.extractfile(x).read() for x in package.getmembers()}
            self.assertEqual(json.loads(files["runtime-self-check.json"]), report)
            self.assertEqual(json.loads(files["manifest.json"])["firmware_release"], report["candidate_release"])

    def test_wrong_architecture_and_truncated_headers_are_rejected(self):
        for platform in candidate.PLATFORMS:
            data = header(platform)
            candidate.check_architecture(data, platform)
            for other in candidate.PLATFORMS:
                if other != platform:
                    with self.assertRaises(ValueError):
                        candidate.check_architecture(data, other)
            with self.assertRaises(ValueError):
                candidate.check_architecture(data[:20], platform)

    def test_missing_helper_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "CAVA helper is required"):
            candidate.build_package("unused", "linux-x86_64", "unused")

    def test_runtime_report_must_belong_to_this_version_and_catalog(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "synthetic"
            binary.write_bytes(header("linux-x86_64"))
            runtime = root / "runtime.json"
            expected = {
                "format": "ak-configurator-self-check-2",
                "platform": "linux-x86_64", "status": "passed",
                "hardware_access": False, "network_access": False,
                "application_version": tomllib.loads((candidate.ROOT / "Cargo.toml").read_text())["package"]["version"],
                **runtime_identity(),
            }
            wrong_version = expected["application_version"] + "-other"
            for field, wrong in (("application_version", wrong_version),
                                 ("candidate_release", "v0.6.0-beta.2"),
                                 ("candidate_definition_sha256", "0" * 64)):
                with self.subTest(field=field):
                    self.assertNotEqual(wrong, expected[field])
                    runtime.write_text(json.dumps({**expected, field: wrong}))
                    output = root / field
                    with self.assertRaisesRegex(ValueError, "Runtime self-check"):
                        candidate.build_package(binary, "linux-x86_64", output, allow_dirty=True,
                                                runtime_check=runtime, cava_helper=binary)
                    self.assertFalse(output.exists())
            runtime.write_text("[]")
            with self.assertRaisesRegex(ValueError, "Runtime self-check"):
                candidate.build_package(binary, "linux-x86_64", root / "out", allow_dirty=True, runtime_check=runtime, cava_helper=binary)

    def test_candidate_contents_identity_hashes_and_no_overwrite(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "synthetic"
            binary.write_bytes(header("linux-x86_64"))
            archive = candidate.build_package(binary, "linux-x86_64", root / "out", allow_dirty=True, cava_helper=binary)
            with tarfile.open(archive, "r:gz") as package:
                contents = {item.name.split("/", 1)[1]: package.extractfile(item).read() for item in package.getmembers()}
                self.assertTrue({"ak-configurator", "INSTALL.en.md", "INSTALL.ru.md", "RGB-PLAN.en.md", "RGB-PLAN.ru.md", "manifest.json", "firmware-provenance.json", "SHA256SUMS", "LICENSE", "FONT-LICENSES.txt", "LUCIDE-LICENSE.txt", "eframe-LICENSE-MIT", "eframe-LICENSE-APACHE", "offline/beta0701-main.json"}.issubset(contents))
                self.assertEqual(contents["audio/cava"], binary.read_bytes())
                self.assertIn("audio-sources/fftw-3.3.10.tar.gz", contents)
                self.assertIn("audio-sources/cava-patched-source.tar.gz", contents)
                self.assertEqual(contents["LICENSE"], (candidate.ROOT / "LICENSE").read_bytes())
                for name in candidate.DOCUMENTS:
                    self.assertIn(name, contents)
                    for target in re.findall(r"\[[^\]\n]*\]\(([^\s)]+)\)", contents[name].decode("utf-8")):
                        link = urlsplit(target)
                        if not link.scheme and not link.netloc and link.path:
                            self.assertIn(link.path, contents, (name, target))
                for language in ("en", "ru"):
                    self.assertIn(f"(BUILD.{language}.md)".encode(), contents[f"MCP.{language}.md"])
                    self.assertIn(f"(MCP.{language}.md)".encode(), contents[f"BUILD.{language}.md"])
                self.assertIn(b"(INSTALL.en.md)", contents["DESKTOP.en.md"])
                for language in ("en", "ru"):
                    guide = f"KEYBOARD-UPDATE.{language}.md"
                    self.assertIn(guide, contents)
                    self.assertIn(f"({guide})".encode(), contents[f"DESKTOP.{language}.md"])
                    self.assertIn(f"(MCP.{language}.md)".encode(), contents[guide])
                self.assertIn(b"(INSTALL.ru.md)", contents["DESKTOP.ru.md"])
                self.assertIn(b"(audio-sources/REBUILD.md)", contents["THIRD-PARTY-AUDIO.en.md"])
                manifest = json.loads(contents["manifest.json"])
                self.assertEqual(manifest["audio_helper"]["sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
                self.assertEqual(manifest["audio_helper"]["path"], "audio/cava")
                for language in ("en", "ru"):
                    link = (f"https://github.com/dvino/ak-configurator/blob/{manifest['source_commit']}/"
                            "docs/session-evidence/BETA0701-KEYBOARD.json")
                    self.assertIn(link.encode(), contents[f"STATUS.{language}.md"])
                self.assertEqual(manifest["firmware_release"], "v0.7.0-beta.1")
                provenance = json.loads(contents["firmware-provenance.json"])
                self.assertEqual(provenance["format"], "ak-configurator-firmware-provenance-2")
                self.assertFalse(provenance["editor_grants_installation"])
                update = provenance["embedded_update"]
                self.assertTrue(update["requires_physical_hold"] and update["requires_device_check"])
                self.assertEqual(update["assets"]["firmware-bundle.zip"]["sha256"],
                                 runtime_identity()["embedded_bundle_sha256"])
                self.assertEqual(provenance["metadata_sha256"], hashlib.sha256(contents["offline/beta0701-main.json"]).hexdigest())
                self.assertFalse(any(name.startswith("offline/firmware-") for name in contents))
                self.assertEqual(manifest["binary_sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
                for line in contents["SHA256SUMS"].decode().splitlines():
                    expected, name = line.split("  ")
                    self.assertEqual(expected, hashlib.sha256(contents[name]).hexdigest())
                executable = next(item for item in package.getmembers() if item.name.endswith("/ak-configurator"))
                self.assertEqual(executable.mode & 0o777, 0o755)
            expected = Path(str(archive) + ".sha256").read_text().split()[0]
            self.assertEqual(expected, hashlib.sha256(archive.read_bytes()).hexdigest())
            with self.assertRaisesRegex(ValueError, "already exists"):
                candidate.build_package(binary, "linux-x86_64", root / "out", allow_dirty=True, cava_helper=binary)


if __name__ == "__main__":
    unittest.main()
