mod common;

use common::*;
use fh_data::*;

#[test]
fn decode_limits_node_key_bytes_budgets() {
    let doc = sample_doc();
    let bytes = doc.encode_fhbin().unwrap();
    let nodes = doc.node_count();

    // Unlimited limits behave exactly like decode.
    let unlim = decode_with_limits(&bytes, DecodeLimits::unlimited()).unwrap();
    assert!(unlim == doc);
    let owned = decode_owned_with_limits(bytes.clone(), DecodeLimits::unlimited()).unwrap();
    assert!(owned == doc);

    // Node budget boundary.
    let ok = DecodeLimits {
        max_nodes: nodes,
        ..DecodeLimits::unlimited()
    };
    assert!(decode_with_limits(&bytes, ok).unwrap() == doc);
    let too_few = DecodeLimits {
        max_nodes: nodes - 1,
        ..DecodeLimits::unlimited()
    };
    assert_eq!(
        decode_with_limits(&bytes, too_few).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );

    // Keys budget boundary on a small explicit 2-member object.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    b.key(b"b").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    let two = b.finish().unwrap();
    let two_bytes = two.encode_fhbin().unwrap();
    let one_key = DecodeLimits {
        max_keys: 1,
        ..DecodeLimits::unlimited()
    };
    assert_eq!(
        decode_with_limits(&two_bytes, one_key).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    let two_keys = DecodeLimits {
        max_keys: 2,
        ..DecodeLimits::unlimited()
    };
    assert!(decode_with_limits(&two_bytes, two_keys).unwrap() == two);

    // Allocation byte budget.
    let tiny = DecodeLimits {
        max_alloc_bytes: 64,
        ..DecodeLimits::unlimited()
    };
    assert_eq!(
        decode_with_limits(&two_bytes, tiny).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    let generous = DecodeLimits {
        max_alloc_bytes: 1 << 20,
        ..DecodeLimits::unlimited()
    };
    assert!(decode_with_limits(&bytes, generous).unwrap() == doc);
}

#[test]
fn decode_limits_hash_scratch_and_malformed_root() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..200 {
        b.key(format!("wide_{i:03}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    let wide = b.finish().unwrap();
    let wide_bytes = wide.encode_fhbin().unwrap();

    // Enough for tables, but not enough for the wide-object scratch table
    // (200 keys need ~2400 bytes of scratch alongside tables).
    let table_only = DecodeLimits {
        max_alloc_bytes: wide.node_count() * 16 + 200 * 8 + 1024,
        ..DecodeLimits::unlimited()
    };
    assert_eq!(
        decode_with_limits(&wide_bytes, table_only)
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );
    let enough = DecodeLimits {
        max_alloc_bytes: 1 << 20,
        ..DecodeLimits::unlimited()
    };
    assert!(decode_with_limits(&wide_bytes, enough).unwrap() == wide);

    // Malformed huge root child count is rejected with small budgets and
    // does not attempt proportional allocation.
    let mut node = Vec::new();
    node.push(0x07); // long array
    encode_varint(u32::MAX as u64 - 1, &mut node);
    let raw = raw_fhbin(0, &node, &[], &[]);
    let limits = DecodeLimits {
        max_nodes: 16,
        max_keys: 16,
        max_alloc_bytes: 1024,
    };
    assert!(decode_with_limits(&raw, limits).is_err());
}
