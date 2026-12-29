#!/usr/bin/env python3
"""Offline inventory and draft/publication identity checks."""
import tempfile
from pathlib import Path
import unittest
from ak820_stable_assets import expected_names, inventory, stage, verify_remote


class StableAssets(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.path = Path(self.temp.name)
        for name in expected_names():
            (self.path / name).write_bytes(name.encode())

    def tearDown(self):
        self.temp.cleanup()

    def remote(self, draft):
        return {"tag_name": "v0.1.0", "draft": draft, "prerelease": False,
                "assets": [{"name": name, "size": size, "digest": h, "state": "uploaded"}
                           for name, (size, h) in inventory(self.path).items()]}

    def test_exact_assets_and_publication(self):
        self.assertEqual(len(stage(self.path)), 37)
        verify_remote(self.path, self.remote(True), True)
        verify_remote(self.path, self.remote(False), False)
        for key, value in (("tag_name", "v0.1.1"), ("draft", True), ("prerelease", True)):
            release = self.remote(False)
            release[key] = value
            with self.assertRaises(ValueError):
                verify_remote(self.path, release, False)
        for key, value in (("digest", "sha256:" + "0"*64), ("size", 0), ("state", "new")):
            release = self.remote(False)
            release["assets"][0][key] = value
            with self.assertRaises(ValueError):
                verify_remote(self.path, release, False)

    def test_missing_extra_or_corrupted_assets_rejected(self):
        extra = self.path / "extra"
        extra.write_text("extra")
        with self.assertRaises(ValueError):
            stage(self.path)
        extra.unlink()
        item = self.path / sorted(expected_names())[0]
        saved = item.read_bytes()
        item.unlink()
        with self.assertRaises(ValueError):
            stage(self.path)
        item.write_bytes(saved)
        stage(self.path)
        item.write_bytes(b"corrupted")
        with self.assertRaises(ValueError):
            inventory(self.path)


if __name__ == "__main__":
    unittest.main()
