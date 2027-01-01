#!/usr/bin/env python3
"""Compare isolated native startup phases for two trusted runtime-smoke builds."""
import argparse
import json
from pathlib import Path
import random
from statistics import median
import tempfile

import test_ak820_runtime_smoke as smoke


def phases(report):
    raw = report["runtime_smoke"]
    smoke.validate(raw, report["application_version"], smoke.expected_os(), smoke.expected_arch())
    values = {item["phase"]: item["elapsed_ms"] for item in raw["startup_timings"]["phases"]}
    splash = values["splash_first_frame_submitted"]
    begin = values["editor_initialization_started"]
    end = values["editor_initialization_finished"]
    editor = values["editor_first_frame_submitted"]
    return {"entry_to_splash": splash, "splash_to_init": begin - splash,
            "init": end - begin, "init_to_editor": editor - end,
            "splash_to_editor": editor - splash, "entry_to_editor": editor}


def summary(pairs):
    result = {}
    rng = random.Random(820)
    for name in pairs[0]["baseline"]:
        a = [pair["baseline"][name] for pair in pairs]
        b = [pair["candidate"][name] for pair in pairs]
        delta = [y - x for x, y in zip(a, b)]
        bootstrap = sorted(median(rng.choices(delta, k=len(delta))) for _ in range(4000))
        result[name] = {"baseline": median(a), "candidate": median(b),
                        "paired_delta": median(delta), "paired_delta_ci95": [bootstrap[100], bootstrap[3899]]}
    return result


def compare(baseline, candidate, count):
    binaries = {"baseline": baseline.resolve(strict=True), "candidate": candidate.resolve(strict=True)}
    hashes = {key: smoke.digest(path) for key, path in binaries.items()}
    versions = {}
    pairs = []
    with tempfile.TemporaryDirectory(prefix="ak820-startup-") as directory:
        report = Path(directory) / "smoke.json"
        # Keep the first observation separate. Each invocation gets fresh settings,
        # while OS file caches, graphics drivers and shader caches remain uncontrolled.
        for index in range(count + 1):
            order = list(binaries)
            if index % 2:
                order.reverse()
            pair = {"order": order}
            for key in order:
                report.unlink(missing_ok=True)
                if not smoke.run(binaries[key], report):
                    raise ValueError(f"{key} runtime smoke failed in pair {index}")
                record = json.loads(report.read_text(encoding="utf-8"))
                if record["status"] != "passed" or record["executable_sha256"] != hashes[key]:
                    raise ValueError(f"{key} executable changed or failed")
                versions[key] = record["application_version"]
                pair[key] = phases(record)
            pairs.append(pair)
    return {"format": "ak820-startup-pairs-1", "os": smoke.expected_os(), "arch": smoke.expected_arch(),
            "sha256": hashes, "versions": versions, "unit": "ms", "display_fence_measured": False,
            "first_pair": pairs[0], "pairs": pairs[1:], "median": summary(pairs[1:])}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--pairs", type=int, default=20)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if not 2 <= args.pairs <= 100 or args.pairs % 2:
        parser.error("Use an even number of pairs between 2 and 100")
    if args.output.exists():
        parser.error("Output already exists")
    result = compare(args.baseline, args.candidate, args.pairs)
    with args.output.open("x", encoding="utf-8") as target:
        json.dump(result, target, indent=2, allow_nan=False)
        target.write("\n")
    print(json.dumps(result["median"], indent=2))


if __name__ == "__main__":
    main()
