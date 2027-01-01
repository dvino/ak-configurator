"""Measure the Windows development build against the pinned 0.1.0 release in CI."""
import argparse
import json
import os
from pathlib import Path
import shutil
import tempfile
import urllib.request
import zipfile

from benchmark_ak820_startup import compare
import run_windows_ci_runtime_smoke as ci

BASELINES = {
    'x86_64': ('x86_64', 35533714, '5eb024ec448d9041d19f2d9bbb78ba50c92d1a254924799c850cd99917a24953'),
    'aarch64': ('arm64', 34392465, '1304b79b0c1c3641b818ad6940c4e6f7f4e88b516c379e2cc82a40a57c79f021'),
}


def baseline(root, arch):
    suffix, size, pin = BASELINES[arch]
    name = f'ak-configurator-0.1.0-windows-{suffix}'
    url = f'https://github.com/dvino/ak-configurator/releases/download/v0.1.0/{name}.zip'
    path = root / 'stable.zip'
    with urllib.request.urlopen(url, timeout=60) as response, path.open('xb') as output:
        output.write(response.read(size + 1))
    if path.stat().st_size != size or ci.digest(path) != pin:
        raise ValueError('Windows release archive differs from the pinned baseline')
    exe = root / 'stable.exe'
    with zipfile.ZipFile(path) as archive:
        exe.write_bytes(archive.read(f'{name}/ak-configurator.exe'))
    ci.verify_pe(exe, ci.PINS[arch][2])
    return exe


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    arch = ci.expected_arch()
    temp = os.environ.get('RUNNER_TEMP')
    if ci.expected_os() != 'windows' or arch not in BASELINES or not temp:
        parser.error('Requires a native Windows CI runner')
    distribution, pin, machine = ci.PINS[arch]
    ci.verify_pe(args.binary, machine)
    with tempfile.TemporaryDirectory(dir=temp) as directory:
        root = Path(directory)
        old = baseline(root, arch)
        new = root / 'candidate.exe'
        shutil.copyfile(args.binary, new)
        if ci.digest(new) != ci.digest(args.binary):
            raise ValueError('Candidate copy changed')
        asset = f'mesa-llvmpipe-{distribution}-{ci.VERSION}.7z'
        ci.download(f'https://github.com/mmozeiko/build-mesa/releases/download/{ci.VERSION}/{asset}',
                    root / asset, pin)
        driver = root / 'opengl32.dll'
        seven_zip = shutil.which('7z') or str(Path(os.environ['ProgramFiles']) / '7-Zip/7z.exe')
        ci.extract_driver(root / asset, driver, machine, seven_zip)
        report = compare(old, new, 20)
        if report['versions']['baseline'] != '0.1.0':
            raise ValueError('Unexpected stable application version')
        report.update(baseline_archive_sha256=BASELINES[arch][2], mesa_version=ci.VERSION,
                      mesa_archive_sha256=pin, adjacent_dll_sha256=ci.digest(driver),
                      driver_load_independently_verified=False, hardware_gpu_validated=False)
        with args.output.open('x', encoding='utf-8') as output:
            json.dump(report, output, indent=2, allow_nan=False)
        print(json.dumps(report['median'], indent=2))


if __name__ == '__main__':
    main()
