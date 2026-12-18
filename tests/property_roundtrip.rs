//! Deterministic property-style roundtrip, differential, and edit-model tests.

use fh_data::*;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }
    fn bool(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

fn random_string(rng: &mut Rng) -> String {
    const PIECES: &[&str] = &[
        "a", "Z", "0", " ", "\"", "\\", "\n", "\t", "\u{0}", "é", "世", "😀", "/", "'", "\u{1f}",
    ];
    let len = rng.below(10);
    let mut s = String::new();
    for _ in 0..len {
        s.push_str(PIECES[rng.below(PIECES.len())]);
    }
    s
}

fn random_bytes(rng: &mut Rng) -> Vec<u8> {
    let len = rng.below(12);
    (0..len).map(|_| rng.next() as u8).collect()
}

fn random_int(rng: &mut Rng) -> i64 {
    const BOUNDARIES: &[i64] = &[
        0,
        1,
        -1,
        31,
        32,
        -32,
        -33,
        63,
        64,
        127,
        128,
        -128,
        -129,
        8191,
        8192,
        -8192,
        -8193,
        65535,
        65536,
        u32::MAX as i64,
        u32::MAX as i64 + 1,
        i64::MIN,
        i64::MAX,
    ];
    if rng.bool() {
        BOUNDARIES[rng.below(BOUNDARIES.len())]
    } else {
        (rng.next() as i64) >> (rng.below(63) as u32)
    }
}

fn random_dec(rng: &mut Rng) -> f64 {
    const VALUES: &[f64] = &[
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.1,
        1.5,
        std::f64::consts::PI,
        1e-10,
        1e20,
        f64::MIN_POSITIVE,
        5e-324,
        f64::MAX,
        f64::MIN,
    ];
    if rng.bool() {
        VALUES[rng.below(VALUES.len())]
    } else {
        let a = rng.next() as i32 as f64;
        let b = ((rng.next() % 1000) as f64 + 1.0) / 100.0;
        a / b
    }
}

#[derive(Clone, Copy)]
struct GenOptions {
    allow_bin: bool,
    allow_nonfinite: bool,
}

fn gen_node(
    b: &mut DocBuilder<'static>,
    rng: &mut Rng,
    depth: usize,
    opts: GenOptions,
    counter: &mut u64,
) {
    let max_tag = if depth >= 4 { 5 } else { 7 };
    let tag = rng.below(max_tag + 1);
    match tag {
        0 => b.null().unwrap(),
        1 => b.bool(rng.bool()).unwrap(),
        2 => b.int(random_int(rng)).unwrap(),
        3 => {
            let v = if opts.allow_nonfinite && rng.below(8) == 0 {
                match rng.below(3) {
                    0 => f64::NAN,
                    1 => f64::INFINITY,
                    _ => f64::NEG_INFINITY,
                }
            } else {
                random_dec(rng)
            };
            b.dec(v).unwrap();
        }
        4 => b.str(&random_string(rng)).unwrap(),
        5 => {
            if opts.allow_bin {
                b.bytes(&random_bytes(rng)).unwrap();
            } else {
                b.str(&random_string(rng)).unwrap();
            }
        }
        6 => {
            b.begin_array().unwrap();
            let n = rng.below(5);
            for _ in 0..n {
                gen_node(b, rng, depth + 1, opts, counter);
            }
            b.end_array().unwrap();
        }
        _ => {
            b.begin_object().unwrap();
            let n = rng.below(5);
            let mut used: Vec<String> = Vec::new();
            for i in 0..n {
                *counter += 1;
                let mut k = format!("k{:x}", *counter);
                if rng.bool() {
                    k.push_str(&random_string(rng));
                }
                let _ = i;
                if used.iter().any(|u| u == &k) {
                    continue;
                }
                used.push(k.clone());
                b.key(k.as_bytes()).unwrap();
                gen_node(b, rng, depth + 1, opts, counter);
            }
            b.end_object().unwrap();
        }
    }
}

fn gen_doc(seed: u64, opts: GenOptions, root_object: bool) -> Doc<'static> {
    let mut rng = Rng::new(seed);
    let mut b = DocBuilder::new();
    let mut counter = 0u64;
    if root_object {
        b.begin_object().unwrap();
        let n = 1 + rng.below(4);
        for i in 0..n {
            let k = format!("root_{i}");
            b.key(k.as_bytes()).unwrap();
            gen_node(&mut b, &mut rng, 1, opts, &mut counter);
        }
        b.end_object().unwrap();
    } else {
        gen_node(&mut b, &mut rng, 0, opts, &mut counter);
    }
    let doc = b.finish().unwrap();
    doc.validate_strict().unwrap();
    doc
}

#[cfg(feature = "json")]
fn doc_json_representable(doc: &Doc<'_>) -> bool {
    fn check(n: NodeView<'_>) -> bool {
        match n.tag() {
            ValueTag::Null | ValueTag::Bool | ValueTag::Int | ValueTag::Text => true,
            ValueTag::Dec => n.as_f64().map(f64::is_finite).unwrap_or(false),
            ValueTag::Bin => false,
            ValueTag::Array => n.iter().all(check),
            ValueTag::Object => n.entries().all(|(_, v)| check(v)),
        }
    }
    check(doc.root())
}

#[cfg(feature = "msgpack")]
fn msgpack_roundtrip(doc: &Doc<'static>) {
    let wire = doc.to_msgpack_vec().unwrap();
    let borrowed = Doc::from_msgpack(&wire).unwrap();
    borrowed.validate().unwrap();
    assert!(borrowed == *doc);
    assert_eq!(borrowed.to_msgpack_vec().unwrap(), wire);
    let owned = Doc::from_msgpack_owned(wire.clone()).unwrap();
    assert!(owned == *doc);
    assert_eq!(owned.to_msgpack_vec().unwrap(), wire);
    // Reference implementation decodes the shared subset and re-encodes it to
    // an equivalent value.
    let mut slice: &[u8] = &wire;
    if let Ok(value) = rmpv::decode::read_value(&mut slice) {
        let mut re = Vec::new();
        rmpv::encode::write_value(&mut re, &value).unwrap();
        let back = Doc::from_msgpack(&re).unwrap();
        assert!(back == *doc, "rmpv differential mismatch");
    }
}

#[cfg(all(feature = "json", feature = "serde"))]
fn json_approx_eq(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value as V;
    match (a, b) {
        (V::Null, V::Null) => true,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::String(x), V::String(y)) => x == y,
        (V::Number(x), V::Number(y)) => {
            if let (Some(xi), Some(yi)) = (x.as_i64(), y.as_i64()) {
                xi == yi
            } else if let (Some(xu), Some(yu)) = (x.as_u64(), y.as_u64()) {
                xu == yu
            } else {
                let (xf, yf) = match (x.as_f64(), y.as_f64()) {
                    (Some(a), Some(b)) => (a, b),
                    _ => return false,
                };
                if xf == yf {
                    true
                } else {
                    let diff = (xf - yf).abs();
                    let scale = xf.abs().max(yf.abs()).max(1.0);
                    diff <= scale * 1e-14
                }
            }
        }
        (V::Array(xa), V::Array(ya)) => {
            xa.len() == ya.len() && xa.iter().zip(ya).all(|(x, y)| json_approx_eq(x, y))
        }
        (V::Object(xo), V::Object(yo)) => {
            xo.len() == yo.len()
                && xo
                    .iter()
                    .all(|(k, xv)| yo.get(k).map(|yv| json_approx_eq(xv, yv)).unwrap_or(false))
        }
        _ => false,
    }
}

#[test]
fn property_random_docs_fhbin_roundtrip_and_determinism() {
    for seed in 1..=300u64 {
        let doc = gen_doc(
            seed.wrapping_mul(0x9e3779b97f4a7c15),
            GenOptions {
                allow_bin: true,
                allow_nonfinite: true,
            },
            false,
        );
        let bytes = doc.encode_fhbin().unwrap();
        let decoded = decode(&bytes).unwrap();
        decoded.validate_strict().unwrap();
        assert!(decoded == doc, "seed={seed}");
        assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
        // Scalar-root/container mixed subtree encoding matches a fresh decode.
        let node_id = (seed as usize % doc.node_count()) as NodeId;
        let node = doc.node(node_id);
        let sub = node.encode_fhbin().unwrap();
        let sub_doc = decode(&sub).unwrap();
        assert!(sub_doc == doc_from_subtree(node));
        assert_eq!(sub_doc.encode_fhbin().unwrap(), sub);
    }
}

fn doc_from_subtree(node: NodeView<'_>) -> Doc<'static> {
    let mut b = DocBuilder::new();
    fn copy(n: NodeView<'_>, b: &mut DocBuilder<'static>) {
        match n.tag() {
            ValueTag::Null => b.null().unwrap(),
            ValueTag::Bool => b.bool(n.as_bool().unwrap()).unwrap(),
            ValueTag::Int => b.int(n.as_i64().unwrap()).unwrap(),
            ValueTag::Dec => b.dec(n.as_f64().unwrap()).unwrap(),
            ValueTag::Text => b.str(n.as_str().unwrap()).unwrap(),
            ValueTag::Bin => b.bytes(n.as_bytes().unwrap()).unwrap(),
            ValueTag::Array => {
                b.begin_array().unwrap();
                for c in n.iter() {
                    copy(c, b);
                }
                b.end_array().unwrap();
            }
            ValueTag::Object => {
                b.begin_object().unwrap();
                for (k, v) in n.entries() {
                    b.key(k).unwrap();
                    copy(v, b);
                }
                b.end_object().unwrap();
            }
        }
    }
    copy(node, &mut b);
    b.finish().unwrap()
}

#[cfg(feature = "json")]
#[test]
fn property_random_docs_json_roundtrip_and_diff() {
    for seed in 1..=300u64 {
        let doc = gen_doc(
            seed.wrapping_mul(0xbf58476d1ce4e5b9),
            GenOptions {
                allow_bin: false,
                allow_nonfinite: false,
            },
            false,
        );
        if !doc_json_representable(&doc) {
            continue;
        }
        let out = doc.to_json_string().unwrap();
        let back = Doc::from_json(&out).unwrap();
        assert!(back == doc, "seed={seed} json={out}");
        assert_eq!(back.to_json_string().unwrap(), out);
        let vec = doc.to_json_vec().unwrap();
        assert_eq!(vec, out.as_bytes());
        let mut sink = Vec::new();
        doc.write_json(&mut sink).unwrap();
        assert_eq!(sink, vec);
        // Differential: serde_json must parse our output to an equal Value as
        // directly serializing the document through serde.
        #[cfg(feature = "serde")]
        {
            let from_text: serde_json::Value = serde_json::from_str(&out).unwrap();
            let via_serde = serde_json::to_value(&doc).unwrap();
            // serde_json's default (non-float_roundtrip) parser can be 1 ULP
            // off for some decimal literals; compare non-float numbers exactly
            // and floats with a tight relative tolerance.
            assert!(
                json_approx_eq(&from_text, &via_serde),
                "seed={seed} json={out} from={from_text} via={via_serde}"
            );
        }
        #[cfg(not(feature = "serde"))]
        {
            let from_text: serde_json::Value = serde_json::from_str(&out).unwrap();
            let _ = from_text;
        }
    }
}

#[cfg(feature = "msgpack")]
#[test]
fn property_random_docs_msgpack_roundtrip_and_diff() {
    for seed in 1..=250u64 {
        let doc = gen_doc(
            seed.wrapping_mul(0x94d049bb133111eb),
            GenOptions {
                allow_bin: true,
                allow_nonfinite: true,
            },
            false,
        );
        msgpack_roundtrip(&doc);
    }
}

#[cfg(feature = "toml")]
#[test]
fn property_random_object_docs_toml_mapping() {
    for seed in 1..=250u64 {
        let doc = gen_doc(
            seed.wrapping_mul(0xd6e8feb86659fd93),
            GenOptions {
                allow_bin: false,
                allow_nonfinite: true,
            },
            true,
        );
        match doc.to_toml_string() {
            Ok(out) => {
                let back = Doc::from_toml(&out).unwrap_or_else(|e| {
                    panic!("toml output failed to parse: seed={seed} err={e:?}\n{out}")
                });
                assert!(back == doc, "seed={seed}\n{out}");
                assert_eq!(back.to_toml_string().unwrap(), out);
            }
            Err(e) => {
                // Only nested/mixed arrays containing objects are unrepresentable.
                assert_eq!(
                    e.code(),
                    ErrorCode::UnsupportedValue,
                    "seed={seed} err={e:?}"
                );
            }
        }
    }
}

#[test]
fn property_random_docmut_edits_match_model() {
    // Root object model with int values and last-write-wins semantics.
    for seed in 1..=80u64 {
        let mut rng = Rng::new(seed.wrapping_mul(0x100000001b3));
        let mut m = DocMut::empty_object();
        let mut model: Vec<(Vec<u8>, i64)> = Vec::new();
        for step in 0..40 {
            let key = format!("key_{}", rng.below(8)).into_bytes();
            let val = rng.next() as i32 as i64;
            match rng.below(5) {
                0 => {
                    // insert (upsert) preserves first-insert position
                    m.insert(0, key.as_slice(), Value::Int(val)).unwrap();
                    if let Some(entry) = model.iter_mut().find(|(k, _)| k == &key) {
                        entry.1 = val;
                    } else {
                        model.push((key.clone(), val));
                    }
                }
                1 => {
                    let existed = model.iter().any(|(k, _)| k == &key);
                    let res = m.insert_new(0, key.as_slice(), Value::Int(val));
                    if existed {
                        assert_eq!(res.unwrap_err().code(), ErrorCode::KeyExists);
                    } else {
                        res.unwrap();
                        model.push((key.clone(), val));
                    }
                }
                2 => {
                    let existed = model.iter().any(|(k, _)| k == &key);
                    let res = m.remove_key(0, key.as_slice());
                    if existed {
                        res.unwrap();
                        model.retain(|(k, _)| k != &key);
                    } else {
                        assert_eq!(res.unwrap_err().code(), ErrorCode::KeyNotFound);
                    }
                }
                3 => {
                    let existed = model.iter().any(|(k, _)| k == &key);
                    let taken = m.take_key(0, key.as_slice());
                    if existed {
                        assert_eq!(
                            taken.unwrap(),
                            Value::Int(model.iter().find(|(k, _)| k == &key).unwrap().1)
                        );
                        model.retain(|(k, _)| k != &key);
                    } else {
                        assert_eq!(taken.unwrap_err().code(), ErrorCode::KeyNotFound);
                    }
                }
                _ => {
                    // Failed insert_new must not modify the container.
                    let res = m.insert_new(0, b"fixed", Value::Int(step));
                    let existed = model.iter().any(|(k, _)| k == b"fixed");
                    if existed {
                        assert_eq!(res.unwrap_err().code(), ErrorCode::KeyExists);
                    } else {
                        res.unwrap();
                        model.push((b"fixed".to_vec(), step));
                    }
                }
            }
            let doc = m.as_doc();
            doc.validate().unwrap();
            let actual: Vec<(Vec<u8>, i64)> = doc
                .root()
                .entries()
                .map(|(k, v)| (k.to_vec(), v.as_i64().unwrap()))
                .collect();
            assert_eq!(actual, model, "seed={seed} step={step}");
        }
        let frozen = m.freeze();
        frozen.validate().unwrap();
        let bytes = frozen.encode_fhbin().unwrap();
        let back = decode(&bytes).unwrap();
        assert!(back == frozen);
    }
}
