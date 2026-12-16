mod common;

use common::*;
use fh_data::*;

#[test]
fn ac09_wide_object_no_quadratic_degradation_and_index() {
    const N: usize = 4_000;
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..N {
        b.key(format!("member_key_{i}").as_bytes()).unwrap();
        b.int(i as i64).unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    doc.validate().unwrap();
    doc.validate_strict().unwrap();

    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    assert!(decoded == doc);
    decoded.validate_strict().unwrap();

    let idx = decoded.object_index(0).unwrap();
    for i in (0..N).step_by(37) {
        let key = format!("member_key_{i}");
        let nid = idx.get(key.as_bytes()).unwrap();
        assert_eq!(decoded.node(nid).as_i64(), Some(i as i64));
    }
    assert!(idx.get(b"absent").is_none());

    // Wide duplicate key detection uses the reusable hash set and finds duplicates.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..N {
        b.key(format!("member_key_{i}").as_bytes()).unwrap();
        b.int(i as i64).unwrap();
    }
    b.key(format!("member_key_{}", N / 2).as_bytes()).unwrap();
    b.int(-1).unwrap();
    b.end_object().unwrap();
    let dup = b.finish().unwrap();
    assert_eq!(
        dup.validate_strict().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    let dup_bytes = dup.encode_fhbin().unwrap();
    assert_eq!(
        decode(&dup_bytes).unwrap_err().code(),
        ErrorCode::DuplicateKey
    );

    // Editing a wide object remains correct.
    let mut m = decoded.to_mut().unwrap();
    m.insert_new(0, b"new_key", Value::Int(7)).unwrap();
    assert_eq!(m.as_doc().root().len(), N + 1);
    m.remove_key(0, b"member_key_10").unwrap();
    assert_eq!(m.as_doc().root().len(), N);
    m.insert(0, b"member_key_20", Value::Int(99)).unwrap();
    assert_eq!(
        m.as_doc()
            .root()
            .get_key(b"member_key_20")
            .unwrap()
            .as_i64(),
        Some(99)
    );
    m.as_doc().validate().unwrap();
    let keys: Vec<Vec<u8>> = m
        .as_doc()
        .root()
        .entries()
        .map(|(k, _)| k.to_vec())
        .collect();
    assert_eq!(keys.len(), N);
    assert_eq!(keys[9], b"member_key_9");
    assert_eq!(keys[10], b"member_key_11");
    assert_eq!(keys[19], b"member_key_20");
    assert_eq!(keys[N - 1], b"new_key");
}

#[test]
fn ac09_large_document_roundtrip() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..50_000 {
        if i % 3 == 0 {
            b.int(i).unwrap();
        } else if i % 3 == 1 {
            b.str("some repeated string value").unwrap();
        } else {
            b.bool(i % 2 == 0).unwrap();
        }
    }
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    doc.validate().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.root().len(), 50_000);
    assert!(decoded == doc);
    assert_eq!(decoded.encode_fhbin().unwrap(), bytes);
}

#[test]
fn ac09_depth_and_size_limits() {
    // Depth 129 rejected on decode and builder.
    let depth129 = raw_nested_arrays(129);
    assert_eq!(decode(&depth129).unwrap_err().code(), ErrorCode::DepthLimit);

    // Declared huge segment sizes do not allocate huge memory; rejected quickly.
    let huge = raw_fhbin(0, &[0x00], &[], &[]);
    let mut h = huge.clone();
    h[12..16].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
    assert!(decode(&h).is_err());

    // Overflowing total_len sum rejected.
    let mut h = huge.clone();
    h[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    h[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    h[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    h[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode(&h).is_err());

    // Deep Value construction limit through DocMut.
    let mut v = Value::Null;
    for _ in 0..129 {
        v = Value::Array(vec![v]);
    }
    assert_eq!(
        DocMut::from_value(v).unwrap_err().code(),
        ErrorCode::DepthLimit
    );

    // 128 levels allowed.
    let mut v = Value::Null;
    for _ in 0..128 {
        v = Value::Array(vec![v]);
    }
    let m = DocMut::from_value(v).unwrap();
    m.as_doc().validate().unwrap();
}

#[test]
fn ac05_wide_object_batch_edit_index_consistency() {
    let mut m = DocMut::empty_object();
    let n = 5_000usize;
    for i in 0..n {
        m.insert(0, format!("k{i:05}").as_bytes(), i as i64)
            .unwrap();
    }
    assert_eq!(m.as_doc().root().len(), n);
    for i in (0..n).step_by(97) {
        assert_eq!(
            m.as_doc()
                .root()
                .get_key(format!("k{i:05}").as_bytes())
                .unwrap()
                .as_i64(),
            Some(i as i64)
        );
    }

    // Replacing a member with a larger subtree changes node ids of later siblings.
    m.insert(
        0,
        b"k02500",
        Value::Array(vec![Value::Int(1), Value::Int(2), Value::Int(3)]),
    )
    .unwrap();
    assert_eq!(
        m.as_doc().root().get_key(b"k04000").unwrap().as_i64(),
        Some(4000)
    );
    assert_eq!(m.as_doc().root().get_key(b"k02500").unwrap().len(), 3);

    // Remove and take on the cached wide object.
    m.remove_key(0, b"k01000").unwrap();
    assert!(m.as_doc().root().get_key(b"k01000").is_none());
    assert_eq!(
        m.as_doc().root().get_key(b"k04999").unwrap().as_i64(),
        Some(4999)
    );
    let taken = m.take_key(0, b"k04999").unwrap();
    assert_eq!(taken, Value::Int(4999));
    assert!(m.as_doc().root().get_key(b"k04999").is_none());

    // Insert_new and set_path continue to work with the cache.
    m.insert_new(0, b"new_key", Value::Int(-1)).unwrap();
    assert_eq!(
        m.as_doc().root().get_key(b"new_key").unwrap().as_i64(),
        Some(-1)
    );
    m.set_path("k01234", Value::Int(9999)).unwrap();
    assert_eq!(
        m.as_doc().root().get_key(b"k01234").unwrap().as_i64(),
        Some(9999)
    );
    m.as_doc().validate().unwrap();

    // Wide object nested in an array: edits before it shift its node ids.
    let mut root = DocMut::empty_array();
    let wide = root.push(0, Value::Object(vec![])).unwrap();
    for i in 0..100 {
        root.insert(wide, format!("n{i:03}").as_bytes(), i as i64)
            .unwrap();
    }
    root.insert_at(0, 0, Value::Int(-1)).unwrap();
    let shifted_wide = root.as_doc().root().get_index(1).unwrap().id();
    assert_eq!(
        root.as_doc()
            .node(shifted_wide)
            .get_key(b"n050")
            .unwrap()
            .as_i64(),
        Some(50)
    );
    root.remove(0, 0).unwrap();
    let restored_wide = root.as_doc().root().get_index(0).unwrap().id();
    assert_eq!(
        root.as_doc()
            .node(restored_wide)
            .get_key(b"n099")
            .unwrap()
            .as_i64(),
        Some(99)
    );
    root.as_doc().validate().unwrap();
}

#[test]
fn ac09_wide_duplicate_key_positions() {
    const N: usize = 2_000;
    // Duplicate occurrence positions: first member, adjacent, last, and the
    // extreme pair (first and last sharing one key).
    for pattern in 0..4 {
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        match pattern {
            0 => {
                b.key(b"k_0000").unwrap();
                b.int(0).unwrap();
                for i in 0..N {
                    b.key(format!("k_{i:04}").as_bytes()).unwrap();
                    b.int(i as i64).unwrap();
                }
            }
            1 => {
                for i in 0..N {
                    b.key(format!("k_{i:04}").as_bytes()).unwrap();
                    b.int(i as i64).unwrap();
                    if i == N / 2 {
                        b.key(format!("k_{i:04}").as_bytes()).unwrap();
                        b.int(-1).unwrap();
                    }
                }
            }
            2 => {
                for i in 0..N {
                    b.key(format!("k_{i:04}").as_bytes()).unwrap();
                    b.int(i as i64).unwrap();
                }
                b.key(format!("k_{:04}", N - 1).as_bytes()).unwrap();
                b.int(-1).unwrap();
            }
            _ => {
                for i in 0..N {
                    let idx = if i == N - 1 { 0 } else { i };
                    b.key(format!("k_{idx:04}").as_bytes()).unwrap();
                    b.int(idx as i64).unwrap();
                }
            }
        }
        b.end_object().unwrap();
        let doc = b.finish().unwrap();
        assert_eq!(
            doc.validate_strict().unwrap_err().code(),
            ErrorCode::DuplicateKey,
            "pattern {pattern}"
        );
        let bytes = doc.encode_fhbin().unwrap();
        assert_eq!(
            decode(&bytes).unwrap_err().code(),
            ErrorCode::DuplicateKey,
            "pattern {pattern}"
        );
    }
}

#[test]
fn ac09_wide_decode_validation_paths() {
    // Path 1: root wide inline object whose values are scalars/arrays only ->
    // direct key-table validation shortcut.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..12 {
        b.key(format!("k{i:02}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    assert_eq!(decode(&bytes).unwrap(), doc);

    // Duplicate root key on the shortcut path is rejected.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..12 {
        b.key(format!("k{i:02}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.key(b"k05").unwrap();
    b.int(99).unwrap();
    b.end_object().unwrap();
    let dup = b.finish().unwrap();
    assert_eq!(
        decode(&dup.encode_fhbin().unwrap()).unwrap_err().code(),
        ErrorCode::DuplicateKey
    );

    // Long keys >16 bytes (hashed with first/last/middle chunks) round-trip
    // and duplicates are still caught exactly.
    let long_prefix = b"prefix_0123456789_";
    let long_suffix = b"_000000000_suffix";
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..10 {
        let k = format!(
            "{}{:02}{}",
            String::from_utf8_lossy(long_prefix),
            i,
            String::from_utf8_lossy(long_suffix)
        );
        b.key(k.as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    let long_doc = b.finish().unwrap();
    let long_bytes = long_doc.encode_fhbin().unwrap();
    assert_eq!(decode(&long_bytes).unwrap(), long_doc);
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..10 {
        let k = format!(
            "{}{:02}{}",
            String::from_utf8_lossy(long_prefix),
            i,
            String::from_utf8_lossy(long_suffix)
        );
        b.key(k.as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    let dup_key = format!(
        "{}{:02}{}",
        String::from_utf8_lossy(long_prefix),
        7,
        String::from_utf8_lossy(long_suffix)
    );
    b.key(dup_key.as_bytes()).unwrap();
    b.int(-1).unwrap();
    b.end_object().unwrap();
    let long_dup = b.finish().unwrap();
    assert_eq!(
        decode(&long_dup.encode_fhbin().unwrap())
            .unwrap_err()
            .code(),
        ErrorCode::DuplicateKey
    );

    // Path 2: root wide object with a nested object key (keys.len > root
    // child count) uses the node-based root validator.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..10 {
        b.key(format!("r{i:02}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.key(b"nested").unwrap();
    b.begin_object().unwrap();
    b.key(b"inner").unwrap();
    b.int(7).unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    let nested_doc = b.finish().unwrap();
    let nested_bytes = nested_doc.encode_fhbin().unwrap();
    assert_eq!(decode(&nested_bytes).unwrap(), nested_doc);

    // Path 3: nested wide object inside a root array uses the general scan.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.begin_object().unwrap();
    for i in 0..12 {
        b.key(format!("n{i:02}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    b.end_array().unwrap();
    let array_doc = b.finish().unwrap();
    let array_bytes = array_doc.encode_fhbin().unwrap();
    assert_eq!(decode(&array_bytes).unwrap(), array_doc);

    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.begin_object().unwrap();
    for i in 0..12 {
        b.key(format!("n{i:02}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.key(b"n03").unwrap();
    b.int(99).unwrap();
    b.end_object().unwrap();
    b.end_array().unwrap();
    let array_dup = b.finish().unwrap();
    assert_eq!(
        decode(&array_dup.encode_fhbin().unwrap())
            .unwrap_err()
            .code(),
        ErrorCode::DuplicateKey
    );
}

#[test]
fn ac09_multiple_wide_objects_key_uniqueness() {
    // Regression: two wide objects (>32 members) in one document share key
    // "a"; the second object grows the validation table and must not see
    // stale slots from the first object.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    for i in 0..32 {
        b.key(format!("x{i:02}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(2).unwrap();
    for i in 0..48 {
        b.key(format!("y{i:02}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    doc.validate_strict().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    decoded.validate_strict().unwrap();
    decoded.to_mut().unwrap().validate_strict().unwrap();
    assert!(decoded == doc);
}

#[test]
fn ac09_wide_keys_with_middle_gap_bytes() {
    // Keys of length 26 differ only in bytes 16..18 (between full 8-byte
    // chunks and the trailing chunk); hashing must cover those bytes.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..600u32 {
        let mut key = [b'a'; 26];
        key[16] = (i & 0xff) as u8;
        key[17] = (i >> 8) as u8;
        for (j, slot) in key[18..].iter_mut().enumerate() {
            *slot = b'z' + (j as u8 % 4);
        }
        b.key(key).unwrap();
        b.int(i as i64).unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    assert!(decoded == doc);
    decoded.validate_strict().unwrap();
}
