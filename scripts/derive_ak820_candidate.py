#!/usr/bin/env python3
"""Derive read-only AK820 candidate metadata from a trusted local build.

Run offline inside an isolated environment with a read-only source tree.
Only the public contract and digests are written. No release qualification,
installation policy, stock data or user settings are produced.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys
import struct


def derive(source, build, toolchain, native_reference):
    sys.path.insert(0, str(source / 'tools'))
    sys.path.insert(0, str(source / 'qmk-8051-ak820/util'))
    import ak820_extension_settings as extensions
    import pack_ak820 as pack
    import firmware_matrix as matrix
    import build_capability_catalog as catalog
    import configure_firmware as configured

    require = configured.require
    require(matrix.ROOT.resolve() == source and build.is_relative_to(matrix.QMK.resolve()),
            'Build must belong to this AK820 source tree')
    require(matrix.candidate_names() == ('main',), 'Expected only main')
    report_path = build / 'build-report.json'
    report_sha = configured.sha(report_path)
    report = configured.load_json(report_path)
    row = matrix.default_row('main')
    config = row['configuration']
    require(config == report['configuration'] and config['nvm_schema'] == 0x082004
            and config['compact_controls_version'] == 4 and len(row['optional_features']) == 17
            and report['keyboard'] == 'ajazz/ak820' and report['keymap'] == 'vial'
            and report['build_id'] == config['nvm_schema'],
            'Unexpected build contract')
    # Re-run the upstream inspection, including linked artifacts, toolchain,
    # input hashes and optimization replay. These checks do not qualify a release.
    inspected = configured.inspect(build, toolchain)
    require(inspected['configuration'] == config and not inspected['release_approved']
            and not inspected['hardware_validated'], 'Expected an unapproved linked build')
    row['identity'] = inspected['identity']
    artifacts = {ext: configured.artifact(report, build, ext) for ext in ('ihx', 'map', 'mem')}
    # The firmware's packer validates the native reference and constructs an
    # empty NVM. The CODE fingerprint includes callbacks absent from the IHX.
    row['settings_identity'] = matrix.settings_identity(build, row, native_reference)
    row['settings_status'] = 'candidate-only'
    # Defaults for blank storage belong to the exact build. Compare the packer's
    # sealed QS v4 record with all 50 bytes of the linked default table.
    # The board takes the Leader timeout from the separate image marker.
    leader = row['settings_identity']['leader_default']['milliseconds']
    defaults = extensions.settings_record(version=4, default_leader=leader)
    require(len(defaults) == 52 and defaults[:5] == b'QS\x04\x2d\xff',
            'Unexpected QMK settings defaults format')
    code = pack.read_ihex(artifacts['ihx'])
    table = defaults[:20] + b'\0\0' + defaults[22:50]
    offsets = [pos for pos, byte in code.items() if byte == defaults[0] and
               all(code.get(pos + i) == val for i, val in enumerate(table))]
    require(len(offsets) == 1, 'QMK settings defaults differ between CODE and packer')
    map_data = artifacts['map'].read_bytes()
    declared = {int(address, 16) for address in re.findall(
        rb'^C:\s+([0-9A-Fa-f]{8})\s+_ak820_settings_default_record\b', map_data, re.M)}
    require(not declared or declared == set(offsets),
            'QMK settings defaults differ from the linked table address')
    row['settings_defaults'] = list(defaults)
    # Only public, compiled defaults enter a new project. These are unrelated
    # to the physical keyboard's saved bindings or the local recovery data.
    symbols = pack.parse_symbols_bytes(map_data)
    keys = struct.unpack('<256H', pack.factory_keymaps(code, symbols))
    row['default_layers'] = [keys[:128], keys[128:]]
    # ENCODER_CCW_CW emits {cw, ccw}. Vial presents {ccw, cw}.
    directions = struct.unpack('<4H', pack.code_bytes(code, symbols['_encoder_map'], 8))
    row['default_encoders'] = [directions[:2][::-1], directions[2:][::-1]]
    row['fixed_limits'] = catalog.fixed_limits(build)
    require(row['fixed_limits']['macro_bytes'] == 4096 and
            'alternate-repeat' in config['base_features'] and
            config['runtime_qmk_settings'] == [*range(1, 8), *range(9, 28)] and
            config['runtime_ak820_settings'] == [22, 23, 24, 25], 'Unknown Vial settings contract')
    require(report_sha == row['identity']['build_report_sha256']
            and report_sha == configured.sha(report_path) and all(
        configured.sha(path) == row['identity'][ext + '_sha256'] for ext, path in artifacts.items()),
        'Inputs changed during inspection')
    for key in ('id', 'build_recipe', 'resources'):
        row.pop(key)
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('source', 'build', 'toolchain', 'native-reference', 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args()
    row = derive(args.source.resolve(), args.build.resolve(), args.toolchain.resolve(),
                 args.native_reference)
    data = json.dumps(row, sort_keys=True, separators=(',', ':')).encode() + b'\n'
    with args.output.open('xb') as output:
        output.write(data)
    print(hashlib.sha256(data).hexdigest())


if __name__ == '__main__':
    main()
