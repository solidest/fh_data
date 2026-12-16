//! Deterministic structured malformed-input smoke tests.
//! Fast seeded mutations complement the exhaustive byte-level fuzz in fhbin.rs.

mod common;

use common::*;
use fh_data::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() as usize) % n
        }
    }
}

#[test]
fn seeded_random_bytes_never_panic() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..1500 {
        let len = rng.below(192);
        let mut buf = Vec::with_capacity(len);
        for _ in 0..len {
            buf.push(rng.next() as u8);
        }
        match decode(&buf) {
            Ok(doc) => {
                doc.validate().unwrap();
                let re = doc.encode_fhbin().unwrap();
                let dec2 = decode(&re).unwrap();
                assert!(dec2 == doc);
            }
            Err(e) => {
                let _ = e.code();
                let _ = e.position();
            }
        }
    }
}

#[test]
fn seeded_mutations_of_valid_docs_never_panic() {
    let base_docs = [
        {
            let mut b = DocBuilder::new();
            b.begin_object().unwrap();
            for i in 0..12 {
                b.key(format!("key_{i}").as_bytes()).unwrap();
                b.int(i).unwrap();
            }
            b.end_object().unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.begin_array().unwrap();
            for i in 0..20 {
                if i % 2 == 0 {
                    b.str("text-value").unwrap();
                } else {
                    b.dec(i as f64 * 0.25).unwrap();
                }
            }
            b.end_array().unwrap();
            b.finish().unwrap()
        },
        sample_doc(),
    ];
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for doc in &base_docs {
        let base = doc.encode_fhbin().unwrap();
        for _ in 0..400 {
            let mut m = base.clone();
            let ops = 1 + rng.below(4);
            for _ in 0..ops {
                match rng.below(4) {
                    0 if !m.is_empty() => {
                        let idx = rng.below(m.len());
                        m[idx] ^= 1u8 << (rng.below(8) as u8);
                    }
                    1 if !m.is_empty() => {
                        let idx = rng.below(m.len());
                        m[idx] = rng.next() as u8;
                    }
                    2 if m.len() > 1 => {
                        let idx = rng.below(m.len());
                        m.remove(idx);
                    }
                    _ => {
                        let idx = rng.below(m.len() + 1);
                        m.insert(idx, rng.next() as u8);
                    }
                }
            }
            // Decode must never panic; accepted documents must satisfy all
            // structural invariants and re-encode deterministically.
            if let Ok(d) = decode(&m) {
                d.validate().unwrap();
                match d.encode_fhbin() {
                    Ok(b1) => {
                        let b2 = decode(&b1).unwrap();
                        assert!(b2 == d);
                    }
                    Err(e) => {
                        // Lazy text UTF-8 validation may reject a mutated
                        // Text payload at encode time.
                        assert_eq!(e.code(), ErrorCode::InvalidUtf8);
                    }
                }
            }
        }
    }
}

#[test]
fn structured_malformed_streams_rejected() {
    // Non-shortest varint child count.
    let nonshortest = raw_fhbin(0, &[0x07, 0x81, 0x00, 0x00], &[], &[]);
    assert_eq!(
        decode(&nonshortest).unwrap_err().code(),
        ErrorCode::InvalidVarint
    );

    // Varint > 10 bytes.
    let long_varint = raw_fhbin(
        0,
        &[
            0x07, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        ],
        &[],
        &[],
    );
    assert!(matches!(
        decode(&long_varint).unwrap_err().code(),
        ErrorCode::InvalidVarint | ErrorCode::Truncated
    ));

    // Declared child count cannot fit in remaining node stream.
    let mut bad_count = vec![0x08, 0x81, 0x01]; // 129 children, only 1 byte after
    bad_count.extend_from_slice(&[0x00; 1]);
    let raw = raw_fhbin(0, &bad_count, &[], &[]);
    assert!(decode(&raw).is_err());

    // Trailing bytes after a complete single root node.
    let trailing = raw_fhbin(0, &[0x00, 0x00], &[], &[]);
    assert!(decode(&trailing).is_err());

    // Two roots / orphan second node.
    let two_roots = raw_fhbin(0, &[0x39, 0x00], &[], &[]);
    assert!(decode(&two_roots).is_err());

    // Truncated Dec payload.
    let short_dec = raw_fhbin(0, &[0x04, 1, 2, 3, 4, 5, 6, 7], &[], &[]);
    assert_eq!(
        decode(&short_dec).unwrap_err().code(),
        ErrorCode::UnexpectedEof
    );

    // Object member without a valid inline key length (short object, 1 member).
    let missing_key = raw_fhbin(0, &[0x3A, 0x05, b'a'], &[], &[]);
    assert!(decode(&missing_key).is_err());
}
