//! Benchmarks for the 0.4.0 refactor surfaces: SourceMap extraction,
//! deterministic diff/patch, canonical streaming hash, and 100k-node
//! allocation-free traversal / memory accounting.

use fh_data::*;
use serde_json::{json, Value as JsonValue};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

struct CountingAlloc;
thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

fn count_alloc(size: usize) {
    let _ = TRACK.try_with(|t| {
        if t.get() {
            let _ = ALLOCS.try_with(|a| a.set(a.get() + 1));
            let _ = BYTES.try_with(|b| b.set(b.get() + size));
        }
    });
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_alloc(layout.size());
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count_alloc(new_size);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measured<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    ALLOCS.with(|a| a.set(0));
    BYTES.with(|b| b.set(0));
    TRACK.with(|t| t.set(true));
    let r = f();
    TRACK.with(|t| t.set(false));
    (r, ALLOCS.with(|a| a.get()), BYTES.with(|b| b.get()))
}

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    xs[xs.len() / 2]
}

fn bench_ns_per_op<F: FnMut()>(mut f: F, inner: usize, samples: usize) -> f64 {
    for _ in 0..2 {
        f();
    }
    let mut results = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t = Instant::now();
        for _ in 0..inner {
            f();
        }
        results.push(t.elapsed().as_nanos() as f64 / inner as f64);
    }
    median(results)
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn env_info() -> JsonValue {
    let cmd = |program: &str, args: &[&str]| -> Option<String> {
        std::process::Command::new(program)
            .args(args)
            .output()
            .ok()
            .and_then(|o| {
                if o.status.success() {
                    String::from_utf8(o.stdout)
                        .ok()
                        .map(|s| s.trim().to_string())
                } else {
                    None
                }
            })
    };
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpu": cmd("sysctl", &["-n", "machdep.cpu.brand_string"]),
        "rustc": cmd("rustc", &["--version"]),
        "profile": "bench/release: lto=thin, codegen-units=1, single-threaded",
        "fh_data_version": env!("CARGO_PKG_VERSION"),
    })
}

fn json_corpus() -> String {
    let mut s = String::from("{\n");
    s.push_str("  \"service\": \"telemetry-gateway\",\n");
    s.push_str("  \"sections\": [\n");
    for i in 0..1500 {
        if i > 0 {
            s.push_str(",\n");
        }
        let _ = write!(
            s,
            "    {{\"id\": {i}, \"name\": \"sensor-{i:04}-温度\", \"enabled\": {}, \"gain\": {}.25, \"tags\": [\"a\", \"b\", \"c\"]}}",
            i % 2 == 0,
            i % 50
        );
    }
    s.push_str("\n  ]\n}\n");
    s
}

fn toml_corpus() -> String {
    let mut s = String::from("title = \"配置\"\n");
    for i in 0..1200 {
        let _ = write!(
            s,
            "\n[section_{i}]\nname = \"sensor-{i:04}-温度\"\nenabled = {}\ngain = {}.25\ntags = [\"a\", \"b\"]\n",
            i % 2 == 0,
            i % 50
        );
    }
    s
}

fn array_doc(n: usize, stride_change: usize) -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..n {
        b.begin_object().unwrap();
        b.key(b"id").unwrap();
        b.int(i as i64).unwrap();
        b.key(b"value").unwrap();
        if stride_change > 0 && i % stride_change == 0 {
            b.str("changed").unwrap();
        } else {
            b.int(i as i64 * 3).unwrap();
        }
        b.key(b"tags").unwrap();
        b.begin_array().unwrap();
        b.str("a").unwrap();
        b.str("b").unwrap();
        b.end_array().unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn ints_doc(n: usize) -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..n {
        b.int(i as i64).unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

struct WalkCount {
    entered: usize,
    checksum: u64,
}
impl<'d> DocVisitor<'d> for WalkCount {
    fn enter(&mut self, node: NodeView<'d>, _depth: usize, path: &PathStack<'d>) -> VisitControl {
        self.entered += 1;
        let mut buf = [0u8; 32];
        let n = path.write_pointer(&mut buf).unwrap_or(0);
        self.checksum = self.checksum.wrapping_add(n as u64);
        if let Some(v) = node.as_i64() {
            self.checksum = self.checksum.wrapping_add(v as u64);
        }
        VisitControl::Continue
    }
}

fn main() {
    // Warm up CPU frequency scaling.
    {
        let start = Instant::now();
        let mut x = 1u64;
        while start.elapsed().as_millis() < 250 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            black_box(x);
        }
    }

    let json_src = json_corpus();
    let toml_src = toml_corpus();
    let (json_doc, json_spans, json_map_mem) = {
        let (doc, map) = Doc::from_json_with_source(&json_src).unwrap();
        (doc.node_count(), map.len(), map.memory_bytes())
    };
    let (toml_doc, toml_spans, toml_map_mem) = {
        let (doc, map) = Doc::from_toml_with_source(&toml_src).unwrap();
        (doc.node_count(), map.len(), map.memory_bytes())
    };

    let json_plain_ns = bench_ns_per_op(
        || {
            let d = Doc::from_json(&json_src).unwrap();
            black_box(d.node_count());
        },
        3,
        7,
    );
    let json_source_ns = bench_ns_per_op(
        || {
            let (d, m) = Doc::from_json_with_source(&json_src).unwrap();
            black_box((d.node_count(), m.len()));
        },
        3,
        7,
    );
    let toml_plain_ns = bench_ns_per_op(
        || {
            let d = Doc::from_toml(&toml_src).unwrap();
            black_box(d.node_count());
        },
        2,
        7,
    );
    let toml_source_ns = bench_ns_per_op(
        || {
            let (d, m) = Doc::from_toml_with_source(&toml_src).unwrap();
            black_box((d.node_count(), m.len()));
        },
        2,
        7,
    );

    // Diff / patch throughput on a 1500-element array of objects.
    let old = array_doc(1500, 0);
    let new = array_doc(1500, 7);
    let old_nodes = old.node_count();
    let (diff_result, diff_allocs, _) = measured(|| diff(&old, &new));
    let entries = diff_result.len();
    let diff_ns = bench_ns_per_op(
        || {
            let d = diff(&old, &new);
            black_box(d.len());
        },
        5,
        7,
    );
    let patch = diff_result.to_patch();
    let patch_ns = bench_ns_per_op(
        || {
            let doc = patch.apply(&old).unwrap();
            black_box(doc.node_count());
        },
        5,
        7,
    );
    let applied = patch.apply(&old).unwrap();
    let patch_roundtrip = applied == new;

    // Streaming canonical hash on a 100k-node int array.
    let big = ints_doc(100_000);
    let canonical_len = big.canonical_bytes().unwrap().len() as u64;
    let (digest, hash_allocs, hash_bytes) = measured(|| {
        let mut h = StableHasher::new();
        h.write_doc(&big).unwrap();
        h.finalize()
    });
    let hash_matches = digest == big.stable_hash().unwrap();
    let hash_ns = bench_ns_per_op(
        || {
            let mut h = StableHasher::new();
            h.write_doc(&big).unwrap();
            black_box(h.finalize());
        },
        3,
        7,
    );
    let (canonical_bytes_out, canonical_allocs, canonical_bytes_alloc) =
        measured(|| big.canonical_bytes().unwrap());
    let canonical_bytes_len = canonical_bytes_out.len();

    // 100k traversal and memory accounting.
    let (memory, memory_allocs, _) = measured(|| big.memory_usage());
    let (walk, walk_allocs, walk_bytes) = measured(|| {
        let mut w = WalkCount {
            entered: 0,
            checksum: 0,
        };
        walk_doc(&big, &mut w);
        w
    });
    let walk_ns = bench_ns_per_op(
        || {
            let mut w = WalkCount {
                entered: 0,
                checksum: 0,
            };
            walk_doc(&big, &mut w);
            black_box(w.entered);
        },
        5,
        7,
    );
    let (cursor_enters, cursor_allocs, _) = measured(|| {
        let mut cursor = DocCursor::new(&big);
        let mut enters = 0usize;
        while let Some(item) = cursor.next() {
            if item.event == CursorEvent::Enter {
                enters += 1;
            }
            let mut buf = [0u8; 32];
            let _ = cursor.path().write_pointer(&mut buf);
        }
        enters
    });

    // Wide object diff/merge (2000 members; guards against O(m²) regressions).
    let wide_n = 2000usize;
    let mk_wide = |reverse: bool, mode: u8| {
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        for i in 0..wide_n {
            let idx = if reverse { wide_n - 1 - i } else { i };
            b.key(format!("k{idx:04}").as_bytes()).unwrap();
            let value = match mode {
                1 if idx == 10 || idx == 1999 => idx as i64 + 10000,
                2 => idx as i64 + 1,
                _ => idx as i64,
            };
            b.int(value).unwrap();
        }
        if mode == 2 {
            b.key(b"new_key").unwrap();
            b.int(7).unwrap();
        }
        b.end_object().unwrap();
        b.finish().unwrap()
    };
    let wide_old = mk_wide(false, 0);
    let wide_new = mk_wide(true, 1);
    let wide_overlay = mk_wide(true, 2);
    let (wide_diff, wide_diff_allocs, _) = measured(|| diff(&wide_old, &wide_new));
    let wide_diff_entries = wide_diff.len();
    let wide_diff_ns = bench_ns_per_op(
        || {
            let d = diff(&wide_old, &wide_new);
            black_box(d.len());
        },
        3,
        7,
    );
    let wide_diff_roundtrip = wide_diff.apply(&wide_old).unwrap() == wide_new;
    let wide_inputs = [
        MergeInput {
            id: "wide_old",
            doc: &wide_old,
            source_map: None,
        },
        MergeInput {
            id: "wide_overlay",
            doc: &wide_overlay,
            source_map: None,
        },
    ];
    let (wide_merged, wide_merge_allocs, _) = measured(|| merge_with_origin(&wide_inputs).unwrap());
    let wide_merge_ns = bench_ns_per_op(
        || {
            let r = merge_with_origin(&wide_inputs).unwrap();
            black_box(r.doc.node_count());
        },
        2,
        7,
    );
    let wide_first_key = wide_merged.doc.root().entries().next().unwrap().0.to_vec();
    let wide_last_key = wide_merged.doc.root().entries().last().unwrap().0.to_vec();
    let wide_order_ok = wide_first_key == b"k0000" && wide_last_key == b"new_key";
    let wide_origin_ok = wide_merged
        .origins
        .origin_by_path(&wide_merged.doc, "k1000")
        .map(|o| o.doc_id == "wide_overlay")
        .unwrap_or(false);
    let wide_checks = wide_diff_entries == 2
        && wide_diff_roundtrip
        && wide_order_ok
        && wide_origin_ok
        && wide_merged.conflicts.len() == wide_n
        && wide_merged.doc.root().len() == wide_n + 1;

    let source_checks =
        json_spans == json_doc && toml_spans == toml_doc && json_doc > 0 && toml_doc > 0;
    let stream_checks = hash_matches
        && hash_allocs == 0
        && hash_bytes == 0
        && canonical_allocs >= 1
        && canonical_bytes_alloc >= canonical_bytes_len
        && walk_allocs == 0
        && walk.entered == big.node_count()
        && walk.checksum > 0
        && cursor_enters == big.node_count()
        && cursor_allocs == 0
        && memory_allocs == 0
        && memory.node_count == big.node_count()
        && patch_roundtrip;

    let report = json!({
        "environment": env_info(),
        "source_map": {
            "json": {
                "source_bytes": json_src.len(),
                "node_count": json_doc,
                "spans": json_spans,
                "map_memory_bytes": json_map_mem,
                "plain_parse_ns": round3(json_plain_ns),
                "with_source_parse_ns": round3(json_source_ns),
                "overhead_ratio": round3(json_source_ns / json_plain_ns),
            },
            "toml": {
                "source_bytes": toml_src.len(),
                "node_count": toml_doc,
                "spans": toml_spans,
                "map_memory_bytes": toml_map_mem,
                "plain_parse_ns": round3(toml_plain_ns),
                "with_source_parse_ns": round3(toml_source_ns),
                "overhead_ratio": round3(toml_source_ns / toml_plain_ns),
            },
            "complete": source_checks,
        },
        "diff_patch": {
            "nodes": old_nodes,
            "diff_entries": entries,
            "diff_allocations": diff_allocs,
            "diff_ns": round3(diff_ns),
            "diff_entries_per_sec": round3(entries as f64 * 1e9 / diff_ns),
            "patch_ns": round3(patch_ns),
            "patch_docs_per_sec": round3(1e9 / patch_ns),
            "roundtrip_equal": patch_roundtrip,
        },
        "stable_hash_streaming": {
            "node_count": big.node_count(),
            "canonical_bytes": canonical_len,
            "write_doc_ns": round3(hash_ns),
            "throughput_gb_s": round3(canonical_len as f64 / hash_ns),
            "stream_allocations": hash_allocs,
            "stream_allocated_bytes": hash_bytes,
            "one_shot_allocations": canonical_allocs,
            "one_shot_allocated_bytes": canonical_bytes_alloc,
            "digest_matches_one_shot": hash_matches,
        },
        "streaming_access": {
            "node_count": big.node_count(),
            "walk_ns": round3(walk_ns),
            "walk_nodes_per_sec": round3(big.node_count() as f64 * 1e9 / walk_ns),
            "walk_allocations": walk_allocs,
            "walk_allocated_bytes": walk_bytes,
            "cursor_enters": cursor_enters,
            "cursor_allocations": cursor_allocs,
            "memory_usage_allocations": memory_allocs,
            "memory_usage": {
                "logical_size": memory.logical_size,
                "node_count": memory.node_count,
                "node_storage_bytes": memory.node_storage_bytes,
                "key_table_bytes": memory.key_table_bytes,
                "primary_bytes": memory.primary_bytes,
                "aux_bytes": memory.aux_bytes,
                "total_bytes": memory.total_bytes,
            },
            "decode_limits": {
                "max_nodes": memory.to_decode_limits().max_nodes,
                "max_keys": memory.to_decode_limits().max_keys,
                "max_alloc_bytes": memory.to_decode_limits().max_alloc_bytes,
            },
        },
        "wide_objects": {
            "members": wide_n,
            "diff_entries": wide_diff_entries,
            "diff_allocations": wide_diff_allocs,
            "diff_ns": round3(wide_diff_ns),
            "diff_entries_per_sec": round3(wide_n as f64 * 1e9 / wide_diff_ns),
            "merge_allocations": wide_merge_allocs,
            "merge_ns": round3(wide_merge_ns),
            "merge_objects_per_sec": round3(1e9 / wide_merge_ns),
            "merge_conflicts": wide_merged.conflicts.len(),
            "diff_roundtrip_equal": wide_diff_roundtrip,
            "merge_order_preserved": wide_order_ok,
            "merge_origin_ok": wide_origin_ok,
            "pass": wide_checks,
        },
        "pass": source_checks && stream_checks && wide_checks,
    });

    let path = "bench/results/refactor_latest.json";
    let _ = std::fs::create_dir_all("bench/results");
    std::fs::write(path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    println!(
        "{path} written; pass={}",
        source_checks && stream_checks && wide_checks
    );
}
