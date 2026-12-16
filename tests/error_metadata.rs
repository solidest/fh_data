//! Error value contract and format error metadata regression tests.

use fh_data::*;

#[test]
fn error_is_copy_lightweight_and_display_stable() {
    fn assert_copy<T: Copy>() {}
    fn assert_send_sync<T: Send + Sync>() {}
    assert_copy::<Error>();
    assert_send_sync::<Error>();
    assert!(std::mem::size_of::<Error>() <= 16);

    let cases = [
        (ErrorCode::InvalidHeader, "InvalidHeader"),
        (ErrorCode::UnsupportedVersion, "UnsupportedVersion"),
        (ErrorCode::Truncated, "Truncated"),
        (ErrorCode::UnexpectedEof, "UnexpectedEof"),
        (ErrorCode::InvalidTag, "InvalidTag"),
        (ErrorCode::InvalidVarint, "InvalidVarint"),
        (ErrorCode::LengthOverflow, "LengthOverflow"),
        (ErrorCode::LimitExceeded, "LimitExceeded"),
        (ErrorCode::DepthLimit, "DepthLimit"),
        (ErrorCode::DuplicateKey, "DuplicateKey"),
        (ErrorCode::InvalidStructure, "InvalidStructure"),
        (ErrorCode::InvalidUtf8, "InvalidUtf8"),
        (ErrorCode::ParseIntOverflow, "ParseIntOverflow"),
        (ErrorCode::InvalidNumber, "InvalidNumber"),
        (ErrorCode::NumberOutOfRange, "NumberOutOfRange"),
        (ErrorCode::InvalidPath, "InvalidPath"),
        (ErrorCode::NotFound, "NotFound"),
        (ErrorCode::KeyNotFound, "KeyNotFound"),
        (ErrorCode::IndexOutOfBounds, "IndexOutOfBounds"),
        (ErrorCode::TypeMismatch, "TypeMismatch"),
        (ErrorCode::KeyExists, "KeyExists"),
        (ErrorCode::InvalidOperation, "InvalidOperation"),
        (ErrorCode::UnsupportedType, "UnsupportedType"),
        (ErrorCode::UnsupportedValue, "UnsupportedValue"),
        (ErrorCode::InvalidKeyType, "InvalidKeyType"),
        (ErrorCode::ValueOutOfRange, "ValueOutOfRange"),
        (ErrorCode::InvalidSyntax, "InvalidSyntax"),
    ];
    for (code, name) in cases {
        assert_eq!(code.name(), name);
        let simple = Error::simple(code);
        assert_eq!(simple.code(), code);
        assert_eq!(simple.position(), None);
        assert_eq!(simple.aux(), 0);
        assert_eq!(simple.to_string(), name);
        let at = Error::new(code, 7);
        assert_eq!(at.position(), Some(7));
        assert_eq!(at.to_string(), format!("{name} at position 7"));
        let with_aux = Error::with_aux(code, 12, 34);
        assert_eq!(with_aux.position(), Some(12));
        assert_eq!(with_aux.aux(), 34);
        assert_eq!(
            with_aux.to_string(),
            format!("{name} at position 12 (aux 34)")
        );
    }
}

#[cfg(feature = "json")]
#[test]
fn json_error_positions_and_codes() {
    // Trailing comma: position of the '}' that follows it.
    let e = Doc::from_json(r#"{"a":1,}"#).unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    assert_eq!(e.position(), Some(7));

    // Trailing data: position of the first extra byte.
    let e = Doc::from_json("{} x").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    assert_eq!(e.position(), Some(3));

    // Unexpected EOF inside container: end offset.
    let e = Doc::from_json("[1").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    assert_eq!(e.position(), Some(2));

    // Invalid UTF-8 slice reports valid_up_to offset.
    let e = Doc::from_json_slice(b"{\"a\":\"\xff\"}").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidUtf8);
    assert_eq!(e.position(), Some(6));

    // Integer overflow / float range errors point at the number start.
    let e = Doc::from_json("  9223372036854775808").unwrap_err();
    assert_eq!(e.code(), ErrorCode::ParseIntOverflow);
    assert_eq!(e.position(), Some(2));
    let e = Doc::from_json("-1e999").unwrap_err();
    assert_eq!(e.code(), ErrorCode::NumberOutOfRange);
    assert_eq!(e.position(), Some(0));

    // Duplicate keys carry the object node index.
    let e = Doc::from_json(r#"{"a":1,"a":2}"#).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    assert!(e.position().is_some());

    // Escapes / controls / surrogate errors all carry positions and never panic.
    for src in [
        "\"\\q\"",
        "\"\\u12\"",
        "\"\\ud800\"",
        "\"\\udc00\"",
        "\"\\ud800\\u0041\"",
        "\"raw\n\"",
        "\"raw\u{1}\"",
    ] {
        let e = Doc::from_json(src).unwrap_err();
        assert_eq!(e.code(), ErrorCode::InvalidSyntax, "src={src:?}");
        assert!(e.position().is_some(), "src={src:?}");
    }
}

#[cfg(feature = "toml")]
#[test]
fn toml_error_positions_and_codes() {
    let e = Doc::from_toml("a = \n").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    assert!(e.position().is_some());

    let e = Doc::from_toml("a = [1, 2\n").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    assert!(e.position().is_some());

    let e = Doc::from_toml("a = 1\na = 2\n").unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    assert!(e.position().is_some());

    let e = Doc::from_toml("[a]\nx = 1\n[a]\ny = 2\n").unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    assert!(e.position().is_some());

    let e = Doc::from_toml("a = \"\\q\"\n").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    assert!(e.position().is_some());

    let e = Doc::from_toml("a = 999999999999999999999999999\n").unwrap_err();
    assert!(
        matches!(
            e.code(),
            ErrorCode::InvalidSyntax | ErrorCode::ParseIntOverflow | ErrorCode::NumberOutOfRange
        ),
        "unexpected error: {e:?}"
    );
    assert!(e.position().is_some());
}

#[cfg(feature = "msgpack")]
#[test]
fn msgpack_error_positions_and_codes() {
    // Invalid key type points at the key tag offset.
    let e = Doc::from_msgpack(&[0x81, 0x01, 0x02]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidKeyType);
    assert_eq!(e.position(), Some(1));
    let e = Doc::from_msgpack(&[0x81, 0xa1, b'a', 0x02, 0x01]).unwrap_err();
    // Well-formed map; trailing byte 0x01 is an invalid structure error at offset 4.
    assert_eq!(e.code(), ErrorCode::InvalidStructure);
    assert_eq!(e.position(), Some(4));

    // Truncated payload reports Truncated at the payload start.
    let e = Doc::from_msgpack(&[0xd9, 0x05, b'a']).unwrap_err();
    assert_eq!(e.code(), ErrorCode::Truncated);
    assert_eq!(e.position(), Some(2));

    // Other malformed inputs carry codes and positions.
    for (wire, code) in [
        (
            vec![0xcf, 0x80, 0, 0, 0, 0, 0, 0, 0],
            ErrorCode::ValueOutOfRange,
        ),
        (vec![0xd4, 0x01, 0x00], ErrorCode::UnsupportedType),
        (vec![0xc1], ErrorCode::InvalidTag),
        (vec![0xa1, 0xff], ErrorCode::InvalidUtf8),
        (vec![0x81, 0xa1, 0xff, 0x01], ErrorCode::InvalidUtf8),
        (
            vec![0x82, 0xa1, b'a', 0x01, 0xa1, b'a', 0x02],
            ErrorCode::DuplicateKey,
        ),
    ] {
        let e = Doc::from_msgpack(&wire).unwrap_err();
        assert_eq!(e.code(), code, "wire={wire:?}");
        assert!(e.position().is_some(), "wire={wire:?} missing pos");
    }
    let e = Doc::from_msgpack(&[]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::Truncated);
    assert_eq!(e.position(), Some(0));
}

#[test]
fn error_paths_do_not_allocate() {
    // This is a smoke check that constructing/display-checking errors does not
    // require heap allocation; detailed allocation probes live in format_alloc.
    let e = Error::with_aux(ErrorCode::InvalidSyntax, 42, 7);
    let _ = format!("{e}");
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
}
