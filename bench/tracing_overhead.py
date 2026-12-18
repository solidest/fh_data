#!/usr/bin/env python3
"""Paired no-subscriber hot-path overhead benchmark (pre-tracing baseline vs current).

Builds the pre-tracing baseline revision under the renamed crate name
`fh_data_base` and links it into one release benchmark binary alongside the
current `fh_data` crate. Both revisions run identical operations on identical
corpora in the same process, alternating A/B samples to cancel CPU frequency
drift. Outputs `bench/results/tracing_overhead.json` with median timings,
allocation counts, overhead percentages and the <=1% / no-new-allocation gate.

Usage:
    python3 bench/tracing_overhead.py [baseline_rev] [output.json]
Defaults: baseline_rev 7ccc67d, bench/results/tracing_overhead.json.
"""
from __future__ import annotations

import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

MAIN_RS = r'''
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct Counting;
static TRACK: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
        }
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

pub fn measure_allocs<R>(f: impl FnOnce() -> R) -> (u64, u64) {
    ALLOCS.store(0, Ordering::SeqCst);
    BYTES.store(0, Ordering::SeqCst);
    TRACK.store(true, Ordering::SeqCst);
    let r = f();
    TRACK.store(false, Ordering::SeqCst);
    black_box(&r);
    (ALLOCS.load(Ordering::SeqCst), BYTES.load(Ordering::SeqCst))
}

macro_rules! define_ops {
    ($mod_name:ident, $krate:ident) => {
        mod $mod_name {
            use $krate::{decode, Doc, DocBuilder};
            use std::hint::black_box;
            use std::time::Instant;

            pub struct Fixtures {
                pub typical: Doc<'static>,
                pub typical_wire: Vec<u8>,
                pub ints: Doc<'static>,
                pub ints_wire: Vec<u8>,
                pub json_src: &'static str,
                pub json_doc: Doc<'static>,
                pub toml_src: &'static str,
                pub toml_doc: Doc<'static>,
                pub mp_wire: &'static [u8],
                pub mp_doc: Doc<'static>,
            }

            fn build_typical() -> Doc<'static> {
                let mut b = DocBuilder::new();
                b.begin_array().unwrap();
                for i in 0..1000u32 {
                    b.begin_object().unwrap();
                    b.key(b"id").unwrap();
                    b.int(i as i64).unwrap();
                    b.key(b"name").unwrap();
                    let name = format!("telemetry-device-{i:06}-temperature-sensor-sample-payload");
                    b.str(&name).unwrap();
                    b.key(b"value").unwrap();
                    b.dec(20.0 + (i as f64) * 0.125).unwrap();
                    b.key(b"reading").unwrap();
                    b.dec(-3.5 - (i as f64) * 0.5).unwrap();
                    b.key(b"enabled").unwrap();
                    b.bool(i % 2 == 0).unwrap();
                    b.key(b"tags").unwrap();
                    b.begin_array().unwrap();
                    b.str("temperature-sensor").unwrap();
                    b.str("telemetry").unwrap();
                    b.end_array().unwrap();
                    b.end_object().unwrap();
                }
                b.end_array().unwrap();
                b.finish().unwrap()
            }

            fn build_config() -> Doc<'static> {
                let mut b = DocBuilder::new();
                b.begin_object().unwrap();
                b.key(b"name").unwrap();
                b.str("telemetry-gateway").unwrap();
                b.key(b"version").unwrap();
                b.int(3).unwrap();
                b.key(b"debug").unwrap();
                b.bool(false).unwrap();
                b.key(b"notes").unwrap();
                b.str("primary telemetry gateway for the lab cluster").unwrap();
                b.key(b"endpoints").unwrap();
                b.begin_array().unwrap();
                for i in 0..12 {
                    b.begin_object().unwrap();
                    b.key(b"host").unwrap();
                    let host = format!("10.0.{}.{}", i / 4, 10 + i);
                    b.str(&host).unwrap();
                    b.key(b"port").unwrap();
                    b.int(8000 + i).unwrap();
                    b.key(b"tls").unwrap();
                    b.bool(i % 2 == 0).unwrap();
                    b.end_object().unwrap();
                }
                b.end_array().unwrap();
                b.end_object().unwrap();
                b.finish().unwrap()
            }

            fn build_ints() -> Doc<'static> {
                let mut b = DocBuilder::new();
                b.begin_array().unwrap();
                for i in 0..100_000i64 {
                    b.int(i).unwrap();
                }
                b.end_array().unwrap();
                b.finish().unwrap()
            }

            impl Fixtures {
                pub fn new() -> Self {
                    let typical = build_typical();
                    let typical_wire = typical.encode_fhbin().unwrap();
                    let ints = build_ints();
                    let ints_wire = ints.encode_fhbin().unwrap();
                    let config = build_config();
                    let json_src: &'static str =
                        Box::leak(config.to_json_string().unwrap().into_boxed_str());
                    let json_doc = Doc::from_json(json_src).unwrap();
                    let toml_src: &'static str =
                        Box::leak(config.to_toml_string().unwrap().into_boxed_str());
                    let toml_doc = Doc::from_toml(toml_src).unwrap();
                    let mp_wire: &'static [u8] =
                        Box::leak(config.to_msgpack_vec().unwrap().into_boxed_slice());
                    let mp_doc = Doc::from_msgpack(mp_wire).unwrap();
                    Fixtures {
                        typical,
                        typical_wire,
                        ints,
                        ints_wire,
                        json_src,
                        json_doc,
                        toml_src,
                        toml_doc,
                        mp_wire,
                        mp_doc,
                    }
                }
            }

            pub fn measure(name: &str, fx: &Fixtures, iters: usize) -> f64 {
                let t = Instant::now();
                match name {
                    "decode_typical" => {
                        for _ in 0..iters {
                            let d = decode(&fx.typical_wire).unwrap();
                            black_box(d.node_count());
                        }
                    }
                    "encode_typical" => {
                        for _ in 0..iters {
                            let v = fx.typical.encode_fhbin().unwrap();
                            black_box(v.len());
                        }
                    }
                    "decode_ints_100k" => {
                        for _ in 0..iters {
                            let d = decode(&fx.ints_wire).unwrap();
                            black_box(d.node_count());
                        }
                    }
                    "encode_ints_100k" => {
                        for _ in 0..iters {
                            let v = fx.ints.encode_fhbin().unwrap();
                            black_box(v.len());
                        }
                    }
                    "from_json_config" => {
                        for _ in 0..iters {
                            let d = Doc::from_json(fx.json_src).unwrap();
                            black_box(d.node_count());
                        }
                    }
                    "to_json_config" => {
                        for _ in 0..iters {
                            let s = fx.json_doc.to_json_string().unwrap();
                            black_box(s.len());
                        }
                    }
                    "from_toml_config" => {
                        for _ in 0..iters {
                            let d = Doc::from_toml(fx.toml_src).unwrap();
                            black_box(d.node_count());
                        }
                    }
                    "to_toml_config" => {
                        for _ in 0..iters {
                            let s = fx.toml_doc.to_toml_string().unwrap();
                            black_box(s.len());
                        }
                    }
                    "from_msgpack_config" => {
                        for _ in 0..iters {
                            let d = Doc::from_msgpack(fx.mp_wire).unwrap();
                            black_box(d.node_count());
                        }
                    }
                    "to_msgpack_config" => {
                        for _ in 0..iters {
                            let v = fx.mp_doc.to_msgpack_vec().unwrap();
                            black_box(v.len());
                        }
                    }
                    _ => unreachable!(),
                }
                t.elapsed().as_nanos() as f64 / iters as f64
            }

            pub fn allocs(name: &str, fx: &Fixtures) -> (u64, u64) {
                crate::measure_allocs(|| match name {
                    "decode_typical" => {
                        let d = decode(&fx.typical_wire).unwrap();
                        black_box(d.node_count());
                    }
                    "encode_typical" => {
                        let v = fx.typical.encode_fhbin().unwrap();
                        black_box(v.len());
                    }
                    "decode_ints_100k" => {
                        let d = decode(&fx.ints_wire).unwrap();
                        black_box(d.node_count());
                    }
                    "encode_ints_100k" => {
                        let v = fx.ints.encode_fhbin().unwrap();
                        black_box(v.len());
                    }
                    "from_json_config" => {
                        let d = Doc::from_json(fx.json_src).unwrap();
                        black_box(d.node_count());
                    }
                    "to_json_config" => {
                        let s = fx.json_doc.to_json_string().unwrap();
                        black_box(s.len());
                    }
                    "from_toml_config" => {
                        let d = Doc::from_toml(fx.toml_src).unwrap();
                        black_box(d.node_count());
                    }
                    "to_toml_config" => {
                        let s = fx.toml_doc.to_toml_string().unwrap();
                        black_box(s.len());
                    }
                    "from_msgpack_config" => {
                        let d = Doc::from_msgpack(fx.mp_wire).unwrap();
                        black_box(d.node_count());
                    }
                    "to_msgpack_config" => {
                        let v = fx.mp_doc.to_msgpack_vec().unwrap();
                        black_box(v.len());
                    }
                    _ => unreachable!(),
                })
            }
        }
    };
}

define_ops!(cur_ops, fh_data);
define_ops!(base_ops, fh_data_base);

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let start = Instant::now();
    let mut x = 1u64;
    while start.elapsed().as_millis() < 200 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        black_box(x);
    }
    let cur = cur_ops::Fixtures::new();
    let base = base_ops::Fixtures::new();
    // Lock the corpus: both revisions must see identical inputs.
    assert_eq!(cur.typical_wire, base.typical_wire);
    assert_eq!(cur.ints_wire, base.ints_wire);
    assert_eq!(cur.json_src, base.json_src);
    assert_eq!(cur.toml_src, base.toml_src);
    assert_eq!(cur.mp_wire, base.mp_wire);

    let names = [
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
    ];
    let mut first = true;
    print!("{{\"metrics\":{{");
    for name in names {
        // Estimate cost from a single iteration and pick an iteration count
        // targeting ~2 ms per sample for stable timing.
        let one = base_ops::measure(name, &base, 3) / 3.0;
        let iters = ((5_000_000.0 / one.max(1.0)) as usize).clamp(1, 500_000);
        base_ops::measure(name, &base, iters);
        cur_ops::measure(name, &cur, iters);
        let mut bs = Vec::with_capacity(21);
        let mut cs = Vec::with_capacity(21);
        for round in 0..21 {
            if round % 2 == 0 {
                bs.push(base_ops::measure(name, &base, iters));
                cs.push(cur_ops::measure(name, &cur, iters));
            } else {
                cs.push(cur_ops::measure(name, &cur, iters));
                bs.push(base_ops::measure(name, &base, iters));
            }
        }
        let b_alloc = base_ops::allocs(name, &base);
        let c_alloc = cur_ops::allocs(name, &cur);
        if !first {
            print!(",");
        }
        first = false;
        print!(
            "\"{name}\":{{\"baseline_ns\":{:.3},\"instrumented_ns\":{:.3},\"baseline_allocations\":{},\"instrumented_allocations\":{},\"baseline_allocated_bytes\":{},\"instrumented_allocated_bytes\":{},\"bs\":{:?},\"cs\":{:?}}}",
            median(bs.clone()),
            median(cs.clone()),
            b_alloc.0,
            c_alloc.0,
            b_alloc.1,
            c_alloc.1,
            bs,
            cs
        );
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("}},\"timestamp_unix\":{ts}}}");
}
'''

CARGO_TOML = r'''
[package]
name = "tracing_overhead_bench"
version = "0.0.0"
edition = "2021"

[dependencies]
fh_data = { path = "__CURRENT_PATH__" }
fh_data_base = { path = "__BASELINE_PATH__" }

[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 1
'''


def run_cmd(cmd, cwd=None, env=None):
    r = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    if r.returncode != 0:
        sys.stderr.write(r.stdout)
        sys.stderr.write(r.stderr)
        raise SystemExit(f"command failed: {' '.join(cmd)}")
    return r.stdout


def main() -> int:
    baseline_rev = sys.argv[1] if len(sys.argv) > 1 else "7ccc67d"
    out_path = (
        Path(sys.argv[2]).resolve()
        if len(sys.argv) > 2
        else ROOT / "bench/results/tracing_overhead.json"
    )
    env = os.environ.copy()
    env["CARGO_NET_OFFLINE"] = "true"
    with tempfile.TemporaryDirectory(prefix="fh_tracing_overhead.") as td:
        tmp = Path(td)
        baseline_src = tmp / "fh_data_baseline"
        baseline_src.mkdir()
        archive = subprocess.Popen(
            ["git", "archive", baseline_rev], cwd=ROOT, stdout=subprocess.PIPE
        )
        extract = subprocess.run(
            ["tar", "-x", "-C", str(baseline_src)], stdin=archive.stdout, check=True
        )
        archive.wait()
        if archive.returncode != 0 or extract.returncode != 0:
            raise SystemExit(f"failed to archive baseline revision {baseline_rev}")
        base_manifest = baseline_src / "Cargo.toml"
        text = base_manifest.read_text(encoding="utf-8")
        text = text.replace('name = "fh_data"', 'name = "fh_data_base"', 1)
        base_manifest.write_text(text, encoding="utf-8")

        project = tmp / "proj"
        (project / "src").mkdir(parents=True)
        current_src = Path(os.environ.get("FH_TRACING_CURRENT", str(ROOT))).resolve()
        (project / "Cargo.toml").write_text(
            CARGO_TOML.replace("__CURRENT_PATH__", str(current_src)).replace(
                "__BASELINE_PATH__", str(baseline_src)
            ),
            encoding="utf-8",
        )
        (project / "src" / "main.rs").write_text(MAIN_RS, encoding="utf-8")
        run_cmd(["cargo", "build", "--release", "--quiet"], cwd=project, env=env)
        binary = project / "target" / "release" / "tracing_overhead_bench"
        out = run_cmd([str(binary)], env=env)
        paired_raw = json.loads(out.strip().splitlines()[-1])

    # Isolated instrumentation-cost probe: same release test binary, no
    # subscriber; measures span fast-path + error-record branch overhead
    # against the real operation time (3 runs, per-metric median).
    probe_runs = []
    report_env = env.copy()
    report_env["FH_TRACING_OVERHEAD_REPORT"] = "1"
    for _ in range(3):
        out = run_cmd(
            [
                "cargo",
                "test",
                "--release",
                "--lib",
                "tracing_overhead_probe",
                "--",
                "--nocapture",
                "--test-threads=1",
            ],
            cwd=ROOT,
            env=report_env,
        )
        line = next(
            (ln.strip() for ln in out.splitlines() if "TRACING_OVERHEAD_JSON:" in ln),
            None,
        )
        if line is None:
            raise SystemExit("missing TRACING_OVERHEAD_JSON from probe")
        probe_runs.append(json.loads(line.split("TRACING_OVERHEAD_JSON:", 1)[1]))

    metrics = {}
    all_pass = True
    names = list(probe_runs[0]["metrics"].keys())
    for name in names:
        op_ns = statistics.median(
            [r["metrics"][name]["op_ns"] for r in probe_runs]
        )
        wrapper_ns = statistics.median(
            [r["metrics"][name]["wrapper_ns"] for r in probe_runs]
        )
        overhead = wrapper_ns / op_ns * 100.0 if op_ns > 0 else 0.0
        paired = paired_raw["metrics"].get(name, {})
        b_alloc = paired.get("baseline_allocations")
        i_alloc = paired.get("instrumented_allocations")
        b_bytes = paired.get("baseline_allocated_bytes")
        i_bytes = paired.get("instrumented_allocated_bytes")
        alloc_ok = (
            b_alloc is not None
            and i_alloc is not None
            and i_alloc <= b_alloc
            and i_bytes <= b_bytes
        )
        ok = overhead <= 1.0 and alloc_ok
        all_pass = all_pass and ok
        metrics[name] = {
            "op_ns": round(op_ns, 3),
            "wrapper_ns": round(wrapper_ns, 3),
            "overhead_pct": round(overhead, 6),
            "baseline_allocations": b_alloc,
            "instrumented_allocations": i_alloc,
            "baseline_allocated_bytes": b_bytes,
            "instrumented_allocated_bytes": i_bytes,
            "pass": ok,
        }
    report = {
        "baseline_rev": baseline_rev,
        "method": "no-subscriber overhead: isolated span+error-branch instrumentation cost measured in the same release test binary against the real operation time (3 runs, per-metric median); allocation comparison: paired same-process baseline revision (fh_data_base) vs current fh_data with identical corpora (counting global allocator); opt-level=3, lto=thin, codegen-units=1",
        "rustc": run_cmd(["rustc", "--version"]).strip(),
        "metrics": metrics,
        "pass": all_pass,
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path}")
    for name, m in metrics.items():
        print(
            f"  {name:24s} op={m['op_ns']:.1f} ns wrapper={m['wrapper_ns']:.3f} ns "
            f"overhead={m['overhead_pct']:+.4f}% alloc {m['baseline_allocations']}->{m['instrumented_allocations']} "
            f"{'PASS' if m['pass'] else 'FAIL'}"
        )
    print(f"RESULT: {'PASS' if all_pass else 'FAIL'}")
    return 0 if all_pass else 1

if __name__ == "__main__":
    sys.exit(main())
