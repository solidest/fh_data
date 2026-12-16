//! FhBin encoder integer boundary golden vectors and small-array indexing.

use fh_data::*;

fn doc_with_root_node(node: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(10 + node.len());
    out.extend_from_slice(b"FHB2");
    out.push(2);
    out.push(0);
    out.extend_from_slice(&(node.len() as u32).to_le_bytes());
    out.extend_from_slice(node);
    out
}

#[test]
fn fhbin_integer_encoding_boundaries_match_golden_bytes() {
    // Canonical v2 node bytes for scalar Int values around every encoding
    // threshold (FixInt / 1-byte zigzag / 2-byte zigzag / 3-byte zigzag).
    let cases: &[(i64, &[u8])] = &[
        (0, &[0x69]),
        (-32, &[0x49]),
        (-1, &[0x68]),
        (31, &[0x88]),
        (63, &[0xa8]),
        (64, &[0xa9]),
        (127, &[0xe8]),
        (128, &[0x03, 0x80, 0x02]),
        (8191, &[0x03, 0xfe, 0x7f]),
        (8192, &[0x03, 0x80, 0x80, 0x01]),
        (-33, &[0x03, 0x41]),
        (-64, &[0x03, 0x7f]),
        (-65, &[0x03, 0x81, 0x01]),
    ];
    for &(v, node) in cases {
        let mut b = DocBuilder::new();
        b.int(v).unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.encode_fhbin().unwrap();
        assert_eq!(wire, doc_with_root_node(node), "golden mismatch for {v}");
        let decoded = decode(&wire).unwrap();
        assert_eq!(decoded.root().as_i64(), Some(v));
        assert_eq!(decoded.encode_fhbin().unwrap(), wire);
    }

    // i64 extremes roundtrip deterministically and remain canonical.
    for v in [
        i64::MIN,
        i64::MAX,
        i64::MIN + 1,
        i64::MAX - 1,
        -1 << 62,
        1 << 62,
    ] {
        let mut b = DocBuilder::new();
        b.int(v).unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.encode_fhbin().unwrap();
        let decoded = decode(&wire).unwrap();
        assert_eq!(decoded.root().as_i64(), Some(v), "v={v}");
        assert_eq!(decoded.encode_fhbin().unwrap(), wire);
    }
    // Full i64::MIN node bytes: tag 0x03 + LEB128(u64::MAX) (9 x 0xff + 0x01).
    let mut b = DocBuilder::new();
    b.int(i64::MIN).unwrap();
    let doc = b.finish().unwrap();
    let mut expected = vec![0x03u8];
    expected.extend_from_slice(&[0xff; 9]);
    expected.push(0x01);
    assert_eq!(doc.encode_fhbin().unwrap(), doc_with_root_node(&expected));
}

#[test]
fn fhbin_array_and_mixed_subtree_encoding_determinism() {
    // Array of mixed scalar/container children exercises both the scalar fast
    // path and frame fallback, and subtree encodings for nested nodes.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    let ints = [
        i64::MIN,
        -8193,
        -8192,
        -65,
        -64,
        -33,
        -32,
        -1,
        0,
        31,
        63,
        64,
        127,
        128,
        8191,
        8192,
        i64::MAX,
    ];
    for v in ints {
        b.int(v).unwrap();
    }
    b.begin_array().unwrap();
    for i in 0..32i64 {
        b.int(i * 1000).unwrap();
    }
    b.end_array().unwrap();
    b.begin_object().unwrap();
    b.key(b"k").unwrap();
    b.str("value").unwrap();
    b.key(b"n").unwrap();
    b.int(-7).unwrap();
    b.end_object().unwrap();
    b.bool(true).unwrap();
    b.null().unwrap();
    b.dec(-0.0).unwrap();
    b.bytes(&[0, 1, 2, 255]).unwrap();
    b.str("text").unwrap();
    b.begin_array().unwrap();
    for i in 0..64i64 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    let wire = doc.encode_fhbin().unwrap();
    let decoded = decode(&wire).unwrap();
    assert!(decoded == doc);
    assert!(decoded.eq_ordered(&doc));
    assert_eq!(decoded.encode_fhbin().unwrap(), wire);
    // Reused buffer path yields byte-identical output.
    let mut out = Vec::with_capacity(wire.len() + 32);
    doc.encode_fhbin_into(&mut out).unwrap();
    assert_eq!(out, wire);
    // Every node's subtree encoding decodes to an equivalent small document.
    for id in 0..doc.node_count() as NodeId {
        let node = doc.node(id);
        let sub = node.encode_fhbin().unwrap();
        let sub_doc = decode(&sub).unwrap();
        sub_doc.validate().unwrap();
        assert_eq!(sub_doc.encode_fhbin().unwrap(), sub);
    }
}

#[test]
fn small_array_access_skips_nested_subtrees() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.int(10).unwrap();
    b.begin_array().unwrap();
    b.int(20).unwrap();
    b.int(21).unwrap();
    b.end_array().unwrap();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(30).unwrap();
    b.end_object().unwrap();
    for i in 0..24i64 {
        b.int(100 + i).unwrap();
    }
    b.str("tail").unwrap();
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    let root = doc.root();
    assert_eq!(root.len(), 28);
    assert_eq!(root.get_index(0).unwrap().as_i64(), Some(10));
    assert_eq!(root.get_index(1).unwrap().tag(), ValueTag::Array);
    assert_eq!(
        root.get_index(1).unwrap().get_index(1).unwrap().as_i64(),
        Some(21)
    );
    assert_eq!(root.get_index(2).unwrap().tag(), ValueTag::Object);
    assert_eq!(
        root.get_index(2).unwrap().get_key(b"a").unwrap().as_i64(),
        Some(30)
    );
    assert_eq!(root.get_index(3).unwrap().as_i64(), Some(100));
    assert_eq!(root.get_index(17).unwrap().as_i64(), Some(114));
    assert_eq!(root.get_index(26).unwrap().as_i64(), Some(123));
    assert_eq!(root.get_index(27).unwrap().as_str().unwrap(), "tail");
    assert!(root.get_index(28).is_none());
    assert!(root.get_index(usize::MAX).is_none());
    // Calling get_index on a non-array returns None.
    let obj = root.get_index(2).unwrap();
    assert!(obj.get_index(0).is_none());
    assert!(root.get_index(1).unwrap().get_index(2).is_none());
    // Out-of-range id via NodeView::node on a decoded document is safe.
    assert!(doc.try_node(doc.node_count() as NodeId).is_none());
}

#[test]
fn fhbin_scalar_and_empty_container_vectors() {
    // Root scalar/empty container determinism and byte stability across repeats.
    for mut b in [
        {
            let mut b = DocBuilder::new();
            b.null().unwrap();
            b
        },
        {
            let mut b = DocBuilder::new();
            b.bool(false).unwrap();
            b
        },
        {
            let mut b = DocBuilder::new();
            b.begin_array().unwrap();
            b.end_array().unwrap();
            b
        },
        {
            let mut b = DocBuilder::new();
            b.begin_object().unwrap();
            b.end_object().unwrap();
            b
        },
        {
            let mut b = DocBuilder::new();
            b.dec(f64::NAN).unwrap();
            b
        },
    ] {
        let doc = b.finish().unwrap();
        let wire = doc.encode_fhbin().unwrap();
        let decoded = decode(&wire).unwrap();
        assert!(decoded == doc);
        assert_eq!(decoded.encode_fhbin().unwrap(), wire);
    }
}
