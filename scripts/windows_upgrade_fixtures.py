#!/usr/bin/env python3
"""Pinned public Windows release files for disposable hosted CI trials."""
import hashlib
import os
from pathlib import Path, PurePosixPath
import urllib.request
import zipfile

PINS = {
    '0.1.0': {
        'windows-arm64': {
            'zip': (34392465, '1304b79b0c1c3641b818ad6940c4e6f7f4e88b516c379e2cc82a40a57c79f021'),
            'setup.exe': (32605176, '494cd835f2ce22ef96720b275a382591b7aa0ecafca14ec554d1f545631899bb'),
        },
        'windows-x86_64': {
            'zip': (35533714, '5eb024ec448d9041d19f2d9bbb78ba50c92d1a254924799c850cd99917a24953'),
            'setup.exe': (33583928, '8e24d0bcea3571f73fbce215f285453dc3a58256bbe065167b93913c7538035e'),
        },
    },
    '0.2.0-beta.1': {
        'windows-arm64': {
            'zip': (34402610, '812b6e6d4a1347dbd3f2ad303cba2e5c8ad19e5554ee584de3bce23a021ad513'),
            'setup.exe': (32254256, '8d2774a25a75cb18b19d8ed903f0dd5bc63ed2a3a1def9ebf8e1ee65cf00be0e'),
        },
        'windows-x86_64': {
            'zip': (35417557, '938c0aba272260eb3ead8d650cd5221353378bafa641fbb0765effdd0bb9afac'),
            'setup.exe': (33153088, '0fbce14a79da768e53d08030fb59e178b023f36ad5285305daf3a1e908161a2c'),
        },
    },
}


def require_disposable_runner():
    if (os.name != 'nt' or os.environ.get('GITHUB_ACTIONS') != 'true'
            or os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted'):
        raise ValueError('Upgrade trials require GitHub-hosted Windows CI')


def download(platform, directory, version):
    require_disposable_runner()
    paths = {}
    for kind, (size, digest) in PINS[version][platform].items():
        name = f'ak-configurator-{version}-{platform}' + ('.zip' if kind == 'zip' else '-setup.exe')
        url = f'https://github.com/dvino/ak-configurator/releases/download/v{version}/{name}'
        with urllib.request.urlopen(url, timeout=120) as response:
            data = response.read(size + 1)
        if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'Pinned fixture size or SHA256 mismatch: {name}')
        path = Path(directory) / name
        with path.open('xb') as f:
            f.write(data)
        paths[kind] = path
    return paths


def extract(archive, platform, destination, version):
    prefix = f'ak-configurator-{version}-{platform}/'
    with zipfile.ZipFile(archive) as source:
        names = [name.casefold() for name in source.namelist()]
        if len(names) != len(set(names)):
            raise ValueError('Duplicate fixture ZIP members')
        for info in source.infolist():
            name = info.filename
            parts = name.split('/')
            if (not name.startswith(prefix) or '\\' in name or ':' in name
                    or any(p in ('', '.', '..') for p in parts) or info.is_dir()
                    or (info.external_attr >> 16) & 0o170000 == 0o120000):
                raise ValueError('Unsafe fixture ZIP member')
            relative = name[len(prefix):]
            target = destination.joinpath(*PurePosixPath(relative).parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            with source.open(info) as src, target.open('xb') as dst:
                import shutil
                shutil.copyfileobj(src, dst)
