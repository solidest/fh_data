use fh_data::*;
use serde_json::{json, Value as JsonValue};
use std::hint::black_box;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    samples[samples.len() / 2]
}

/// Measures the median nanoseconds per call of `f`.
fn bench_ns_per_call<F: FnMut()>(mut f: F, samples: usize, target_sample_ns: u128) -> f64 {
    for _ in 0..3 {
        f();
    }
    let t = Instant::now();
    f();
    let one = t.elapsed().as_nanos().max(1);
    let iters = ((target_sample_ns / one) as usize).clamp(1, 5_000_000);
    let mut results = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t = Instant::now();
        for _ in 0..iters {
            f();
        }
        let elapsed = t.elapsed().as_nanos() as f64;
        results.push(elapsed / iters as f64);
    }
    median(results)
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

fn build_small_object_mut() -> DocMut {
    let mut m = DocMut::empty_object();
    m.insert(0, b"id", Value::Int(42)).unwrap();
    m.insert(0, b"active", Value::Bool(true)).unwrap();
    m.insert(0, b"value", Value::Dec(3.5)).unwrap();
    m.insert(0, b"count", Value::Int(7)).unwrap();
    m.insert(0, b"level", Value::Int(2)).unwrap();
    m
}

fn fill_small_object_builder(b: &mut DocBuilder<'static>) {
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
        "uname": cmd("uname", &["-a"]),
        "cpu": cmd("sysctl", &["-n", "machdep.cpu.brand_string"]),
        "memory_bytes": cmd("sysctl", &["-n", "hw.memsize"])
            .and_then(|s| s.parse::<u64>().ok()),
        "rustc": cmd("rustc", &["--version"]),
        "cargo": cmd("cargo", &["--version"]),
        "profile": "bench/release: opt-level=3, lto=\"thin\", codegen-units=1",
        "threads": "single-threaded",
        "fh_data_version": env!("CARGO_PKG_VERSION"),
    })
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn merge_into_latest(section: &str, value: JsonValue) {
    let path = "bench/results/latest.json";
    let mut root: JsonValue = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = root.as_object_mut() {
        obj.insert(section.to_string(), value);
    } else {
        root = json!({ section: value });
    }
    let _ = std::fs::create_dir_all("bench/results");
    std::fs::write(path, serde_json::to_string_pretty(&root).unwrap()).unwrap();
}

fn main() {
    // Warm up the CPU frequency governor before timing any metric.
    {
        let start = Instant::now();
        let mut x = 1u64;
        while start.elapsed().as_millis() < 300 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            black_box(x);
        }
    }
    let typical = build_typical();
    let typical_nodes = typical.node_count();
    let typical_bytes = typical.encode_fhbin().unwrap().len();
    let bytes = typical.encode_fhbin().unwrap();

    // ---- FhBin encode ----
    let encode_fresh_ns = bench_ns_per_call(
        || {
            let v = typical.encode_fhbin().unwrap();
            black_box(v.len());
        },
        7,
        5_000_000,
    );
    let mut out = Vec::new();
    let encode_reuse_ns = bench_ns_per_call(
        || {
            typical.encode_fhbin_into(&mut out).unwrap();
            black_box(out.len());
        },
        7,
        5_000_000,
    );

    // ---- FhBin decode ----
    let decode_ns = bench_ns_per_call(
        || {
            let d = decode(&bytes).unwrap();
            black_box(&d);
        },
        7,
        5_000_000,
    );

    // ---- Object key lookup: 8 members ----
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    let keys8: Vec<&[u8]> = vec![
        b"alpha", b"bravo", b"charlie", b"delta", b"echo", b"foxtrot", b"golf", b"hotel",
    ];
    for (i, k) in keys8.iter().enumerate() {
        b.key(k).unwrap();
        b.int(i as i64).unwrap();
    }
    b.end_object().unwrap();
    let obj8 = b.finish().unwrap();
    let root8 = obj8.root();
    let mut idx = 0usize;
    let lookup8_ns = bench_ns_per_call(
        || {
            let k = keys8[idx & 7];
            idx = idx.wrapping_add(1);
            black_box(root8.get_key(k));
        },
        7,
        5_000_000,
    );

    // ---- Object key lookup: large object + built index ----
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    let mut wide_keys: Vec<Vec<u8>> = Vec::with_capacity(1024);
    for i in 0..1024 {
        let k = format!("wide_key_{i:04}").into_bytes();
        b.key(&k).unwrap();
        b.int(i as i64).unwrap();
        wide_keys.push(k);
    }
    b.end_object().unwrap();
    let wide = b.finish().unwrap();
    let wide_idx = wide.object_index(0).unwrap();
    let mut widx = 0usize;
    let lookup_large_ns = bench_ns_per_call(
        || {
            let k = &wide_keys[widx & 1023];
            widx = widx.wrapping_add(1);
            black_box(wide_idx.get(k));
        },
        7,
        5_000_000,
    );

    // ---- Sequential traversal ----
    let traverse_ns = bench_ns_per_call(
        || {
            let mut acc = 0u64;
            for n in typical.iter_nodes() {
                acc = acc.wrapping_add(n.id() as u64);
            }
            black_box(acc);
        },
        7,
        5_000_000,
    );

    // ---- Subtree skip ----
    let record0 = typical.root().get_index(0).unwrap();
    let subtree_skip_ns = bench_ns_per_call(
        || {
            black_box(record0.subtree_end());
        },
        7,
        5_000_000,
    );

    // ---- Scalar get ----
    let scalar_node = record0.get_key(b"id").unwrap();
    let scalar_get_ns = bench_ns_per_call(
        || {
            black_box(scalar_node.as_i64());
        },
        7,
        5_000_000,
    );

    // ---- Small array random access (i <= 8) ----
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..16 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    let small_arr_doc = b.finish().unwrap();
    let small_arr = small_arr_doc.root();
    let mut aidx = 0usize;
    let small_array_ns = bench_ns_per_call(
        || {
            let i = aidx & 7;
            aidx = aidx.wrapping_add(1);
            black_box(small_arr.get_index(i));
        },
        7,
        5_000_000,
    );

    // ---- DocMut construction: typical small object ----
    let docmut_ns = bench_ns_per_call(
        || {
            let m = build_small_object_mut();
            black_box(&m);
        },
        7,
        5_000_000,
    );

    // ---- DocBuilder construction: new ----
    let builder_new_ns = bench_ns_per_call(
        || {
            let mut b = DocBuilder::new();
            fill_small_object_builder(&mut b);
            let d = b.finish().unwrap();
            black_box(&d);
        },
        7,
        5_000_000,
    );

    // ---- DocBuilder construction: recycled ----
    let mut b = DocBuilder::new();
    fill_small_object_builder(&mut b);
    let mut held = Some(b.finish().unwrap());
    let builder_reuse_ns = bench_ns_per_call(
        || {
            let d = held.take().unwrap();
            b.recycle(d);
            fill_small_object_builder(&mut b);
            let nd = b.finish().unwrap();
            black_box(&nd);
            held = Some(nd);
        },
        7,
        5_000_000,
    );

    // ---- Wide object batch edit (5000 sequential inserts) ----
    let batch_keys: Vec<Vec<u8>> = (0..5000)
        .map(|i| format!("batch_key_{i:05}").into_bytes())
        .collect();
    let batch_ns = bench_ns_per_call(
        || {
            let mut m = DocMut::empty_object();
            for (i, k) in batch_keys.iter().enumerate() {
                m.insert(0, k, i as i64).unwrap();
            }
            black_box(&m);
        },
        7,
        5_000_000,
    );
    let batch_members_per_s = 5000.0 / batch_ns * 1000.0;

    let encode_gbs = typical_bytes as f64 / encode_fresh_ns; // bytes/ns == GB/s
    let encode_reuse_gbs = typical_bytes as f64 / encode_reuse_ns;
    let decode_mnodes = typical_nodes as f64 / decode_ns * 1000.0;
    let decode_gbs = typical_bytes as f64 / decode_ns;
    let traverse_mnodes = typical_nodes as f64 / traverse_ns * 1000.0;
    let docmut_mobjects = 1000.0 / docmut_ns;
    let builder_new_mobjects = 1000.0 / builder_new_ns;
    let builder_reuse_mobjects = 1000.0 / builder_reuse_ns;

    let metrics = json!({
        "fhbin_encode_gbs": {
            "value": round3(encode_gbs),
            "pass_line": 1.0,
            "goal": 2.0,
            "pass": encode_gbs >= 1.0,
            "reuse_gbs": round3(encode_reuse_gbs),
            "reuse_ns_per_call": round3(encode_reuse_ns)
        },
        "fhbin_decode_mnodes_per_s": {
            "value": round3(decode_mnodes),
            "pass_line": 200.0,
            "goal": 250.0,
            "pass": decode_mnodes >= 200.0 && decode_gbs >= 2.4,
            "decode_gbs": round3(decode_gbs),
            "decode_gbs_pass_line": 2.4,
            "ns_per_decode": round3(decode_ns)
        },
        "key_lookup_8_ns": {
            "value": round3(lookup8_ns),
            "pass_line": 25.0,
            "goal": 12.0,
            "pass": lookup8_ns <= 25.0
        },
        "key_lookup_large_indexed_ns": {
            "value": round3(lookup_large_ns),
            "pass_line": 80.0,
            "goal": 40.0,
            "pass": lookup_large_ns <= 80.0
        },
        "sequential_traversal_mnodes_per_s": {
            "value": round3(traverse_mnodes),
            "pass_line": 150.0,
            "pass": traverse_mnodes >= 150.0
        },
        "subtree_skip_ns": {
            "value": round3(subtree_skip_ns),
            "pass_line": 10.0,
            "goal": 5.0,
            "pass": subtree_skip_ns <= 10.0
        },
        "scalar_get_ns": {
            "value": round3(scalar_get_ns),
            "pass_line": 2.0,
            "goal": 1.0,
            "pass": scalar_get_ns <= 2.0
        },
        "small_array_random_access_ns": {
            "value": round3(small_array_ns),
            "pass_line": 15.0,
            "goal": 8.0,
            "pass": small_array_ns <= 15.0
        },
        "docmut_construct_mobjects_per_s": {
            "value": round3(docmut_mobjects),
            "pass_line": 10.0,
            "goal": 15.0,
            "pass": docmut_mobjects >= 10.0
        },
        "docbuilder_new_mobjects_per_s": {
            "value": round3(builder_new_mobjects),
            "pass_line": 10.0,
            "goal": 15.0,
            "pass": builder_new_mobjects >= 10.0
        },
        "docbuilder_reuse_mobjects_per_s": {
            "value": round3(builder_reuse_mobjects),
            "pass_line": 15.0,
            "goal": 25.0,
            "pass": builder_reuse_mobjects >= 15.0
        },
        "wide_object_batch_insert_5000": {
            "ns_per_batch": round3(batch_ns),
            "members_per_s_millions": round3(batch_members_per_s)
        }
    });

    let report = json!({
        "generated_unix_secs": SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(),
        "environment": env_info(),
        "method": "single-threaded release bench, 7 samples, median; fixed corpora",
        "reproduce": "cargo bench",
        "corpora": {
            "typical_nodes": typical_nodes,
            "typical_bytes": typical_bytes,
            "typical_bytes_per_node": round3(typical_bytes as f64 / typical_nodes as f64),
            "wide_object_members": 1024,
            "small_object_members": 5,
        },
        "metrics": metrics,
    });

    merge_into_latest("fh_data_bench", report.clone());
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
