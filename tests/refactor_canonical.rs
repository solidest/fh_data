use fh_data::*;

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn obj_a_b(order_ba: bool) -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    if order_ba {
        b.key(b"b").unwrap();
        b.int(1).unwrap();
        b.key(b"a").unwrap();
        b.bool(true).unwrap();
    } else {
        b.key(b"a").unwrap();
        b.bool(true).unwrap();
        b.key(b"b").unwrap();
        b.int(1).unwrap();
    }
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn nested(order_reverse: bool) -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    if order_reverse {
        b.key(b"b").unwrap();
        b.begin_array().unwrap();
        b.int(1).unwrap();
        b.int(2).unwrap();
        b.end_array().unwrap();
        b.key(b"a").unwrap();
        b.begin_object().unwrap();
        b.key(b"z").unwrap();
        b.null().unwrap();
        b.key(b"y").unwrap();
        b.str("x").unwrap();
        b.end_object().unwrap();
    } else {
        b.key(b"a").unwrap();
        b.begin_object().unwrap();
        b.key(b"y").unwrap();
        b.str("x").unwrap();
        b.key(b"z").unwrap();
        b.null().unwrap();
        b.end_object().unwrap();
        b.key(b"b").unwrap();
        b.begin_array().unwrap();
        b.int(1).unwrap();
        b.int(2).unwrap();
        b.end_array().unwrap();
    }
    b.end_object().unwrap();
    b.finish().unwrap()
}

#[test]
fn sha256_standard_vectors() {
    let hash = |data: &[u8]| {
        let mut h = Sha256::new();
        h.update(data);
        hex(&h.finalize())
    };
    assert_eq!(
        hash(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hash(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    let million_a = vec![b'a'; 1_000_000];
    let mut h = Sha256::new();
    for chunk in million_a.chunks(7777) {
        h.update(chunk);
    }
    assert_eq!(
        hex(&h.finalize()),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );

    // Streaming through the CanonicalSink impl equals direct updates.
    let mut sink = Sha256::new();
    let mut hasher = StableHasher::new();
    hasher.update(b"streamed");
    CanonicalSink::write(&mut sink, b"str");
    CanonicalSink::write(&mut sink, b"eamed");
    assert_eq!(sink.finalize(), hasher.finalize());
}

#[test]
fn canonical_v1_vector_and_prefix() {
    let doc = obj_a_b(true);
    let mut expected = Vec::new();
    expected.extend_from_slice(b"fh_data.canonical.v1\0");
    expected.push(0x08); // object
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&1u32.to_le_bytes());
    expected.extend_from_slice(b"a");
    expected.push(0x02); // true
    expected.extend_from_slice(&1u32.to_le_bytes());
    expected.extend_from_slice(b"b");
    expected.push(0x03); // int
    expected.extend_from_slice(&1i64.to_le_bytes());
    assert_eq!(doc.canonical_bytes().unwrap(), expected);
    assert_eq!(canonical_bytes(&doc).unwrap(), expected);
    assert!(expected.starts_with(CANONICAL_PREFIX));
    assert_eq!(CANONICAL_PREFIX, b"fh_data.canonical.v1\0");

    // Streaming into a sink matches one-shot bytes.
    let mut sink = Vec::new();
    write_canonical(&doc, &mut sink).unwrap();
    assert_eq!(sink, expected);

    let mut h = StableHasher::new();
    h.write_doc(&doc).unwrap();
    assert_eq!(h.finalize(), stable_hash(&doc).unwrap());
    assert_eq!(doc.stable_hash().unwrap(), stable_hash(&doc).unwrap());
}

#[test]
fn canonical_key_order_and_format_independence() {
    let a = nested(false);
    let b = nested(true);
    assert_eq!(a.canonical_bytes().unwrap(), b.canonical_bytes().unwrap());
    assert_eq!(a.stable_hash().unwrap(), b.stable_hash().unwrap());

    // FhBin round trip does not change the canonical digest.
    let bin = a.encode_fhbin().unwrap();
    let decoded = decode(&bin).unwrap();
    assert_eq!(decoded.stable_hash().unwrap(), a.stable_hash().unwrap());

    // Different value kinds remain domain-separated.
    let mut tb = DocBuilder::new();
    tb.str("abc").unwrap();
    let text = tb.finish().unwrap();
    let mut bld = DocBuilder::new();
    bld.bytes(b"abc").unwrap();
    let bin_doc = bld.finish().unwrap();
    assert_ne!(text.stable_hash().unwrap(), bin_doc.stable_hash().unwrap());
}

#[test]
fn canonical_float_rules() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.dec(-0.0).unwrap();
    b.dec(0.0).unwrap();
    b.dec(f64::NAN).unwrap();
    b.dec(f64::from_bits(0x7ff8_0000_0000_0001)).unwrap();
    b.dec(f64::INFINITY).unwrap();
    b.dec(f64::NEG_INFINITY).unwrap();
    b.end_array().unwrap();
    let doc = b.finish().unwrap();

    // -0.0 and +0.0 produce identical bytes; NaN payloads canonicalize.
    let mut b2 = DocBuilder::new();
    b2.begin_array().unwrap();
    b2.dec(0.0).unwrap();
    b2.dec(-0.0).unwrap();
    b2.dec(f64::from_bits(0xfff8_0000_0000_0000)).unwrap();
    b2.dec(f64::NAN).unwrap();
    b2.dec(f64::INFINITY).unwrap();
    b2.dec(f64::NEG_INFINITY).unwrap();
    b2.end_array().unwrap();
    let doc2 = b2.finish().unwrap();
    assert_eq!(
        doc.canonical_bytes().unwrap(),
        doc2.canonical_bytes().unwrap()
    );
    assert_eq!(doc.stable_hash().unwrap(), doc2.stable_hash().unwrap());

    let bytes = doc.canonical_bytes().unwrap();
    // Prefix + array tag + len + 6 * (dec tag + 8 bytes)
    assert_eq!(bytes.len(), CANONICAL_PREFIX.len() + 1 + 4 + 6 * 9);
    let base = CANONICAL_PREFIX.len() + 5;
    assert_eq!(&bytes[base + 1..base + 9], &0u64.to_le_bytes());
    assert_eq!(
        &bytes[base + 2 * 9 + 1..base + 2 * 9 + 9],
        &0x7ff8_0000_0000_0000u64.to_le_bytes()
    );
}

#[test]
fn canonical_rejects_invalid_utf8() {
    let mut b = DocBuilder::new();
    b.text_bytes(&[0xff, 0xfe]).unwrap();
    let doc = b.finish().unwrap();
    assert_eq!(
        doc.canonical_bytes().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
    assert_eq!(
        doc.stable_hash().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key([0xff]).unwrap();
    b.null().unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    assert_eq!(
        stable_hash(&doc).unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
}

#[test]
fn canonical_large_array_streams() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..100_000i64 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    let mut h = StableHasher::new();
    h.write_doc(&doc).unwrap();
    let digest = h.finalize();
    assert_eq!(digest, doc.stable_hash().unwrap());
    let bytes = doc.canonical_bytes().unwrap();
    assert_eq!(bytes.len(), CANONICAL_PREFIX.len() + 1 + 4 + 100_000 * 9);
    assert_eq!(Sha256::new().finalize(), Sha256::new().finalize());
}
