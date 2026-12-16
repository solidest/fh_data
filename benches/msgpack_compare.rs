use fh_data::*;
use serde::ser::{self, Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::{json, Value as JsonValue};
use std::hint::black_box;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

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
        "memory_bytes": cmd("sysctl", &["-n", "hw.memsize"])
            .and_then(|s| s.parse::<u64>().ok()),
        "rustc": cmd("rustc", &["--version"]),
        "cargo": cmd("cargo", &["--version"]),
        "profile": "bench/release: opt-level=3, lto=\"thin\", codegen-units=1",
        "threads": "single-threaded",
        "versions": {
            "fh_data": env!("CARGO_PKG_VERSION"),
            "rmp-serde": version("rmp-serde"),
            "rmpv": version("rmpv"),
            "zerompk": version("zerompk"),
            "rmp": version("rmp"),
            "serde_json": version("serde_json"),
            "serde": version("serde"),
        }
    })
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

// ---------------------------------------------------------------------------
// Corpora (built once and shared by all libraries)
// ---------------------------------------------------------------------------

fn build_typical_config() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..200u32 {
        b.begin_object().unwrap();
        b.key(b"id").unwrap();
        b.int(i as i64).unwrap();
        b.key(b"name").unwrap();
        let name = format!("device-{i:05}-configuration");
        b.str(&name).unwrap();
        b.key(b"value").unwrap();
        b.dec(20.0 + (i as f64) * 0.25).unwrap();
        b.key(b"enabled").unwrap();
        b.bool(i % 2 == 0).unwrap();
        b.key(b"tags").unwrap();
        b.begin_array().unwrap();
        b.str("sensor").unwrap();
        b.str("telemetry").unwrap();
        b.end_array().unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn build_repeated_keys() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..300i64 {
        b.begin_object().unwrap();
        b.key(b"device_identifier").unwrap();
        b.int(i).unwrap();
        b.key(b"sensor_measurement").unwrap();
        b.int(1000 + i).unwrap();
        b.key(b"measurement_units").unwrap();
        b.str("celsius").unwrap();
        b.key(b"status_flag").unwrap();
        b.bool(i % 2 == 0).unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn build_string_dense() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..500u32 {
        let s = format!(
            "string-payload-{i:04}-lorem-ipsum-dolor-sit-amet-variable-length-{}",
            "x".repeat((i % 7) as usize)
        );
        b.str(&s).unwrap();
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn build_numeric_dense() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..500i64 {
        if i % 5 == 0 {
            b.dec((i as f64) * 0.125 + 0.5).unwrap();
        } else {
            b.int(i * 3 - 250).unwrap();
        }
    }
    b.end_array().unwrap();
    b.finish().unwrap()
}

fn build_wide_object() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..1024u32 {
        let key = format!("wide_object_member_key_{i:04}");
        b.key(key.as_bytes()).unwrap();
        b.int(i as i64).unwrap();
    }
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn build_deep_nested() -> Doc<'static> {
    let mut b = DocBuilder::new();
    for _ in 0..100 {
        b.begin_array().unwrap();
    }
    b.begin_object().unwrap();
    b.key(b"leaf").unwrap();
    b.int(1).unwrap();
    b.end_object().unwrap();
    for _ in 0..100 {
        b.end_array().unwrap();
    }
    b.finish().unwrap()
}

fn build_small_doc() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"id").unwrap();
    b.int(42).unwrap();
    b.key(b"active").unwrap();
    b.bool(true).unwrap();
    b.key(b"value").unwrap();
    b.dec(3.5).unwrap();
    b.key(b"name").unwrap();
    b.str("small").unwrap();
    b.key(b"count").unwrap();
    b.int(7).unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn logical_bytes(node: NodeView<'_>) -> u64 {
    match node.tag() {
        ValueTag::Null | ValueTag::Bool => 1,
        ValueTag::Int | ValueTag::Dec => 8,
        ValueTag::Text | ValueTag::Bin => node.len() as u64,
        ValueTag::Array => node.iter().map(logical_bytes).sum(),
        ValueTag::Object => node
            .entries()
            .map(|(k, v)| k.len() as u64 + logical_bytes(v))
            .sum(),
    }
}

fn to_json_value(node: NodeView<'_>) -> JsonValue {
    match node.tag() {
        ValueTag::Null => JsonValue::Null,
        ValueTag::Bool => JsonValue::Bool(node.as_bool().unwrap_or(false)),
        ValueTag::Int => JsonValue::Number(node.as_i64().unwrap_or(0).into()),
        ValueTag::Dec => node
            .as_f64()
            .and_then(serde_json::Number::from_f64)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null),
        ValueTag::Text => JsonValue::String(node.as_str().unwrap_or("").to_string()),
        ValueTag::Bin => JsonValue::Array(
            node.as_bytes()
                .unwrap_or(&[])
                .iter()
                .map(|b| JsonValue::Number((*b as u64).into()))
                .collect(),
        ),
        ValueTag::Array => JsonValue::Array(node.iter().map(to_json_value).collect()),
        ValueTag::Object => {
            let mut map = serde_json::Map::new();
            for (k, v) in node.entries() {
                let key = String::from_utf8_lossy(k).into_owned();
                map.insert(key, to_json_value(v));
            }
            JsonValue::Object(map)
        }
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

// serde Serialize adapter over a NodeView (no library serde feature needed).
struct SerNode<'a>(NodeView<'a>);

struct SerKey<'a>(&'a [u8]);

impl Serialize for SerKey<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match core::str::from_utf8(self.0) {
            Ok(s) => serializer.serialize_str(s),
            Err(_) => serializer.serialize_bytes(self.0),
        }
    }
}

impl Serialize for SerNode<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let n = self.0;
        match n.tag() {
            ValueTag::Null => serializer.serialize_unit(),
            ValueTag::Bool => serializer.serialize_bool(n.as_bool().unwrap_or(false)),
            ValueTag::Int => serializer.serialize_i64(n.as_i64().unwrap_or(0)),
            ValueTag::Dec => serializer.serialize_f64(n.as_f64().unwrap_or(0.0)),
            ValueTag::Text => {
                let s = n
                    .as_str()
                    .map_err(|e| ser::Error::custom(format_args!("{e}")))?;
                serializer.serialize_str(s)
            }
            ValueTag::Bin => serializer.serialize_bytes(n.as_bytes().unwrap_or(&[])),
            ValueTag::Array => {
                let mut seq = serializer.serialize_seq(Some(n.len()))?;
                for child in n.iter() {
                    seq.serialize_element(&SerNode(child))?;
                }
                seq.end()
            }
            ValueTag::Object => {
                let mut map = serializer.serialize_map(Some(n.len()))?;
                for (k, v) in n.entries() {
                    map.serialize_entry(&SerKey(k), &SerNode(v))?;
                }
                map.end()
            }
        }
    }
}

/// Best (most favourable to MessagePack) value among the three comparison
/// libraries for a metric where smaller is better (payload bytes, latency ns).
fn best_min_of_three(a: f64, b: f64, c: f64) -> f64 {
    a.min(b).min(c)
}

/// Best (most favourable to MessagePack) value among the three comparison
/// libraries for a metric where larger is better (throughput rate).
fn best_max_of_three(a: f64, b: f64, c: f64) -> f64 {
    a.max(b).max(c)
}

fn compare_corpus(name: &str, doc: &Doc<'static>) -> JsonValue {
    let fh_bytes = doc.encode_fhbin().unwrap();
    let fh_payload = fh_bytes.len() as f64;
    let raw_bytes = logical_bytes(doc.root()) as f64;
    let rmp_serde_bytes = rmp_serde::to_vec(&SerNode(doc.root())).unwrap();
    let mut rmpv_bytes = Vec::new();
    let rmpv_val = to_rmpv_value(doc.root());
    rmpv::encode::write_value(&mut rmpv_bytes, &rmpv_val).unwrap();
    let zerompk_val = to_zerompk_value(doc.root());
    let zerompk_bytes = zerompk::to_msgpack_vec(&zerompk_val).unwrap();
    let json_val = to_json_value(doc.root());

    // Encode/decode latencies (ns per call).
    let fh_enc_ns = bench_ns_per_call(
        || {
            let v = doc.encode_fhbin().unwrap();
            black_box(v.len());
        },
        7,
        5_000_000,
    );
    let fh_dec_ns = bench_ns_per_call(
        || {
            let d = decode(&fh_bytes).unwrap();
            black_box(&d);
        },
        7,
        5_000_000,
    );
    let ser_enc_ns = bench_ns_per_call(
        || {
            let v = rmp_serde::to_vec(&SerNode(doc.root())).unwrap();
            black_box(v.len());
        },
        7,
        5_000_000,
    );
    let ser_dec_ns = bench_ns_per_call(
        || {
            let v: JsonValue = rmp_serde::from_slice(&rmp_serde_bytes).unwrap();
            let _ = json_val;
            black_box(v);
        },
        7,
        5_000_000,
    );
    let rmpv_enc_ns = bench_ns_per_call(
        || {
            let mut buf = Vec::new();
            rmpv::encode::write_value(&mut buf, &rmpv_val).unwrap();
            black_box(buf.len());
        },
        7,
        5_000_000,
    );
    let rmpv_dec_ns = bench_ns_per_call(
        || {
            let mut slice: &[u8] = &rmpv_bytes;
            let v = rmpv::decode::read_value(&mut slice).unwrap();
            black_box(v);
        },
        7,
        5_000_000,
    );
    let zerompk_enc_ns = bench_ns_per_call(
        || {
            let v = zerompk::to_msgpack_vec(&zerompk_val).unwrap();
            black_box(v.len());
        },
        7,
        5_000_000,
    );
    let zerompk_dec_ns = bench_ns_per_call(
        || {
            let v: zerompk::Value<'_> = zerompk::from_msgpack(&zerompk_bytes).unwrap();
            black_box(v);
        },
        7,
        5_000_000,
    );

    // Throughput uses the shared logical data size so differing payload
    // compactness does not distort the rate comparison; payload-based rates
    // are also reported for completeness.
    let rate = |bytes: f64, ns: f64| bytes / ns; // bytes/ns == GB/s
    let fh_enc_rate = rate(raw_bytes, fh_enc_ns);
    let ser_enc_rate = rate(raw_bytes, ser_enc_ns);
    let rmpv_enc_rate = rate(raw_bytes, rmpv_enc_ns);
    let zerompk_enc_rate = rate(raw_bytes, zerompk_enc_ns);
    let fh_dec_rate = rate(raw_bytes, fh_dec_ns);
    let ser_dec_rate = rate(raw_bytes, ser_dec_ns);
    let rmpv_dec_rate = rate(raw_bytes, rmpv_dec_ns);
    let zerompk_dec_rate = rate(raw_bytes, zerompk_dec_ns);

    let fh_size = fh_payload;
    let ser_size = rmp_serde_bytes.len() as f64;
    let rmpv_size = rmpv_bytes.len() as f64;
    let zerompk_size = zerompk_bytes.len() as f64;

    json!({
        "raw_logical_bytes": raw_bytes,
        "fh_data": {
            "payload_bytes": fh_size,
            "encode_ns": round3(fh_enc_ns),
            "decode_ns": round3(fh_dec_ns),
            "encode_gbs_logical": round3(fh_enc_rate),
            "decode_gbs_logical": round3(fh_dec_rate),
            "encode_gbs_payload": round3(rate(fh_payload, fh_enc_ns)),
            "decode_gbs_payload": round3(rate(fh_payload, fh_dec_ns)),
        },
        "rmp_serde": {
            "payload_bytes": ser_size,
            "encode_ns": round3(ser_enc_ns),
            "decode_ns": round3(ser_dec_ns),
            "encode_gbs_logical": round3(ser_enc_rate),
            "decode_gbs_logical": round3(ser_dec_rate),
            "encode_gbs_payload": round3(rate(ser_size, ser_enc_ns)),
            "decode_gbs_payload": round3(rate(ser_size, ser_dec_ns)),
        },
        "rmpv": {
            "payload_bytes": rmpv_size,
            "encode_ns": round3(rmpv_enc_ns),
            "decode_ns": round3(rmpv_dec_ns),
            "encode_gbs_logical": round3(rmpv_enc_rate),
            "decode_gbs_logical": round3(rmpv_dec_rate),
            "encode_gbs_payload": round3(rate(rmpv_size, rmpv_enc_ns)),
            "decode_gbs_payload": round3(rate(rmpv_size, rmpv_dec_ns)),
        },
        "zerompk": {
            "payload_bytes": zerompk_size,
            "encode_ns": round3(zerompk_enc_ns),
            "decode_ns": round3(zerompk_dec_ns),
            "encode_gbs_logical": round3(zerompk_enc_rate),
            "decode_gbs_logical": round3(zerompk_dec_rate),
            "encode_gbs_payload": round3(rate(zerompk_size, zerompk_enc_ns)),
            "decode_gbs_payload": round3(rate(zerompk_size, zerompk_dec_ns)),
        },
        "ratios_vs_mp_best": {
            "payload_size_ratio": round3(
                fh_size / best_min_of_three(ser_size, rmpv_size, zerompk_size)
            ),
            "encode_logical_ratio": round3(
                fh_enc_rate
                    / best_max_of_three(ser_enc_rate, rmpv_enc_rate, zerompk_enc_rate)
            ),
            "decode_logical_ratio": round3(
                fh_dec_rate
                    / best_max_of_three(ser_dec_rate, rmpv_dec_rate, zerompk_dec_rate)
            ),
            "encode_payload_ratio": round3(
                rate(fh_payload, fh_enc_ns)
                    / best_max_of_three(
                        rate(ser_size, ser_enc_ns),
                        rate(rmpv_size, rmpv_enc_ns),
                        rate(zerompk_size, zerompk_enc_ns),
                    )
            ),
            "decode_payload_ratio": round3(
                rate(fh_payload, fh_dec_ns)
                    / best_max_of_three(
                        rate(ser_size, ser_dec_ns),
                        rate(rmpv_size, rmpv_dec_ns),
                        rate(zerompk_size, zerompk_dec_ns),
                    )
            ),
            "encode_latency_speedup": round3(
                best_min_of_three(ser_enc_ns, rmpv_enc_ns, zerompk_enc_ns) / fh_enc_ns
            ),
            "decode_latency_speedup": round3(
                best_min_of_three(ser_dec_ns, rmpv_dec_ns, zerompk_dec_ns) / fh_dec_ns
            ),
        },
        "corpus_name": name,
    })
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
    let corpora: Vec<(&str, Doc<'static>)> = vec![
        ("typical_config", build_typical_config()),
        ("repeated_keys", build_repeated_keys()),
        ("string_dense", build_string_dense()),
        ("numeric_dense", build_numeric_dense()),
        ("wide_object", build_wide_object()),
        ("deep_nested", build_deep_nested()),
        ("small_doc", build_small_doc()),
    ];

    let mut results = serde_json::Map::new();
    for (name, doc) in &corpora {
        let entry = compare_corpus(name, doc);
        results.insert((*name).to_string(), entry);
    }

    // Aggregate metrics against PRD 6.3 targets.
    let get = |corpus: &str, path: &str| -> f64 {
        let mut v = &results[corpus];
        for part in path.split('.') {
            v = &v[part];
        }
        v.as_f64().unwrap()
    };
    let repeated_size_ratio = get("repeated_keys", "ratios_vs_mp_best.payload_size_ratio");
    let other_names = [
        "typical_config",
        "string_dense",
        "numeric_dense",
        "wide_object",
        "deep_nested",
    ];
    let mut other_size_ratios: Vec<f64> = other_names
        .iter()
        .map(|n| get(n, "ratios_vs_mp_best.payload_size_ratio"))
        .collect();
    let other_size_median = median(std::mem::take(&mut other_size_ratios));
    let other_size_max = other_names
        .iter()
        .map(|n| get(n, "ratios_vs_mp_best.payload_size_ratio"))
        .fold(0.0f64, f64::max);

    let mut enc_ratios: Vec<f64> = corpora
        .iter()
        .map(|(n, _)| get(n, "ratios_vs_mp_best.encode_logical_ratio"))
        .collect();
    let enc_median_ratio = median(std::mem::take(&mut enc_ratios));
    let mut dec_ratios: Vec<f64> = corpora
        .iter()
        .map(|(n, _)| get(n, "ratios_vs_mp_best.decode_logical_ratio"))
        .collect();
    let dec_median_ratio = median(std::mem::take(&mut dec_ratios));

    let small_enc_speedup = get("small_doc", "ratios_vs_mp_best.encode_latency_speedup");
    let small_dec_speedup = get("small_doc", "ratios_vs_mp_best.decode_latency_speedup");

    let report = json!({
        "generated_unix_secs": SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs(),
        "environment": env_info(),
        "method": "single-threaded release bench; same fixed corpus; 7 samples median; MessagePack baseline = best of rmp-serde, rmpv and zerompk (min payload size, max throughput, min latency); throughput compared on shared logical data size (payload-based rates also reported)",
        "reproduce": "cargo bench",
        "comparison_baseline": "best of rmp-serde/rmpv/zerompk (min payload size, max throughput rate, min latency)",
        "libraries": {
            "rmp-serde": "serde-based generic MessagePack implementation (decode target serde_json::Value)",
            "rmpv": "tree/Value-oriented MessagePack implementation",
            "zerompk": "zero-copy, zero-dependency, no_std-compatible MessagePack serializer (Value tree implementation)",
        },
        "corpora": results,
        "summary": {
            "repeated_keys_size_ratio": round3(repeated_size_ratio),
            "repeated_keys_size_reduction_percent": round3((1.0 - repeated_size_ratio) * 100.0),
            "other_corpora_size_ratio_median": round3(other_size_median),
            "other_corpora_size_ratio_max": round3(other_size_max),
            "encode_logical_ratio_median": round3(enc_median_ratio),
            "decode_logical_ratio_median": round3(dec_median_ratio),
            "small_doc_encode_latency_speedup": round3(small_enc_speedup),
            "small_doc_decode_latency_speedup": round3(small_dec_speedup),
        },
        "prd_6_3_targets": {
            "encode_throughput_ratio": {
                "value": round3(enc_median_ratio),
                "pass_line": 0.90,
                "goal": 1.00,
                "pass": enc_median_ratio >= 0.90,
            },
            "decode_throughput_ratio": {
                "value": round3(dec_median_ratio),
                "pass_line": 1.50,
                "goal": 2.00,
                "pass": dec_median_ratio >= 1.50,
            },
            "repeated_keys_payload_ratio": {
                "value": round3(repeated_size_ratio),
                "pass_line": 0.85,
                "goal": 0.80,
                "pass": repeated_size_ratio <= 0.85,
            },
            "other_payload_ratio_median": {
                "value": round3(other_size_median),
                "pass_line": 1.05,
                "goal": 1.00,
                "pass": other_size_median <= 1.05,
            },
            "small_doc_encode_latency_speedup": {
                "value": round3(small_enc_speedup),
                "pass_line": 1.00,
                "goal": 1.20,
                "pass": small_enc_speedup >= 1.00,
            },
            "small_doc_decode_latency_speedup": {
                "value": round3(small_dec_speedup),
                "pass_line": 1.00,
                "goal": 1.20,
                "pass": small_dec_speedup >= 1.00,
            },
        },
    });

    merge_into_latest("msgpack_compare", report.clone());
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
