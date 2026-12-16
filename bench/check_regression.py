#!/usr/bin/env python3
"""Regression gate for fh_data benchmarks.

Checks:
1. PRD 6.2 metrics recorded in bench/results/latest.json are all passing.
2. PRD 6.3 MessagePack comparison targets in latest.json are all passing.
3. Against bench/results/eidata_compare_baseline.json, no key fh_data
   latency regresses by more than the tolerance. A regression is reported
   only when both the absolute fh_data latency worsens and the paired
   fh_data/EiData ratio worsens beyond the tolerance, to avoid false
   positives from machine-wide frequency/load drift and EiData measurement
   noise. If the EiData comparison artifacts are absent (or `--skip-eidata`
   is passed), this step is skipped explicitly with a recorded reason.

Exit status is non-zero if any check fails.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LATEST = ROOT / "bench/results/latest.json"
EIDATA_CURRENT = ROOT / "bench/results/eidata_compare.json"
EIDATA_BASELINE = ROOT / "bench/results/eidata_compare_baseline.json"
TOLERANCE = 0.08


def load(path: Path):
    with path.open("r", encoding="utf-8") as f:
        return json.load(f)


def check_pass_flags(latest: dict, failures: list[str]) -> None:
    metrics = latest.get("fh_data_bench", {}).get("metrics", {})
    for name, metric in metrics.items():
        if metric.get("pass") is False:
            failures.append(
                f"PRD 6.2 metric {name} failed: value={metric.get('value')} "
                f"pass_line={metric.get('pass_line')} goal={metric.get('goal')}"
            )
    targets = latest.get("msgpack_compare", {}).get("prd_6_3_targets", {})
    for name, target in targets.items():
        if target.get("pass") is False:
            failures.append(
                f"PRD 6.3 target {name} failed: value={target.get('value')} "
                f"pass_line={target.get('pass_line')} goal={target.get('goal')}"
            )


def collect_latencies(data: dict) -> dict[str, tuple[float, float | None]]:
    """Returns metric path -> (fh_latency_ns, paired_ratio_or_None)."""
    out: dict[str, tuple[float, float | None]] = {}
    for corpus, entry in data.get("binary_corpora", {}).items():
        fh = entry.get("fh_data") or {}
        ratios = entry.get("ratios") or {}
        for field, ratio_key in [
            ("encode_ns", "encode_speed_ratio_fh_over_eidata"),
            ("decode_ns", "decode_speed_ratio_fh_over_eidata"),
        ]:
            value = fh.get(field)
            if isinstance(value, (int, float)) and value > 0:
                out[f"binary.{corpus}.{field}"] = (float(value), ratios.get(ratio_key))
    for section, fields in [
        ("access", None),
        ("construction", None),
    ]:
        for metric, entry in data.get(section, {}).items():
            if not isinstance(entry, dict):
                continue
            ratio = entry.get("speed_ratio_fh_over_eidata")
            for field, value in entry.items():
                if not isinstance(value, (int, float)) or value <= 0:
                    continue
                if not field.endswith("_ns") or "eidata" in field:
                    continue
                # Skip the paired eidata timing field; keep fh-side timings.
                paired = None
                if section == "access":
                    paired = ratio
                elif metric == "docmut_small5" and field == "construct_ns":
                    paired = entry.get("construct_speed_ratio_fh_over_eidata")
                elif metric == "docmut_small5" and field == "construct_freeze_ns":
                    paired = entry.get("freeze_speed_ratio_fh_over_eidata")
                elif metric == "docmut_eidata7_shape":
                    paired = entry.get("speed_ratio_fh_over_eidata")
                elif metric == "docbuilder_small5" and field == "new_fh_ns":
                    paired = entry.get("new_speed_ratio_fh_over_eidata")
                elif metric == "docbuilder_small5" and field == "reuse_fh_ns":
                    paired = entry.get("reuse_speed_ratio_fh_over_eidata")
                elif metric == "docbuilder_eidata7_shape":
                    paired = entry.get("new_speed_ratio_fh_over_eidata")
                out[f"{section}.{metric}.{field}"] = (float(value), paired)
    return out


def compare_eidata(current: dict, baseline: dict, failures: list[str]) -> None:
    cur = collect_latencies(current)
    base = collect_latencies(baseline)
    warnings = []
    for path, (base_ns, base_ratio) in sorted(base.items()):
        if path not in cur:
            continue
        cur_ns, cur_ratio = cur[path]
        abs_change = cur_ns / base_ns
        paired_change = None
        if (
            isinstance(base_ratio, (int, float))
            and base_ratio > 0
            and isinstance(cur_ratio, (int, float))
            and cur_ratio > 0
        ):
            paired_change = cur_ratio / base_ratio
        degraded_abs = abs_change > 1.0 + TOLERANCE
        degraded_paired = paired_change is not None and paired_change > 1.0 + TOLERANCE
        if degraded_abs and degraded_paired:
            failures.append(
                f"{path} regressed: fh {base_ns:.1f}->{cur_ns:.1f} ns "
                f"(x{abs_change:.3f}), paired ratio x{paired_change:.3f}"
            )
        elif degraded_abs or (degraded_paired and abs_change > 1.0):
            warnings.append(
                f"{path}: fh x{abs_change:.3f}, paired ratio "
                f"{'x%.3f' % paired_change if paired_change is not None else 'n/a'}"
            )
    if warnings:
        print("WARNINGS (within noise/no dual confirmation):")
        for w in warnings:
            print("  " + w)


def report_allocations(current: dict, baseline: dict) -> None:
    print("Decode allocations (baseline -> current, bytes):")
    for corpus, entry in sorted(current.get("binary_corpora", {}).items()):
        fh = entry.get("fh_data") or {}
        if "decode_allocs" not in fh:
            continue
        old = (baseline.get("binary_corpora", {}).get(corpus) or {}).get("fh_data") or {}
        old_a = old.get("decode_allocs")
        old_b = old.get("decode_alloc_bytes")
        print(
            f"  {corpus:18s} {old_a}/{old_b} -> "
            f"{fh.get('decode_allocs')}/{fh.get('decode_alloc_bytes')}"
        )


def main() -> int:
    skip_eidata = "--skip-eidata" in sys.argv[1:]
    if not LATEST.exists():
        print(f"ERROR: missing {LATEST}; run `cargo bench` first.")
        return 1
    latest = load(LATEST)
    failures: list[str] = []
    check_pass_flags(latest, failures)
    if skip_eidata:
        print("SKIP EiData comparison: --skip-eidata requested.")
    elif not EIDATA_CURRENT.exists() or not EIDATA_BASELINE.exists():
        print(
            "SKIP EiData comparison: missing "
            f"{EIDATA_CURRENT if not EIDATA_CURRENT.exists() else EIDATA_BASELINE}; "
            "run bench/eidata_compare locally (requires external EiData checkout)."
        )
    else:
        current = load(EIDATA_CURRENT)
        baseline = load(EIDATA_BASELINE)
        compare_eidata(current, baseline, failures)
        report_allocations(current, baseline)
    if failures:
        print("REGRESSION CHECK FAILED:")
        for f in failures:
            print("  - " + f)
        return 1
    print("Regression check passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
