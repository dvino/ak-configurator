#!/usr/bin/env python3
"""Offline checks for the installer CI safety gates."""
import io
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import bootstrap_inno_setup as bootstrap
import build_windows_installer as installer
import test_windows_installer_runtime as runtime
import windows_signing_ci as signing
import windows_upgrade_fixtures as fixtures
from verify_ak820_release_candidate import verify_upgrade_trials
import zipfile


class BootstrapTests(unittest.TestCase):
    def test_rejects_wrong_download_before_signature_or_execution(self):
        with tempfile.TemporaryDirectory() as temp, \
             mock.patch.object(bootstrap.urllib.request, 'urlopen', return_value=io.BytesIO(b'wrong')), \
             mock.patch.object(bootstrap.subprocess, 'run') as run:
            with self.assertRaisesRegex(ValueError, 'size or SHA256'):
                bootstrap.bootstrap(Path(temp) / 'new')
            run.assert_not_called()

    def test_refuses_existing_destination(self):
        with tempfile.TemporaryDirectory() as temp, \
             mock.patch.object(bootstrap.urllib.request, 'urlopen') as download:
            with self.assertRaisesRegex(ValueError, 'Destination'):
                bootstrap.bootstrap(Path(temp))
            download.assert_not_called()


class RuntimeGuardTests(unittest.TestCase):
    def test_junction_command_accepts_normalized_windows_environment(self):
        system = Path('Windows Root')
        with mock.patch.dict(os.environ, {'SYSTEMROOT': str(system)}, clear=True), \
                mock.patch.object(runtime.subprocess, 'run') as run:
            env = dict(os.environ)
            runtime.create_junction(Path('link folder'), Path('target folder'), env)
        run.assert_called_once_with(
            [str(system / 'System32' / 'cmd.exe'), '/d', '/c', 'mklink', '/J',
             'link folder', 'target folder'], check=True, env=env, timeout=30)

    def test_existing_start_menu_group_is_refused(self):
        with tempfile.TemporaryDirectory() as temp, \
             mock.patch.object(runtime.uuid, 'uuid4', return_value=runtime.uuid.UUID(int=0)):
            group = Path(temp) / ('AK Configurator Test ' + '0' * 32)
            group.mkdir()
            with self.assertRaisesRegex(ValueError, 'group is unavailable'):
                runtime.new_group(Path(temp))

    def test_setup_without_group_override_proof_is_refused_before_execution(self):
        with tempfile.TemporaryDirectory() as temp, mock.patch.object(runtime.subprocess, 'run') as run:
            setup = Path(temp) / 'setup.exe'
            setup.write_bytes(b'fixture')
            setup.with_name(setup.name + '.build.json').write_text('{}', encoding='utf-8')
            with self.assertRaisesRegex(ValueError, 'group override'):
                runtime.execute(setup, Path(temp) / 'smoke.json')
            run.assert_not_called()

    def test_refuses_foreign_or_unregistered_installation(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            install = root / 'program'
            with mock.patch.object(runtime, 'existing_install', return_value=[str(root / 'other')]):
                with self.assertRaisesRegex(ValueError, 'another location'):
                    runtime.guard(root, install)
                with self.assertRaisesRegex(ValueError, 'another location'):
                    runtime.guard(root, install, install)
            with mock.patch.object(runtime, 'existing_install', return_value=[]):
                with self.assertRaisesRegex(ValueError, 'not registered'):
                    runtime.guard(root, install, install)
            with mock.patch.object(runtime, 'existing_install', return_value=[str(install), str(root / 'other')]):
                with self.assertRaisesRegex(ValueError, 'another location'):
                    runtime.guard(root, install, install)

    def test_refuses_path_outside_root(self):
        with tempfile.TemporaryDirectory() as temp, mock.patch.object(runtime, 'existing_install', return_value=[]):
            with self.assertRaisesRegex(ValueError, 'escaped'):
                runtime.guard(Path(temp), Path(temp).parent / 'elsewhere')


class UpgradeRulesTests(unittest.TestCase):
    def test_only_selected_architecture_and_current_package(self):
        contents = {'SHA256SUMS': b'current', 'audio/cava.exe': b'', 'ak-configurator.exe': b''}
        for target in installer.PORTABLE_SUMS:
            rules = installer.upgrade_rules(target, contents)
            self.assertIn(installer.sha256(b'current'), rules)
            for platform, hashes in installer.PORTABLE_SUMS.items():
                for digest in hashes:
                    self.assertEqual(digest in rules, platform == target)
            self.assertIn("CanReplaceFile(Dir, 'audio/cava.exe', Lines)", rules)
            self.assertNotIn("CanReplaceFile(Dir, 'SHA256SUMS'", rules)

    def test_unsafe_payload_paths_rejected(self):
        for name in ('../bad', 'bad//file', '/absolute', "bad'quote", 'bad:stream', 'audio/./x'):
            with self.subTest(name=name), self.assertRaises(ValueError):
                installer.upgrade_rules('windows-arm64', {'SHA256SUMS': b'', name: b''})


class UpgradeFixtureTests(unittest.TestCase):
    def test_download_refuses_non_hosted_runner(self):
        with tempfile.TemporaryDirectory() as temp, mock.patch.dict(os.environ, {}, clear=True), \
             mock.patch.object(fixtures.urllib.request, 'urlopen') as download:
            with self.assertRaisesRegex(ValueError, 'GitHub-hosted'):
                fixtures.download('windows-x86_64', Path(temp), '0.2.0-beta.1')
            download.assert_not_called()

    def test_previous_download_rejects_bad_size_or_digest_before_install(self):
        for version in fixtures.PINS:
            for value in (b'a', b'different'):
                bad = {'windows-x86_64': {'zip': (1, installer.sha256(b'b'))}}
                with self.subTest(version=version, data=value), tempfile.TemporaryDirectory() as temp, \
                     mock.patch.object(fixtures, 'require_disposable_runner'), \
                     mock.patch.dict(fixtures.PINS, {version: bad}), \
                     mock.patch.object(fixtures.urllib.request, 'urlopen', return_value=io.BytesIO(value)) as get:
                    with self.assertRaisesRegex(ValueError, 'size or SHA256'):
                        fixtures.download('windows-x86_64', Path(temp), version)
                    self.assertIn(f'/v{version}/ak-configurator-{version}-windows-x86_64.zip', get.call_args.args[0])
                    self.assertFalse(list(Path(temp).iterdir()))

    def test_extract_rejects_traversal_and_duplicates(self):
        prefix = 'ak-configurator-0.1.0-windows-x86_64/'
        with tempfile.TemporaryDirectory() as temp:
            archive = Path(temp) / 'fixture.zip'
            destination = Path(temp) / 'out'
            destination.mkdir()
            with zipfile.ZipFile(archive, 'w') as package:
                package.writestr(prefix + '../escape', b'bad')
            with self.assertRaisesRegex(ValueError, 'Unsafe'):
                fixtures.extract(archive, 'windows-x86_64', destination, '0.1.0')
            self.assertFalse((Path(temp) / 'escape').exists())

    def test_extract_rejects_wrong_version_or_noncanonical_name(self):
        prefix = 'ak-configurator-0.2.0-beta.1-windows-x86_64/'
        for names in (('/bad',), ('nested/./bad',), ('same', 'Same'), ('X:bad',)):
            with self.subTest(names=names), tempfile.TemporaryDirectory() as temp:
                archive = Path(temp) / 'fixture.zip'
                destination = Path(temp) / 'out'
                destination.mkdir()
                with zipfile.ZipFile(archive, 'w') as package:
                    for name in names:
                        package.writestr(prefix + name, b'bad')
                for version in fixtures.PINS:
                    with self.assertRaises(ValueError):
                        fixtures.extract(archive, 'windows-x86_64', destination, version)
                self.assertFalse(list(destination.iterdir()))

    def test_extract_accepts_normal_package(self):
        with tempfile.TemporaryDirectory() as temp:
            archive = Path(temp) / 'fixture.zip'
            destination = Path(temp) / 'out'
            destination.mkdir()
            with zipfile.ZipFile(archive, 'w') as package:
                package.writestr('ak-configurator-0.1.0-windows-arm64/ak-configurator.exe', b'fixture')
            fixtures.extract(archive, 'windows-arm64', destination, '0.1.0')
            self.assertEqual((destination / 'ak-configurator.exe').read_bytes(), b'fixture')

class UpgradeEvidenceTests(unittest.TestCase):
    def test_both_published_sources_and_all_scenarios_are_required(self):
        self.assertEqual(set(fixtures.PINS), {'0.1.0', '0.2.0-beta.1'})
        for target in ('windows-arm64', 'windows-x86_64'):
            receipts = {
                version: {
                    'source_version': version,
                    'source_setup_sha256': targets[target]['setup.exe'][1],
                    'source_zip_sha256': targets[target]['zip'][1],
                    'setup_upgrade_verified': True,
                    'portable_upgrade_verified': True,
                    'portable_conversion_verified': True,
                    'direct_conversion_verified': True,
                    'settings_bytes_preserved': True,
                    'unrelated_folder_rejected': True,
                    'modified_and_linked_targets_rejected': True,
                } for version, targets in fixtures.PINS.items()
            }
            verify_upgrade_trials(target, receipts)
            other = 'windows-arm64' if target == 'windows-x86_64' else 'windows-x86_64'
            with self.assertRaises(ValueError):
                verify_upgrade_trials(other, receipts)
            for version, receipt in receipts.items():
                with self.assertRaises(ValueError):
                    verify_upgrade_trials(target, {version: receipt})
                for field in receipt:
                    bad = {**receipt, field: 1 if receipt[field] is True else 'wrong'}
                    with self.subTest(field=field, source=version), self.assertRaises(ValueError):
                        verify_upgrade_trials(target, {**receipts, version: bad})

    def test_profile_probe_is_exclusive_and_detects_changes(self):
        with tempfile.TemporaryDirectory() as temp, \
             mock.patch.object(fixtures, 'require_disposable_runner'), \
             mock.patch.object(runtime, 'known_folder', return_value=Path(temp).resolve()):
            settings = Path(temp) / 'ak-configurator' / 'app_settings.json'
            with runtime.settings_probe() as check:
                self.assertIn('installer_probe', json.loads(settings.read_bytes()))
                check()
            self.assertFalse(settings.parent.exists())
            settings.parent.mkdir()
            settings.write_bytes(b'original')
            with self.assertRaises(FileExistsError), runtime.settings_probe():
                self.fail('Accepted a non-test settings file')
            self.assertEqual(settings.read_bytes(), b'original')
            settings.unlink()
            with self.assertRaisesRegex(ValueError, 'settings probe'), runtime.settings_probe():
                settings.write_bytes(b'changed')
            self.assertEqual(settings.read_bytes(), b'changed')

    def test_profile_probe_refuses_non_hosted_runner(self):
        with mock.patch.dict(os.environ, {}, clear=True), mock.patch.object(runtime, 'known_folder') as lookup:
            with self.assertRaisesRegex(ValueError, 'GitHub-hosted'), runtime.settings_probe():
                self.fail('Unexpected settings access')
            lookup.assert_not_called()


class SigningGuardTests(unittest.TestCase):
    def test_stock_certificate_modules_load_with_inherited_module_path_hidden(self):
        env = {**os.environ, 'PSModulePath': str(Path(tempfile.gettempdir()) / 'ak-no-modules')}
        script = r"""
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSHOME 'Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1') -Force
Import-Module (Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\Modules\PKI\PKI.psd1') -Force
if (-not (Get-PSProvider Certificate)) { throw 'Certificate provider unavailable' }
foreach ($name in @('Get-AuthenticodeSignature', 'Import-PfxCertificate', 'Import-Certificate')) {
    if (-not (Get-Command $name -ErrorAction Stop)) { throw "Missing command: $name" }
}
"""
        signing.run_powershell(script, env)

    def test_powershell_failure_propagates(self):
        with self.assertRaises(signing.subprocess.CalledProcessError):
            signing.run_powershell("throw 'expected fixture failure'", dict(os.environ))

    def test_signing_diagnostics_are_bounded_and_do_not_echo_exception(self):
        error = signing.subprocess.CalledProcessError(1, ['encoded command'])
        with mock.patch.object(signing.subprocess, 'run', side_effect=error) as run:
            with self.assertRaises(signing.subprocess.CalledProcessError) as caught:
                signing.run_powershell(signing.IMPORT, {})
        encoded = run.call_args.args[0][-1]
        wrapped = signing.base64.b64decode(encoded).decode('utf-16le')
        self.assertIn("$stage = 'pfx-ephemeral-import'", wrapped)
        self.assertIn("$stage = 'pfx-my-import'", wrapped)
        self.assertIn("'root-import'", wrapped)
        self.assertIn("'publisher-import'", wrapped)
        self.assertIn('GetBaseException().HResult', wrapped)
        self.assertNotIn('$_.Exception.Message', wrapped)
        self.assertEqual(caught.exception.cmd, 'Windows PowerShell signing helper')

    def test_powershell_timeout_redacts_command(self):
        error = signing.subprocess.TimeoutExpired(['encoded-secret-marker'], 120)
        with mock.patch.object(signing.subprocess, 'run', side_effect=error):
            with self.assertRaises(signing.subprocess.TimeoutExpired) as caught:
                signing.run_powershell('fixture', {})
        self.assertEqual(caught.exception.timeout, 120)
        self.assertNotIn('encoded-secret-marker', str(caught.exception))
        self.assertEqual(caught.exception.cmd, 'Windows PowerShell signing helper')

    def test_machine_publisher_is_checked_imported_and_cleaned(self):
        machine = r'Cert:\LocalMachine\TrustedPublisher'
        user = r'Cert:\CurrentUser\TrustedPublisher'
        self.assertEqual(signing.IMPORT.count(machine), 3)
        self.assertEqual(signing.CLEANUP.count(machine), 1)
        self.assertNotIn(user, signing.IMPORT + signing.CLEANUP)
        self.assertLess(signing.IMPORT.index('Certificate already exists'),
                        signing.IMPORT.index("WriteAllText($env:AK_CI_CERT_OWNERSHIP"))
        self.assertIn('if ($imported.Thumbprint -ne $thumb)', signing.IMPORT)
        self.assertIn('if (-not (Test-Path -LiteralPath $env:AK_CI_CERT_OWNERSHIP))', signing.CLEANUP)
        self.assertIn('if (Test-Path $path) { Remove-Item $path -Force }', signing.CLEANUP)

    def test_publisher_store_open_is_guarded_and_single_attempt(self):
        script = signing.IMPORT
        self.assertLess(script.index('PFX identity mismatch'), script.index('Certificate already exists'))
        self.assertLess(script.index('Certificate already exists'), script.index("WriteAllText($env:AK_CI_CERT_OWNERSHIP"))
        self.assertLess(script.index("WriteAllText($env:AK_CI_CERT_OWNERSHIP"), script.index("$stage = 'publisher-store-open'"))
        self.assertLess(script.index("$stage = 'publisher-store-open'"), script.index('$publisher.Open('))
        self.assertLess(script.index('$publisher.Open('), script.index('Import-Certificate -FilePath'))
        self.assertEqual(script.count('$publisher.Open('), 1)
        self.assertIn('OpenFlags]::ReadWrite', script)
        self.assertIn('RegistryView]::Registry64', script)
        self.assertEqual(script.count("OpenSubKey('SOFTWARE\\Microsoft\\SystemCertificates\\TrustedPublisher', $false)"), 2)
        self.assertIn('finally { $publisher.Close() }', script)
        self.assertNotIn('New-Item', script)

    def test_untrusted_event_rejected_before_import(self):
        with mock.patch.dict(os.environ, {'GITHUB_ACTIONS': 'true', 'RUNNER_ENVIRONMENT': 'github-hosted', 'GITHUB_REPOSITORY': 'dvino/ak-configurator',
                                          'GITHUB_EVENT_NAME': 'pull_request'}, clear=True), \
             mock.patch.object(signing, 'run_powershell') as powershell:
            with self.assertRaisesRegex(ValueError, 'Untrusted'):
                signing.execute(Path('unused'), ['unused'])
            powershell.assert_not_called()

    def test_cleanup_after_child_failure_and_secrets_removed_from_child(self):
        env = {'GITHUB_ACTIONS': 'true', 'RUNNER_ENVIRONMENT': 'github-hosted', 'GITHUB_REPOSITORY': 'dvino/ak-configurator',
               'GITHUB_EVENT_NAME': 'push', signing.THUMBPRINT: 'A' * 40,
               signing.MODE: 'local-development', signing.PFX: 'YWJj', signing.PASSWORD: 'secret'}
        with tempfile.TemporaryDirectory() as temp:
            public = Path(temp) / 'public.cer'
            public.write_bytes(b'fixture')
            env['RUNNER_TEMP'] = temp
            with mock.patch.dict(os.environ, env, clear=True), \
                 mock.patch.object(signing, 'run_powershell') as powershell, \
                 mock.patch.object(signing.subprocess, 'run', side_effect=signing.subprocess.CalledProcessError(1, 'child')) as child:
                with self.assertRaises(signing.subprocess.CalledProcessError):
                    signing.execute(public, ['child'])
                self.assertEqual([call.args[0] for call in powershell.call_args_list], [signing.IMPORT, signing.CLEANUP])
                self.assertNotIn(signing.PFX, child.call_args.kwargs['env'])
                self.assertNotIn(signing.PASSWORD, child.call_args.kwargs['env'])


if __name__ == '__main__':
    unittest.main()
