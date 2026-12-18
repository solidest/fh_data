//! Format adapter benchmark (JSON / TOML / MessagePack).
//!
//! Kept separate from the core FhBin benchmark: run with
//! `cargo bench --bench formats_bench`. Fixed deterministic corpora cover
//! typical config, array-dense, object-dense, string-dense and small docs;
//! parse/generate latency, throughput, allocation counts and bytes are
//! recorded to `bench/results/formats_latest.json`.

use fh_data::*;
use serde_json::{json, Value as JsonValue};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Allocation counting
// ---------------------------------------------------------------------------

struct CountingAlloc;
static TRACK: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
        }
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_alloc<F: FnMut()>(mut f: F) -> (u64, u64) {
    f(); // warmup
    ALLOC_COUNT.store(0, Ordering::Relaxed);
    ALLOC_BYTES.store(0, Ordering::Relaxed);
    TRACK.store(true, Ordering::Relaxed);
    f();
    TRACK.store(false, Ordering::Relaxed);
    (
        ALLOC_COUNT.load(Ordering::Relaxed),
        ALLOC_BYTES.load(Ordering::Relaxed),
    )
}

// ---------------------------------------------------------------------------
// Timing helpers
// ---------------------------------------------------------------------------

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    samples[samples.len() / 2]
}

fn bench_ns_per_call<F: FnMut()>(mut f: F, samples: usize, target_sample_ns: u128) -> f64 {
    for _ in 0..3 {
        f();
    }
    let t = Instant::now();
    f();
    let one = t.elapsed().as_nanos().max(1);
    let iters = ((target_sample_ns / one) as usize).clamp(1, 2_000_000);
    let mut results = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t = Instant::now();
        for _ in 0..iters {
            f();
        }
        let elapsed = t.elapsed().as_nanos() as f64;
        results.push(elapsed / (iters as f64));
    }
    median(results)
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn throughput_gb_s(bytes: usize, ns: f64) -> f64 {
    if ns <= 0.0 {
        0.0
    } else {
        bytes as f64 / ns
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

// ---------------------------------------------------------------------------
// Fixed deterministic corpora
// ---------------------------------------------------------------------------

/// Small representative configuration document.
fn corpus_small() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"ok").unwrap();
    b.bool(true).unwrap();
    b.key(b"id").unwrap();
    b.int(42).unwrap();
    b.key(b"name").unwrap();
    b.str("sensor-7").unwrap();
    b.key(b"temp").unwrap();
    b.dec(23.5).unwrap();
    b.key(b"tags").unwrap();
    b.begin_array().unwrap();
    b.str("lab").unwrap();
    b.str("north").unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

/// Typical nested configuration document with tables and arrays of tables.
fn corpus_config() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"name").unwrap();
    b.str("telemetry-gateway").unwrap();
    b.key(b"version").unwrap();
    b.int(3).unwrap();
    b.key(b"debug").unwrap();
    b.bool(false).unwrap();
    b.key(b"sample_rate").unwrap();
    b.dec(0.25).unwrap();
    b.key(b"limits").unwrap();
    b.begin_object().unwrap();
    b.key(b"max_connections").unwrap();
    b.int(128).unwrap();
    b.key(b"timeout_ms").unwrap();
    b.int(1500).unwrap();
    b.key(b"retry").unwrap();
    b.begin_object().unwrap();
    b.key(b"enabled").unwrap();
    b.bool(true).unwrap();
    b.key(b"backoff").unwrap();
    b.begin_array().unwrap();
    for v in [100, 250, 500, 1000] {
        b.int(v).unwrap();
    }
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    b.key(b"endpoints").unwrap();
    b.begin_array().unwrap();
    for i in 0..12 {
        b.begin_object().unwrap();
        b.key(b"host").unwrap();
        let host = format!("10.0.{}.{}", i / 4, 10 + i);
        b.str(&host).unwrap();
        b.key(b"port").unwrap();
        b.int(8000 + i as i64).unwrap();
        b.key(b"tls").unwrap();
        b.bool(i % 2 == 0).unwrap();
        b.key(b"weight").unwrap();
        b.dec(1.0 + i as f64 * 0.125).unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    b.key(b"notes").unwrap();
    b.str("primary telemetry gateway for the lab cluster")
        .unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

/// Array-dense document: 2000 integers in one array.
fn corpus_array_dense() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"values").unwrap();
    b.begin_array().unwrap();
    for i in 0..2000i64 {
        b.int(i * 7 - 7000).unwrap();
    }
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

/// Object-dense document: 500 members, preserving insertion order.
fn corpus_object_dense() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..500u32 {
        let key = format!("field_{i:04}");
        b.key(key.as_bytes()).unwrap();
        if i % 3 == 0 {
            b.int(i as i64 * 11).unwrap();
        } else {
            let s = format!("value-{i:04}");
            b.str(&s).unwrap();
        }
    }
    b.end_object().unwrap();
    b.finish().unwrap()
}

/// String-dense document: 100 medium strings with unicode and escapes.
fn corpus_string_dense() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"items").unwrap();
    b.begin_array().unwrap();
    for i in 0..100u32 {
        let s = format!(
            "device-{i:03}-payload-αβγ-0123456789abcdefghijklmnopqrstuvwxyz-\"quoted\"-line{}",
            i % 7
        );
        b.str(&s).unwrap();
    }
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn corpora() -> Vec<(&'static str, Doc<'static>)> {
    vec![
        ("small_doc", corpus_small()),
        ("config", corpus_config()),
        ("array_dense", corpus_array_dense()),
        ("object_dense", corpus_object_dense()),
        ("string_dense", corpus_string_dense()),
    ]
}

// ---------------------------------------------------------------------------
// Comparison library conversions (same style as msgpack_compare)
// ---------------------------------------------------------------------------

fn to_serde_json_value(node: NodeView<'_>) -> JsonValue {
    match node.tag() {
        ValueTag::Null => JsonValue::Null,
        ValueTag::Bool => JsonValue::Bool(node.as_bool().unwrap_or(false)),
        ValueTag::Int => JsonValue::from(node.as_i64().unwrap_or(0)),
        ValueTag::Dec => JsonValue::from(node.as_f64().unwrap_or(0.0)),
        ValueTag::Text => JsonValue::String(node.as_str().unwrap_or("").to_string()),
        ValueTag::Bin => {
            JsonValue::String(String::from_utf8_lossy(node.as_bytes().unwrap_or(&[])).into_owned())
        }
        ValueTag::Array => JsonValue::Array(node.iter().map(to_serde_json_value).collect()),
        ValueTag::Object => JsonValue::Object(
            node.entries()
                .map(|(k, v)| {
                    (
                        String::from_utf8_lossy(k).into_owned(),
                        to_serde_json_value(v),
                    )
                })
                .collect(),
        ),
    }
}

fn to_rmpv_value(node: NodeView<'_>) -> rmpv::Value {
    match node.tag() {
        ValueTag::Null => rmpv::Value::Nil,
        ValueTag::Bool => rmpv::Value::Boolean(node.as_bool().unwrap_or(false)),
        ValueTag::Int => rmpv::Value::Integer(node.as_i64().unwrap_or(0).into()),
        ValueTag::Dec => rmpv::Value::F64(node.as_f64().unwrap_or(0.0)),
        ValueTag::Text => rmpv::Value::String(node.as_str().unwrap_or("").to_string().into()),
        ValueTag::Bin => rmpv::Value::Binary(node.as_bytes().unwrap_or(&[]).to_vec()),
        ValueTag::Array => rmpv::Value::Array(node.iter().map(to_rmpv_value).collect()),
        ValueTag::Object => rmpv::Value::Map(
            node.entries()
                .map(|(k, v)| {
                    (
                        rmpv::Value::String(String::from_utf8_lossy(k).into_owned().into()),
                        to_rmpv_value(v),
                    )
                })
                .collect(),
        ),
    }
}

fn to_zerompk_value(node: NodeView<'_>) -> zerompk::Value<'static> {
    use std::borrow::Cow;
    match node.tag() {
        ValueTag::Null => zerompk::Value::Nil,
        ValueTag::Bool => zerompk::Value::Boolean(node.as_bool().unwrap_or(false)),
        ValueTag::Int => {
            let v = node.as_i64().unwrap_or(0);
            if v >= 0 {
                zerompk::Value::Unsigned(v as u64)
            } else {
                zerompk::Value::Signed(v)
            }
        }
        ValueTag::Dec => zerompk::Value::Float64(node.as_f64().unwrap_or(0.0)),
        ValueTag::Text => {
            zerompk::Value::String(Cow::Owned(node.as_str().unwrap_or("").to_string()))
        }
        ValueTag::Bin => {
            zerompk::Value::Binary(Cow::Owned(node.as_bytes().unwrap_or(&[]).to_vec()))
        }
        ValueTag::Array => zerompk::Value::Array(node.iter().map(to_zerompk_value).collect()),
        ValueTag::Object => zerompk::Value::Map(
            node.entries()
                .map(|(k, v)| {
                    (
                        zerompk::Value::String(Cow::Owned(String::from_utf8_lossy(k).into_owned())),
                        to_zerompk_value(v),
                    )
                })
                .collect(),
        ),
    }
}

// ---------------------------------------------------------------------------
// Per-corpus benchmark
// ---------------------------------------------------------------------------

fn metric(ns: f64, input_bytes: usize, allocs: (u64, u64)) -> JsonValue {
    json!({
        "ns_per_call": round3(ns),
        "throughput_gb_s": round3(throughput_gb_s(input_bytes, ns)),
        "allocations": allocs.0,
        "allocated_bytes": allocs.1,
    })
}

fn bench_json(name: &str, doc: &Doc<'static>) -> JsonValue {
    let input = doc.to_json_string().unwrap();
    let bytes = input.as_bytes();
    let parsed = Doc::from_json(&input).unwrap();
    assert!(parsed == *doc, "json corpus mismatch: {name}");

    let parse_ns = bench_ns_per_call(
        || {
            let d = Doc::from_json(&input).unwrap();
            black_box(d.node_count());
        },
        7,
        20_000_000,
    );
    let parse_alloc = measure_alloc(|| {
        let d = Doc::from_json(&input).unwrap();
        black_box(d.node_count());
    });
    let gen_ns = bench_ns_per_call(
        || {
            let s = doc.to_json_string().unwrap();
            black_box(s.len());
        },
        7,
        20_000_000,
    );
    let gen_alloc = measure_alloc(|| {
        let s = doc.to_json_string().unwrap();
        black_box(s.len());
    });

    let value: JsonValue = serde_json::from_str(&input).unwrap();
    let base_parse_ns = bench_ns_per_call(
        || {
            let v: JsonValue = serde_json::from_str(&input).unwrap();
            black_box(v);
        },
        7,
        20_000_000,
    );
    let base_gen_ns = bench_ns_per_call(
        || {
            let s = serde_json::to_string(&value).unwrap();
            black_box(s.len());
        },
        7,
        20_000_000,
    );
    let base_parse_alloc = measure_alloc(|| {
        let v: JsonValue = serde_json::from_str(&input).unwrap();
        black_box(v);
    });
    let base_gen_alloc = measure_alloc(|| {
        let s = serde_json::to_string(&value).unwrap();
        black_box(s.len());
    });

    json!({
        "input_bytes": bytes.len(),
        "input_fnv1a64": format!("{:016x}", fnv1a(bytes)),
        "doc_nodes": doc.node_count(),
        "parse": metric(parse_ns, bytes.len(), parse_alloc),
        "generate": metric(gen_ns, bytes.len(), gen_alloc),
        "baseline_serde_json": {
            "parse": metric(base_parse_ns, bytes.len(), base_parse_alloc),
            "generate": metric(base_gen_ns, bytes.len(), base_gen_alloc),
        }
    })
}

fn bench_toml(name: &str, doc: &Doc<'static>) -> JsonValue {
    let input = doc.to_toml_string().unwrap();
    let bytes = input.as_bytes();
    let parsed = Doc::from_toml(&input).unwrap();
    assert!(parsed == *doc, "toml corpus mismatch: {name}");

    let parse_ns = bench_ns_per_call(
        || {
            let d = Doc::from_toml(&input).unwrap();
            black_box(d.node_count());
        },
        7,
        20_000_000,
    );
    let parse_alloc = measure_alloc(|| {
        let d = Doc::from_toml(&input).unwrap();
        black_box(d.node_count());
    });
    let gen_ns = bench_ns_per_call(
        || {
            let s = doc.to_toml_string().unwrap();
            black_box(s.len());
        },
        7,
        20_000_000,
    );
    let gen_alloc = measure_alloc(|| {
        let s = doc.to_toml_string().unwrap();
        black_box(s.len());
    });

    json!({
        "input_bytes": bytes.len(),
        "input_fnv1a64": format!("{:016x}", fnv1a(bytes)),
        "doc_nodes": doc.node_count(),
        "parse": metric(parse_ns, bytes.len(), parse_alloc),
        "generate": metric(gen_ns, bytes.len(), gen_alloc),
    })
}

fn bench_msgpack(name: &str, doc: &Doc<'static>) -> JsonValue {
    let input = doc.to_msgpack_vec().unwrap();
    let bytes = input.as_slice();
    let parsed = Doc::from_msgpack(bytes).unwrap();
    assert!(parsed == *doc, "msgpack corpus mismatch: {name}");

    let parse_ns = bench_ns_per_call(
        || {
            let d = Doc::from_msgpack(bytes).unwrap();
            black_box(d.node_count());
        },
        7,
        20_000_000,
    );
    let parse_alloc = measure_alloc(|| {
        let d = Doc::from_msgpack(bytes).unwrap();
        black_box(d.node_count());
    });
    let gen_ns = bench_ns_per_call(
        || {
            let v = doc.to_msgpack_vec().unwrap();
            black_box(v.len());
        },
        7,
        20_000_000,
    );
    let gen_alloc = measure_alloc(|| {
        let v = doc.to_msgpack_vec().unwrap();
        black_box(v.len());
    });

    // Mainstream MessagePack baselines: best of rmp-serde/rmpv/zerompk.
    let rmp_serde_val: JsonValue = rmp_serde::from_slice(bytes).unwrap();
    let rmp_serde_bytes = rmp_serde::to_vec(&rmp_serde_val).unwrap();
    let rmpv_val = to_rmpv_value(doc.root());
    let mut rmpv_bytes = Vec::new();
    rmpv::encode::write_value(&mut rmpv_bytes, &rmpv_val).unwrap();
    let zerompk_val = to_zerompk_value(doc.root());
    let zerompk_bytes = zerompk::to_msgpack_vec(&zerompk_val).unwrap();
    let zerompk_borrowed: zerompk::Value<'_> = zerompk::from_msgpack(bytes).unwrap();
    let _ = (
        &rmp_serde_bytes,
        &rmpv_bytes,
        &zerompk_bytes,
        &zerompk_borrowed,
    );

    let rmp_serde_dec = bench_ns_per_call(
        || {
            let v: JsonValue = rmp_serde::from_slice(bytes).unwrap();
            black_box(v);
        },
        7,
        20_000_000,
    );
    let rmpv_dec = bench_ns_per_call(
        || {
            let mut slice: &[u8] = bytes;
            let v = rmpv::decode::read_value(&mut slice).unwrap();
            black_box(v);
        },
        7,
        20_000_000,
    );
    let zerompk_dec = bench_ns_per_call(
        || {
            let v: zerompk::Value<'_> = zerompk::from_msgpack(bytes).unwrap();
            black_box(v);
        },
        7,
        20_000_000,
    );
    let rmp_serde_enc = bench_ns_per_call(
        || {
            let v = rmp_serde::to_vec(&rmp_serde_val).unwrap();
            black_box(v.len());
        },
        7,
        20_000_000,
    );
    let rmpv_enc = bench_ns_per_call(
        || {
            let mut buf = Vec::new();
            rmpv::encode::write_value(&mut buf, &rmpv_val).unwrap();
            black_box(buf.len());
        },
        7,
        20_000_000,
    );
    let zerompk_enc = bench_ns_per_call(
        || {
            let v = zerompk::to_msgpack_vec(&zerompk_val).unwrap();
            black_box(v.len());
        },
        7,
        20_000_000,
    );
    let best_dec = rmp_serde_dec.min(rmpv_dec).min(zerompk_dec);
    let best_enc = rmp_serde_enc.min(rmpv_enc).min(zerompk_enc);

    // Keep conversions used so the compiler cannot drop them.
    let _ = (&parsed, &to_serde_json_value(doc.root()));

    json!({
        "input_bytes": bytes.len(),
        "input_fnv1a64": format!("{:016x}", fnv1a(bytes)),
        "doc_nodes": doc.node_count(),
        "parse": metric(parse_ns, bytes.len(), parse_alloc),
        "generate": metric(gen_ns, bytes.len(), gen_alloc),
        "baseline_best_of_three": {
            "parse": {
                "best_ns_per_call": round3(best_dec),
                "throughput_gb_s": round3(throughput_gb_s(bytes.len(), best_dec)),
                "rmp_serde_ns": round3(rmp_serde_dec),
                "rmpv_ns": round3(rmpv_dec),
                "zerompk_ns": round3(zerompk_dec),
            },
            "generate": {
                "best_ns_per_call": round3(best_enc),
                "throughput_gb_s": round3(throughput_gb_s(bytes.len(), best_enc)),
                "rmp_serde_ns": round3(rmp_serde_enc),
                "rmpv_ns": round3(rmpv_enc),
                "zerompk_ns": round3(zerompk_enc),
            }
        }
    })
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
    let lock = include_str!("../Cargo.lock");
    let version = |name: &str| -> Option<String> {
        let needle = format!("name = \"{name}\"\nversion = \"");
        let start = lock.find(&needle)? + needle.len();
        let end = lock[start..].find('"')? + start;
        Some(lock[start..end].to_string())
    };
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "uname": cmd("uname", &["-a"]),
        "cpu": cmd("sysctl", &["-n", "machdep.cpu.brand_string"]),
        "rustc": cmd("rustc", &["--version"]),
        "cargo": cmd("cargo", &["--version"]),
        "profile": "bench/release: opt-level=3, lto=\"thin\", codegen-units=1",
        "threads": "single-threaded",
        "sampling": "7 samples, median; throughput uses serialized input bytes",
        "versions": {
            "fh_data": env!("CARGO_PKG_VERSION"),
            "serde_json": version("serde_json"),
            "rmp-serde": version("rmp-serde"),
            "rmpv": version("rmpv"),
            "zerompk": version("zerompk"),
            "toml_edit": version("toml_edit"),
        }
    })
}

fn main() {
    // CPU warmup.
    let mut warm = 0u64;
    for i in 0..20_000_000u64 {
        warm = warm.wrapping_add(i.wrapping_mul(2654435761));
    }
    black_box(warm);

    let docs = corpora();
    let mut json_section = serde_json::Map::new();
    let mut toml_section = serde_json::Map::new();
    let mut msgpack_section = serde_json::Map::new();
    for (name, doc) in &docs {
        eprintln!("json/{name} ...");
        json_section.insert((*name).to_string(), bench_json(name, doc));
        eprintln!("toml/{name} ...");
        toml_section.insert((*name).to_string(), bench_toml(name, doc));
        eprintln!("msgpack/{name} ...");
        msgpack_section.insert((*name).to_string(), bench_msgpack(name, doc));
    }

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let root = json!({
        "report": "fh_data format adapter benchmark",
        "timestamp_unix": timestamp,
        "environment": env_info(),
        "corpora": {
            "small_doc": "3-member object with scalar and small array values",
            "config": "nested config with sub-tables and 12-element array of objects",
            "array_dense": "single array of 2000 integers",
            "object_dense": "single object with 500 ordered members",
            "string_dense": "array of 100 medium strings with unicode and escapes",
        },
        "formats": {
            "json": json_section,
            "toml": toml_section,
            "msgpack": msgpack_section,
        }
    });
    let _ = std::fs::create_dir_all("bench/results");
    let path = "bench/results/formats_latest.json";
    std::fs::write(path, serde_json::to_string_pretty(&root).unwrap()).unwrap();
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "path": path,
            "timestamp_unix": timestamp,
            "formats": {
                "json": root["formats"]["json"],
                "toml": root["formats"]["toml"],
                "msgpack": root["formats"]["msgpack"],
            }
        }))
        .unwrap()
    );
}
