"""Enforce the single AK820 beta.6 build policy across the runtime and package."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'scripts'))
import ak820_package_metadata as package
from capture_ak820_settings import verify_inputs


class CandidateTest(unittest.TestCase):
    def test_only_the_current_contract_is_distributed(self):
        inputs = package.public_inputs()
        self.assertEqual(list(inputs), ['offline/beta6-main.json'])
        row = json.loads(next(iter(inputs.values())))
        self.assertEqual(package.RELEASE, 'v0.6.0-beta.6')
        self.assertEqual(row['profile'], 'main')
        self.assertEqual(row['identity']['profile'], row['profile'])
        self.assertFalse(row['installable'])
        self.assertFalse(row['release_approved'])
        self.assertEqual(row['settings_status'], 'candidate-only')
        evidence = package.provenance()
        self.assertFalse(evidence["editor_grants_installation"])
        embedded = evidence["embedded_update"]
        self.assertTrue(embedded["published_target"])
        self.assertTrue(embedded["requires_device_check"])
        self.assertTrue(embedded["requires_physical_hold"])
        self.assertFalse(embedded["hardware_validated"])
        self.assertEqual(set(embedded["assets"]), {"release-catalog.json", "capability-catalog.json",
                                                   "firmware-matrix.json", "firmware-bundle.zip"})
        implementation = (ROOT / 'src/ak820_current.rs').read_text(encoding='utf-8')
        catalog = (ROOT / 'src/ak820_update/catalog.rs').read_text(encoding='utf-8')
        for key, pin in package.runtime_identity().items():
            if key.startswith("embedded_"):
                self.assertIn('"' + pin + '"', catalog)
                continue
            self.assertIn('"' + pin + '"', implementation)
        # These are published installer declarations. The desktop session
        # and its separate Vial access rules are exercised by the Rust tests.
        assets = ROOT / 'assets/ak820'
        release = json.loads((assets / 'beta6-release-catalog.json').read_bytes())
        capabilities = json.loads((assets / 'beta6-capability-catalog.json').read_bytes())
        self.assertEqual(len(capabilities['images']), 1)
        for item in (release, capabilities, capabilities['images'][0]):
            self.assertIs(item['settings_writes_authorized'], False)

    def test_editor_matches_the_published_keyboard_receipt(self):
        receipt = json.loads((ROOT / 'docs/session-evidence/BETA1-KEYBOARD.json').read_bytes())
        raw = package.public_inputs()['offline/beta6-main.json']
        row = json.loads(raw)
        settings = row['settings_identity']
        self.assertEqual(receipt['tag'], package.RELEASE)
        self.assertEqual(receipt['url'], 'https://github.com/dvino/ak820/releases/tag/' + package.RELEASE)
        self.assertEqual(receipt['metadata_sha256'], hashlib.sha256(raw).hexdigest())
        self.assertEqual(receipt['profile'], row['profile'])
        self.assertEqual(receipt['identity'], row['identity'])
        self.assertEqual(receipt['packed_code_sha256'], settings['code_sha256'])
        self.assertEqual(receipt['settings_record_version'], settings['settings_record_version'])
        self.assertEqual(receipt['modules'], len(row['optional_features']))
        self.assertEqual(receipt['vial'], row['configuration']['runtime_qmk_settings'])
        self.assertEqual(receipt['ak820'], row['configuration']['runtime_ak820_settings'])
        self.assertIs(receipt['settings_writes_authorized'], False)
        self.assertIs(receipt['installable_by_configurator'], False)
        self.assertIs(receipt['physical_check'], False)

    def test_one_complete_editor(self):
        row = json.loads(package.public_inputs()['offline/beta6-main.json'])
        modules = row['capabilities']['optional_modules']
        self.assertEqual(len(modules), 17)
        self.assertEqual(list(map(len, row['default_layers'])), [128, 128])
        self.assertEqual(row['default_encoders'], [[0xaa, 0xa9], [0xbc, 0xbb]])
        self.assertEqual(row['default_layers'][1][114], 0x7820)
        self.assertEqual(row['default_layers'][1][88], 0xa9)
        self.assertEqual(modules, dict.fromkeys(row['optional_features'], True))
        for family, ids in [('qmk', [1, 2, 3, 4, 6, 7, 18, 19]), ('ak820', [22, 23])]:
            self.assertEqual(row['capabilities'][f'runtime_{family}_settings_ids'], ids)
            self.assertEqual(row['configuration'][f'runtime_{family}_settings'], ids)
        self.assertEqual(row['fixed_limits'], {
            'layers': 6, 'encoders': 1, 'macros': 16, 'macro_bytes': 8192, 'combos': 8,
            'tap_dance': 8, 'key_overrides': 8, 'rgb_leds': 82, 'rgb_maximum_brightness': 160,
        })
        settings = row['settings_identity']
        self.assertEqual(settings['profile'], 'main')
        self.assertEqual(settings['ihx_sha256'], row['identity']['ihx_sha256'])
        self.assertEqual(settings['nvm_schema'], 0x082003)
        self.assertEqual(settings['settings_record_version'], 3)
        self.assertEqual(settings['leader_default']['milliseconds'], 300)
        self.assertEqual(bytes(row['settings_defaults']),
                         bytes.fromhex('51530311ff002800c80000005000af00000100002c011a4b'))
        self.assertEqual(settings['direct_protocol'], 1)
        self.assertEqual(settings['compact_controls_version'], 3)
        self.assertTrue(settings['combo_media'])
        self.assertIn('caps-word-toggle', settings['combo_actions'])
        codes = settings['supported_keycodes']
        self.assertEqual(len(codes), 15408)
        self.assertEqual(codes, sorted(set(codes)))


class ModelInputTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.build = Path(temporary.name)
        self.identity = {}
        self.entries = []
        self.model = {"identity": self.identity}
        for ext in ("ihx", "map", "mem"):
            self.add_file(f"ajazz_ak820_vial.{ext}")
            self.identity[ext + "_sha256"] = self.entries[-1]["sha256"]
        self.first = self.add_file("dce/a/common.rst")
        self.second = self.add_file("dce/b/common.rst")
        self.report = self.build / "build-report.json"
        self.pin_report()

    def add_file(self, name):
        data = name.encode("ascii")
        path = self.build / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        self.entries.append({"path": ".build/run/main/" + name, "size": len(data),
                             "sha256": hashlib.sha256(data).hexdigest()})
        return path

    def pin_report(self):
        data = json.dumps({"artifacts": self.entries}).encode()
        self.report.write_bytes(data)
        self.identity["build_report_sha256"] = hashlib.sha256(data).hexdigest()

    def test_build_paths_and_hashes_match(self):
        verify_inputs(self.build, self.model)
        self.second.write_bytes(self.first.read_bytes())
        with self.assertRaises(ValueError):
            verify_inputs(self.build, self.model)

    def test_missing_extra_or_renamed_symbols_cannot_enter_the_emulator(self):
        for fault in ("missing", "extra", "rename"):
            with self.subTest(fault=fault):
                other = self.first.with_name("another.rst")
                other.unlink(missing_ok=True)
                self.first.write_bytes(b"dce/a/common.rst")
                if fault == "extra":
                    other.write_bytes(self.first.read_bytes())
                elif fault == "rename":
                    self.first.rename(other)
                else:
                    self.first.unlink()
                with self.assertRaises(ValueError):
                    verify_inputs(self.build, self.model)

    def test_report_is_required_and_bound_to_the_contract(self):
        self.report.write_bytes(self.report.read_bytes() + b" ")
        with self.assertRaises(ValueError):
            verify_inputs(self.build, self.model)
        self.report.unlink()
        with self.assertRaises(ValueError):
            verify_inputs(self.build, self.model)

    def test_ambiguous_or_empty_listings_are_rejected(self):
        self.entries.append(self.entries[-1])
        self.pin_report()
        with self.assertRaises(ValueError):
            verify_inputs(self.build, self.model)
        self.entries = self.entries[:3]
        self.first.unlink()
        self.second.unlink()
        self.pin_report()
        with self.assertRaises(ValueError):
            verify_inputs(self.build, self.model)


if __name__ == '__main__':
    unittest.main()
