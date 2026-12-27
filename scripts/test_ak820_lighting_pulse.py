#!/usr/bin/env python3
"""Exercise CAVA against a private, synthetic PulseAudio output.

Starts only the native Unix socket and a null sink. No system devices, default
server, GUI, microphone or user configuration participate in this test.
"""
import argparse
import contextlib
import math
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import threading
import time


@contextlib.contextmanager
def private_monitor(root):
    env = dict(os.environ)
    env.pop("PULSE_SOURCE", None)
    env.pop("PULSE_SINK", None)
    server = "unix:" + str(root / "native")
    env.update(HOME=str(root), XDG_CONFIG_HOME=str(root), XDG_RUNTIME_DIR=str(root), TMPDIR=str(root),
               PULSE_SERVER=server, PULSE_RUNTIME_PATH=str(root), LC_ALL="C")
    args = ["pulseaudio", "-n", "--daemonize=no", "--use-pid-file=no", "--exit-idle-time=-1",
            "--disable-shm=yes", "--log-target=stderr", "--log-level=error",
            "-L", "module-native-protocol-unix auth-anonymous=true socket=" + str(root / "native"),
            "-L", "module-null-sink sink_name=ak820_test rate=44100 channels=2"]
    with (root / "log").open("wb") as log:
        process = subprocess.Popen(args, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=log)
        try:
            deadline = time.monotonic() + 10
            while True:
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("Cannot start private sound server: " + (root / "log").read_text()[-900:])
                result = subprocess.run(["pactl", "--server", server, "list", "short", "sources"],
                                        timeout=3, capture_output=True, env=env, text=True)
                if result.returncode == 0 and result.stdout:
                    break
                time.sleep(.05)
            sources = [line.split()[1] for line in result.stdout.splitlines()]
            assert sources == ["ak820_test.monitor"], sources
            yield env
        finally:
            process.terminate()
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=3)


def provide_signal(env, silence, stop):
    with subprocess.Popen(["pacat", "--playback", "--raw", "--format=s16le", "--channels=2",
                           "--rate=44100", "--device=ak820_test", "--latency-msec=100"],
                          env=env, stdin=subprocess.PIPE, stderr=subprocess.DEVNULL) as player:
        tone = b"".join(struct.pack("<hh", *([int(20000 * math.sin(2 * math.pi * 1000 * i / 44100))] * 2))
                        for i in range(4410))
        quiet = bytes(len(tone))
        try:
            while not stop.is_set():
                player.stdin.write(quiet if silence.is_set() else tone)
                player.stdin.flush()
        except BrokenPipeError:
            pass
        finally:
            player.terminate()


@contextlib.contextmanager
def playback(env):
    silence = threading.Event()
    stop = threading.Event()
    thread = threading.Thread(target=provide_signal, args=(env, silence, stop), daemon=True)
    thread.start()
    try:
        yield silence
    finally:
        stop.set()
        thread.join(timeout=4)
        assert not thread.is_alive(), "synthetic player stuck"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path, help="bundled CAVA")
    parser.add_argument("--runner", required=True, type=Path, help="Rust test executable")
    args = parser.parse_args()
    helper = args.binary.resolve(strict=True)
    runner = args.runner.resolve(strict=True)
    test = "ak820_rgb_audio::tests::private_monitor_reaches_rendered_frames"
    with tempfile.TemporaryDirectory(prefix="ak820-pulse-") as directory:
        root = Path(directory)
        with private_monitor(root) as env, playback(env) as silence:
            env["AK820_TEST_CAVA"] = str(helper)
            with subprocess.Popen([str(runner), "--ignored", "--test-threads=1", "--exact", test],
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=env,
                                  text=True) as child:
                try:
                    deadline = time.monotonic() + 20
                    marker = root / "signal-received"
                    while child.poll() is None and not marker.exists() and time.monotonic() < deadline:
                        time.sleep(.025)
                    silence.set()
                    report = child.communicate(timeout=10)[0]
                except BaseException:
                    child.kill()
                    child.wait()
                    raise
            print(report)
            assert child.returncode == 0 and "test result: ok. 1 passed;" in report
            assert marker.is_file() and not (root / "cava").exists()
            assert not list(root.glob("ak-configurator-audio-*")), "temporary audio configuration retained"


if __name__ == "__main__":
    main()
