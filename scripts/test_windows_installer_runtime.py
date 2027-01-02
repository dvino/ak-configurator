#!/usr/bin/env python3
"""Exercise install, reinstall and uninstall in an isolated Windows runner account."""
import argparse
import base64
import ctypes
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import uuid

import windows_upgrade_fixtures as fixtures

from ak820_package_metadata import runtime_identity
from test_ak820_installed_candidate import verify_installed_support

KEY = r'Software\Microsoft\Windows\CurrentVersion\Uninstall\{98D90734-FF33-4BCE-9E69-5434767DD69B}_is1'


def known_folder(guid):
    # Inno and dirs::config_dir resolve shell folders independently of APPDATA.
    folder_id = ctypes.create_string_buffer(uuid.UUID(guid).bytes_le)
    value = ctypes.c_void_p()
    shell = ctypes.windll.shell32
    shell.SHGetKnownFolderPath.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p)]
    shell.SHGetKnownFolderPath.restype = ctypes.c_long
    status = shell.SHGetKnownFolderPath(folder_id, 0, None, ctypes.byref(value))
    if status != 0:
        raise OSError(f'Cannot resolve current-user shell folder {guid}: {status}')
    try:
        return Path(ctypes.wstring_at(value)).resolve(strict=True)
    finally:
        free = ctypes.windll.ole32.CoTaskMemFree
        free.argtypes = [ctypes.c_void_p]
        free.restype = None
        free(value)


def programs_folder():
    return known_folder('a77f5d77-2e2b-44c3-a6a2-aba601054a51')


@contextmanager
def settings_probe():
    """Check byte preservation in the disposable account's actual RoamingAppData."""
    fixtures.require_disposable_runner()
    roaming = known_folder('3eb685db-65f9-4cf6-a03a-e3ef65729f3d')
    directory = roaming / 'ak-configurator'
    created = not directory.exists()
    if created:
        directory.mkdir()
    if directory.is_symlink() or directory.resolve(strict=True) != directory:
        raise ValueError('Refusing linked profile directory')
    path = directory / 'app_settings.json'
    marker = json.dumps({'installer_probe': uuid.uuid4().hex}).encode('ascii')
    with path.open('xb') as f:
        f.write(marker)

    def verify():
        if (directory.resolve(strict=True) != directory or path.is_symlink()
                or path.resolve(strict=True) != path or path.read_bytes() != marker):
            raise ValueError('Setup changed the settings probe')

    yield verify
    verify()
    path.unlink()
    if created:
        directory.rmdir()


def new_group(programs):
    programs = programs.resolve(strict=True)
    name = 'AK Configurator Test ' + uuid.uuid4().hex
    path = programs / name
    if path.exists() or path.is_symlink() or path.parent.resolve() != programs:
        raise ValueError('Fresh Start Menu group is unavailable')
    return name, path


def existing_install():
    # A child process may inherit a packaged runtime's registry view. Refuse it:
    # an apparently absent key in that view does not prove physical absence.
    length = ctypes.c_uint32(0)
    status = ctypes.windll.kernel32.GetCurrentPackageFullName(ctypes.byref(length), None)
    if status != 15700:  # APPMODEL_ERROR_NO_PACKAGE
        raise OSError('Registry guard requires an unpackaged Python process')
    # Query both views from Windows PowerShell.
    script = r'''
$ErrorActionPreference = 'Stop'
Import-Module "$env:SystemRoot\System32\WindowsPowerShell\v1.0\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$result = @()
foreach ($view in @([Microsoft.Win32.RegistryView]::Registry32, [Microsoft.Win32.RegistryView]::Registry64)) {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser, $view)
    try {
        $key = $base.OpenSubKey($env:AK_INSTALLER_TEST_REGISTRY_KEY)
        try {
            if ($null -eq $key) { $result += @{present = $false; location = $null} }
            else {
                $location = $key.GetValue('InstallLocation', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                if ($location -isnot [string] -or [string]::IsNullOrWhiteSpace($location)) { $location = '<unknown location>' }
                $result += @{present = $true; location = $location}
            }
        } finally { if ($null -ne $key) { $key.Dispose() } }
    } finally { $base.Dispose() }
}
ConvertTo-Json -InputObject $result -Compress
'''
    powershell = Path(os.environ['SystemRoot']) / 'System32' / 'WindowsPowerShell' / 'v1.0' / 'powershell.exe'
    encoded = base64.b64encode(script.encode('utf-16le')).decode('ascii')
    result = subprocess.run([str(powershell), '-NoProfile', '-NonInteractive', '-EncodedCommand', encoded],
                            env={**os.environ, 'AK_INSTALLER_TEST_REGISTRY_KEY': KEY},
                            capture_output=True, check=True, timeout=30)
    try:
        views = json.loads(result.stdout.decode('utf-8-sig'))
        if not isinstance(views, list) or len(views) != 2:
            raise ValueError('Invalid registry view count')
        locations = []
        for view in views:
            if not isinstance(view, dict) or set(view) != {'present', 'location'} or type(view['present']) is not bool:
                raise ValueError('Invalid registry view result')
            if view['present']:
                if not isinstance(view['location'], str) or not view['location'].strip():
                    raise ValueError('Invalid installation location')
                locations.append(view['location'])
            elif view['location'] is not None:
                raise ValueError('Invalid absent registry view')
        return locations
    except (UnicodeError, json.JSONDecodeError, TypeError) as exc:
        raise ValueError('Invalid registry query output') from exc


def guard(root, install, expected=None):
    root = root.resolve(strict=True)
    if not root.is_relative_to(Path(tempfile.gettempdir()).resolve()) or root == Path(tempfile.gettempdir()).resolve():
        raise ValueError('Test root must be inside the system temporary directory')
    if not install.resolve().is_relative_to(root) or install.resolve() == root:
        raise ValueError('Install directory escaped test root')
    existing = existing_install()
    if any(expected is None or Path(location).resolve() != expected.resolve() for location in existing):
        raise ValueError('Existing Inno installation belongs to another location; refusing test')
    if expected is not None and not existing:
        raise ValueError('Expected test installation is not registered')


def execute(setup, report, signing_thumbprint=None, signtool=None, upgrade_fixtures=False):
    if upgrade_fixtures:
        fixtures.require_disposable_runner()
    setup = setup.resolve(strict=True)
    if report.exists():
        raise ValueError('Report already exists')
    build = json.loads(setup.with_name(setup.name + '.build.json').read_text(encoding='utf-8'))
    if (build.get('start_menu_group_override') is not True
            or build.get('output_sha256') != hashlib.sha256(setup.read_bytes()).hexdigest()):
        raise ValueError('Setup build report does not prove the isolated group override')
    # Refuse before creating any test files if the registry view is unsafe or
    # an installation already owns the registration. guard() checks again later.
    if existing_install():
        raise ValueError('Existing Inno installation belongs to another location; refusing test')
    # Keep the directory on failure so an incomplete install is not deleted blindly.
    root = Path(tempfile.mkdtemp(prefix='ak-installer-test-')).resolve()
    print(f'Isolated installer test directory: {root}', flush=True)
    install = root / 'program'
    local = root / 'local'
    roaming = root / 'roaming'
    local.mkdir()
    roaming.mkdir()
    sentinel = local / 'preserve-user-data.txt'
    sentinel.write_text('keep', encoding='ascii')
    env = {**os.environ, 'LOCALAPPDATA': str(local), 'APPDATA': str(roaming)}
    group_name, group_path = new_group(programs_folder())
    guard(root, install)
    command = [str(setup), '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER',
               f'/DIR={install}', f'/GROUP={group_name}']
    subprocess.run(command, env=env, check=True, timeout=300)
    guard(root, install, install)
    verify_installed_support(install, install / 'SHA256SUMS')
    if group_path.is_symlink() or not (group_path / 'AK Configurator.lnk').is_file():
        raise ValueError('Isolated Start Menu shortcut missing')
    executable = install / 'ak-configurator.exe'
    check = root / 'self-check.json'
    subprocess.run([str(executable), '--self-check', '--output', str(check)], env=env, check=True, timeout=60)
    result = json.loads(check.read_text(encoding='utf-8'))
    expected = {'format': 'ak-configurator-self-check-2', 'platform': build['platform'],
                'application_version': build['application_version'], 'status': 'passed', **runtime_identity()}
    if (not isinstance(result, dict) or any(result.get(key) != value for key, value in expected.items())
            or result.get('hardware_access') is not False or result.get('network_access') is not False):
        raise ValueError('Installed self-check did not pass offline')
    binary_hash = hashlib.sha256(executable.read_bytes()).hexdigest()
    guard(root, install, install)
    subprocess.run(command, env=env, check=True, timeout=300)
    guard(root, install, install)
    verify_installed_support(install, install / 'SHA256SUMS')
    if group_path.is_symlink() or not (group_path / 'AK Configurator.lnk').is_file():
        raise ValueError('Isolated Start Menu shortcut missing after reinstall')
    if hashlib.sha256(executable.read_bytes()).hexdigest() != binary_hash:
        raise ValueError('Reinstall changed executable unexpectedly')
    uninstaller = install / 'unins000.exe'
    if signing_thumbprint:
        if not signtool:
            raise ValueError('Signature verification requires SignTool')
        from windows_signing import verify_file
        verify_file(uninstaller, signing_thumbprint, signtool)
    subprocess.run([str(uninstaller), '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'],
                   env=env, check=True, timeout=300)
    guard(root, install)
    if executable.exists() or sentinel.read_text(encoding='ascii') != 'keep':
        raise ValueError('Uninstall or user data preservation failed')
    upgrade_evidence = None
    if upgrade_fixtures:
        upgrade_evidence = {}
        with settings_probe() as check_settings:
            for version in fixtures.PINS:
                trial = root / f'from-{version}'
                trial.mkdir()
                upgrade_evidence[version] = exercise_upgrades(
                    trial, setup, build['platform'], env, group_name, group_path,
                    binary_hash, version, check_settings)
    evidence = {'format': 'ak-configurator-windows-installer-smoke-1',
        'setup_sha256': hashlib.sha256(setup.read_bytes()).hexdigest(), 'installed_self_check': result,
        'reinstall_verified': True, 'uninstalled': True, 'user_data_preserved': True,
        'start_menu_group_isolated': True}
    if upgrade_evidence is not None:
        evidence['upgrade_trials'] = upgrade_evidence
    if signing_thumbprint:
        evidence.update(uninstaller_signature_verified=True, signer_thumbprint=signing_thumbprint.upper())
    report.write_text(json.dumps(evidence, indent=2) + '\n', encoding='utf-8')
    # Only a successful, registry-free test owns this fresh directory.
    guard(root, install)
    import shutil
    shutil.rmtree(root)


def create_junction(link, target, env):
    # Windows normalizes os.environ keys to uppercase. A plain child env
    # dictionary no longer has Windows' case-insensitive lookup.
    cmd = Path(os.environ['SYSTEMROOT']) / 'System32' / 'cmd.exe'
    subprocess.run([str(cmd), '/d', '/c', 'mklink', '/J', str(link), str(target)],
                   check=True, env=env, timeout=30)


def exercise_upgrades(root, setup, platform, env, group_name, group_path, binary_hash, version, check_settings):
    guard(root, root / 'upgrade')
    paths = fixtures.download(platform, root, version)

    def command(exe, directory, *extra):
        return [str(exe), '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER',
                f'/DIR={directory}', f'/GROUP={group_name}', *extra]

    def check_installed(directory):
        check_settings()
        verify_installed_support(directory, directory / 'SHA256SUMS')
        if hashlib.sha256((directory / 'ak-configurator.exe').read_bytes()).hexdigest() != binary_hash:
            raise ValueError('Upgrade installed unexpected executable')
        if not (directory / 'unins000.exe').is_file() or not (group_path / 'AK Configurator.lnk').is_file():
            raise ValueError('Registered upgrade missing uninstaller or shortcut')

    def uninstall(directory):
        guard(root, directory, directory)
        subprocess.run([str(directory / 'unins000.exe'), '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'],
                       env=env, check=True, timeout=300)
        guard(root, directory)
        check_settings()
        if (directory / 'ak-configurator.exe').exists() or group_path.exists():
            raise ValueError('Upgrade uninstall left executable or group')

    unrelated = root / 'unrelated'
    unrelated.mkdir()
    unrelated_marker = unrelated / 'unrelated.txt'
    unrelated_marker.write_text('keep', encoding='ascii')
    guard(root, unrelated)
    rejected = subprocess.run(command(setup, unrelated), env=env, timeout=300)
    guard(root, unrelated)
    if (rejected.returncode == 0 or unrelated_marker.read_text(encoding='ascii') != 'keep'
            or set(p.name for p in unrelated.iterdir()) != {'unrelated.txt'} or group_path.exists()):
        raise ValueError('Unrelated folder was not safely rejected')

    def reject_changed_targets(directory, registered):
        expected = directory if registered else None
        guard(root, directory, expected)
        args = command(setup, directory) if registered else command(setup, directory, '/PORTABLE')
        audio = directory / 'audio'
        helper = audio / 'cava.exe'
        original = helper.read_bytes()
        binary = (directory / 'ak-configurator.exe').read_bytes()

        def refused(expected_helper):
            result = subprocess.run(args, env=env, timeout=300)
            guard(root, directory, expected)
            if (result.returncode == 0 or helper.read_bytes() != expected_helper
                    or (directory / 'ak-configurator.exe').read_bytes() != binary):
                raise ValueError('Unsafe upgrade destination was not safely rejected')

        helper.write_bytes(b'local edits')
        refused(b'local edits')
        helper.write_bytes(original)
        # Keep identical bytes behind a junction to isolate path checks from hash checks.
        moved = root / ('audio-' + directory.name)
        audio.rename(moved)
        create_junction(audio, moved, env)
        try:
            refused(original)
        finally:
            audio.rmdir()
            moved.rename(audio)

    old = root / 'upgrade'
    subprocess.run(command(paths['setup.exe'], old), env=env, check=True, timeout=300)
    guard(root, old, old)
    check_settings()
    reject_changed_targets(old, True)
    marker = old / 'preserve-marker.txt'
    marker.write_text('keep', encoding='ascii')
    subprocess.run(command(setup, old), env=env, check=True, timeout=300)
    guard(root, old, old)
    check_installed(old)
    if marker.read_text(encoding='ascii') != 'keep':
        raise ValueError('Setup upgrade lost marker')
    uninstall(old)

    portable = root / 'portable'
    portable.mkdir()
    fixtures.extract(paths['zip'], platform, portable, version)
    reject_changed_targets(portable, False)
    marker = portable / 'preserve-marker.txt'
    marker.write_text('keep', encoding='ascii')
    guard(root, portable)
    subprocess.run(command(setup, portable, '/PORTABLE'), env=env, check=True, timeout=300)
    guard(root, portable)
    check_settings()
    verify_installed_support(portable, portable / 'SHA256SUMS')
    if (hashlib.sha256((portable / 'ak-configurator.exe').read_bytes()).hexdigest() != binary_hash
            or (portable / 'unins000.exe').exists() or group_path.exists()
            or marker.read_text(encoding='ascii') != 'keep'):
        raise ValueError('Portable upgrade identity or isolation failed')
    subprocess.run(command(setup, portable), env=env, check=True, timeout=300)
    guard(root, portable, portable)
    check_installed(portable)
    if marker.read_text(encoding='ascii') != 'keep':
        raise ValueError('Portable conversion lost marker')
    uninstall(portable)
    # Also convert the old ZIP directly, before any portable update can replace its manifest.
    direct = root / 'conversion'
    direct.mkdir()
    fixtures.extract(paths['zip'], platform, direct, version)
    guard(root, direct)
    subprocess.run(command(setup, direct), env=env, check=True, timeout=300)
    guard(root, direct, direct)
    check_installed(direct)
    uninstall(direct)
    return {'source_version': version,
            'source_setup_sha256': hashlib.sha256(paths['setup.exe'].read_bytes()).hexdigest(),
            'source_zip_sha256': hashlib.sha256(paths['zip'].read_bytes()).hexdigest(),
            'settings_bytes_preserved': True, 'direct_conversion_verified': True, 'setup_upgrade_verified': True,
            'portable_upgrade_verified': True, 'portable_conversion_verified': True,
            'unrelated_folder_rejected': True, 'modified_and_linked_targets_rejected': True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--setup', type=Path, required=True)
    parser.add_argument('--report', type=Path, required=True)
    parser.add_argument('--execute', action='store_true', help='explicitly permit install, reinstall and uninstall')
    parser.add_argument('--upgrade-fixtures', action='store_true')
    parser.add_argument('--signing-thumbprint')
    parser.add_argument('--signtool', type=Path)
    args = parser.parse_args()
    if not args.execute:
        parser.error('--execute is required')
    try:
        if bool(args.signing_thumbprint) != bool(args.signtool):
            raise ValueError('Provide both signing thumbprint and SignTool')
        execute(args.setup, args.report, args.signing_thumbprint, args.signtool, args.upgrade_fixtures)
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        parser.exit(1, f'Installer runtime test stopped: {exc}\n')


if __name__ == '__main__':
    main()
