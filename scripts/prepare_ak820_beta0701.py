#!/usr/bin/env python3
"""Stage locally pinned 0.7.0-beta.1 or planned beta.2 artifacts offline.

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
TARGETS = {TAG: 'beta0701', 'v0.7.0-beta.2': 'beta0702'}
NAMES = ('main.json', 'release-catalog.json', 'firmware-matrix.json',
         'capability-catalog.json', 'firmware-bundle.zip')

MODULES = frozenset((
    'nkro', 'grave-escape', 'vialrgb-direct', 'tap-dance', 'key-overrides',
    'qmk-settings', 'mac-pc', 'os-indicators', 'leader', 'nkro-control',
    'one-shot', 'space-cadet', 'mouse-keys', 'auto-shift', 'gui-lock',
    'ctrl-gui-swap', 'dynamic-macros',
))
LIMITS = {'layers': 6, 'encoders': 1, 'rgb_leds': 82, 'rgb_maximum_brightness': 160,
          'macros': 16, 'macro_bytes': 4096, 'combos': 8, 'tap_dance': 8, 'key_overrides': 8}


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
    def invalid_number(token):
        raise ValueError('Non-finite JSON number: ' + token)
    return json.loads(data, object_pairs_hook=unique, parse_constant=invalid_number)


def same_json(a, b):
    # Python considers True == 1 and 4.0 == 4. Firmware contracts do not.
    return json.dumps(a, sort_keys=True, allow_nan=False) == json.dumps(b, sort_keys=True, allow_nan=False)


def expected_modules(modules):
    return (isinstance(modules, list) and len(modules) == len(MODULES) and
            all(isinstance(item, str) for item in modules) and set(modules) == MODULES)


def check_asset(assets, name, data):
    require(same_json(assets.get(name), {'size': len(data), 'sha256': digest(data)}),
            'Release catalog asset mismatch: ' + name)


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
    # The firmware packer imports its NVM helpers lazily. Scope all imports
    # to the same reviewed checkout, including repeated calls from tests.
    util = (source.resolve(strict=True) / 'qmk-8051-ak820/util').resolve(strict=True)
    names = ('pack_ak820', 'ak820_extension_settings', 'ak820_leader_marker', 'native_macro_import')
    saved = {name: sys.modules.pop(name) for name in names if name in sys.modules}
    sys.path.insert(0, str(util))
    try:
        import pack_ak820 as pack
        require(Path(pack.__file__).resolve() == util / 'pack_ak820.py',
                'Unexpected firmware packer')
        result = _pack_code(pack, ihx, map_bytes, native_reference)
        for name in names:
            if name in sys.modules:
                require(Path(sys.modules[name].__file__).resolve() == util / (name + '.py'),
                        'Unexpected firmware helper: ' + name)
        return result
    finally:
        sys.path.pop(0)
        for name in names:
            sys.modules.pop(name, None)
        sys.modules.update(saved)


def _pack_code(pack, ihx, map_bytes, native_reference):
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


def validate(data, source, native_reference, target=TAG):
    require(target in TARGETS, 'Unsupported target tag')
    candidate = parse_json(data['main.json'])
    release = parse_json(data['release-catalog.json'])
    matrix = parse_json(data['firmware-matrix.json'])
    caps = parse_json(data['capability-catalog.json'])
    require(release.get('tag') == target and release.get('default_profile') == 'main' and
            release.get('catalog_profiles') == ['main'] and release.get('installable_profiles') == ['main'],
            'Unexpected release tag or profiles')
    for name in ('firmware-matrix.json', 'capability-catalog.json'):
        check_asset(release['assets'], name, data[name])
    row = one(matrix['profiles'], 'profile')
    image = one(caps['images'], 'profile')
    require(candidate.get('profile') == 'main' and candidate.get('installable') is False and
            candidate.get('release_approved') is False, 'Expected a non-installable derived candidate')
    for key in ('identity', 'configuration', 'capabilities', 'optional_features', 'settings_identity'):
        require(candidate.get(key) is not None and same_json(candidate[key], row.get(key)),
                'Candidate/matrix mismatch: ' + key)
    identity = candidate['identity']
    settings = candidate['settings_identity']
    config = candidate['configuration']
    modules = candidate['optional_features']
    enabled = candidate['capabilities'].get('optional_modules')
    require(matrix.get('format') == 'ak820-firmware-matrix-1' and
            caps.get('format') == 'ak820-development-capability-catalog-1' and
            all(obj.get('profile') == 'main' and same_json(obj.get('nvm_schema'), 0x082004)
                for obj in (config, identity, settings)) and
            all(same_json(obj.get('compact_controls_version'), 4) for obj in (config, settings)) and
            same_json(settings.get('settings_record_version'), 4) and
            same_json(settings.get('direct_protocol'), 1) and
            expected_modules(modules) and expected_modules(settings.get('features')) and
            config.get('optional_features') == modules and isinstance(enabled, dict) and
            set(enabled) == MODULES and all(value is True for value in enabled.values()) and
            same_json(candidate.get('fixed_limits'), LIMITS),
            'Unexpected main module or settings contract')
    require(image.get('model') == 'ajazz/ak820' and same_json(image.get('build_identity'), identity) and
            same_json(image.get('settings_schema'), config['nvm_schema']) and
            same_json(image.get('fixed_limits'), LIMITS) and
            settings.get('ihx_sha256') == identity.get('ihx_sha256'), 'Capability identity mismatch')
    keycodes = settings.get('supported_keycodes')
    require(isinstance(keycodes, list) and 0 < len(keycodes) <= 65536 and
            all(type(value) is int and 0 <= value <= 0xffff for value in keycodes) and
            keycodes == sorted(set(keycodes)), 'Invalid supported keycodes')
    packed_hash = settings.get('code_sha256')
    require(isinstance(packed_hash, str) and re.fullmatch(r'[0-9a-f]{64}', packed_hash),
            'Invalid packed CODE hash')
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
            image.get('compatible_transitions') == [] and
            migration.get('scope') == 'exact-current-image-only',
            'Missing explicit settings reset')
    transitions = matrix.get('settings_transitions')
    require(isinstance(transitions, list) and all(
                isinstance(pair, dict) and set(pair) == {'source', 'target'} and
                pair['source'] == pair['target'] == identity['ihx_sha256']
                for pair in transitions),
            'Unexpected settings transfer between builds')
    require('flashing_authorized_images' in release and
            release['flashing_authorized_images'] == [{'profile': 'main', 'ihx_sha256': identity['ihx_sha256'],
                                                       'code_sha256': packed_hash}],
            'Release packed image mismatch')
    with zipfile.ZipFile(io.BytesIO(data['firmware-bundle.zip'])) as bundle:
        names = bundle.namelist()
        require(len(names) == len(set(names)), 'Duplicate bundle member')
        assets = release['assets']
        require(set(names) == {name for name in assets if name.startswith('profiles/main/')} and
                all('..' not in name.split('/') and '\\' not in name for name in names),
                'Unexpected main bundle contents')
        required = {'profiles/main/firmware/application.' + ext: ext for ext in ('ihx', 'map', 'mem')}
        required['profiles/main/reports/build-report.json'] = 'report'
        artifacts = {}
        # Check every bundled member, including qualification and installer
        # records. No entries are extracted to disk.
        for member in bundle.infolist():
            name = member.filename
            size = assets[name].get('size')
            require(type(size) is int and size == member.file_size and 0 <= size <= 16 * 1024 * 1024,
                    'Invalid bundled asset size: ' + name)
            blob = bundle.read(member)
            check_asset(assets, name, blob)
            if name in required:
                artifacts[required[name]] = blob
        require(set(artifacts) == {'ihx', 'map', 'mem', 'report'}, 'Incomplete main bundle')
        for ext in ('ihx', 'map', 'mem'):
            require(digest(artifacts[ext]) == identity.get(ext + '_sha256'), 'Bundle artifact mismatch: ' + ext)
        report = artifacts['report']
        require(digest(report) == identity.get('build_report_sha256'), 'Build report mismatch')
        parsed = parse_json(report)
        require(same_json(parsed.get('configuration'), candidate['configuration']) and
                parsed.get('keyboard') == 'ajazz/ak820' and parsed.get('keymap') == 'vial',
                'Build report contract mismatch')
    require(len(candidate.get('settings_defaults', [])) == 52 and
            len(candidate.get('default_layers', [])) == 2 and
            all(len(layer) == 128 for layer in candidate['default_layers']) and
            len(candidate.get('default_encoders', [])) == 2 and
            all(len(layer) == 2 for layer in candidate['default_encoders']), 'Incomplete derived defaults')
    defaults = candidate['settings_defaults']
    require(isinstance(defaults, list) and all(type(value) is int and 0 <= value <= 255 for value in defaults)
            and defaults[:5] == [0x51, 0x53, 4, 0x2d, 0xff] and
            all(isinstance(layer, list) and all(type(value) is int and 0 <= value <= 0xffff
                for value in layer) for layer in candidate['default_layers'] + candidate['default_encoders']),
            'Invalid derived defaults')
    require(packed_digest(artifacts['ihx'], artifacts['map'], source, native_reference) == packed_hash,
            'Packed CODE derived from bundled IHX and map differs from settings identity')
    return candidate


def prepare(directory, receipt, output, source, native_reference, target=TAG):
    require(target in TARGETS, 'Unsupported target tag')
    data = checked_inputs(directory, receipt)
    validate(data, source, native_reference, target)
    output = output.absolute()
    require(not output.exists() and not output.is_symlink(), 'Output must not already exist')
    require(output.parent.is_dir(), 'Output parent must exist')
    prefix = TARGETS[target]
    with tempfile.TemporaryDirectory(prefix='.' + prefix + '-', dir=output.parent) as tmp:
        stage = Path(tmp) / 'result'
        stage.mkdir()
        for name in NAMES:
            (stage / (prefix + '-' + name)).write_bytes(data[name])
        stage.rename(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--input-dir', required=True, type=Path)
    parser.add_argument('--receipt', required=True, type=Path)
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--source', required=True, type=Path)
    parser.add_argument('--native-reference', required=True, type=Path)
    parser.add_argument('--target', choices=tuple(TARGETS), default=TAG)
    args = parser.parse_args()
    prepare(args.input_dir, args.receipt, args.output, args.source, args.native_reference, args.target)


if __name__ == '__main__':
    main()
