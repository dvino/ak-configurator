#!/usr/bin/env python3
"""Compare every u16 against the adjacent firmware's offline source models.

Uses a temporary standalone rustc executable; no Cargo outputs or devices.
The candidate is not an image identity or authorization to write a device.
"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FW = ROOT.parent / 'ak820'
sys.path.insert(0, str(FW / 'tools' / 'installer'))
sys.path.insert(0, str(FW / 'qmk-8051-ak820' / 'util'))
sys.path.insert(0, str(FW / 'tools'))
from ak820_device_protocol import DeviceAPI
import settings_backup as backup
import ak820_extension_settings as ext

FEATURES = tuple(sorted(backup.MODULE_FEATURES))
IMAGE = {'ihx_sha256': backup.EXPANDED_ACTIONS_IHX, 'features': FEATURES, 'compact_controls_version': 4, 'macro_layer_tap': True}
SOURCES = ('matrix', 'encoder', 'macro', 'macro-tap', 'macro-down', 'macro-up')

def valid(fn, raw):
    try:
        fn(raw)
        return True
    except ValueError:
        return False

def linked_outputs(build, candidate):
    """Run both linked C52 predicates on the same IHX as the editor definition."""
    sys.path[:0] = [str(FW / 'audits/beta0701-20270101'), str(FW / 'audits/ak820-vialplus-20270101')]
    from extra import config, emitted, sha, verify
    from linked_domains import collect

    def verify_inputs():
        verify(build)
        for ext in ('ihx', 'map', 'mem'):
            assert sha(build / ('ajazz_ak820_vial.' + ext)) == candidate['identity'][ext + '_sha256']

    verify_inputs()
    simulator = config.validate_tools(FW / 'toolchains/sdcc-4.6.0') / 'bin/s51'
    with tempfile.TemporaryDirectory() as tmp:
        firmware = emitted.Firmware(build, simulator, Path(tmp) / 'linked')
        result = {name: bytes(collect(firmware, override))
                  for name, override in [('generated-output', False), ('override-output', True)]}
    verify_inputs()
    return result


def main():
    if not __debug__:
        raise RuntimeError('Contract assertions require Python without -O')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--candidate', type=Path, help='Derived main.json for the exact build')
    parser.add_argument('--linked-build', type=Path, help='Exact firmware build for C52 predicate replay')
    parser.add_argument('--output', type=Path, help='New JSON file of verified domain counts and SHA-256 values')
    args = parser.parse_args()
    if bool(args.linked_build) != bool(args.candidate):
        parser.error('Supply --candidate and --linked-build together')
    if args.output and not args.candidate:
        parser.error('--output requires an exact --candidate')
    image = IMAGE
    if args.candidate:
        candidate = json.loads(args.candidate.read_bytes())
        image = candidate['settings_identity']
        assert candidate['profile'] == 'main'
        assert image['ihx_sha256'] == candidate['identity']['ihx_sha256'] == backup.EXPANDED_ACTIONS_IHX
        assert set(image['features']) == set(candidate['optional_features']) == set(FEATURES)
        image['supported_keycodes'] = frozenset(image['supported_keycodes'])
    module = json.dumps(str(ROOT / 'src/ak820_next.rs'))
    harness = '''#[path = MODULE] mod candidate;
use candidate::*;
use candidate::model::*;
use std::io::{self, Write};
fn main() {
 assert!(combo([4,5,0,0], 0));
 assert!(combo([4,0,0,0], 0));
 assert!(!combo([4,5,4,0], 0));
 for value in 0..=u16::MAX {
  assert_eq!(tap_dance([0,0,0,0,value]), value <= 32767);
 }
 for options in 0..=255u8 {
  let mut ko = [0;10]; ko[9] = options;
  assert_eq!(key_override(&ko), options & 0x40 == 0);
  let mut alt = [0;6]; alt[5] = options;
  assert_eq!(alt_repeat(&alt), options & 0xf0 == 0);
 }
 let sources = [Source::Matrix,Source::Encoder,Source::Macro,Source::MacroTap,Source::MacroDown,Source::MacroUp];
 let mut out = io::BufWriter::new(io::stdout());
 for domain in 0..13 { for c in 0..=u16::MAX {
 let b = c.to_le_bytes();
 let v = match domain {
  0..=5 => supports_keycode(c, sources[domain]),
  6 => generated_output(c),
  7 => override_trigger(c),
  8 => override_output(c),
  9 => alt_code(c),
  10 => {
    let accepted = c == 0 || combo_member(c);
    for slot in 0..4 {
      let mut keys = [0; 4];
      keys[slot] = c;
      assert_eq!(combo(keys,0), accepted);
    }
    accepted
  },
  11 => tap_dance([c,0,0,0,200]),
  12 => alt_repeat(&[b[0],b[1],0,0,0,0]) && alt_repeat(&[0,0,b[0],b[1],0,0]),
  _ => unreachable!()
 }; out.write_all(&[u8::from(v)]).unwrap(); } }
}'''.replace('MODULE', module)
    with tempfile.TemporaryDirectory(prefix='ak820-next-') as tmp:
        src = Path(tmp) / 'main.rs'
        exe = Path(tmp) / 'contract'
        src.write_text(harness)
        subprocess.run(['rustc', '--edition=2021', '--cfg', 'test', '-A', 'dead_code', str(src), '-o', str(exe)], check=True)
        data = subprocess.check_output([str(exe)])
    assert len(data) == 13 * 65536
    refs = [lambda c, source=source: backup.image_keycode_supported(c, image, context=source) for source in SOURCES]
    refs += [ext.generated_output_valid, lambda c: c == 0 or 4 <= c <= 0xa4,
             lambda c: ext.output_valid(c, False),
             lambda c: valid(ext.validate_alt_repeat, c.to_bytes(2, 'little') + bytes(4)),
             lambda c: valid(lambda row: DeviceAPI.validate_combo(row, version=2),
                             c.to_bytes(2, 'little') + bytes(8)),
             ext.generated_output_valid,
             lambda c: valid(ext.validate_alt_repeat, bytes(2) + c.to_bytes(2, 'little') + bytes(2))]
    names = (*SOURCES, 'generated-output', 'override-trigger', 'override-output', 'alt-repeat', 'combo-input', 'tap-dance-output', 'alt-repeat-both-fields')
    linked = linked_outputs(args.linked_build.resolve(), candidate) if args.linked_build else {}
    checks = {}
    for i, (name, ref) in enumerate(zip(names, refs, strict=True)):
        actual = data[i*65536:(i+1)*65536]
        expected = bytes(int(ref(c)) for c in range(65536))
        if actual != expected:
            first = next(c for c, (a, b) in enumerate(zip(actual, expected)) if a != b)
            raise AssertionError(f'{name}: mismatch at {first:#06x} ({actual[first]} != {expected[first]})')
        digest = hashlib.sha256(actual).hexdigest()
        if name in linked:
            assert actual == linked[name], (name, 'linked predicate mismatch')
        checks[name] = {'accepted': sum(expected), 'sha256': hashlib.sha256(expected).hexdigest()}
        print(f'{name}: {sum(actual)} accepted, sha256 {digest}')
    if args.output:
        with args.output.open('x', encoding='utf-8') as output:
            json.dump(checks, output, indent=2, sort_keys=True)
            output.write('\n')
    print('All domains matched firmware offline models.')
    if linked:
        print('Both linked C52 predicates matched all 65536 codes for', image['ihx_sha256'])

if __name__ == '__main__':
    main()
