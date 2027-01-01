#!/usr/bin/env python3
"""Pinned public 0.1.0 Windows fixtures for disposable hosted CI trials."""
import hashlib
import os
from pathlib import Path, PurePosixPath
import urllib.request
import zipfile

PINS = {
    'windows-arm64': {'zip': (34392465, '1304b79b0c1c3641b818ad6940c4e6f7f4e88b516c379e2cc82a40a57c79f021'), 'setup.exe': (32605176, '494cd835f2ce22ef96720b275a382591b7aa0ecafca14ec554d1f545631899bb')},
    'windows-x86_64': {'zip': (35533714, '5eb024ec448d9041d19f2d9bbb78ba50c92d1a254924799c850cd99917a24953'), 'setup.exe': (33583928, '8e24d0bcea3571f73fbce215f285453dc3a58256bbe065167b93913c7538035e')},
}


def download(platform, directory):
    if (os.name != 'nt' or os.environ.get('GITHUB_ACTIONS') != 'true'
            or os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted'):
        raise ValueError('Upgrade fixtures may only be downloaded on GitHub-hosted Windows CI')
    paths = {}
    for kind, (size, digest) in PINS[platform].items():
        name = f'ak-configurator-0.1.0-{platform}' + ('.zip' if kind == 'zip' else '-setup.exe')
        url = 'https://github.com/dvino/ak-configurator/releases/download/v0.1.0/' + name
        with urllib.request.urlopen(url, timeout=120) as response:
            data = response.read(size + 1)
        if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'Pinned fixture size or SHA256 mismatch: {name}')
        path = Path(directory) / name
        path.write_bytes(data)
        paths[kind] = path
    return paths


def extract(archive, platform, destination):
    prefix = f'ak-configurator-0.1.0-{platform}/'
    with zipfile.ZipFile(archive) as source:
        names = source.namelist()
        if len(names) != len(set(names)):
            raise ValueError('Duplicate fixture ZIP members')
        for info in source.infolist():
            name = info.filename
            parts = PurePosixPath(name).parts
            if (not name.startswith(prefix) or '\\' in name or ':' in name
                    or any(p in ('.', '..') for p in parts) or info.is_dir()
                    or (info.external_attr >> 16) & 0o170000 == 0o120000):
                raise ValueError('Unsafe fixture ZIP member')
            relative = name[len(prefix):]
            if not relative:
                raise ValueError('Empty fixture ZIP member')
            target = destination.joinpath(*PurePosixPath(relative).parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            with source.open(info) as src, target.open('xb') as dst:
                import shutil
                shutil.copyfileobj(src, dst)
