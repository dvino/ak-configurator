"""Enforce the single AK820 0.7.0-beta.1 build policy across the runtime and package."""
import binascii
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
from stage_ak820_cpu_profile import release_report, stage


class CandidateTest(unittest.TestCase):
    def test_only_the_current_contract_is_distributed(self):
        inputs = package.public_inputs()
        self.assertEqual(list(inputs), ['offline/beta0701-main.json'])
        row = json.loads(next(iter(inputs.values())))
        self.assertEqual(package.RELEASE, 'v0.7.0-beta.1')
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
        release = json.loads((assets / 'beta0701-release-catalog.json').read_bytes())
        capabilities = json.loads((assets / 'beta0701-capability-catalog.json').read_bytes())
        self.assertEqual(len(capabilities['images']), 1)
        self.assertEqual(release['update_policy']['update_protocol'], 'ak820-wired-1')
        self.assertIs(release['update_policy']['settings_backward_compatible'], False)
        image = capabilities['images'][0]
        # The release step promotes the catalog and this one exact image.
        # A development catalog cannot authorize an installation.
        for item in (release, capabilities, image):
            self.assertIs(item['release_approved'], True)
            self.assertIs(item['flashing_authorized'], True)
            self.assertIs(item['settings_writes_authorized'], False)
            self.assertIs(item['hardware_validated'], False)
        self.assertEqual(release['installable_profiles'], ['main'])
        self.assertEqual(release['flashing_authorized_images'], [{
            'profile': 'main',
            'ihx_sha256': row['identity']['ihx_sha256'],
            'code_sha256': row['settings_identity']['code_sha256'],
        }])
        self.assertEqual(image['profile'], 'main')
        self.assertEqual(image['build_identity'], row['identity'])
        matrix = json.loads((assets / 'beta0701-firmware-matrix.json').read_bytes())
        self.assertEqual(len(matrix['profiles']), 1)
        target = matrix['profiles'][0]
        for field in ('identity', 'profile', 'configuration', 'settings_identity'):
            self.assertEqual(target[field], row[field], field)
        self.assertIs(target['installable'], True)
        self.assertIs(target['release_approved'], True)
        self.assertEqual(image['code_identity']['ranges'], [
            {'start': 0x28a0, 'end_exclusive': 0x3000},
            {'start': 0x3027, 'end_exclusive': 0xd700},
        ])
        self.assertEqual(image['module_storage']['schema'], 0x082004)
        self.assertIn('mouse-keys', image['module_storage']['limits']['tap_dance']['special_action_outputs'])
        modules = image['module_storage']['modules']
        self.assertEqual(modules['ak820_settings']['enabled_selectors'], [22, 23])
        self.assertEqual(modules['ak820_header']['enabled_selectors'], [24, 25])
        qmk = modules['qmk_settings']
        self.assertEqual(qmk['enabled_qsids'], [*range(1, 8), *range(9, 28)])
        self.assertEqual((qmk['record_offset'], qmk['record_version'], qmk['stored_record_bytes']),
                         (0x780, 4, 52))
        for name, start in [('tap_dance', 0x6c4), ('key_overrides', 0x718)]:
            entry = modules[name]
            self.assertEqual((entry['enabled_entries'], entry['stored_entries'], entry['entry_bytes']),
                             (8, 8, 10))
            self.assertEqual(entry['entry_offsets'], list(range(start, start + 80, 10)))
        alt = modules['alt_repeat_keys']
        self.assertEqual((alt['enabled_entries'], alt['stored_entries'], alt['entry_bytes']), (8, 8, 6))
        self.assertEqual(alt['entry_offsets'], list(range(0x7c0, 0x7f0, 6)))

    def test_first_stable_catalog_is_a_pinned_documentation_only_alias(self):
        assets = ROOT / 'assets/ak820'
        old = json.loads((assets / 'beta7-release-catalog.json').read_bytes())
        raw = (assets / 'stable-release-catalog.json').read_bytes()
        new = json.loads(raw)
        self.assertEqual(hashlib.sha256(raw).hexdigest(),
                         '0f4fc4bb84f9e4964063a8280d398ac70d14cd6a312f149e8e26b05270f11db8')
        self.assertEqual(new['tag'], 'v0.6.0')
        self.assertEqual(new['status'], 'stable')
        # Permit no contract/asset change beyond these documented text files.
        docs = {'README.md', 'docs/ru/README.md', 'docs/INSTALL.md',
                'docs/ru/INSTALL.md', 'docs/STATUS.md', 'docs/ru/STATUS.md',
                'docs/CONFIGURATION.md', 'docs/ru/CONFIGURATION.md',
                'docs/SETTINGS-BACKUP.md', 'docs/ru/SETTINGS-BACKUP.md',
                'INSTALL-en.md', 'INSTALL-ru.md'}
        self.assertEqual(set(old['assets']), set(new['assets']))
        self.assertEqual({name for name in old['assets'] if old['assets'][name] != new['assets'][name]}, docs)
        new['tag'], new['status'] = old['tag'], old['status']
        new['assets'] = {name:old['assets'][name] for name in new['assets']}
        self.assertEqual(new, old)
        implementation = (ROOT / 'src/ak820_update/catalog.rs').read_text(encoding='utf-8')
        self.assertIn(hashlib.sha256(raw).hexdigest(), implementation)
        self.assertIn('stable-release-catalog.json', implementation)

    def test_editor_matches_the_published_keyboard_receipt(self):
        receipt = json.loads((ROOT / 'docs/session-evidence/BETA0701-KEYBOARD.json').read_bytes())
        raw = package.public_inputs()['offline/beta0701-main.json']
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
        self.assertIs(receipt['editor_grants_installation'], False)
        self.assertIs(receipt['release_approved'], True)
        self.assertIs(receipt['flashing_authorized'], True)
        self.assertIs(receipt['physical_check'], False)

    def test_one_complete_editor(self):
        row = json.loads(package.public_inputs()['offline/beta0701-main.json'])
        modules = row['capabilities']['optional_modules']
        self.assertEqual(len(modules), 17)
        self.assertEqual(list(map(len, row['default_layers'])), [128, 128])
        self.assertEqual(row['default_encoders'], [[0xaa, 0xa9], [0xbc, 0xbb]])
        self.assertEqual(row['default_layers'][1][114], 0x7820)
        self.assertEqual(row['default_layers'][1][88], 0xa9)
        self.assertEqual(modules, dict.fromkeys(row['optional_features'], True))
        for family, ids in [('qmk', [*range(1, 8), *range(9, 28)]), ('ak820', [22, 23, 24, 25])]:
            self.assertEqual(row['capabilities'][f'runtime_{family}_settings_ids'], ids)
            self.assertEqual(row['configuration'][f'runtime_{family}_settings'], ids)
        self.assertEqual(row['fixed_limits'], {
            'layers': 6, 'encoders': 1, 'macros': 16, 'macro_bytes': 4096, 'combos': 8,
            'tap_dance': 8, 'key_overrides': 8, 'rgb_leds': 82, 'rgb_maximum_brightness': 160,
        })
        settings = row['settings_identity']
        self.assertEqual(settings['profile'], 'main')
        self.assertEqual(settings['ihx_sha256'], row['identity']['ihx_sha256'])
        self.assertEqual(row['capabilities']['dynamic_entries'], {'combos': 8, 'tap_dance': 8, 'key_overrides': 8})
        self.assertEqual(settings['nvm_schema'], 0x082004)
        self.assertEqual(settings['settings_record_version'], 4)
        self.assertEqual(settings['leader_default']['milliseconds'], 300)
        defaults = bytes(row['settings_defaults'])
        self.assertEqual(len(defaults), 52)
        self.assertEqual(defaults[:5], bytes.fromhex('5153042dff'))
        self.assertEqual(int.from_bytes(defaults[20:22], 'little'), settings['leader_default']['milliseconds'])
        self.assertEqual(int.from_bytes(defaults[50:], 'little'), binascii.crc_hqx(defaults[:50], 0xffff))
        self.assertEqual(settings['direct_protocol'], 1)
        self.assertEqual(settings['compact_controls_version'], 4)
        self.assertTrue(settings['combo_media'])
        self.assertEqual(settings['combo_actions'], ['caps-word-toggle', 'mouse-keys'])
        codes = settings['supported_keycodes']
        self.assertEqual(len(codes), 15866)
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

    def test_public_report_is_bound_to_the_editor(self):
        model = json.loads(package.public_inputs()["offline/beta0701-main.json"])
        self.assertEqual(package.sha256(release_report()), model["identity"]["build_report_sha256"])

    def test_staged_profile_uses_the_published_report_and_preserves_local_inputs(self):
        report = self.report.read_bytes()
        local = report + b" "
        self.report.write_bytes(local)
        with tempfile.TemporaryDirectory() as output:
            profile = stage(self.build, Path(output), self.model, report)
            verify_inputs(profile, self.model)
            self.assertEqual((profile / "build-report.json").read_bytes(), report)
            self.assertEqual(self.report.read_bytes(), local)
            self.assertEqual(self.first.read_bytes(), (profile / "dce/a/common.rst").read_bytes())
            with self.assertRaises(ValueError):
                stage(self.build, self.build, self.model, report)
            with self.assertRaises(ValueError):
                stage(self.build, Path(output), self.model, local)
            self.second.write_bytes(b"modified listing")
            with self.assertRaises(ValueError):
                stage(self.build, Path(output), self.model, report)
            # stage resolves its root, including /var aliases and Windows short paths.
            self.assertEqual(list(Path(output).resolve(strict=True).iterdir()), [profile])
            verify_inputs(profile, self.model)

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
