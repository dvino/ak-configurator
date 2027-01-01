#!/usr/bin/env python3
"""Stage public 0.7.0-beta.1 C52 inputs without modifying the local firmware build."""
import argparse
import io
import json
from pathlib import Path
import shutil
import tempfile
import zipfile

import ak820_package_metadata as package
from capture_ak820_settings import verify_inputs


def release_report():
    """Only the report from the embedded, receipt-checked bundle is eligible."""
    expected = package.embedded_update()["firmware-bundle.zip"]
    data = (package.ROOT / "assets/ak820/beta0701-firmware-bundle.zip").read_bytes()
    if len(data) != expected["size"] or package.sha256(data) != expected["sha256"]:
        raise ValueError("The published firmware bundle changed")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        return archive.read("profiles/main/reports/build-report.json")


def stage(build, output_root, model, report):
    build = build.resolve(strict=True)
    output_root = output_root.resolve(strict=True)
    if output_root.is_relative_to(build):
        raise ValueError("Keep the simulator profile outside the local build")
    if package.sha256(report) != model["identity"]["build_report_sha256"]:
        raise ValueError("Unexpected published build report")
    profile = Path(tempfile.mkdtemp(prefix="ak820-c52-", dir=output_root))
    try:
        for ext in ("ihx", "map", "mem"):
            name = f"ajazz_ak820_vial.{ext}"
            shutil.copyfile(build / name, profile / name)
        for listing in (build / "dce").rglob("*.rst"):
            target = profile / listing.relative_to(build)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(listing, target)
        (profile / "build-report.json").write_bytes(report)
        verify_inputs(profile, model)
    except BaseException:
        shutil.rmtree(profile)
        raise
    return profile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--local-build", required=True, type=Path)
    parser.add_argument("--output-root", required=True, type=Path)
    args = parser.parse_args()
    model = json.loads(package.public_inputs()["offline/beta0701-main.json"])
    print(stage(args.local_build, args.output_root, model, release_report()))


if __name__ == "__main__":
    main()
