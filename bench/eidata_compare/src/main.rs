use fh_data::{decode, DocBuilder as FhBuilder, DocMut as FhMut, ErrorCode, NodeView, ObjectIndex};
use serde_json::{json, Value as J};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

// ---------------------------------------------------------------------------
// Global allocation counter (counts allocations + reallocs; disabled during
// throughput timing; enabled only for allocation probes).
// ---------------------------------------------------------------------------

struct Counting;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(new_size, Ordering::Relaxed);
        }
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    ALLOCS.store(0, Ordering::SeqCst);
    BYTES.store(0, Ordering::SeqCst);
    COUNTING.store(true, Ordering::SeqCst);
    let r = f();
    COUNTING.store(false, Ordering::SeqCst);
    (
        r,
        ALLOCS.load(Ordering::SeqCst),
        BYTES.load(Ordering::SeqCst),
    )
}

// ---------------------------------------------------------------------------
// Timing helpers
// ---------------------------------------------------------------------------

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn bench_ns<F: FnMut()>(mut f: F, samples: usize, target_ns: u128) -> f64 {
    for _ in 0..2 {
        f();
    }
    let t = Instant::now();
    f();
    let one = t.elapsed().as_nanos().max(1);
    let iters = ((target_ns / one) as usize).clamp(1, 1_000_000);
    let mut results = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t = Instant::now();
        for _ in 0..iters {
            f();
        }
        results.push(t.elapsed().as_nanos() as f64 / iters as f64);
    }
    median(results)
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn mbps(bytes: f64, ns: f64) -> f64 {
    // bytes/ns = GB/s; ×1000 = MB/s
    bytes / ns * 1000.0
}

// ---------------------------------------------------------------------------
// eidata -> fh_data conversion (outside timed regions)
// ---------------------------------------------------------------------------

fn convert_ei_node(
    n: eidata::NodeRef<'_, '_>,
    b: &mut FhBuilder<'static>,
) -> Result<(), fh_data::Error> {
    match n.kind() {
        eidata::Kind::Null => b.null(),
        eidata::Kind::Bool => b.bool(n.as_bool().unwrap_or(false)),
        eidata::Kind::Int => b.int(
            n.as_i64()
                .ok_or_else(|| fh_data::Error::simple(ErrorCode::InvalidStructure))?,
        ),
        eidata::Kind::Dec => b.dec(
            n.as_f64()
                .ok_or_else(|| fh_data::Error::simple(ErrorCode::InvalidStructure))?,
        ),
        eidata::Kind::Text => {
            let s = n
                .as_str()
                .ok_or_else(|| fh_data::Error::simple(ErrorCode::InvalidUtf8))?;
            b.str(s)
        }
        eidata::Kind::Bin => b.bytes(n.as_bytes().unwrap_or(&[])),
        eidata::Kind::Array => {
            b.begin_array()?;
            for child in n.iter() {
                convert_ei_node(child, b)?;
            }
            b.end_array()
        }
        eidata::Kind::Object => {
            b.begin_object()?;
            for (k, v) in n.entries() {
                b.key(k)?;
                convert_ei_node(v, b)?;
            }
            b.end_object()
        }
    }
}

fn eidata_to_fh(edoc: &eidata::Doc<'_>) -> Result<fh_data::Doc<'static>, fh_data::Error> {
    let mut b = FhBuilder::new();
    convert_ei_node(edoc.root(), &mut b)?;
    b.finish()
}

// ---------------------------------------------------------------------------
// Tree visitors / node counters using public APIs
// ---------------------------------------------------------------------------

fn count_fh(n: NodeView<'_>) -> u64 {
    let mut c = 1;
    for child in n.iter() {
        c += count_fh(child);
    }
    c
}

fn count_ei(n: eidata::NodeRef<'_, '_>) -> u64 {
    let mut c = 1;
    for child in n.iter() {
        c += count_ei(child);
    }
    c
}

// ---------------------------------------------------------------------------
// Native synthetic corpus builders
// ---------------------------------------------------------------------------

fn fh_small8() -> fh_data::Doc<'static> {
    let keys = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"];
    let mut b = FhBuilder::new();
    b.begin_object().unwrap();
    for (i, k) in keys.iter().enumerate() {
        b.key(k).unwrap();
        b.int(i as i64).unwrap();
    }
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn ei_small8() -> eidata::Doc<'static> {
    let keys = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"];
    let mut b = eidata::DocBuilder::object();
    for (i, k) in keys.iter().enumerate() {
        b.key(k).int(i as i64);
    }
    b.finish().unwrap()
}

fn fh_array16() -> fh_data::Doc<'static> {
    let mut b = FhBuilder::new();
    b.begin_array().unwrap();
    for i in 0..16 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn ei_array16() -> eidata::Doc<'static> {
    let mut b = eidata::DocBuilder::array();
    for i in 0..16 {
        b.int(i);
    }
    b.finish().unwrap()
}

fn fh_array_100k() -> fh_data::Doc<'static> {
    let mut b = FhBuilder::new();
    b.begin_array().unwrap();
    for i in 0..100_000i64 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn ei_array_100k() -> eidata::Doc<'static> {
    let mut b = eidata::DocBuilder::array();
    for i in 0..100_000i64 {
        b.int(i);
    }
    b.finish().unwrap()
}

fn fh_wide_1024() -> fh_data::Doc<'static> {
    let mut b = FhBuilder::new();
    b.begin_object().unwrap();
    for i in 0..1024u32 {
        let k = format!("wide_key_{i:04}");
        b.key(k.as_bytes()).unwrap();
        b.int(i as i64).unwrap();
    }
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn ei_wide_1024() -> eidata::Doc<'static> {
    let mut b = eidata::DocBuilder::object();
    for i in 0..1024u32 {
        let k = format!("wide_key_{i:04}");
        b.key(&k).int(i as i64);
    }
    b.finish().unwrap()
}

fn fh_pointer_doc() -> fh_data::Doc<'static> {
    let mut b = FhBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.begin_object().unwrap();
    b.key(b"b").unwrap();
    b.begin_array().unwrap();
    b.begin_object().unwrap();
    b.key(b"c").unwrap();
    b.int(42).unwrap();
    b.end_object().unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn ei_pointer_doc() -> eidata::Doc<'static> {
    let mut b = eidata::DocBuilder::object();
    b.key("a").begin_object();
    b.key("b").begin_array();
    b.begin_object();
    b.key("c").int(42);
    b.end().unwrap();
    b.end().unwrap();
    b.end().unwrap();
    b.finish().unwrap()
}

fn fh_traversal_doc() -> fh_data::Doc<'static> {
    let mut b = FhBuilder::new();
    b.begin_array().unwrap();
    for i in 0..1000i64 {
        b.begin_object().unwrap();
        b.key(b"id").unwrap();
        b.int(i).unwrap();
        b.key(b"name").unwrap();
        b.str("device-000001").unwrap();
        b.key(b"on").unwrap();
        b.bool(i % 2 == 0).unwrap();
        b.key(b"value").unwrap();
        b.dec((i as f64) * 0.5).unwrap();
        b.key(b"tags").unwrap();
        b.begin_array().unwrap();
        b.int(1).unwrap();
        b.int(2).unwrap();
        b.end_array().unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn ei_traversal_doc() -> eidata::Doc<'static> {
    let mut b = eidata::DocBuilder::array();
    for i in 0..1000i64 {
        b.begin_object();
        b.key("id").int(i);
        b.key("name").text("device-000001");
        b.key("on").bool(i % 2 == 0);
        b.key("value").f64(i as f64 * 0.5);
        b.key("tags").begin_array().int(1).int(2).end().unwrap();
        b.end().unwrap();
    }
    b.finish().unwrap()
}

// ---------------------------------------------------------------------------
// Construction shapes
// ---------------------------------------------------------------------------

fn fh_build_small5_mut() -> FhMut {
    let mut m = FhMut::empty_object();
    m.insert(0, b"id", 42i64).unwrap();
    m.insert(0, b"active", true).unwrap();
    m.insert(0, b"value", 3.5f64).unwrap();
    m.insert(0, b"count", 7i64).unwrap();
    m.insert(0, b"level", 2i64).unwrap();
    m
}

fn ei_build_small5_mut() -> eidata::DocMut {
    let mut m = eidata::DocMut::object();
    m.insert_int("id", 42);
    m.insert_bool("active", true);
    m.insert_f64("value", 3.5);
    m.insert_int("count", 7);
    m.insert_int("level", 2);
    m
}

fn fh_build_eidata7_mut_borrowed() -> FhMut {
    let mut m = FhMut::empty_object();
    m.insert_int(0, b"id", 42).unwrap();
    m.insert_dec(0, b"v", 21.0).unwrap();
    m.insert_text(0, b"name", "device-000001").unwrap();
    m.insert_bool(0, b"on", true).unwrap();
    m.insert_int(0, b"level", 2).unwrap();
    m.insert(0, b"tags", fh_data::Value::Array(Vec::new()))
        .unwrap();
    m
}

fn fh_build_eidata7_mut() -> FhMut {
    let mut m = FhMut::empty_object();
    m.insert(0, b"id", 42i64).unwrap();
    m.insert(0, b"v", 21.0f64).unwrap();
    m.insert(0, b"name", fh_data::Value::Text("device-000001".to_string()))
        .unwrap();
    m.insert(0, b"on", true).unwrap();
    m.insert(0, b"level", 2i64).unwrap();
    m.insert(0, b"tags", fh_data::Value::Array(Vec::new())).unwrap();
    m
}

fn ei_build_eidata7_mut() -> eidata::DocMut {
    let mut m = eidata::DocMut::object();
    m.insert_int("id", 42);
    m.insert_f64("v", 21.0);
    m.insert_text("name", "device-000001");
    m.insert_bool("on", true);
    m.insert_int("level", 2);
    m.insert_array("tags");
    m
}

fn fh_build_small5_builder(b: &mut FhBuilder<'static>) {
    b.begin_object().unwrap();
    b.key(b"id").unwrap();
    b.int(42).unwrap();
    b.key(b"active").unwrap();
    b.bool(true).unwrap();
    b.key(b"value").unwrap();
    b.dec(3.5).unwrap();
    b.key(b"count").unwrap();
    b.int(7).unwrap();
    b.key(b"level").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
}

fn ei_build_small5_builder(b: &mut eidata::DocBuilder) {
    b.key("id").int(42);
    b.key("active").bool(true);
    b.key("value").f64(3.5);
    b.key("count").int(7);
    b.key("level").int(2);
}

fn fh_build_eidata7_builder(b: &mut FhBuilder<'static>) {
    b.begin_object().unwrap();
    b.key(b"id").unwrap();
    b.int(42).unwrap();
    b.key(b"v").unwrap();
    b.dec(21.0).unwrap();
    b.key(b"name").unwrap();
    b.str("device-000001").unwrap();
    b.key(b"on").unwrap();
    b.bool(true).unwrap();
    b.key(b"level").unwrap();
    b.int(2).unwrap();
    b.key(b"tags").unwrap();
    b.begin_array().unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
}

fn ei_build_eidata7_builder(b: &mut eidata::DocBuilder) {
    b.key("id").int(42);
    b.key("v").f64(21.0);
    b.key("name").text("device-000001");
    b.key("on").bool(true);
    b.key("level").int(2);
    b.key("tags").begin_array().end().unwrap();
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

fn main() {
    // Warm up CPU frequency governor.
    {
        let start = Instant::now();
        let mut x = 1u64;
        while start.elapsed().as_millis() < 300 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            black_box(x);
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let eidata_root = manifest
        .join("../../../../../WorkBuddy/spaces/2026_12_02_09-45-28");
    let corpus_dir = eidata_root.join("bench/data");
    let out_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "bench/results/eidata_compare.json".to_string());

    let mut report = serde_json::Map::new();
    report.insert(
        "environment".into(),
        json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "rustc": std::process::Command::new("rustc").arg("--version").output().ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()),
            "profile": "release: opt-level=3, lto=thin, codegen-units=1; single-threaded",
            "fh_data_version": env!("CARGO_PKG_VERSION"),
            "eidata_path": eidata_root.to_string_lossy(),
            "method": "same process, same corpora, 7-sample median, CPU warmup 300ms; alloc probe via counting global allocator",
        }),
    );

    // ---- Binary codec + JSON EiData-only + traversal on JSON corpora ----
    let corpora = [
        "small.json",
        "config_1m.json",
        "strings_1m.json",
        "numbers_1m.json",
        "wide_10k.json",
        "ints_100k.json",
        "deep_200.json",
        "large_8m.json",
        "large_64m.json",
    ];
    let mut binary_results = serde_json::Map::new();
    let mut json_only = serde_json::Map::new();

    for name in corpora {
        let path = corpus_dir.join(name);
        let src = std::fs::read(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
        let json_bytes = src.len() as f64;
        let edoc = eidata::Doc::parse_bytes(&src).unwrap_or_else(|e| panic!("eidata parse {name}: {e:?}"));
        let nodes_ei = count_ei(edoc.root());

        // EiData JSON-only metrics (fh_data has no JSON by PRD non-goal).
        let parse_ns = bench_ns(
            || {
                let d = eidata::Doc::parse_bytes(&src).unwrap();
                black_box(&d);
            },
            7,
            5_000_000,
        );
        let mut probe = Vec::new();
        edoc.serialize_into(&mut probe).unwrap();
        let out_bytes = probe.len() as f64;
        let emit_ns = bench_ns(
            || {
                let mut out = Vec::new();
                edoc.serialize_into(&mut out).unwrap();
                black_box(out.len());
            },
            7,
            5_000_000,
        );
        let pretty_ns = bench_ns(
            || {
                let mut out = Vec::new();
                edoc.serialize_pretty_into(&mut out, eidata::Indent::Tab).unwrap();
                black_box(out.len());
            },
            7,
            5_000_000,
        );
        json_only.insert(
            name.into(),
            json!({
                "json_bytes": json_bytes,
                "compact_bytes": out_bytes,
                "parse_ns": round3(parse_ns),
                "parse_ms_per_op": round3(parse_ns / 1e6),
                "parse_mbps": round3(mbps(json_bytes, parse_ns)),
                "emit_compact_ns": round3(emit_ns),
                "emit_compact_mbps": round3(mbps(out_bytes, emit_ns)),
                "emit_pretty_ns": round3(pretty_ns),
                "emit_pretty_mbps": round3(mbps(out_bytes, pretty_ns)),
                "fh_data": "not_applicable (JSON is a PRD non-goal)",
            }),
        );

        // EiData binary metrics always measured.
        let ebin = edoc.to_eibin();
        let ebin_len = ebin.len() as f64;
        let eround = eidata::Doc::from_eibin(&ebin).unwrap();
        let e_roundtrip_ok = eround == edoc;
        let e_enc_ns = bench_ns(
            || {
                let b = edoc.to_eibin();
                black_box(b.len());
            },
            7,
            5_000_000,
        );
        let e_dec_ns = bench_ns(
            || {
                let d = eidata::Doc::from_eibin(&ebin).unwrap();
                black_box(&d);
            },
            7,
            5_000_000,
        );
        let (_, e_enc_allocs, e_enc_alloc_bytes) =
            measure_allocs(|| black_box(edoc.to_eibin().len()));
        let (_, e_dec_allocs, e_dec_alloc_bytes) =
            measure_allocs(|| black_box(eidata::Doc::from_eibin(&ebin).unwrap().root().idx()));

        let eidata_entry = json!({
            "payload_bytes": ebin_len,
            "payload_ratio_vs_json": round3(ebin_len / json_bytes),
            "roundtrip_ok": e_roundtrip_ok,
            "encode_ns": round3(e_enc_ns),
            "decode_ns": round3(e_dec_ns),
            "encode_mbps_json": round3(mbps(json_bytes, e_enc_ns)),
            "decode_mbps_json": round3(mbps(json_bytes, e_dec_ns)),
            "encode_gbps_payload": round3(ebin_len / e_enc_ns),
            "decode_gbps_payload": round3(ebin_len / e_dec_ns),
            "decode_mnodes_per_s": round3(nodes_ei as f64 / e_dec_ns * 1000.0),
            "encode_allocs": e_enc_allocs,
            "encode_alloc_bytes": e_enc_alloc_bytes,
            "decode_allocs": e_dec_allocs,
            "decode_alloc_bytes": e_dec_alloc_bytes,
        });

        // fh_data equivalent via DOM conversion.
        match eidata_to_fh(&edoc) {
            Ok(fdoc) => {
                let nodes_fh = fdoc.node_count() as u64;
                if nodes_fh != nodes_ei {
                    panic!("node count mismatch {name}: fh={nodes_fh} ei={nodes_ei}");
                }
                let fbin = fdoc.encode_fhbin().unwrap();
                let fbin_len = fbin.len() as f64;
                let fround = decode(&fbin).unwrap();
                let f_roundtrip_ok = fround == fdoc;
                let f_enc_ns = bench_ns(
                    || {
                        let b = fdoc.encode_fhbin().unwrap();
                        black_box(b.len());
                    },
                    7,
                    5_000_000,
                );
                let f_dec_ns = bench_ns(
                    || {
                        let d = decode(&fbin).unwrap();
                        black_box(&d);
                    },
                    7,
                    5_000_000,
                );
                let (_, f_enc_allocs, f_enc_alloc_bytes) =
                    measure_allocs(|| black_box(fdoc.encode_fhbin().unwrap().len()));
                let (_, f_dec_allocs, f_dec_alloc_bytes) =
                    measure_allocs(|| black_box(decode(&fbin).unwrap().node_count()));
                let fh_entry = json!({
                    "payload_bytes": fbin_len,
                    "payload_ratio_vs_json": round3(fbin_len / json_bytes),
                    "roundtrip_ok": f_roundtrip_ok,
                    "encode_ns": round3(f_enc_ns),
                    "decode_ns": round3(f_dec_ns),
                    "encode_mbps_json": round3(mbps(json_bytes, f_enc_ns)),
                    "decode_mbps_json": round3(mbps(json_bytes, f_dec_ns)),
                    "encode_gbps_payload": round3(fbin_len / f_enc_ns),
                    "decode_gbps_payload": round3(fbin_len / f_dec_ns),
                    "decode_mnodes_per_s": round3(nodes_fh as f64 / f_dec_ns * 1000.0),
                    "encode_allocs": f_enc_allocs,
                    "encode_alloc_bytes": f_enc_alloc_bytes,
                    "decode_allocs": f_dec_allocs,
                    "decode_alloc_bytes": f_dec_alloc_bytes,
                });
                let ratios = json!({
                    "payload_size_fh_over_eidata": round3(fbin_len / ebin_len),
                    "encode_speed_ratio_fh_over_eidata": round3(e_enc_ns / f_enc_ns),
                    "decode_speed_ratio_fh_over_eidata": round3(e_dec_ns / f_dec_ns),
                    "payload_encode_ratio_fh_over_eidata": round3((fbin_len / f_enc_ns) / (ebin_len / e_enc_ns)),
                    "payload_decode_ratio_fh_over_eidata": round3((fbin_len / f_dec_ns) / (ebin_len / e_dec_ns)),
                });
                binary_results.insert(
                    name.into(),
                    json!({
                        "json_bytes": json_bytes,
                        "nodes": nodes_fh,
                        "fh_data": fh_entry,
                        "eidata": eidata_entry,
                        "ratios": ratios,
                    }),
                );
            }
            Err(e) => {
                binary_results.insert(
                    name.into(),
                    json!({
                        "json_bytes": json_bytes,
                        "nodes": nodes_ei,
                        "eidata": eidata_entry,
                        "fh_data": {
                            "supported": false,
                            "error_code": format!("{:?}", e.code()),
                            "note": "fh_data depth limit is 128; deep_200 exceeds it"
                        }
                    }),
                );
            }
        }
    }
    report.insert("binary_corpora".into(), J::Object(binary_results));
    report.insert("json_eidata_only".into(), J::Object(json_only));

    // ---- DOM access microbenchmarks ----
    let mut access = serde_json::Map::new();

    // 1) All-node traversal via recursive public iter() visitor.
    let fh_trav = fh_traversal_doc();
    let ei_trav = ei_traversal_doc();
    let trav_nodes_fh = count_fh(fh_trav.root());
    let trav_nodes_ei = count_ei(ei_trav.root());
    assert_eq!(trav_nodes_fh, trav_nodes_ei);
    let fh_trav_ns = bench_ns(
        || {
            black_box(count_fh(fh_trav.root()));
        },
        7,
        5_000_000,
    );
    let ei_trav_ns = bench_ns(
        || {
            black_box(count_ei(ei_trav.root()));
        },
        7,
        5_000_000,
    );
    // fh_data flat node iteration (no EiData equivalent public API).
    let fh_flat_ns = bench_ns(
        || {
            let mut acc = 0u64;
            for n in fh_trav.iter_nodes() {
                acc = acc.wrapping_add(n.id() as u64);
            }
            black_box(acc);
        },
        7,
        5_000_000,
    );
    access.insert(
        "tree_visitor_traversal".into(),
        json!({
            "nodes": trav_nodes_fh,
            "fh_data_ns": round3(fh_trav_ns),
            "eidata_ns": round3(ei_trav_ns),
            "fh_mnodes_per_s": round3(trav_nodes_fh as f64 / fh_trav_ns * 1000.0),
            "eidata_mnodes_per_s": round3(trav_nodes_ei as f64 / ei_trav_ns * 1000.0),
            "speed_ratio_fh_over_eidata": round3(ei_trav_ns / fh_trav_ns),
            "fh_flat_iter_nodes_ns": round3(fh_flat_ns),
            "fh_flat_iter_nodes_mnodes_per_s": round3(trav_nodes_fh as f64 / fh_flat_ns * 1000.0),
        }),
    );

    // 2) Container direct-children iteration on 100k int array.
    let fh_arr100 = fh_array_100k();
    let ei_arr100 = ei_array_100k();
    let fh_child_ns = bench_ns(
        || {
            let mut acc = 0i64;
            for n in fh_arr100.root().iter() {
                acc = acc.wrapping_add(n.as_i64().unwrap_or(0));
            }
            black_box(acc);
        },
        7,
        5_000_000,
    );
    let ei_child_ns = bench_ns(
        || {
            let mut acc = 0i64;
            for n in ei_arr100.root().iter() {
                acc = acc.wrapping_add(n.as_i64().unwrap_or(0));
            }
            black_box(acc);
        },
        7,
        5_000_000,
    );
    access.insert(
        "container_child_iteration_100k".into(),
        json!({
            "children": 100_000,
            "fh_data_ns": round3(fh_child_ns),
            "eidata_ns": round3(ei_child_ns),
            "fh_melems_per_s": round3(100_000.0 / fh_child_ns * 1000.0),
            "eidata_melems_per_s": round3(100_000.0 / ei_child_ns * 1000.0),
            "speed_ratio_fh_over_eidata": round3(ei_child_ns / fh_child_ns),
        }),
    );

    // 3) Small object (8 members) linear key lookup.
    let fh_s8 = fh_small8();
    let ei_s8 = ei_small8();
    let keys8: [&str; 8] = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"];
    let fh_s8_root = fh_s8.root();
    let ei_s8_root = ei_s8.root();
    let mut idx = 0usize;
    let fh_key8_ns = bench_ns(
        || {
            let k = keys8[idx & 7];
            idx = idx.wrapping_add(1);
            black_box(fh_s8_root.get_key(k.as_bytes()));
        },
        7,
        5_000_000,
    );
    let mut idx = 0usize;
    let ei_key8_ns = bench_ns(
        || {
            let k = keys8[idx & 7];
            idx = idx.wrapping_add(1);
            black_box(ei_s8_root.get_key(k));
        },
        7,
        5_000_000,
    );
    access.insert(
        "key_lookup_8_members".into(),
        json!({
            "fh_data_ns": round3(fh_key8_ns),
            "eidata_ns": round3(ei_key8_ns),
            "speed_ratio_fh_over_eidata": round3(ei_key8_ns / fh_key8_ns),
        }),
    );

    // 4) Wide object (1024 members) indexed lookup.
    let fh_w = fh_wide_1024();
    let ei_w = ei_wide_1024();
    let fh_idx: ObjectIndex<'_> = fh_w.object_index(0).unwrap();
    let ei_idx = ei_w.root().build_index().unwrap();
    let keys_w: Vec<String> = (0..1024).map(|i| format!("wide_key_{i:04}")).collect();
    let mut widx = 0usize;
    let fh_keyw_ns = bench_ns(
        || {
            let k = keys_w[widx & 1023].as_bytes();
            widx = widx.wrapping_add(1);
            black_box(fh_idx.get(k));
        },
        7,
        5_000_000,
    );
    let mut widx = 0usize;
    let ei_keyw_ns = bench_ns(
        || {
            let k = keys_w[widx & 1023].as_str();
            widx = widx.wrapping_add(1);
            black_box(ei_idx.get(k));
        },
        7,
        5_000_000,
    );
    access.insert(
        "wide_object_indexed_lookup_1024".into(),
        json!({
            "fh_data_ns": round3(fh_keyw_ns),
            "eidata_ns": round3(ei_keyw_ns),
            "speed_ratio_fh_over_eidata": round3(ei_keyw_ns / fh_keyw_ns),
        }),
    );

    // 5) Scalar get (as_i64) and small array random access (i<=8).
    let fh_a16 = fh_array16();
    let ei_a16 = ei_array16();
    let fh_scalar = fh_a16.root().get_index(0).unwrap();
    let ei_scalar = ei_a16.root().get(0).unwrap();
    let fh_scalar_ns = bench_ns(
        || {
            black_box(fh_scalar.as_i64());
        },
        7,
        5_000_000,
    );
    let ei_scalar_ns = bench_ns(
        || {
            black_box(ei_scalar.as_i64());
        },
        7,
        5_000_000,
    );
    let fh_a16_root = fh_a16.root();
    let ei_a16_root = ei_a16.root();
    let mut i = 0usize;
    let fh_rand_ns = bench_ns(
        || {
            let n = i & 7;
            i = i.wrapping_add(1);
            black_box(fh_a16_root.get_index(n));
        },
        7,
        5_000_000,
    );
    let mut i = 0usize;
    let ei_rand_ns = bench_ns(
        || {
            let n = i & 7;
            i = i.wrapping_add(1);
            black_box(ei_a16_root.get(n));
        },
        7,
        5_000_000,
    );
    access.insert(
        "scalar_get".into(),
        json!({
            "fh_data_ns": round3(fh_scalar_ns),
            "eidata_ns": round3(ei_scalar_ns),
            "speed_ratio_fh_over_eidata": round3(ei_scalar_ns / fh_scalar_ns),
        }),
    );
    access.insert(
        "small_array_random_access_i_le_8".into(),
        json!({
            "fh_data_ns": round3(fh_rand_ns),
            "eidata_ns": round3(ei_rand_ns),
            "speed_ratio_fh_over_eidata": round3(ei_rand_ns / fh_rand_ns),
        }),
    );

    // 6) RFC 6901 pointer lookup (nested path).
    let fh_ptr = fh_pointer_doc();
    let ei_ptr = ei_pointer_doc();
    let fh_ptr_ns = bench_ns(
        || {
            black_box(fh_ptr.pointer("/a/b/0/c"));
        },
        7,
        5_000_000,
    );
    let ei_ptr_ns = bench_ns(
        || {
            black_box(ei_ptr.root().pointer("/a/b/0/c"));
        },
        7,
        5_000_000,
    );
    access.insert(
        "pointer_lookup_nested".into(),
        json!({
            "path": "/a/b/0/c",
            "fh_data_ns": round3(fh_ptr_ns),
            "eidata_ns": round3(ei_ptr_ns),
            "speed_ratio_fh_over_eidata": round3(ei_ptr_ns / fh_ptr_ns),
        }),
    );

    report.insert("access".into(), J::Object(access));

    // ---- Construction benchmarks ----
    let mut construction = serde_json::Map::new();

    // DocMut scalar 5-member object (construct only & construct+freeze).
    let fh_mut_construct_ns = bench_ns(
        || {
            let m = fh_build_small5_mut();
            black_box(&m);
        },
        7,
        5_000_000,
    );
    let ei_mut_construct_ns = bench_ns(
        || {
            let m = ei_build_small5_mut();
            black_box(&m);
        },
        7,
        5_000_000,
    );
    let fh_mut_freeze_ns = bench_ns(
        || {
            let d = fh_build_small5_mut().freeze();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    let ei_mut_freeze_ns = bench_ns(
        || {
            let d = ei_build_small5_mut().freeze();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    let (_, fh_mut_allocs, fh_mut_alloc_bytes) =
        measure_allocs(|| black_box(fh_build_small5_mut().freeze().node_count()));
    let (_, ei_mut_allocs, ei_mut_alloc_bytes) =
        measure_allocs(|| black_box(ei_build_small5_mut().freeze().root().len()));

    construction.insert(
        "docmut_small5".into(),
        json!({
            "construct_ns": round3(fh_mut_construct_ns),
            "eidata_construct_ns": round3(ei_mut_construct_ns),
            "fh_mobjects_per_s": round3(1000.0 / fh_mut_construct_ns),
            "eidata_mobjects_per_s": round3(1000.0 / ei_mut_construct_ns),
            "construct_speed_ratio_fh_over_eidata": round3(ei_mut_construct_ns / fh_mut_construct_ns),
            "construct_freeze_ns": round3(fh_mut_freeze_ns),
            "eidata_construct_freeze_ns": round3(ei_mut_freeze_ns),
            "fh_freeze_mobjects_per_s": round3(1000.0 / fh_mut_freeze_ns),
            "eidata_freeze_mobjects_per_s": round3(1000.0 / ei_mut_freeze_ns),
            "freeze_speed_ratio_fh_over_eidata": round3(ei_mut_freeze_ns / fh_mut_freeze_ns),
            "fh_allocs": fh_mut_allocs,
            "fh_alloc_bytes": fh_mut_alloc_bytes,
            "eidata_allocs": ei_mut_allocs,
            "eidata_alloc_bytes": ei_mut_alloc_bytes,
        }),
    );

    // DocMut 7-node shape matching EiData synthetic benchmark.
    let fh_mut7_ns = bench_ns(
        || {
            let d = fh_build_eidata7_mut().freeze();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    let ei_mut7_ns = bench_ns(
        || {
            let d = ei_build_eidata7_mut().freeze();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    construction.insert(
        "docmut_eidata7_shape".into(),
        json!({
            "shape": "object{id:int, v:dec, name:text, on:bool, level:int, tags:array} = 7 nodes",
            "fh_ns": round3(fh_mut7_ns),
            "eidata_ns": round3(ei_mut7_ns),
            "fh_mobjects_per_s": round3(1000.0 / fh_mut7_ns),
            "eidata_mobjects_per_s": round3(1000.0 / ei_mut7_ns),
            "speed_ratio_fh_over_eidata": round3(ei_mut7_ns / fh_mut7_ns),
        }),
    );

    // Borrowed scalar helper variant of the eidata7 record (no temporary String).
    let fh_mut7_borrowed_ns = bench_ns(
        || {
            let d = fh_build_eidata7_mut_borrowed().freeze();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    construction.insert(
        "docmut_eidata7_borrowed".into(),
        json!({
            "shape": "object{id:int, v:dec, name:text, on:bool, level:int, tags:array} = 7 nodes",
            "api": "DocMut::insert_int/dec/text/bool + Value::Array for empty tags",
            "fh_ns": round3(fh_mut7_borrowed_ns),
            "eidata_ns": round3(ei_mut7_ns),
            "fh_mobjects_per_s": round3(1000.0 / fh_mut7_borrowed_ns),
            "eidata_mobjects_per_s": round3(1000.0 / ei_mut7_ns),
            "speed_ratio_fh_over_eidata": round3(ei_mut7_ns / fh_mut7_borrowed_ns),
        }),
    );

    // DocBuilder new / reuse (scalar5 and eidata7).
    let fh_bnew_ns = bench_ns(
        || {
            let mut b = FhBuilder::new();
            fh_build_small5_builder(&mut b);
            let d = b.finish().unwrap();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    let ei_bnew_ns = bench_ns(
        || {
            let mut b = eidata::DocBuilder::object();
            ei_build_small5_builder(&mut b);
            let d = b.finish().unwrap();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    let mut fh_b = FhBuilder::new();
    fh_build_small5_builder(&mut fh_b);
    let mut fh_held = Some(fh_b.finish().unwrap());
    let fh_breuse_ns = bench_ns(
        || {
            let d = fh_held.take().unwrap();
            fh_b.recycle(d);
            fh_build_small5_builder(&mut fh_b);
            let nd = fh_b.finish().unwrap();
            black_box(&nd);
            fh_held = Some(nd);
        },
        7,
        5_000_000,
    );
    let seed = {
        let mut b = eidata::DocBuilder::object();
        ei_build_small5_builder(&mut b);
        b.finish().unwrap().into_builder().reuse(eidata::Kind::Object)
    };
    let mut ei_held: Option<eidata::DocBuilder> = Some(seed);
    let ei_breuse_ns = bench_ns(
        || {
            let mut b = ei_held.take().unwrap();
            ei_build_small5_builder(&mut b);
            let d = b.finish().unwrap();
            black_box(&d);
            ei_held = Some(d.into_builder().reuse(eidata::Kind::Object));
        },
        7,
        5_000_000,
    );
    let (_, fh_bnew_allocs, fh_bnew_bytes) = measure_allocs(|| {
        let mut b = FhBuilder::new();
        fh_build_small5_builder(&mut b);
        black_box(b.finish().unwrap().node_count())
    });
    let (_, ei_bnew_allocs, ei_bnew_bytes) = measure_allocs(|| {
        let mut b = eidata::DocBuilder::object();
        ei_build_small5_builder(&mut b);
        black_box(b.finish().unwrap().root().len())
    });
    construction.insert(
        "docbuilder_small5".into(),
        json!({
            "new_fh_ns": round3(fh_bnew_ns),
            "new_eidata_ns": round3(ei_bnew_ns),
            "new_fh_mobjects_per_s": round3(1000.0 / fh_bnew_ns),
            "new_eidata_mobjects_per_s": round3(1000.0 / ei_bnew_ns),
            "new_speed_ratio_fh_over_eidata": round3(ei_bnew_ns / fh_bnew_ns),
            "reuse_fh_ns": round3(fh_breuse_ns),
            "reuse_eidata_ns": round3(ei_breuse_ns),
            "reuse_fh_mobjects_per_s": round3(1000.0 / fh_breuse_ns),
            "reuse_eidata_mobjects_per_s": round3(1000.0 / ei_breuse_ns),
            "reuse_speed_ratio_fh_over_eidata": round3(ei_breuse_ns / fh_breuse_ns),
            "new_fh_allocs": fh_bnew_allocs,
            "new_fh_alloc_bytes": fh_bnew_bytes,
            "new_eidata_allocs": ei_bnew_allocs,
            "new_eidata_alloc_bytes": ei_bnew_bytes,
        }),
    );

    let fh_b7_ns = bench_ns(
        || {
            let mut b = FhBuilder::new();
            fh_build_eidata7_builder(&mut b);
            let d = b.finish().unwrap();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    let ei_b7_ns = bench_ns(
        || {
            let mut b = eidata::DocBuilder::object();
            ei_build_eidata7_builder(&mut b);
            let d = b.finish().unwrap();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    construction.insert(
        "docbuilder_eidata7_shape".into(),
        json!({
            "shape": "object{id:int, v:dec, name:text, on:bool, level:int, tags:array} = 7 nodes",
            "new_fh_ns": round3(fh_b7_ns),
            "new_eidata_ns": round3(ei_b7_ns),
            "new_fh_mobjects_per_s": round3(1000.0 / fh_b7_ns),
            "new_eidata_mobjects_per_s": round3(1000.0 / ei_b7_ns),
            "new_speed_ratio_fh_over_eidata": round3(ei_b7_ns / fh_b7_ns),
        }),
    );

    report.insert("construction".into(), J::Object(construction));

    // ---- Limits / API capabilities probes ----
    let mut limits = serde_json::Map::new();
    let fi_size = std::mem::size_of::<fh_data::Error>();
    let ei_size = std::mem::size_of::<eidata::Error>();
    limits.insert(
        "error_size_bytes".into(),
        json!({"fh_data": fi_size, "eidata": ei_size}),
    );
    limits.insert(
        "max_depth".into(),
        json!({"fh_data": 128, "eidata": eidata::MAX_DEPTH}),
    );
    // fh_data depth 128 ok, 129 rejected.
    let fh_depth = (|| -> Result<(), fh_data::Error> {
        let mut b = FhBuilder::new();
        for _ in 0..129 {
            b.begin_array()?;
        }
        Ok(())
    })();
    let fh_depth128 = (|| -> Result<(), fh_data::Error> {
        let mut b = FhBuilder::new();
        for _ in 0..128 {
            b.begin_array()?;
        }
        b.null()?;
        for _ in 0..128 {
            b.end_array()?;
        }
        b.finish()?;
        Ok(())
    })();
    limits.insert(
        "fh_data_builder_depth_128".into(),
        json!({"ok": fh_depth128.is_ok(), "error": fh_depth128.err().map(|e| format!("{:?}", e.code()))}),
    );
    limits.insert(
        "fh_data_builder_depth_129".into(),
        json!({"ok": fh_depth.is_ok(), "error": fh_depth.err().map(|e| format!("{:?}", e.code()))}),
    );
    let ei_depth = |containers: usize| -> bool {
        let mut b = eidata::DocBuilder::array();
        for _ in 1..containers {
            b.begin_array();
        }
        b.int(1);
        b.finish().is_ok()
    };
    limits.insert(
        "eidata_builder_depth_probe".into(),
        json!({
            "max_depth_const": eidata::MAX_DEPTH,
            "containers_512_ok": ei_depth(512),
            "containers_513_ok": ei_depth(513),
        }),
    );
    // deep_200.json: eidata parse ok, fh_data conversion fails depth limit.
    let deep_src = std::fs::read(corpus_dir.join("deep_200.json")).unwrap();
    let deep_ei = eidata::Doc::parse_bytes(&deep_src).unwrap();
    let deep_fh = eidata_to_fh(&deep_ei);
    limits.insert(
        "deep_200_json".into(),
        json!({
            "eidata_parse_ok": true,
            "eidata_nodes": count_ei(deep_ei.root()),
            "fh_data_supported": deep_fh.is_ok(),
            "fh_data_error": deep_fh.err().map(|e| format!("{:?}", e.code())),
        }),
    );
    // Non-UTF-8 keys: fh_data supports raw byte keys; eidata lookup is str-only.
    let mut fh_raw = FhBuilder::new();
    fh_raw.begin_object().unwrap();
    fh_raw.key([0xffu8]).unwrap();
    fh_raw.int(1).unwrap();
    fh_raw.end_object().unwrap();
    let fh_raw_doc = fh_raw.finish().unwrap();
    limits.insert(
        "raw_non_utf8_key_lookup".into(),
        json!({
            "fh_data_get_key_bytes": fh_raw_doc.root().get_key([0xffu8]).and_then(|n| n.as_i64()),
            "eidata_lookup_api": "get_key(&str) only; entries() exposes raw key bytes",
        }),
    );
    report.insert("limits_and_api".into(), J::Object(limits));

    // ---- JSON output ----
    let json_text = serde_json::to_string_pretty(&J::Object(report)).unwrap();
    if let Some(parent) = std::path::Path::new(&out_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out_path, &json_text).unwrap();
    println!("{}", json_text);
}
