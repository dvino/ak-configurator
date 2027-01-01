"""Offline checks for startup sample pairing, identity and phase validation."""
import hashlib
import io
import json
import zipfile
import benchmark_windows_ci as windows
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import benchmark_ak820_startup as benchmark
import test_ak820_runtime_smoke as smoke


def example(binary, finish):
    raw = dict(format=smoke.FORMAT, application_version="test", status="passed",
               os=smoke.expected_os(), arch=smoke.expected_arch(),
               cases=[dict(name=name, status="passed") for name in (*smoke.COMMON_CASES, "native_tray")],
               rendered_frames=12, live_hid_allowed=False, physical_behavior_validated=False,
               isolated_settings=True, startup_timings=dict(
                   unit="milliseconds_from_process_entry", display_fence_measured=False,
                   phases=[dict(phase=name, elapsed_ms=ms)
                           for name, ms in zip(smoke.STARTUP_PHASES, [2, 4, 8, 10, 12, finish])]))
    return dict(status="passed", executable_sha256=smoke.digest(binary),
                application_version="test", runtime_smoke=raw)


class StartupPairs(unittest.TestCase):
    def test_first_pair_is_separate_and_measured_order_balances(self):
        order = []

        def run(binary, output):
            order.append(binary.name)
            finish = 500 if len(order) <= 2 else 31 if binary.name == "A" else 23
            output.write_text(json.dumps(example(binary, finish)), encoding="utf-8")
            return True

        with tempfile.TemporaryDirectory() as directory, patch.object(smoke, "run", run):
            a, b = [Path(directory) / name for name in "AB"]
            a.write_bytes(b"old")
            b.write_bytes(b"new")
            report = benchmark.compare(a, b, 2)
        self.assertEqual(order, list("ABBAAB"))
        self.assertEqual(report["first_pair"]["baseline"]["entry_to_editor"], 500)
        self.assertEqual(report["median"]["splash_to_editor"]["candidate"], 19)
        self.assertEqual(report["median"]["entry_to_editor"]["paired_delta_ci95"], [-8, -8])

    def test_rejects_malformed_or_live_samples(self):
        for key, value in (("live_hid_allowed", True), ("startup_timings", {})):
            record = example(Path(__file__), 20)
            record["runtime_smoke"][key] = value
            with self.assertRaises(ValueError):
                benchmark.phases(record)

    def test_failure_or_binary_change_stops_first_pair(self):
        for passed in (False, True):
            def run(binary, output):
                record = example(binary, 20)
                record["executable_sha256"] = "0" * 64
                output.write_text(json.dumps(record), encoding="utf-8")
                return passed

            with patch.object(smoke, "run", side_effect=run) as invoke:
                with self.assertRaises(ValueError):
                    benchmark.compare(Path(__file__), Path(__file__), 2)
                self.assertEqual(invoke.call_count, 1)


class WindowsBaseline(unittest.TestCase):
    def test_digest_and_architecture_before_execution(self):
        for arch, (suffix, _, _) in windows.BASELINES.items():
            name = f'ak-configurator-0.1.0-windows-{suffix}'
            machine = windows.ci.PINS[arch][2]
            header = b'MZ' + bytes(58) + (64).to_bytes(4, 'little')
            exe = header + b'PE\0\0' + machine.to_bytes(2, 'little')
            stream = io.BytesIO()
            with zipfile.ZipFile(stream, 'w') as archive:
                archive.writestr(f'{name}/ak-configurator.exe', exe)
                archive.writestr('../outside.exe', b'ignored')
            data = stream.getvalue()
            pins = {arch: (suffix, len(data), hashlib.sha256(data).hexdigest())}
            with tempfile.TemporaryDirectory() as directory, patch.dict(windows.BASELINES, pins):
                root = Path(directory)
                for blob in (data + b'x', b'x' + data[1:], data[:-1]):
                    with patch.object(windows.urllib.request, 'urlopen', return_value=io.BytesIO(blob)):
                        with self.assertRaisesRegex(ValueError, 'pinned baseline'):
                            windows.baseline(root, arch)
                    self.assertFalse((root / 'stable.exe').exists())
                    (root / 'stable.zip').unlink()
                with patch.object(windows.urllib.request, 'urlopen', return_value=io.BytesIO(data)):
                    self.assertEqual(windows.baseline(root, arch).read_bytes(), exe)
                wrong = next(other for other in windows.BASELINES if other != arch)
                with self.assertRaises(ValueError):
                    windows.ci.verify_pe(root / 'stable.exe', windows.ci.PINS[wrong][2])


if __name__ == "__main__":
    unittest.main()
