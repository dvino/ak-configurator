#!/usr/bin/env python3
"""Stage and compare exact assets for the first stable AK Configurator release."""
import hashlib
import json
from pathlib import Path
import sys

VERSION = "0.1.0"
TAG = "v" + VERSION
PLATFORMS = ("linux-arm64", "linux-x86_64", "macos-arm64", "macos-x86_64",
             "windows-arm64", "windows-x86_64")


def expected_names():
    names = {"release-manifest.json", "app-update-index.json"}
    for platform in PLATFORMS:
        base = f"ak-configurator-{VERSION}-{platform}"
        suffix = ".tar.gz" if platform.startswith("linux") else (
            ".app.zip" if platform.startswith("macos") else ".zip")
        names.update((base + suffix, base + suffix + ".sha256",
                      f"install-smoke-{platform}.json", f"runtime-smoke-{platform}.json"))
        if platform.startswith("windows"):
            names.update((base + "-setup.exe", base + "-setup.exe.sha256",
                          base + "-setup.exe.build.json", base + "-setup.exe.build.p7s",
                          f"setup-smoke-{platform}.json"))
    return names


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def inventory(directory):
    expected = expected_names() | {"SHA256SUMS"}
    actual = {p.name for p in directory.iterdir()}
    if expected != actual:
        raise ValueError(f"Incorrect asset inventory (missing={expected-actual}, extra={actual-expected})")
    result = {}
    for name in sorted(expected):
        path = directory / name
        if not path.is_file() or path.is_symlink() or path.stat().st_size <= 0:
            raise ValueError(f"Invalid asset: {name}")
        result[name] = (path.stat().st_size, "sha256:" + digest(path))
    expected_sums = "".join(f"{h[7:]}  {name}\n" for name, (_, h) in result.items()
                            if name != "SHA256SUMS")
    if (directory / "SHA256SUMS").read_text(encoding="ascii") != expected_sums:
        raise ValueError("SHA256SUMS does not cover the exact asset inventory")
    return result


def stage(directory):
    if {p.name for p in directory.iterdir()} != expected_names():
        raise ValueError("Expected exactly the verified 36 release assets")
    with (directory / "SHA256SUMS").open("x", encoding="ascii", newline="\n") as sums:
        for name in sorted(expected_names()):
            path = directory / name
            if not path.is_file() or path.is_symlink() or path.stat().st_size <= 0:
                raise ValueError(f"Invalid asset: {name}")
            sums.write(f"{digest(path)}  {name}\n")
    return inventory(directory)


def verify_remote(directory, release, draft):
    if (release.get("tag_name") != TAG or release.get("draft") is not draft
            or release.get("prerelease") is not False):
        raise ValueError("Unexpected release identity or publication state")
    assets = release.get("assets", [])
    local = inventory(directory)
    if len(assets) != len(local):
        raise ValueError("Remote asset count mismatch")
    remote = {}
    for asset in assets:
        name = asset["name"]
        if name in remote or asset.get("state") != "uploaded":
            raise ValueError("Duplicate or incomplete remote asset")
        remote[name] = (asset["size"], asset["digest"])
    if remote != local:
        raise ValueError("Remote asset digest or size mismatch")


def main():
    directory = Path(sys.argv[2])
    if sys.argv[1] == "stage":
        stage(directory)
    elif sys.argv[1] in ("draft", "published"):
        verify_remote(directory, json.load(sys.stdin), sys.argv[1] == "draft")
    else:
        raise ValueError("Unexpected operation")


if __name__ == "__main__":
    main()
