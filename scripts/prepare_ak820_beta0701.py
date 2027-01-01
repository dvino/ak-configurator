#!/usr/bin/env python3
"""Import locally pinned 0.7.0-beta.1 artifacts; no download or device access.

The receipt is an independently verified JSON mapping of input filenames to
{"size": integer, "sha256": lowercase hex}. Use a trusted local firmware packer
and a private read-only native reference. Packed bytes stay in memory. The candidate must be produced
from the exact build using derive_ak820_candidate.py and independently reviewed.
This importer checks consistency, not release provenance or device authorization.
"""
import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import sys
import tempfile
import zipfile

TAG = 'v0.7.0-beta.1'
NAMES = ('main.json', 'release-catalog.json', 'firmware-matrix.json',
         'capability-catalog.json', 'firmware-bundle.zip')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def parse_json(data):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, 'Duplicate JSON key: ' + key)
            result[key] = value
        return result
    return json.loads(data, object_pairs_hook=unique)


def one(rows, key):
    require(isinstance(rows, list) and len(rows) == 1 and
            isinstance(rows[0], dict) and rows[0].get(key) == 'main',
            'Expected exactly the main profile')
    return rows[0]


def checked_inputs(directory, receipt):
    pins = parse_json(receipt.read_bytes())
    require(isinstance(pins, dict) and set(pins) == set(NAMES), 'Receipt must pin exactly the five inputs')
    data = {}
    for name in NAMES:
        pin = pins[name]
        require(isinstance(pin, dict) and set(pin) == {'size', 'sha256'} and
                type(pin['size']) is int and pin['size'] >= 0 and
                isinstance(pin['sha256'], str) and re.fullmatch(r'[0-9a-f]{64}', pin['sha256']),
                'Invalid receipt entry: ' + name)
        data[name] = (directory / name).read_bytes()
        require(len(data[name]) == pin['size'] and digest(data[name]) == pin['sha256'],
                'Input differs from receipt: ' + name)
    return data


def packed_digest(ihx, map_bytes, source, native_reference):
    sys.path.insert(0, str(source.resolve(strict=True) / 'qmk-8051-ak820/util'))
    try:
        import pack_ak820 as pack
    finally:
        sys.path.pop(0)
    require(Path(pack.__file__).resolve() == (source / 'qmk-8051-ak820/util/pack_ak820.py').resolve(),
            'Unexpected firmware packer')
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'application.ihx'
        path.write_bytes(ihx)
        code = pack.read_ihex(path)
    schema = 0x082004
    nvm, _ = pack.initial_nvm_for_target(pack.empty_nvm(), target_build_id=schema,
                                         code=code, map_bytes=map_bytes)
    payload = pack.pack(code, pack.parse_symbols_bytes(map_bytes), native_reference.read_bytes(),
                        nvm, False, target_build_id=schema)
    pack.verify_payload(payload, target_build_id=schema)
    require((pack.APP_START, pack.CODE_END) == (0x2800, 0xd700), 'Unexpected CODE range')
    return digest(payload[:pack.CODE_END - pack.APP_START])


def validate(data, source, native_reference):
    candidate = parse_json(data['main.json'])
    release = parse_json(data['release-catalog.json'])
    matrix = parse_json(data['firmware-matrix.json'])
    caps = parse_json(data['capability-catalog.json'])
    require(release.get('tag') == TAG and release.get('default_profile') == 'main' and
            release.get('catalog_profiles') == ['main'] and release.get('installable_profiles') == ['main'],
            'Unexpected release tag or profiles')
    for name in ('firmware-matrix.json', 'capability-catalog.json'):
        require(release['assets'].get(name) == {'size': len(data[name]), 'sha256': digest(data[name])},
                'Release catalog asset mismatch: ' + name)
    row = one(matrix['profiles'], 'profile')
    image = one(caps['images'], 'profile')
    require(candidate.get('profile') == 'main' and candidate.get('installable') is False and
            candidate.get('release_approved') is False, 'Expected a non-installable derived candidate')
    for key in ('identity', 'configuration', 'capabilities', 'optional_features', 'settings_identity'):
        require(candidate.get(key) is not None and candidate[key] == row.get(key), 'Candidate/matrix mismatch: ' + key)
    identity = candidate['identity']
    settings = candidate['settings_identity']
    require(image.get('model') == 'ajazz/ak820' and image.get('build_identity') == identity and
            image.get('settings_schema') == candidate['configuration'].get('nvm_schema') and
            image.get('fixed_limits') == candidate.get('fixed_limits') and
            settings.get('ihx_sha256') == identity.get('ihx_sha256'), 'Capability identity mismatch')
    packed_hash = settings.get('code_sha256')
    require(candidate['configuration'].get('nvm_schema') == 0x082004, 'Unexpected schema')
    require(release.get('format') == 'ak820-beta-release-catalog-1' and
            release.get('status') == 'beta' and row.get('installable') is True and
            row.get('release_approved') is True and
            release.get('update_policy', {}).get('update_protocol') == 'ak820-wired-1',
            'Unexpected release policy')
    for record in (release, caps, image):
        require(record.get('release_approved') is True and
                record.get('flashing_authorized') is True and
                record.get('settings_writes_authorized') is False and
                record.get('hardware_validated') is False,
                'Unexpected catalog permission policy')
    migration = image['module_storage']['migration']
    require(release['update_policy'].get('settings_backward_compatible') is False and
            migration.get('scope') == 'exact-current-image-only',
            'Missing explicit settings reset')
    require(all(pair.get('source') == pair.get('target') == identity['ihx_sha256']
                for pair in matrix.get('settings_transitions', [])),
            'Unexpected settings transfer between builds')
    require('flashing_authorized_images' in release and
            release['flashing_authorized_images'] == [{'profile': 'main', 'ihx_sha256': identity['ihx_sha256'],
                                                       'code_sha256': packed_hash}],
            'Release packed image mismatch')
    with zipfile.ZipFile(io.BytesIO(data['firmware-bundle.zip'])) as bundle:
        names = bundle.namelist()
        require(len(names) == len(set(names)), 'Duplicate bundle member')
        artifacts = {}
        for ext in ('ihx', 'map', 'mem'):
            name = 'profiles/main/firmware/application.' + ext
            blob = artifacts[ext] = bundle.read(name)
            require(digest(blob) == identity.get(ext + '_sha256'), 'Bundle artifact mismatch: ' + ext)
            entry = release['assets'].get(name)
            require(entry == {'size': len(blob), 'sha256': digest(blob)}, 'Catalog artifact mismatch: ' + ext)
        report = bundle.read('profiles/main/reports/build-report.json')
        require(digest(report) == identity.get('build_report_sha256'), 'Build report mismatch')
        require(release['assets'].get('profiles/main/reports/build-report.json') ==
                {'size': len(report), 'sha256': digest(report)}, 'Catalog build report mismatch')
        parsed = parse_json(report)
        require(parsed.get('configuration') == candidate['configuration'] and
                parsed.get('keyboard') == 'ajazz/ak820' and parsed.get('keymap') == 'vial',
                'Build report contract mismatch')
    require(len(candidate.get('settings_defaults', [])) == 52 and
            len(candidate.get('default_layers', [])) == 2 and
            all(len(layer) == 128 for layer in candidate['default_layers']) and
            len(candidate.get('default_encoders', [])) == 2 and
            all(len(layer) == 2 for layer in candidate['default_encoders']), 'Incomplete derived defaults')
    require(packed_digest(artifacts['ihx'], artifacts['map'], source, native_reference) == packed_hash,
            'Packed CODE derived from bundled IHX and map differs from settings identity')
    return candidate


def prepare(directory, receipt, output, source, native_reference):
    data = checked_inputs(directory, receipt)
    validate(data, source, native_reference)
    output = output.absolute()
    require(not output.exists() and not output.is_symlink(), 'Output must not already exist')
    require(output.parent.is_dir(), 'Output parent must exist')
    with tempfile.TemporaryDirectory(prefix='.beta0701-', dir=output.parent) as tmp:
        stage = Path(tmp) / 'result'
        stage.mkdir()
        for name in NAMES:
            (stage / ('beta0701-' + name)).write_bytes(data[name])
        stage.rename(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--input-dir', required=True, type=Path)
    parser.add_argument('--receipt', required=True, type=Path)
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--source', required=True, type=Path)
    parser.add_argument('--native-reference', required=True, type=Path)
    args = parser.parse_args()
    prepare(args.input_dir, args.receipt, args.output, args.source, args.native_reference)


if __name__ == '__main__':
    main()
