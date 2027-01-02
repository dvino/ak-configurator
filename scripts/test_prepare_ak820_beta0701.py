#!/usr/bin/env python3
from unittest.mock import patch
import json
from pathlib import Path
import tempfile
import unittest

import prepare_ak820_beta0701 as importer

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / 'assets/ak820'


def encoded(value):
    return json.dumps(value, sort_keys=True).encode()


def fixture():
    # Retag the previous public bundle solely to exercise importer checks.
    data = {name: (ASSETS / ('beta7-' + name)).read_bytes() for name in importer.NAMES}
    release = json.loads(data['release-catalog.json'])
    release['update_policy']['settings_backward_compatible'] = False
    release['tag'] = importer.TAG
    data['release-catalog.json'] = encoded(release)
    return data


class PackerImportTests(unittest.TestCase):
    def test_packer_loads_lazy_helpers_only_from_the_chosen_source(self):
        import sys
        import types
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            util = directory / 'qmk-8051-ak820/util'
            util.mkdir(parents=True)
            (util / 'pack_ak820.py').write_text('def read():\n    import ak820_extension_settings as ext\n    return ext.value\n')
            (util / 'ak820_extension_settings.py').write_text('value = "from checked directory"\n')
            previous = types.ModuleType('ak820_extension_settings')
            previous.value = 'unrelated checkout'
            with patch.dict(sys.modules, {'ak820_extension_settings': previous}), \
                    patch.object(importer, '_pack_code', side_effect=lambda pack, *_: pack.read()):
                paths = sys.path.copy()
                for _ in range(2):
                    self.assertEqual(importer.packed_digest(b'', b'', directory, None), 'from checked directory')
                    self.assertIs(sys.modules['ak820_extension_settings'], previous)
                    self.assertEqual(sys.path, paths)


class ImportTests(unittest.TestCase):
    def setUp(self):
        # Public tests have no native reference. Only substitute the private packing step.
        pin = json.loads(fixture()['main.json'])['settings_identity']['code_sha256']
        packer = patch.object(importer, 'packed_digest', return_value=pin)
        self.packer = packer.start()
        self.addCleanup(packer.stop)

    def test_prepare_is_reproducible_and_refuses_existing_output(self):
        data = fixture()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = root / 'inputs'
            inputs.mkdir()
            pins = {}
            for name, blob in data.items():
                (inputs / name).write_bytes(blob)
                pins[name] = {'size': len(blob), 'sha256': importer.digest(blob)}
            receipt = root / 'receipt.json'
            receipt.write_bytes(encoded(pins))
            importer.prepare(inputs, receipt, root / 'a', None, None)
            importer.prepare(inputs, receipt, root / 'b', None, None)
            for name in importer.NAMES:
                self.assertEqual((root / 'a' / ('beta0701-' + name)).read_bytes(), data[name])
                self.assertEqual((root / 'b' / ('beta0701-' + name)).read_bytes(), data[name])
            with self.assertRaises(ValueError):
                importer.prepare(inputs, receipt, root / 'a', None, None)
            (inputs / 'main.json').write_bytes(b'changed')
            with self.assertRaises(ValueError):
                importer.prepare(inputs, receipt, root / 'bad', None, None)
            self.assertFalse((root / 'bad').exists())

    def test_synthetic_target_selection_and_output_prefix(self):
        beta1 = fixture()
        beta2 = beta1.copy()
        release = json.loads(beta2['release-catalog.json'])
        release['tag'] = 'v0.7.0-beta.2'
        beta2['release-catalog.json'] = encoded(release)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = root / 'inputs'
            inputs.mkdir()
            receipt = root / 'receipt.json'
            for data, target, prefix in ((beta1, importer.TAG, 'beta0701'),
                                         (beta2, 'v0.7.0-beta.2', 'beta0702')):
                for name, blob in data.items():
                    (inputs / name).write_bytes(blob)
                receipt.write_bytes(encoded({name: {'size': len(blob), 'sha256': importer.digest(blob)}
                                             for name, blob in data.items()}))
                importer.prepare(inputs, receipt, root / prefix, None, None, target)
                self.assertEqual(sorted(p.name for p in (root / prefix).iterdir()),
                                 sorted(prefix + '-' + name for name in importer.NAMES))
                other = 'v0.7.0-beta.2' if target == importer.TAG else importer.TAG
                with self.assertRaisesRegex(ValueError, 'tag or profiles'):
                    importer.prepare(inputs, receipt, root / (prefix + '-wrong'), None, None, other)
                self.assertFalse((root / (prefix + '-wrong')).exists())
            with self.assertRaisesRegex(ValueError, 'Unsupported target'):
                importer.prepare(inputs, receipt, root / 'unknown', None, None, 'v0.7.0-beta.3')

    def test_rejects_malformed_derived_defaults_and_modules(self):
        for field, value, reason in (
            ('settings_defaults', [0] * 52, 'Invalid derived defaults'),
            ('settings_defaults', [True] * 52, 'Invalid derived defaults'),
            ('default_layers', [[0] * 128, [False] * 128], 'Invalid derived defaults'),
            ('default_encoders', [[0, 0], [0, 65536]], 'Invalid derived defaults'),
        ):
            with self.subTest(field=field, value=value[0]):
                data = fixture()
                candidate = json.loads(data['main.json'])
                candidate[field] = value
                data['main.json'] = encoded(candidate)
                with self.assertRaisesRegex(ValueError, reason):
                    importer.validate(data, None, None)
        data = fixture()
        candidate = json.loads(data['main.json'])
        matrix = json.loads(data['firmware-matrix.json'])
        candidate['optional_features'][0] = candidate['optional_features'][1]
        matrix['profiles'][0]['optional_features'] = candidate['optional_features']
        data['main.json'] = encoded(candidate)
        data['firmware-matrix.json'] = encoded(matrix)
        release = json.loads(data['release-catalog.json'])
        blob = data['firmware-matrix.json']
        release['assets']['firmware-matrix.json'] = {'size': len(blob), 'sha256': importer.digest(blob)}
        data['release-catalog.json'] = encoded(release)
        with self.assertRaisesRegex(ValueError, 'module or settings contract'):
            importer.validate(data, None, None)

    def test_rejects_unexpected_or_ill_typed_contracts_even_if_metadata_agrees(self):
        for fault in ('modules', 'version', 'limit', 'keycode', 'direct'):
            with self.subTest(fault=fault):
                data = fixture()
                candidate = json.loads(data['main.json'])
                matrix = json.loads(data['firmware-matrix.json'])
                row = matrix['profiles'][0]
                settings = candidate['settings_identity']
                if fault == 'modules':
                    first = candidate['optional_features'][0]
                    for names in (candidate['optional_features'], settings['features'],
                                  candidate['configuration']['optional_features']):
                        names[names.index(first)] = 'unreviewed'
                    enabled = candidate['capabilities']['optional_modules']
                    enabled['unreviewed'] = enabled.pop(first)
                elif fault == 'version':
                    candidate['configuration']['compact_controls_version'] = 4.0
                elif fault == 'limit':
                    candidate['fixed_limits']['encoders'] = True
                elif fault == 'keycode':
                    settings['supported_keycodes'][0] = False
                else:
                    settings['direct_protocol'] = True
                for field in ('configuration', 'settings_identity', 'optional_features', 'capabilities'):
                    row[field] = candidate[field]
                data['main.json'] = encoded(candidate)
                blob = data['firmware-matrix.json'] = encoded(matrix)
                release = json.loads(data['release-catalog.json'])
                release['assets']['firmware-matrix.json'] = {'size': len(blob), 'sha256': importer.digest(blob)}
                data['release-catalog.json'] = encoded(release)
                with self.assertRaisesRegex(ValueError, 'module or settings contract|supported keycodes'):
                    importer.validate(data, None, None)
                self.packer.assert_not_called()

    def test_rejects_missing_or_mismatched_review_record_before_packing(self):
        for fault in ('missing', 'changed', 'size'):
            with self.subTest(fault=fault):
                data = fixture()
                release = json.loads(data['release-catalog.json'])
                assets = release['assets']
                name = 'profiles/main/reviews/independent-review.md'
                if fault == 'missing':
                    del assets[name]
                elif fault == 'changed':
                    assets[name]['sha256'] = '0' * 64
                else:
                    assets[name]['size'] = float(assets[name]['size'])
                data['release-catalog.json'] = encoded(release)
                with self.assertRaisesRegex(ValueError, 'bundle contents|asset mismatch|asset size'):
                    importer.validate(data, None, None)
                self.packer.assert_not_called()

    def test_rejects_mismatched_packed_code_and_real_old_tag(self):
        data = fixture()
        self.packer.return_value = importer.digest(bytes(0xd700 - 0x2800))
        with self.assertRaisesRegex(ValueError, 'Packed CODE derived from bundled IHX'):
            importer.validate(data, None, None)
        self.packer.assert_called_once()
        altered = data.copy()
        altered['release-catalog.json'] = (ASSETS / 'beta7-release-catalog.json').read_bytes()
        with self.assertRaisesRegex(ValueError, 'tag or profiles'):
            importer.validate(altered, None, None)

    def test_requires_explicit_reset_even_with_exact_scope(self):
        for flag in (True, None, 0, 'false'):
            data = fixture()
            release = json.loads(data['release-catalog.json'])
            policy = release['update_policy']
            if flag is None:
                del policy['settings_backward_compatible']
            else:
                policy['settings_backward_compatible'] = flag
            data['release-catalog.json'] = encoded(release)
            with self.assertRaisesRegex(ValueError, 'settings reset'):
                importer.validate(data, None, None)

    def test_catalogs_must_agree_on_permissions_and_reset(self):
        for name, section, field, value, reason in [
            ('firmware-matrix.json', 'settings_transitions', 'source', 'a' * 64, 'settings transfer'),
            ('firmware-matrix.json', 'profiles', 'installable', False, 'policy'),
            ('capability-catalog.json', 'images', 'settings_writes_authorized', True, 'policy'),
            ('capability-catalog.json', None, 'release_approved', False, 'policy'),
            ('capability-catalog.json', 'images', 'flashing_authorized', False, 'policy'),
            ('capability-catalog.json', 'images', 'hardware_validated', True, 'policy'),
            ('capability-catalog.json', 'images', 'migration', {}, 'settings reset'),
        ]:
            with self.subTest(section=section, field=field):
                data = fixture()
                document = json.loads(data[name])
                record = document[section][0] if section else document
                if field == 'migration':
                    record = record['module_storage']
                record[field] = value
                data[name] = encoded(document)
                release = json.loads(data['release-catalog.json'])
                release['assets'][name] = {'size': len(data[name]), 'sha256': importer.digest(data[name])}
                data['release-catalog.json'] = encoded(release)
                with self.assertRaisesRegex(ValueError, reason):
                    importer.validate(data, None, None)

    def test_rejects_missing_image_or_changed_permissions(self):
        data = fixture()
        for key, value in [('flashing_authorized_images', None), ('release_approved', False),
                           ('flashing_authorized', False), ('settings_writes_authorized', True),
                           ('update_policy', {})]:
            with self.subTest(key=key):
                release = json.loads(data['release-catalog.json'])
                if value is None:
                    del release[key]
                else:
                    release[key] = value
                with self.assertRaisesRegex(ValueError, 'policy|packed image'):
                    importer.validate({**data, 'release-catalog.json': encoded(release)}, None, None)

    def test_rejects_duplicate_json_and_artifact_mismatch(self):
        with self.assertRaisesRegex(ValueError, 'Duplicate'):
            importer.parse_json(b'{"a":1,"a":2}')
        with self.assertRaisesRegex(ValueError, 'Non-finite'):
            importer.parse_json(b'{"a":NaN}')
        data = fixture()
        candidate = json.loads(data['main.json'])
        candidate['identity']['ihx_sha256'] = '0' * 64
        data['main.json'] = encoded(candidate)
        with self.assertRaisesRegex(ValueError, 'Candidate/matrix'):
            importer.validate(data, None, None)


def check_private_repack(source, native_reference):
    """Run separately inside the offline sandbox using the real firmware packer."""
    data = fixture()
    importer.validate(data, source, native_reference)
    # Contradict the real IHX with a different CODE digest in *every* catalog.
    wrong = importer.digest(bytes(0xd700 - 0x2800))
    candidate = json.loads(data['main.json'])
    matrix = json.loads(data['firmware-matrix.json'])
    release = json.loads(data['release-catalog.json'])
    candidate['settings_identity']['code_sha256'] = wrong
    matrix['profiles'][0]['settings_identity']['code_sha256'] = wrong
    release['flashing_authorized_images'][0]['code_sha256'] = wrong
    data['main.json'] = encoded(candidate)
    data['firmware-matrix.json'] = encoded(matrix)
    release['assets']['firmware-matrix.json'] = {
        'size': len(data['firmware-matrix.json']), 'sha256': importer.digest(data['firmware-matrix.json'])}
    data['release-catalog.json'] = encoded(release)
    with unittest.TestCase().assertRaisesRegex(ValueError, 'Packed CODE derived from bundled IHX'):
        importer.validate(data, source, native_reference)


if __name__ == '__main__':
    unittest.main()
