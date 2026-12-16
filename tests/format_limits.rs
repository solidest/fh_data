#![cfg(any(feature = "json", feature = "toml", feature = "msgpack"))]

//! Resource-limit tests for external format parsers.

use fh_data::*;

fn limits(max_nodes: usize, max_keys: usize, max_alloc_bytes: usize) -> DecodeLimits {
    DecodeLimits {
        max_nodes,
        max_keys,
        max_alloc_bytes,
    }
}

#[cfg(feature = "json")]
#[test]
fn json_decode_limits() {
    // Node budget: [1,2,3] has root + 3 scalars = 4 nodes.
    let ok = Doc::from_json_with_limits("[1,2,3]", limits(4, 16, 4096)).unwrap();
    assert_eq!(ok.root().len(), 3);
    let e = Doc::from_json_with_limits("[1,2,3]", limits(3, 16, 4096)).unwrap_err();
    assert_eq!(e.code(), ErrorCode::LimitExceeded);
    // Scalar root requires one node.
    assert!(Doc::from_json_with_limits("1", limits(1, 0, 1024)).is_ok());
    assert_eq!(
        Doc::from_json_with_limits("1", limits(0, 0, 1024))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Key budget.
    let src = r#"{"a":1,"b":2,"c":3}"#;
    assert!(Doc::from_json_with_limits(src, limits(16, 3, 4096)).is_ok());
    let e = Doc::from_json_with_limits(src, limits(16, 2, 4096)).unwrap_err();
    assert_eq!(e.code(), ErrorCode::LimitExceeded);

    // Allocation budget: borrowed unescaped payload is not counted; escaped
    // payload needs temporary/aux storage and is bounded.
    let long = "x".repeat(8192);
    let unescaped = format!("{{\"s\":\"{long}\"}}");
    assert!(Doc::from_json_with_limits(&unescaped, limits(16, 4, 4096)).is_ok());
    let escaped = format!("{{\"s\":\"{}\"}}", "\\n".repeat(4096));
    let e = Doc::from_json_with_limits(&escaped, limits(16, 4, 2048)).unwrap_err();
    assert_eq!(e.code(), ErrorCode::LimitExceeded);
    assert!(Doc::from_json_with_limits(&escaped, limits(16, 4, 100_000)).is_ok());

    // Slice and owned variants enforce the same limits.
    assert_eq!(
        Doc::from_json_slice_with_limits(unescaped.as_bytes(), limits(16, 4, 4096))
            .unwrap()
            .get_path("s")
            .unwrap()
            .as_str()
            .unwrap()
            .len(),
        8192
    );
    assert_eq!(
        Doc::from_json_owned_with_limits(unescaped.clone(), limits(1, 4, 4096))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Unlimited limits match from_json behavior on a valid large input.
    let u = DecodeLimits::unlimited();
    assert!(Doc::from_json_with_limits(&escaped, u).is_ok());
    assert!(
        Doc::from_json_with_limits("{\"a\":1,\"a\":2}", u)
            .unwrap_err()
            .code()
            == ErrorCode::DuplicateKey
    );
}

#[cfg(feature = "msgpack")]
#[test]
fn msgpack_decode_limits() {
    // Array of 5 integers: root + 5 = 6 nodes.
    let wire = [0x95, 1, 2, 3, 4, 5];
    assert!(Doc::from_msgpack_with_limits(&wire, limits(6, 0, 4096)).is_ok());
    let e = Doc::from_msgpack_with_limits(&wire, limits(5, 0, 4096)).unwrap_err();
    assert_eq!(e.code(), ErrorCode::LimitExceeded);

    // Map {"a":1,"b":2}: 3 nodes, 2 keys.
    let map = [0x82, 0xa1, b'a', 1, 0xa1, b'b', 2];
    assert!(Doc::from_msgpack_with_limits(&map, limits(3, 2, 4096)).is_ok());
    assert_eq!(
        Doc::from_msgpack_with_limits(&map, limits(3, 1, 4096))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );
    assert_eq!(
        Doc::from_msgpack_owned_with_limits(map.to_vec(), limits(2, 2, 4096))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Allocation budget counts node/key logical allocations, not borrowed
    // str/bin payload bytes.
    let mut big = vec![0xdb];
    let len = 16 * 1024u32;
    big.extend_from_slice(&len.to_be_bytes());
    big.extend(std::iter::repeat_n(b'x', len as usize));
    assert!(Doc::from_msgpack_with_limits(&big, limits(1, 0, 16)).is_ok());
    assert_eq!(
        Doc::from_msgpack_with_limits(&big, limits(1, 0, 8))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Unlimited path preserves normal error priority.
    let e = Doc::from_msgpack_with_limits(
        &[0xcf, 0x80, 0, 0, 0, 0, 0, 0, 0],
        DecodeLimits::unlimited(),
    )
    .unwrap_err();
    assert_eq!(e.code(), ErrorCode::ValueOutOfRange);
}

#[cfg(feature = "toml")]
#[test]
fn toml_decode_limits() {
    // Root table + two scalar values = 3 nodes, 2 keys.
    let src = "a = 1\nb = 2\n";
    assert!(Doc::from_toml_with_limits(src, limits(3, 2, 4096)).is_ok());
    assert_eq!(
        Doc::from_toml_with_limits(src, limits(2, 2, 4096))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );
    assert_eq!(
        Doc::from_toml_with_limits(src, limits(3, 1, 4096))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Allocation budget includes copied strings (owned document).
    let long = "x".repeat(4096);
    let src = format!("a = \"{long}\"\n");
    assert!(Doc::from_toml_with_limits(&src, limits(4, 2, 8192)).is_ok());
    assert_eq!(
        Doc::from_toml_with_limits(&src, limits(4, 2, 1024))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Deep (>16, dedicated stack thread) documents also enforce limits.
    let mut deep = String::from("a = ");
    for _ in 0..20 {
        deep.push_str("{ a = ");
    }
    deep.push('1');
    for _ in 0..20 {
        deep.push_str(" }");
    }
    assert!(Doc::from_toml_with_limits(&deep, DecodeLimits::unlimited()).is_ok());
    assert_eq!(
        Doc::from_toml_with_limits(&deep, limits(10, 100, 100_000))
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Syntax errors still take priority before limit checks.
    let e = Doc::from_toml_with_limits("a = \n", limits(1, 1, 16)).unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
}
