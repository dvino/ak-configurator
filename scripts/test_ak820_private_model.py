#!/usr/bin/env python3
"""Exercise the exact 0.7.0-beta.1 model in a private, isolated Linux test environment.

Use trusted, read-only artifacts and a local native reference. Run without device
nodes or network. Derived binary inputs stay in anonymous memory. This performs
no device operations or hardware qualification. Temporary test archives stay
inside the isolated environment.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys


def require(condition, message):
    if not condition:
        raise ValueError(message)


def model(source, build, native_reference):
    sys.path.insert(0, str(source / 'qmk-8051-ak820/util'))
    sys.path.insert(0, str(source / 'tools'))
    import pack_ak820 as pack

    directory = Path(__file__).resolve().parents[1]
    contract = json.loads((directory / 'assets/ak820/beta0701-main.json').read_bytes())
    identity = contract['identity']
    native = native_reference.read_bytes()
    pack.validate_native(native)
    ihx = build / 'ajazz_ak820_vial.ihx'
    link_map = build / 'ajazz_ak820_vial.map'
    for path, key in [(ihx, 'ihx_sha256'), (link_map, 'map_sha256')]:
        require(hashlib.sha256(path.read_bytes()).hexdigest() == identity[key],
                'Build differs from the checked-in candidate')
    schema = contract['configuration']['nvm_schema']
    code = pack.read_ihex(ihx)
    maps = link_map.read_bytes()
    symbols = pack.parse_symbols_bytes(maps)
    nvm, _ = pack.initial_nvm_for_target(pack.empty_nvm(),
                                 target_build_id=schema, code=code, map_bytes=maps)
    defaults = bytes(contract['settings_defaults'])
    require(len(defaults) == 52 and nvm[0x780:0x7b4] == defaults,
            'Initial model settings differ from the companion contract')
    payload = pack.pack(code, symbols, native, nvm, False, target_build_id=schema)
    pack.verify_payload(payload, target_build_id=schema)
    require(pack.digest(payload[:pack.CODE_END - pack.APP_START]) ==
            contract['settings_identity']['code_sha256'], 'Packed CODE identity differs')
    rom = bytearray(native)
    rom[pack.APP_START:pack.APP_END] = payload
    require(rom[0x27c0:0x27c4] == bytes.fromhex('aa5533cc'), 'Unexpected boot marker')
    # Model the RGB initialization in ak820_rgb.c and config.h. A fresh package
    # precedes first startup. Leave the package and its initial NVM digest alone.
    start = pack.NVM_START + 24
    require(rom[start:start + 8] == bytes(8), 'Unexpected initial RGB settings')
    rom[start:start + 8] = bytes([5, 0, 255, 80, 96, 255, 0, 0])
    # The reference packer above starts from empty_nvm. The installed
    # keyboard has the two linked layers and its encoder directions as well.
    from test_ak820_update_model import factory_nvm
    initialized = factory_nvm(pack, code, symbols, maps)
    require(len(initialized) == 0x1800, 'Invalid factory settings size')
    rom[pack.NVM_START:pack.NVM_START + len(initialized)] = initialized
    return payload, rom, ihx, link_map


def run_tests(runner, source, build, native_reference):
    payload, rom, ihx, link_map = model(source, build, native_reference)
    env = dict(os.environ, AK820_BETA7_IHX=str(ihx), AK820_BETA7_MAP=str(link_map),
               AK820_BETA7_NATIVE=str(native_reference))
    descriptors = []
    try:
        for name, data in [('AK820_BETA7_MODEL_ROM', rom), ('AK820_BETA7_PERMANENT_PATH', payload)]:
            fd = os.memfd_create('private-ak820-model')
            descriptors.append(fd)
            require(os.write(fd, data) == len(data), 'Incomplete in-memory model')
            env[name] = f'/proc/self/fd/{fd}'
        for test in [
            'hid::hid_ak820::transaction_tests::diagnostic_bootstrap_exact_beta7_private_payload',
            'ak820_backup_files::private_current_model_roundtrips_native_and_mcp_archives',
            'ak820_image_pack::private_current_packer_agrees_with_reference',
            'hid::hid_ak820::factory_tests::private_current_reset_restore_cycle',
            'hid::hid_ak820::factory_tests::private_current_reset_faults',
            'hid::hid_ak820::factory_tests::private_current_macro_repair_faults',
            'mcp::backend::tests::private_current_mcp_maintenance_cycle',
            'mcp::backend::tests::private_current_mcp_interrupted_macros',
            'app::ak820_install::page::ui_tests::private_current_ui_interrupted_macros',
            'mcp::backend::tests::private_current_mcp_typed_settings',
            'app::ak820_install::page::ui_tests::private_current_ui_reset_cycle',
        ]:
            result = subprocess.run([runner, '--ignored', '--exact', test], env=env,
                                    pass_fds=descriptors, stdout=subprocess.PIPE,
                                    stderr=subprocess.STDOUT, text=True, timeout=60, check=False)
            require(result.returncode == 0 and 'test result: ok. 1 passed;' in result.stdout,
                    'Private model test failed or was missing: ' + test)
            print('PASS', test)
    finally:
        for fd in descriptors:
            os.close(fd)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('runner', 'source', 'build', 'native-reference'):
        parser.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args()
    require(hasattr(os, 'memfd_create'), 'This offline test uses Linux anonymous files')
    run_tests(args.runner.resolve(), args.source.resolve(), args.build.resolve(),
              args.native_reference.resolve())


if __name__ == '__main__':
    main()
