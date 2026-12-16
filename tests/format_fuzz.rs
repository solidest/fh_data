#![cfg(any(feature = "json", feature = "toml", feature = "msgpack"))]

//! Deterministic pseudo-random malformed-input tests for the external format
//! parsers: no input may panic or produce an invalid document.

fn xorshift(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

#[cfg(any(feature = "json", feature = "msgpack"))]
fn random_bytes(state: &mut u64, max_len: usize) -> Vec<u8> {
    let len = (xorshift(state) as usize) % (max_len + 1);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(xorshift(state) as u8);
    }
    out
}

#[cfg(feature = "json")]
const JSON_SAMPLES: &[&[u8]] = &[
    br#"{"a":1,"b":[true,null,"x\n\u0000"],"c":{"d":-1.5e2}}"#,
    br#"[1,2,3,"hello",{"k":"v"}]"#,
    br#"{"unicode":"\u4e16\u754c\ud83d\ude00","escaped":"\"\\\/\b\f\n\r\t"}"#,
];

#[cfg(feature = "msgpack")]
const MSGPACK_SAMPLES: &[&[u8]] = &[
    &[0x82, 0xa1, b'a', 0x01, 0xa1, b'b', 0x92, 0xc3, 0xc0],
    &[
        0x81, 0xa3, b'k', b'e', b'y', 0xcb, 0x3f, 0xf8, 0, 0, 0, 0, 0, 0,
    ],
    &[0x93, 0xa2, b'h', b'i', 0xc4, 0x02, 0x00, 0xff, 0x80],
];

#[cfg(feature = "toml")]
const TOML_SAMPLES: &[&str] = &[
    "a = 1\nb = [1, 2, 3]\n[c]\nd = \"x\"\n",
    "[[items]]\nid = 1\n[[items]]\nid = 2\n",
    "s = \"hello\\nworld\"\nt = true\nf = 1.5\n",
];

#[cfg(feature = "json")]
#[test]
fn fuzz_json_random_and_bitflips_no_panic() {
    let mut state = 0x1234_5678_9abc_def0u64;
    for _ in 0..2000 {
        let bytes = random_bytes(&mut state, 64);
        if let Ok(doc) = fh_data::Doc::from_json_slice(&bytes) {
            doc.validate().unwrap();
            let _ = doc.to_json_vec();
        }
    }
    // Restrict to ASCII JSON-ish alphabet for deeper coverage.
    let alphabet = b"{}[],:\"\\-+0123456789.eEtruefalsnul abc\n\t\r\x00\x7f";
    for _ in 0..4000 {
        let len = (xorshift(&mut state) as usize) % 48;
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            let idx = (xorshift(&mut state) as usize) % alphabet.len();
            bytes.push(alphabet[idx]);
        }
        if let Ok(doc) = fh_data::Doc::from_json_slice(&bytes) {
            doc.validate().unwrap();
            let _ = doc.to_json_vec();
        }
    }
    for sample in JSON_SAMPLES {
        fh_data::Doc::from_json_slice(sample)
            .unwrap()
            .validate()
            .unwrap();
        for i in 0..sample.len() {
            for bit in 0..8u8 {
                let mut m = sample.to_vec();
                m[i] ^= 1 << bit;
                if let Ok(doc) = fh_data::Doc::from_json_slice(&m) {
                    doc.validate().unwrap();
                    let _ = doc.to_json_vec();
                }
            }
        }
        for cut in 0..sample.len() {
            if let Ok(doc) = fh_data::Doc::from_json_slice(&sample[..cut]) {
                doc.validate().unwrap();
            }
        }
    }
}

#[cfg(feature = "msgpack")]
#[test]
fn fuzz_msgpack_random_and_bitflips_no_panic() {
    let mut state = 0x0fed_cba9_8765_4321u64;
    for _ in 0..4000 {
        let bytes = random_bytes(&mut state, 64);
        if let Ok(doc) = fh_data::Doc::from_msgpack(&bytes) {
            doc.validate().unwrap();
            let _ = doc.to_msgpack_vec();
        }
    }
    for sample in MSGPACK_SAMPLES {
        fh_data::Doc::from_msgpack(sample)
            .unwrap()
            .validate()
            .unwrap();
        for i in 0..sample.len() {
            for bit in 0..8u8 {
                let mut m = sample.to_vec();
                m[i] ^= 1 << bit;
                if let Ok(doc) = fh_data::Doc::from_msgpack(&m) {
                    doc.validate().unwrap();
                    let _ = doc.to_msgpack_vec();
                }
            }
        }
        for cut in 0..sample.len() {
            if let Ok(doc) = fh_data::Doc::from_msgpack(&sample[..cut]) {
                doc.validate().unwrap();
            }
        }
    }
    // Long length prefixes must be rejected without allocation bombs.
    let huge = [0xdd, 0xff, 0xff, 0xff, 0xff];
    assert!(fh_data::Doc::from_msgpack(&huge).is_err());
    let huge_str = [0xdb, 0xff, 0xff, 0xff, 0xff];
    assert!(fh_data::Doc::from_msgpack(&huge_str).is_err());
    let huge_bin = [0xc6, 0xff, 0xff, 0xff, 0xff];
    assert!(fh_data::Doc::from_msgpack(&huge_bin).is_err());
    let huge_arr = [0xdd, 0x7f, 0xff, 0xff, 0xff];
    assert!(fh_data::Doc::from_msgpack(&huge_arr).is_err());
    let huge_map = [0xdf, 0x7f, 0xff, 0xff, 0xff];
    assert!(fh_data::Doc::from_msgpack(&huge_map).is_err());
}

#[cfg(feature = "toml")]
#[test]
fn fuzz_toml_random_and_bitflips_no_panic() {
    let mut state = 0xdead_beef_cafe_babeu64;
    let alphabet: Vec<char> = "abc[]{}=.,\"'\\+#\n\r\t 0123456789-+:_TZ世界"
        .chars()
        .collect();
    for _ in 0..3000 {
        let len = (xorshift(&mut state) as usize) % 64;
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            let idx = (xorshift(&mut state) as usize) % alphabet.len();
            s.push(alphabet[idx]);
        }
        if let Ok(doc) = fh_data::Doc::from_toml(&s) {
            doc.validate().unwrap();
            let _ = doc.to_toml_string();
        }
    }
    for sample in TOML_SAMPLES {
        fh_data::Doc::from_toml(sample).unwrap().validate().unwrap();
        let bytes = sample.as_bytes();
        for i in 0..bytes.len() {
            let mut m = bytes.to_vec();
            m[i] = if m[i] == b'x' { b'[' } else { b'x' };
            if let Ok(s) = std::str::from_utf8(&m) {
                if let Ok(doc) = fh_data::Doc::from_toml(s) {
                    doc.validate().unwrap();
                    let _ = doc.to_toml_string();
                }
            }
        }
        for cut in 0..sample.len() {
            if let Ok(doc) = fh_data::Doc::from_toml(&sample[..cut]) {
                doc.validate().unwrap();
            }
        }
    }
}
