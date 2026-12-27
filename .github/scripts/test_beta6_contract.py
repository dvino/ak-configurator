"""Enforce the single AK820 beta.6 build policy across the runtime and package."""
import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'scripts'))
import ak820_package_metadata as package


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
        self.assertEqual(package.provenance()['installable'], False)
        implementation = (ROOT / 'src/ak820_current.rs').read_text(encoding='utf-8')
        for pin in package.runtime_identity().values():
            self.assertIn('"' + pin + '"', implementation)
        for flag in ['SAVED_WRITES', 'BACKUP', 'RESTORE', 'FLASHING']:
            self.assertIn(f'const {flag}_AUTHORIZED: bool = false;', implementation)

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


if __name__ == '__main__':
    unittest.main()
