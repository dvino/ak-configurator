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
