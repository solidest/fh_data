mod common;

use common::*;
use fh_data::*;

#[test]
fn ac01_roundtrip_all_types_and_determinism() {
    let doc = sample_doc();
    let bytes = doc.encode_fhbin().unwrap();

    // Deterministic: repeated encoding and re-encoding decoded doc match byte-for-byte.
    let bytes2 = doc.encode_fhbin().unwrap();
    assert_eq!(bytes, bytes2);

    let decoded = decode(&bytes).unwrap();
    assert!(decoded == doc);
    assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
    decoded.validate().unwrap();
    decoded.validate_strict().unwrap();

    // encode_into clears and reuses output buffer.
    let mut out = b"junk".to_vec();
    doc.encode_fhbin_into(&mut out).unwrap();
    assert_eq!(out, bytes);
    out.extend_from_slice(b"tail");
    doc.encode_fhbin_into(&mut out).unwrap();
    assert_eq!(out, bytes);

    // decode_owned gives an owned equivalent document.
    let owned = decode_owned(bytes.clone()).unwrap();
    assert!(owned == doc);
    assert_eq!(owned.encode_fhbin().unwrap(), bytes);
}

#[test]
fn ac01_scalar_roots_and_empty_containers() {
    let cases: Vec<Doc<'static>> = vec![
        {
            let mut b = DocBuilder::new();
            b.null().unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.bool(false).unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.bool(true).unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.int(i64::MIN).unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.int(i64::MAX).unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.dec(-0.0).unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.str("").unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.bytes(&[]).unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.begin_array().unwrap();
            b.end_array().unwrap();
            b.finish().unwrap()
        },
        {
            let mut b = DocBuilder::new();
            b.begin_object().unwrap();
            b.end_object().unwrap();
            b.finish().unwrap()
        },
    ];
    for doc in cases {
        let bytes = doc.encode_fhbin().unwrap();
        let decoded = decode(&bytes).unwrap();
        assert!(decoded == doc);
        assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
        decoded.validate().unwrap();
    }
}

#[test]
fn ac01_dec_bit_pattern_roundtrip() {
    let patterns: [u64; 9] = [
        0.0f64.to_bits(),
        (-0.0f64).to_bits(),
        1.0f64.to_bits(),
        f64::INFINITY.to_bits(),
        f64::NEG_INFINITY.to_bits(),
        0x7ff8_0000_0000_0001u64, // quiet NaN payload 1
        0x7ff8_0000_0000_1234u64, // quiet NaN payload 2
        0x7ff0_0000_0000_0001u64, // signaling NaN payload
        f64::MIN_POSITIVE.to_bits(),
    ];
    for bits in patterns {
        let mut b = DocBuilder::new();
        b.dec(f64::from_bits(bits)).unwrap();
        let doc = b.finish().unwrap();
        let bytes = doc.encode_fhbin().unwrap();
        let decoded = decode(&bytes).unwrap();
        let v = decoded.root().as_f64().unwrap();
        assert_eq!(v.to_bits(), bits, "bits {bits:#x}");
        assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
    }
}

#[test]
fn ac01_integers_full_i64_range() {
    for v in [
        i64::MIN,
        i64::MIN + 1,
        -1_000_000,
        -65,
        -64,
        -1,
        0,
        1,
        63,
        64,
        127,
        128,
        1_000_000,
        i64::MAX - 1,
        i64::MAX,
    ] {
        let mut b = DocBuilder::new();
        b.int(v).unwrap();
        let doc = b.finish().unwrap();
        let bytes = doc.encode_fhbin().unwrap();
        let decoded = decode(&bytes).unwrap();
        assert_eq!(decoded.root().as_i64(), Some(v));
    }
}

#[test]
fn ac03_decode_zero_copy() {
    let doc = sample_doc();
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();

    let range = bytes.as_ptr() as usize..bytes.as_ptr() as usize + bytes.len();
    let root = decoded.root();

    let name = root.get_key(b"name").unwrap();
    let s = name.as_str().unwrap();
    assert!(range.contains(&(s.as_ptr() as usize)));
    assert_eq!(s, "device-\0-α");

    let raw = root.get_key(b"raw").unwrap();
    let b = raw.as_bytes().unwrap();
    assert!(range.contains(&(b.as_ptr() as usize)));
    assert_eq!(b, &[0, 1, 255]);

    let mut saw_key = false;
    for (k, _) in root.entries() {
        if k == b"name" {
            saw_key = true;
            assert!(range.contains(&(k.as_ptr() as usize)), "key not zero-copy");
        }
    }
    assert!(saw_key);

    // Key dictionary entries are also zero-copy.
    let mut bld = DocBuilder::new();
    bld.begin_array().unwrap();
    for i in 0..60 {
        bld.begin_object().unwrap();
        bld.key(b"repeated_key").unwrap();
        bld.int(i).unwrap();
        bld.key(b"second_key").unwrap();
        bld.int(i).unwrap();
        bld.end_object().unwrap();
    }
    bld.end_array().unwrap();
    let dict_doc = bld.finish().unwrap();
    let dict_bytes = dict_doc.encode_fhbin().unwrap();
    assert_ne!(dict_bytes[5] & 1, 0, "expected key dictionary");
    let decoded_dict = decode(&dict_bytes).unwrap();
    let range = dict_bytes.as_ptr() as usize..dict_bytes.as_ptr() as usize + dict_bytes.len();
    let arr = decoded_dict.root();
    for elem in arr.iter() {
        for (k, _) in elem.entries() {
            assert!(
                range.contains(&(k.as_ptr() as usize)),
                "dict key not zero-copy"
            );
        }
    }
}

#[test]
fn ac01_key_dictionary_adaptation() {
    // Small document: always inline.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    b.key(b"a2").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    let small = b.finish().unwrap();
    let small_bytes = small.encode_fhbin().unwrap();
    assert_eq!(small_bytes[5] & 1, 0);
    let small_node_len = u32::from_le_bytes(small_bytes[6..10].try_into().unwrap()) as usize;
    assert_eq!(small_bytes.len(), 10 + small_node_len);
    assert_eq!(&small_bytes[0..6], &[b'F', b'H', b'B', b'2', 2, 0]);

    // >128 nodes with repeated member keys: dictionary enabled.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..60 {
        b.begin_object().unwrap();
        b.key(b"x").unwrap();
        b.int(i).unwrap();
        b.key(b"y").unwrap();
        b.int(i).unwrap();
        b.key(b"z").unwrap();
        b.int(i).unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    let repeated = b.finish().unwrap();
    let repeated_bytes = repeated.encode_fhbin().unwrap();
    assert_eq!(repeated_bytes[5] & 1, 1, "expected dictionary flag");
    let dict_len = u32::from_le_bytes(repeated_bytes[10..14].try_into().unwrap());
    assert!(dict_len > 0);
    let decoded = decode(&repeated_bytes).unwrap();
    assert!(decoded == repeated);
    assert_eq!(decoded.encode_fhbin().unwrap(), repeated_bytes);

    // >128 nodes with all-distinct member keys in the first 48: inline.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..80 {
        b.begin_object().unwrap();
        b.key(format!("unique_key_{i}").as_bytes()).unwrap();
        b.int(i).unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    let unique = b.finish().unwrap();
    let unique_bytes = unique.encode_fhbin().unwrap();
    assert_eq!(unique_bytes[5] & 1, 0, "distinct keys should be inline");
    let decoded = decode(&unique_bytes).unwrap();
    assert!(decoded == unique);
}

#[test]
fn ac02_truncated_inputs_all_prefixes() {
    let bytes = sample_doc().encode_fhbin().unwrap();
    for len in 0..bytes.len() {
        let res = decode(&bytes[..len]);
        assert!(res.is_err(), "prefix len {len} should fail");
    }
    // Extra trailing data rejected.
    let mut with_tail = bytes.clone();
    with_tail.push(0);
    assert!(decode(&with_tail).is_err());
}

#[test]
fn ac02_header_validation() {
    let valid = sample_doc().encode_fhbin().unwrap();

    let mut b = valid.clone();
    b[0] = b'X';
    assert_eq!(decode(&b).unwrap_err().code(), ErrorCode::InvalidHeader);

    let mut b = valid.clone();
    b[4] = 1;
    assert_eq!(
        decode(&b).unwrap_err().code(),
        ErrorCode::UnsupportedVersion
    );

    for bad_flag in [0x04u8, 0x08, 0x40, 0x80] {
        let mut b = valid.clone();
        b[5] |= bad_flag;
        assert_eq!(decode(&b).unwrap_err().code(), ErrorCode::InvalidHeader);
    }

    // Short input is rejected as truncated before header fields are read.
    for cut in 0..10 {
        assert_eq!(
            decode(&valid[..cut]).unwrap_err().code(),
            ErrorCode::Truncated
        );
    }

    // Declared node length exceeds input.
    let mut b = valid.clone();
    let node_len = u32::from_le_bytes(b[6..10].try_into().unwrap());
    b[6..10].copy_from_slice(&(node_len + 1).to_le_bytes());
    assert!(decode(&b).is_err());

    // Trailing data after a complete document.
    let mut b = valid.clone();
    b.push(0);
    assert_eq!(decode(&b).unwrap_err().code(), ErrorCode::InvalidStructure);

    // Huge declared node length fails without huge allocation.
    let mut b = vec![0u8; 10];
    b[..4].copy_from_slice(b"FHB2");
    b[4] = 2;
    b[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode(&b).is_err());

    // Flags inconsistent with absent/zero length fields.
    let node = [0x00u8];
    let b = raw_fhbin(0x01, &node, &[], &[]);
    assert_eq!(decode(&b).unwrap_err().code(), ErrorCode::InvalidHeader);
    let b = raw_fhbin(0x02, &node, &[], &[]);
    assert_eq!(decode(&b).unwrap_err().code(), ErrorCode::InvalidHeader);
    // Length sum mismatch.
    let mut b = raw_fhbin(0, &node, &[], &[]);
    b[6..10].copy_from_slice(&100u32.to_le_bytes());
    assert!(decode(&b).is_err());
}

#[test]
fn ac02_extra_segment_skipped() {
    // Decoder accepts an opaque extra segment independent of flags/len.
    let bytes = raw_fhbin(0x02, &[0x00], &[], &[1, 2, 3]);
    let doc = decode(&bytes).unwrap();
    assert!(doc.root().is_null());

    // Empty extra segment with flag set is inconsistent.
    let bytes = raw_fhbin(0x02, &[0x00], &[], &[]);
    assert!(decode(&bytes).is_err());
}

#[test]
fn ac02_malformed_node_stream() {
    // Unknown tag (reserved range 0xE9..=0xFF).
    let bytes = raw_fhbin(0, &[0xE9], &[], &[]);
    assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::InvalidTag);

    // Empty node stream.
    let bytes = raw_fhbin(0, &[], &[], &[]);
    assert!(decode(&bytes).is_err());

    // Multiple roots / orphan trailing node.
    let bytes = raw_fhbin(0, &[0x00, 0x00], &[], &[]);
    assert!(decode(&bytes).is_err());

    // Non-minimal varint for int 0 (zigzag 0 as 0x80 0x00).
    let bytes = raw_fhbin(0, &[0x03, 0x80, 0x00], &[], &[]);
    assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::InvalidVarint);

    // Overlong varint (>10 bytes).
    let bytes = raw_fhbin(
        0,
        &[
            0x03, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00,
        ],
        &[],
        &[],
    );
    assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::InvalidVarint);

    // u64 overflow in 10th varint byte.
    let bytes = raw_fhbin(
        0,
        &[
            0x03, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02,
        ],
        &[],
        &[],
    );
    assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::InvalidVarint);

    // String length past stream end (long form for len > 15).
    let mut node = vec![0x05];
    encode_varint(100, &mut node);
    node.extend_from_slice(b"ab");
    let bytes = raw_fhbin(0, &node, &[], &[]);
    assert!(decode(&bytes).is_err());

    // String length exceeds u32.
    let mut node = vec![0x05];
    encode_varint(u32::MAX as u64 + 1, &mut node);
    let bytes = raw_fhbin(0, &node, &[], &[]);
    assert!(decode(&bytes).is_err());

    // Array claims 3 children but stream ends (short array tag 0x2C).
    let bytes = raw_fhbin(0, &[0x2C, 0x00], &[], &[]);
    assert!(decode(&bytes).is_err());

    // Array claims 2 children but has 3.
    let bytes = raw_fhbin(0, &[0x2B, 0x00, 0x00, 0x00], &[], &[]);
    assert!(decode(&bytes).is_err());

    // Truncated Dec payload.
    let bytes = raw_fhbin(0, &[0x04, 0, 0, 0, 0], &[], &[]);
    assert!(decode(&bytes).is_err());

    // Invalid bool payload in memory isn't an issue; wire has separate tags.
    // Tag 0x01/0x02 are valid booleans.
    let bytes = raw_fhbin(0, &[0x01], &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_bool(), Some(false));
    let bytes = raw_fhbin(0, &[0x02], &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_bool(), Some(true));
}

#[test]
fn ac02_duplicate_keys_rejected() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"dup").unwrap();
    b.int(1).unwrap();
    b.key(b"other").unwrap();
    b.int(2).unwrap();
    b.key(b"dup").unwrap();
    b.int(3).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    // Builder deliberately does not check uniqueness; strict validation catches it.
    assert_eq!(
        doc.validate_strict().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    let bytes = doc.encode_fhbin().unwrap();
    assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::DuplicateKey);

    // Wide object duplicate detection (>32 members hash path).
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..40 {
        b.key(format!("k{i}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.key(b"k17").unwrap();
    b.int(99).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    assert_eq!(
        doc.validate_strict().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    let bytes = doc.encode_fhbin().unwrap();
    assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::DuplicateKey);
}

#[test]
fn ac02_depth_limit() {
    let depth128 = raw_nested_arrays(128);
    let doc = decode(&depth128).unwrap();
    doc.validate().unwrap();
    assert_eq!(doc.encode_fhbin().unwrap(), depth128);

    let depth129 = raw_nested_arrays(129);
    assert_eq!(decode(&depth129).unwrap_err().code(), ErrorCode::DepthLimit);
}

#[test]
fn ac02_dict_segment_validation() {
    // Dict with entry 0 and member referencing index 1 -> error.
    let node = [0x3A, 0x01, 0x00];
    let mut dict = Vec::new();
    encode_varint(1, &mut dict); // entry_count
    encode_varint(1, &mut dict);
    dict.push(b'a');
    let bytes = raw_fhbin(0x01, &node, &dict, &[]);
    assert!(decode(&bytes).is_err());

    // Dict entry length overruns dict segment.
    let node = [0x3A, 0x00, 0x00];
    let mut dict = Vec::new();
    encode_varint(1, &mut dict);
    encode_varint(10, &mut dict);
    dict.extend_from_slice(b"a");
    let bytes = raw_fhbin(0x01, &node, &dict, &[]);
    assert!(decode(&bytes).is_err());

    // Trailing garbage inside dict segment.
    let mut dict = Vec::new();
    encode_varint(1, &mut dict);
    encode_varint(1, &mut dict);
    dict.push(b'a');
    dict.push(0);
    let node = [0x3A, 0x00, 0x00];
    let bytes = raw_fhbin(0x01, &node, &dict, &[]);
    assert!(decode(&bytes).is_err());

    // Valid dict document handcrafted: object {"a": null}.
    let mut dict = Vec::new();
    encode_varint(1, &mut dict);
    encode_varint(1, &mut dict);
    dict.push(b'a');
    let node = [0x3A, 0x00, 0x00];
    let bytes = raw_fhbin(0x01, &node, &dict, &[]);
    let doc = decode(&bytes).unwrap();
    let root = doc.root();
    assert!(root.is_object());
    let v = root.get_key(b"a").unwrap();
    assert!(v.is_null());
}

#[test]
fn ac02_fuzz_mutations_never_panic() {
    let bytes = sample_doc().encode_fhbin().unwrap();
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as u32
    };

    // Single-bit flips of the valid encoding.
    for bit in 0..(bytes.len() * 8) {
        let mut m = bytes.clone();
        m[bit / 8] ^= 1 << (bit % 8);
        if let Ok(doc) = decode(&m) {
            doc.validate().unwrap();
        }
    }

    // Random byte inputs of varying lengths.
    for len in 0..=64usize {
        for _ in 0..20 {
            let mut v = vec![0u8; len];
            for x in &mut v {
                *x = next() as u8;
            }
            if let Ok(doc) = decode(&v) {
                doc.validate().unwrap();
            }
        }
    }

    // Random mutations of a valid document.
    for _ in 0..2000 {
        let mut m = bytes.clone();
        let flips = 1 + (next() % 4) as usize;
        for _ in 0..flips {
            let idx = (next() as usize) % m.len();
            m[idx] = next() as u8;
        }
        let trunc = (next() as usize) % (m.len() + 1);
        let input = &m[..trunc];
        if let Ok(doc) = decode(input) {
            doc.validate().unwrap();
        }
    }
}

#[test]
fn ac01_validate_owned_and_to_mut_roundtrip() {
    let doc = sample_doc();
    let encoded = doc.encode_fhbin().unwrap();
    let decoded = decode_owned(encoded.clone()).unwrap();
    let m = decoded.to_mut().unwrap();
    m.validate_ok();
    assert_eq!(m.as_doc().encode_fhbin().unwrap(), encoded);
    let frozen = m.freeze();
    assert!(frozen == doc);
    assert_eq!(frozen.encode_fhbin().unwrap(), encoded);
}

trait ValidateOk {
    fn validate_ok(&self);
}
impl ValidateOk for DocMut {
    fn validate_ok(&self) {
        self.as_doc().validate().unwrap();
    }
}

#[test]
fn ac01_small_root_object_fast_path_edges() {
    // Scalar root object with inline keys (fast path in decode).
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"").unwrap();
    b.null().unwrap();
    b.key(b"b").unwrap();
    b.bool(true).unwrap();
    b.key(b"i").unwrap();
    b.int(i64::MIN).unwrap();
    b.key(b"d").unwrap();
    b.dec(-0.0).unwrap();
    b.key(b"t").unwrap();
    b.str("a\0b").unwrap();
    b.key(b"x").unwrap();
    b.bytes(&[0, 255]).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    assert!(bytes.len() < 128);
    let decoded = decode(&bytes).unwrap();
    assert!(decoded == doc);
    assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
    decoded.validate_strict().unwrap();

    // Nested container inside a tiny root object falls back to the general
    // decoder and must produce the same bytes/equality.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    b.key(b"b").unwrap();
    b.begin_object().unwrap();
    b.key(b"c").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    let nested = b.finish().unwrap();
    let nb = nested.encode_fhbin().unwrap();
    assert_eq!(decode(&nb).unwrap(), nested);

    // Nine scalar members exceed the small-root fast path.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..9 {
        b.key(format!("k{i}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    let nine = b.finish().unwrap();
    let nbytes = nine.encode_fhbin().unwrap();
    assert_eq!(decode(&nbytes).unwrap(), nine);

    // Duplicate keys in a small scalar root object (including empty keys) are
    // rejected with DuplicateKey.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"").unwrap();
    b.int(1).unwrap();
    b.key(b"other").unwrap();
    b.int(2).unwrap();
    b.key(b"").unwrap();
    b.int(3).unwrap();
    b.end_object().unwrap();
    let dup = b.finish().unwrap();
    let db = dup.encode_fhbin().unwrap();
    assert_eq!(decode(&db).unwrap_err().code(), ErrorCode::DuplicateKey);

    // Invalid tag / truncation in the fast-path structure never panics.
    let bad_tag = raw_fhbin(0, &[0x3A, 0x01, b'a', 0xE9], &[], &[]);
    assert_eq!(decode(&bad_tag).unwrap_err().code(), ErrorCode::InvalidTag);
    let valid_small = raw_fhbin(0, &[0x3A, 0x01, b'a', 0x6A], &[], &[]);
    for cut in 0..valid_small.len() {
        assert!(decode(&valid_small[..cut]).is_err(), "cut {cut}");
    }
    let decoded_small = decode(&valid_small).unwrap();
    assert_eq!(
        decoded_small.root().get_key(b"a").unwrap().as_i64(),
        Some(1)
    );

    // Extra segment disables the fast path but still decodes identically.
    let with_extra = raw_fhbin(
        0x02,
        &[0x3B, 0x01, b'a', 0x6A, 0x01, b'b', 0x6B],
        &[],
        &[0, 0, 0],
    );
    let de = decode(&with_extra).unwrap();
    assert_eq!(de.root().get_key(b"a").unwrap().as_i64(), Some(1));
    assert_eq!(de.root().get_key(b"b").unwrap().as_i64(), Some(2));
}

#[test]
fn ac01_dict_key_length_boundaries() {
    // Exercise key equality paths for empty, 1..8, 9..16 and >16 byte keys.
    let keys: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"a".to_vec(),
        b"ab".to_vec(),
        b"abc".to_vec(),
        b"abcd".to_vec(),
        b"abcde".to_vec(),
        b"abcdefgh".to_vec(),
        b"abcdefghi".to_vec(),
        b"abcdefghijklmnop".to_vec(),
        b"abcdefghijklmnopq".to_vec(),
        b"long_key_abcdefghijklmnopqrstuvwx".to_vec(),
    ];
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for r in 0..40 {
        b.begin_object().unwrap();
        for (ki, k) in keys.iter().enumerate() {
            b.key(k).unwrap();
            b.int((r * keys.len() + ki) as i64).unwrap();
        }
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    assert!(decoded == doc);
    decoded.validate_strict().unwrap();
    assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
}

#[test]
fn ac01_small_root_object_depth_fallback() {
    // Root object small node stream with nesting deeper than the fast stack
    // limit must fall back to the general decoder.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"deep").unwrap();
    for _ in 0..20 {
        b.begin_array().unwrap();
    }
    b.int(1).unwrap();
    for _ in 0..20 {
        b.end_array().unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    assert!(bytes.len() < 160);
    let decoded = decode(&bytes).unwrap();
    assert!(decoded == doc);
    assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
}

#[test]
fn ac02_v2_tag_canonical_forms() {
    // Fixint boundaries -32 and 127 are single-byte tags.
    let bytes = raw_fhbin(0, &[0x49], &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_i64(), Some(-32));
    let bytes = raw_fhbin(0, &[0xE8], &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_i64(), Some(127));

    // Values just outside the fixint range use tag 0x03.
    let mut node = vec![0x03];
    encode_varint(
        ((-33i64) as u64) << 1 ^ (((-33i64) >> 63) as u64),
        &mut node,
    );
    let bytes = raw_fhbin(0, &node, &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_i64(), Some(-33));
    let mut node = vec![0x03];
    encode_varint((128i64 as u64) << 1, &mut node);
    let bytes = raw_fhbin(0, &node, &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_i64(), Some(128));

    // Short text/bin forms.
    let bytes = raw_fhbin(0, &[0x09], &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_str().unwrap(), "");
    let mut node = vec![0x0D]; // short text len 4
    node.extend_from_slice(b"abcd");
    let bytes = raw_fhbin(0, &node, &[], &[]);
    assert_eq!(decode(&bytes).unwrap().root().as_str().unwrap(), "abcd");
    let bytes = raw_fhbin(0, &[0x1B, 1, 2], &[], &[]); // short bin len 2
    assert_eq!(
        decode(&bytes).unwrap().root().as_bytes(),
        Some(&[1u8, 2][..])
    );

    // Non-canonical long forms are rejected.
    let bytes = raw_fhbin(0, &[0x03, 0x54], &[], &[]); // zigzag 42 via long tag
    assert_eq!(
        decode(&bytes).unwrap_err().code(),
        ErrorCode::InvalidStructure
    );
    let mut node = vec![0x05, 5];
    node.extend_from_slice(b"hello");
    let bytes = raw_fhbin(0, &node, &[], &[]);
    assert_eq!(
        decode(&bytes).unwrap_err().code(),
        ErrorCode::InvalidStructure
    );
    let bytes = raw_fhbin(0, &[0x06, 0x00], &[], &[]);
    assert_eq!(
        decode(&bytes).unwrap_err().code(),
        ErrorCode::InvalidStructure
    );
    let bytes = raw_fhbin(0, &[0x07, 0x01, 0x00], &[], &[]);
    assert_eq!(
        decode(&bytes).unwrap_err().code(),
        ErrorCode::InvalidStructure
    );
    let bytes = raw_fhbin(0, &[0x08, 0x00], &[], &[]);
    assert_eq!(
        decode(&bytes).unwrap_err().code(),
        ErrorCode::InvalidStructure
    );

    // Short containers, including empty.
    let bytes = raw_fhbin(0, &[0x29], &[], &[]); // short array 0
    assert!(decode(&bytes).unwrap().root().is_array());
    let bytes = raw_fhbin(0, &[0x39], &[], &[]); // short object 0
    assert!(decode(&bytes).unwrap().root().is_object());
    let bytes = raw_fhbin(0, &[0x2B, 0x6A, 0x6B], &[], &[]); // array len 2
    let d = decode(&bytes).unwrap();
    assert_eq!(d.root().get_index(0).unwrap().as_i64(), Some(1));
    assert_eq!(d.root().get_index(1).unwrap().as_i64(), Some(2));

    // Reserved tags and non-canonical tag payloads.
    for tag in [0xE9u8, 0xEA, 0xFF] {
        let bytes = raw_fhbin(0, &[tag], &[], &[]);
        assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::InvalidTag);
    }
}
