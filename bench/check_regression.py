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
4. Format adapter benchmark artifacts (bench/results/formats_latest.json) are
   checked against bench/results/formats_baseline.json: fixed-corpus checksums
   must match, parse/generate throughput must not regress beyond 30%, and
   allocation counts must stay within baseline + 2.
5. Tracing overhead artifact (bench/results/tracing_overhead.json): no-subscriber
   hot-path overhead must be <= 1% for every metric and allocation counts/bytes
   must not exceed the pre-tracing baseline revision.
6. Refactor benchmark artifact (bench/results/refactor_latest.json): SourceMap
   completeness/bounded memory/overhead, zero-allocation streaming traversal and
   streaming canonical hashing, deterministic diff/patch roundtrip, and throughput
   against bench/results/refactor_baseline.json (max 35% regression).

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
FORMATS_CURRENT = ROOT / "bench/results/formats_latest.json"
FORMATS_BASELINE = ROOT / "bench/results/formats_baseline.json"
TRACING_OVERHEAD = ROOT / "bench/results/tracing_overhead.json"
REFACTOR_CURRENT = ROOT / "bench/results/refactor_latest.json"
REFACTOR_BASELINE = ROOT / "bench/results/refactor_baseline.json"
REFACTOR_MIN_THROUGHPUT_FRACTION = 0.65
REFACTOR_MAX_SOURCE_OVERHEAD_RATIO = 6.0
REFACTOR_MAX_MAP_MEMORY_BYTES_PER_NODE = 64
REFACTOR_MAX_MAP_MEMORY_SOURCE_MULTIPLE = 4.0
TOLERANCE = 0.08
FORMAT_MIN_THROUGHPUT_FRACTION = 0.70
FORMAT_ALLOC_SLACK = 2
FORMAT_REQUIRED_CORPORA = ["small_doc", "config", "array_dense", "object_dense", "string_dense"]
FORMAT_REQUIRED_FORMATS = ["json", "toml", "msgpack"]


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



def check_formats(current: dict, baseline: dict, failures: list[str]) -> None:
    cur_formats = current.get("formats", {})
    base_formats = baseline.get("formats", {})
    for fmt in FORMAT_REQUIRED_FORMATS:
        cur_sec = cur_formats.get(fmt)
        base_sec = base_formats.get(fmt)
        if not isinstance(cur_sec, dict):
            failures.append(f"format gate: missing format section {fmt!r} in formats_latest.json")
            continue
        if not isinstance(base_sec, dict):
            failures.append(f"format gate: missing format section {fmt!r} in formats_baseline.json")
            continue
        for corpus in FORMAT_REQUIRED_CORPORA:
            if corpus not in cur_sec:
                failures.append(f"format gate: missing {fmt}/{corpus} in formats_latest.json")
                continue
            if corpus not in base_sec:
                failures.append(f"format gate: missing {fmt}/{corpus} in formats_baseline.json")
                continue
            c = cur_sec[corpus]
            b = base_sec[corpus]
            if c.get("input_bytes") != b.get("input_bytes") or c.get("input_fnv1a64") != b.get("input_fnv1a64"):
                failures.append(
                    f"format gate: fixed corpus drift for {fmt}/{corpus}: "
                    f"{b.get('input_bytes')}B/{b.get('input_fnv1a64')} -> "
                    f"{c.get('input_bytes')}B/{c.get('input_fnv1a64')}"
                )
            for phase in ("parse", "generate"):
                cp = c.get(phase, {})
                bp = b.get(phase, {})
                ct = cp.get("throughput_gb_s")
                bt = bp.get("throughput_gb_s")
                if isinstance(ct, (int, float)) and isinstance(bt, (int, float)) and bt > 0:
                    if ct < bt * FORMAT_MIN_THROUGHPUT_FRACTION:
                        failures.append(
                            f"format gate: {fmt}/{corpus}/{phase} throughput regressed "
                            f"{bt:.3f} -> {ct:.3f} GB/s "
                            f"(limit {bt * FORMAT_MIN_THROUGHPUT_FRACTION:.3f})"
                        )
                ca = cp.get("allocations")
                ba = bp.get("allocations")
                if isinstance(ca, (int, float)) and isinstance(ba, (int, float)):
                    if ca > ba + FORMAT_ALLOC_SLACK:
                        failures.append(
                            f"format gate: {fmt}/{corpus}/{phase} allocations regressed "
                            f"{ba} -> {ca} (slack {FORMAT_ALLOC_SLACK})"
                        )


def print_format_summary(current: dict, baseline: dict) -> None:
    print("Format benchmark summary (baseline -> current throughput GB/s):")
    for fmt in FORMAT_REQUIRED_FORMATS:
        cs = current.get("formats", {}).get(fmt, {})
        bs = baseline.get("formats", {}).get(fmt, {})
        for corpus in FORMAT_REQUIRED_CORPORA:
            c = cs.get(corpus, {})
            b = bs.get(corpus, {})
            try:
                print(
                    f"  {fmt:7s} {corpus:12s} parse {b['parse']['throughput_gb_s']:.3f} -> "
                    f"{c['parse']['throughput_gb_s']:.3f}, generate "
                    f"{b['generate']['throughput_gb_s']:.3f} -> "
                    f"{c['generate']['throughput_gb_s']:.3f}"
                )
            except (KeyError, TypeError):
                pass


def check_refactor(current: dict, baseline: dict, failures: list[str]) -> None:
    if current.get("pass") is not True:
        failures.append("refactor gate: report pass=false")
    sm = current.get("source_map", {})
    if sm.get("complete") is not True:
        failures.append("refactor gate: SourceMap coverage incomplete")
    for fmt in ("json", "toml"):
        entry = sm.get(fmt, {})
        nodes = entry.get("node_count", 0)
        spans = entry.get("spans", 0)
        src_bytes = entry.get("source_bytes", 0)
        map_bytes = entry.get("map_memory_bytes", 0)
        ratio = entry.get("overhead_ratio", 0)
        if nodes <= 0 or spans != nodes:
            failures.append(
                f"refactor gate: SourceMap {fmt} spans {spans} != nodes {nodes}"
            )
        if not isinstance(ratio, (int, float)) or ratio > REFACTOR_MAX_SOURCE_OVERHEAD_RATIO:
            failures.append(
                f"refactor gate: SourceMap {fmt} parse overhead ratio {ratio} "
                f"> {REFACTOR_MAX_SOURCE_OVERHEAD_RATIO}"
            )
        if nodes > 0 and (
            not isinstance(map_bytes, (int, float))
            or map_bytes > nodes * REFACTOR_MAX_MAP_MEMORY_BYTES_PER_NODE
        ):
            failures.append(
                f"refactor gate: SourceMap {fmt} memory {map_bytes}B exceeds "
                f"{REFACTOR_MAX_MAP_MEMORY_BYTES_PER_NODE}B/node"
            )
        if src_bytes > 0 and (
            not isinstance(map_bytes, (int, float))
            or map_bytes > src_bytes * REFACTOR_MAX_MAP_MEMORY_SOURCE_MULTIPLE
        ):
            failures.append(
                f"refactor gate: SourceMap {fmt} memory {map_bytes}B exceeds "
                f"{REFACTOR_MAX_MAP_MEMORY_SOURCE_MULTIPLE}x source bytes"
            )

    dp = current.get("diff_patch", {})
    if dp.get("roundtrip_equal") is not True:
        failures.append("refactor gate: diff/patch roundtrip mismatch")
    hs = current.get("stable_hash_streaming", {})
    if (
        hs.get("digest_matches_one_shot") is not True
        or hs.get("stream_allocations") != 0
        or hs.get("stream_allocated_bytes") != 0
        or hs.get("one_shot_allocations", 0) < 1
    ):
        failures.append(
            "refactor gate: streaming hash must allocate 0 bytes and match one-shot"
        )
    wo = current.get("wide_objects", {})
    if wo.get("pass") is not True or wo.get("diff_entries") != 2:
        failures.append("refactor gate: wide object diff/merge check failed")
    if wo.get("merge_conflicts", 0) < 2000:
        failures.append("refactor gate: wide object merge conflicts incomplete")
    sa = current.get("streaming_access", {})
    if (
        sa.get("walk_allocations") != 0
        or sa.get("walk_allocated_bytes") != 0
        or sa.get("cursor_allocations") != 0
        or sa.get("memory_usage_allocations") != 0
    ):
        failures.append("refactor gate: streaming traversal/memory accounting allocated")
    if sa.get("node_count", 0) < 100_000 or sa.get("cursor_enters") != sa.get("node_count"):
        failures.append("refactor gate: 100k-node traversal incomplete")
    mem = sa.get("memory_usage", {})
    limits = sa.get("decode_limits", {})
    if (
        mem.get("node_storage_bytes") != mem.get("node_count", 0) * 16
        or mem.get("total_bytes")
        != mem.get("node_storage_bytes", 0)
        + mem.get("key_table_bytes", 0)
        + mem.get("primary_bytes", 0)
        + mem.get("aux_bytes", 0)
        or limits.get("max_nodes") != mem.get("node_count")
    ):
        failures.append("refactor gate: memory accounting/DecodeLimits mapping inconsistent")

    for path, current_field in [
        ("diff_patch", "diff_entries_per_sec"),
        ("diff_patch", "patch_docs_per_sec"),
        ("stable_hash_streaming", "throughput_gb_s"),
        ("streaming_access", "walk_nodes_per_sec"),
        ("wide_objects", "diff_entries_per_sec"),
        ("wide_objects", "merge_objects_per_sec"),
    ]:
        cur_v = current.get(path, {}).get(current_field)
        base_v = baseline.get(path, {}).get(current_field)
        if isinstance(cur_v, (int, float)) and isinstance(base_v, (int, float)) and base_v > 0:
            if cur_v < base_v * REFACTOR_MIN_THROUGHPUT_FRACTION:
                failures.append(
                    f"refactor gate: {path}.{current_field} regressed "
                    f"{base_v:.3f} -> {cur_v:.3f} (limit "
                    f"{base_v * REFACTOR_MIN_THROUGHPUT_FRACTION:.3f})"
                )


def print_refactor_summary(data: dict) -> None:
    sm = data.get("source_map", {})
    dp = data.get("diff_patch", {})
    hs = data.get("stable_hash_streaming", {})
    sa = data.get("streaming_access", {})
    print("Refactor benchmark summary:")
    for fmt in ("json", "toml"):
        e = sm.get(fmt, {})
        print(
            f"  source_map/{fmt}: nodes={e.get('node_count')} "
            f"overhead=x{e.get('overhead_ratio')} "
            f"map_bytes={e.get('map_memory_bytes')} "
            f"({e.get('map_memory_bytes', 0) / max(e.get('source_bytes', 1), 1):.2f}x source)"
        )
    print(
        f"  diff/patch: entries={dp.get('diff_entries')} "
        f"diff={dp.get('diff_entries_per_sec')}/s patch={dp.get('patch_docs_per_sec')} docs/s "
        f"roundtrip={dp.get('roundtrip_equal')}"
    )
    print(
        f"  stable_hash: {hs.get('throughput_gb_s')} GB/s "
        f"stream_alloc={hs.get('stream_allocations')} "
        f"one_shot_alloc={hs.get('one_shot_allocations')} "
        f"match={hs.get('digest_matches_one_shot')}"
    )
    wo = data.get("wide_objects", {})
    print(
        f"  wide_objects: members={wo.get('members')} entries={wo.get('diff_entries')} "
        f"diff={wo.get('diff_entries_per_sec')}/s merge={wo.get('merge_objects_per_sec')} objs/s "
        f"conflicts={wo.get('merge_conflicts')} pass={wo.get('pass')}"
    )
    print(
        f"  streaming: {sa.get('node_count')} nodes "
        f"walk={sa.get('walk_nodes_per_sec')} nodes/s "
        f"walk_alloc={sa.get('walk_allocations')} "
        f"cursor_alloc={sa.get('cursor_allocations')} "
        f"memory_alloc={sa.get('memory_usage_allocations')}"
    )


def check_tracing_overhead(data: dict, failures: list[str]) -> None:
    required = [
        "decode_typical",
        "encode_typical",
        "decode_ints_100k",
        "encode_ints_100k",
        "from_json_config",
        "to_json_config",
        "from_toml_config",
        "to_toml_config",
        "from_msgpack_config",
        "to_msgpack_config",
    ]
    metrics = data.get("metrics", {})
    for name in required:
        m = metrics.get(name)
        if not isinstance(m, dict):
            failures.append(f"tracing overhead gate: missing metric {name!r}")
            continue
        pct = m.get("overhead_pct")
        if not isinstance(pct, (int, float)) or pct > 1.0:
            failures.append(
                f"tracing overhead gate: {name} overhead {pct}% > 1%"
            )
        b_alloc = m.get("baseline_allocations")
        i_alloc = m.get("instrumented_allocations")
        b_bytes = m.get("baseline_allocated_bytes")
        i_bytes = m.get("instrumented_allocated_bytes")
        if (
            not isinstance(b_alloc, (int, float))
            or not isinstance(i_alloc, (int, float))
            or i_alloc > b_alloc
        ):
            failures.append(
                f"tracing overhead gate: {name} allocations {b_alloc} -> {i_alloc}"
            )
        if (
            not isinstance(b_bytes, (int, float))
            or not isinstance(i_bytes, (int, float))
            or i_bytes > b_bytes
        ):
            failures.append(
                f"tracing overhead gate: {name} allocated bytes {b_bytes} -> {i_bytes}"
            )
    if data.get("pass") is False:
        failures.append("tracing overhead gate: report pass=false")


def print_tracing_summary(data: dict) -> None:
    print("Tracing no-subscriber overhead gate:")
    for name, m in data.get("metrics", {}).items():
        print(
            f"  {name:24s} op={m.get('op_ns', 0):.1f} ns "
            f"wrapper={m.get('wrapper_ns', 0):.3f} ns "
            f"overhead={m.get('overhead_pct', 0):.4f}% "
            f"alloc {m.get('baseline_allocations')}->{m.get('instrumented_allocations')}"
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
    if "--skip-formats" in sys.argv[1:]:
        print("SKIP format benchmark gate: --skip-formats requested.")
    elif not FORMATS_BASELINE.exists():
        print(f"SKIP format benchmark gate: missing {FORMATS_BASELINE}.")
    elif not FORMATS_CURRENT.exists():
        failures.append(
            f"format gate: missing {FORMATS_CURRENT}; run `cargo bench --bench formats_bench` first."
        )
    else:
        fcur = load(FORMATS_CURRENT)
        fbase = load(FORMATS_BASELINE)
        check_formats(fcur, fbase, failures)
        print_format_summary(fcur, fbase)
    if not TRACING_OVERHEAD.exists():
        failures.append(
            f"tracing overhead gate: missing {TRACING_OVERHEAD}; run `python3 bench/tracing_overhead.py` first."
        )
    else:
        tov = load(TRACING_OVERHEAD)
        check_tracing_overhead(tov, failures)
        print_tracing_summary(tov)
    if not REFACTOR_CURRENT.exists():
        failures.append(
            f"refactor gate: missing {REFACTOR_CURRENT}; run `cargo bench --bench refactor_bench` first."
        )
    elif not REFACTOR_BASELINE.exists():
        failures.append(f"refactor gate: missing baseline {REFACTOR_BASELINE}.")
    else:
        rcur = load(REFACTOR_CURRENT)
        rbase = load(REFACTOR_BASELINE)
        check_refactor(rcur, rbase, failures)
        print_refactor_summary(rcur)
    if failures:
        print("REGRESSION CHECK FAILED:")
        for f in failures:
            print("  - " + f)
        return 1
    print("Regression check passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
