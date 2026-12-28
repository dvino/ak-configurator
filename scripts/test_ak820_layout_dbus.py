#!/usr/bin/env python3
"""Exercise native Linux input language and window focus detection on disposable D-Bus sessions."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

LAYOUT = "qmk_hid_host::ak820_layout_tests::private_wayland_layout_sources"
FOCUS = "app_discovery::tests::gnome_focus_follows_activation_loss_and_a_new_owner"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runner", required=True, type=Path)
    runner = parser.parse_args().runner.resolve(strict=True)
    if sys.platform != "linux":
        parser.error("Linux D-Bus required")
    with tempfile.TemporaryDirectory(prefix="ak820-layout-", dir="/tmp") as directory:
        root = Path(directory)
        # No session services, activations or permissions from the host.
        config = root / "bus.conf"
        config.write_text(f"""<busconfig>
          <type>session</type><listen>unix:path={root}/bus</listen><auth>EXTERNAL</auth>
          <policy context="default">
            <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
          </policy>
        </busconfig>""", encoding="utf-8")
        # zbus discovers the IBus address by asking the ibus command.
        ibus = root / "ibus"
        ibus.write_text('#!/bin/sh\n[ "$1" = address ] || exit 1\nprintf "%s\\n" "$DBUS_SESSION_BUS_ADDRESS"\n',
                        encoding="utf-8")
        ibus.chmod(0o700)
        for desktop, test in (("KDE", LAYOUT), ("GNOME", LAYOUT), ("Other", LAYOUT),
                              ("sway", LAYOUT), ("Hyprland", LAYOUT), ("GNOME", FOCUS)):
            case = "window focus" if test == FOCUS else "layout source"
            env = {"HOME": directory, "XDG_RUNTIME_DIR": directory, "XDG_CONFIG_HOME": directory,
                   "PATH": f"{root}:/usr/bin:/bin", "XDG_SESSION_TYPE": "wayland",
                   "XDG_CURRENT_DESKTOP": desktop, "AK820_PRIVATE_LAYOUT_BUS": f"{root}/bus"}
            if desktop in ("sway", "Hyprland"):
                # The KDE service is alive on this bus, but neither local
                # compositor socket is. Never read a different session.
                env.update(SWAYSOCK=f"{root}/absent.sock", HYPRLAND_INSTANCE_SIGNATURE="stale")
            result = subprocess.run(["dbus-run-session", f"--config-file={config}", "--",
                                     str(runner), "--ignored", "--exact", test],
                                    env=env, text=True, timeout=30, stdout=subprocess.PIPE,
                                    stderr=subprocess.STDOUT)
            if result.returncode or "test result: ok. 1 passed;" not in result.stdout:
                raise RuntimeError(f"{desktop} {case} fixture failed\n{result.stdout}")
            print(f"{desktop} {case} on a private D-Bus session passed")


if __name__ == "__main__":
    main()
