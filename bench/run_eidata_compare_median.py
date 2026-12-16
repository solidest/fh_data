#!/usr/bin/env python3
"""Run the EiData comparison harness multiple times and save per-metric medians.

Usage: python3 bench/run_eidata_compare_median.py [runs] [output.json]
Defaults: 3 runs, bench/results/eidata_compare.json.
"""
from __future__ import annotations

import json
import os
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def merge_median(values: list):
    if isinstance(values[0], bool):
        return all(values)
    if isinstance(values[0], (int, float)):
        return statistics.median(values)
    if isinstance(values[0], dict):
        keys = values[0].keys()
        return {k: merge_median([v[k] for v in values]) for k in keys}
    if isinstance(values[0], list):
        if not values[0]:
            return values[0]
        if all(isinstance(v, (int, float)) and not isinstance(v, bool) for v in values[0]):
            return [merge_median([v[i] for v in values]) for i in range(len(values[0]))]
        return values[0]
    return values[0]


def main() -> int:
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 3
    out_path = (
        Path(sys.argv[2]).resolve()
        if len(sys.argv) > 2
        else ROOT / "bench/results/eidata_compare.json"
    )
    manifest = ROOT / "bench/eidata_compare/Cargo.toml"
    env = os.environ.copy()
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target/eidata_compare"))
    results = []
    with tempfile.TemporaryDirectory() as td:
        for i in range(runs):
            tmp = Path(td) / f"run_{i}.json"
            subprocess.run(
                [
                    "cargo",
                    "run",
                    "--release",
                    "--quiet",
                    "--manifest-path",
                    str(manifest),
                    "--",
                    str(tmp),
                ],
                cwd=ROOT,
                env=env,
                check=True,
            )
            results.append(json.loads(tmp.read_text(encoding="utf-8")))
    merged = merge_median(results)
    merged["sampling"] = {
        "runs": runs,
        "aggregation": "per-metric median across full harness runs (each run itself uses 7-sample medians)",
        "note": "reduces machine frequency/load drift for small-difference metrics",
    }
    out_path.write_text(json.dumps(merged, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path} ({runs}-run median)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
