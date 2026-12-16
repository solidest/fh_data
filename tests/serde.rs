#![cfg(feature = "serde")]
mod common;

use common::*;
use fh_data::*;

#[test]
fn ac10_serde_json_roundtrip() {
    let json = r#"{
        "null": null,
        "true": true,
        "false": false,
        "int": -42,
        "big": 9007199254740993,
        "float": 1.5,
        "text": "hello\n\u0000世界",
        "arr": [1, "two", null, [], {}, {"nested": [true, false]}],
        "empty_obj": {},
        "escaped\"\\key": 7
    }"#;
    let doc: Doc<'_> = serde_json::from_str(json).unwrap();
    doc.validate().unwrap();
    doc.validate_strict().unwrap();

    assert_eq!(doc.get_path("null").unwrap().tag(), ValueTag::Null);
    assert_eq!(doc.get_path("true").unwrap().as_bool(), Some(true));
    assert_eq!(doc.get_path("false").unwrap().as_bool(), Some(false));
    assert_eq!(doc.get_path("int").unwrap().as_i64(), Some(-42));
    assert_eq!(
        doc.get_path("big").unwrap().as_i64(),
        Some(9007199254740993)
    );
    assert_eq!(doc.get_path("float").unwrap().as_f64(), Some(1.5));
    assert_eq!(
        doc.get_path("text").unwrap().as_str().unwrap(),
        "hello\n\0世界"
    );
    assert_eq!(doc.get_path("arr[3]").unwrap().len(), 0);
    assert_eq!(
        doc.pointer("/arr/5/nested/0").unwrap().as_bool(),
        Some(true)
    );
    assert_eq!(doc.get_path("escaped\"\\key").unwrap().as_i64(), Some(7));
    assert_eq!(doc.root().len(), 10);

    // Object order preserved from input.
    let keys: Vec<String> = doc
        .root()
        .entries()
        .map(|(k, _)| String::from_utf8(k.to_vec()).unwrap())
        .collect();
    assert_eq!(
        keys,
        vec![
            "null",
            "true",
            "false",
            "int",
            "big",
            "float",
            "text",
            "arr",
            "empty_obj",
            "escaped\"\\key"
        ]
    );

    // Serialize back and re-deserialize.
    let out = serde_json::to_string(&doc).unwrap();
    let back: Doc<'_> = serde_json::from_str(&out).unwrap();
    assert!(back == doc);
    assert!(back.eq_ordered(&doc));
    back.validate_strict().unwrap();
    // Output is owned, so DeserializeOwned (and Doc<'static>) is supported.
    let owned: Doc<'static> = serde_json::from_str(&out).unwrap();
    assert!(owned == doc);
}

#[test]
fn ac10_serde_scalar_roots_and_empty_containers() {
    let cases = [
        ("null", ValueTag::Null),
        ("true", ValueTag::Bool),
        ("42", ValueTag::Int),
        ("-7", ValueTag::Int),
        ("1.25", ValueTag::Dec),
        ("\"str\"", ValueTag::Text),
        ("[]", ValueTag::Array),
        ("{}", ValueTag::Object),
    ];
    for (text, tag) in cases {
        let doc: Doc<'_> = serde_json::from_str(text).unwrap();
        assert_eq!(doc.root().tag(), tag, "input {text}");
        let ser = serde_json::to_string(&doc).unwrap();
        let doc2: Doc<'_> = serde_json::from_str(&ser).unwrap();
        assert!(doc2 == doc, "input {text} -> {ser}");
    }
}

#[test]
fn ac10_serde_deep_nesting_limit() {
    let json99 = format!("{}0{}", "[".repeat(99), "]".repeat(99));
    let doc: Doc<'_> = serde_json::from_str(&json99).unwrap();
    doc.validate().unwrap();

    let json129 = format!("{}0{}", "[".repeat(129), "]".repeat(129));
    assert!(serde_json::from_str::<Doc<'_>>(&json129).is_err());
}

#[test]
fn ac10_serde_escaped_keys_roundtrip() {
    let json = r#"{"b":1,"a":2,"q\"\\\n":3,"~":4}"#;
    let doc: Doc<'_> = serde_json::from_str(json).unwrap();
    let keys: Vec<Vec<u8>> = doc.root().entries().map(|(k, _)| k.to_vec()).collect();
    assert_eq!(
        keys,
        vec![
            b"b".to_vec(),
            b"a".to_vec(),
            b"q\"\\\n".to_vec(),
            b"~".to_vec()
        ]
    );
    let out = serde_json::to_string(&doc).unwrap();
    let back: Doc<'_> = serde_json::from_str(&out).unwrap();
    assert!(back == doc);
    assert!(back.eq_ordered(&doc));
}

#[test]
fn ac10_serde_bytes_and_messagepack() {
    let doc = sample_doc();
    let bytes = rmp_serde::to_vec(&doc).unwrap();
    let back: Doc<'_> = rmp_serde::from_slice(&bytes).unwrap();
    back.validate().unwrap();
    assert!(back == doc);
    let raw = back.get_path("raw").unwrap();
    assert_eq!(raw.tag(), ValueTag::Bin);
    assert_eq!(raw.as_bytes(), Some(&[0, 1, 255][..]));

    // Scalar binary root.
    let mut b = DocBuilder::new();
    b.bytes(&[0, 1, 2, 3]).unwrap();
    let bin_doc = b.finish().unwrap();
    let bytes = rmp_serde::to_vec(&bin_doc).unwrap();
    let back: Doc<'_> = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(back.root().tag(), ValueTag::Bin);
    assert_eq!(back.root().as_bytes(), Some(&[0, 1, 2, 3][..]));
}

#[test]
fn ac10_serde_errors() {
    // u64 outside i64 range rejected.
    assert!(serde_json::from_str::<Doc<'_>>("18446744073709551615").is_err());
    // Malformed JSON rejected by format.
    assert!(serde_json::from_str::<Doc<'_>>("{\"a\":}").is_err());
    assert!(serde_json::from_str::<Doc<'_>>("{\"a\":1} trailing").is_err());

    // Non-finite floats are delegated to the target format (no panic).
    let mut b = DocBuilder::new();
    b.dec(f64::NAN).unwrap();
    let doc = b.finish().unwrap();
    if let Ok(s) = serde_json::to_string(&doc) {
        assert_eq!(s, "null");
    }

    // Invalid UTF-8 text cannot be serialized as a string.
    let mut b = DocBuilder::new();
    b.text_bytes(&[0xff]).unwrap();
    let doc = b.finish().unwrap();
    assert!(serde_json::to_string(&doc).is_err());
    assert!(rmp_serde::to_vec(&doc).is_err());
}

#[test]
fn ac10_serde_rejects_duplicate_object_keys() {
    // BR-01: objects must never contain duplicate keys after deserialization.
    assert!(serde_json::from_str::<Doc<'_>>(r#"{"a":1,"a":2}"#).is_err());
    assert!(serde_json::from_str::<Doc<'_>>(r#"{"outer":{"x":1,"x":2}}"#).is_err());
    assert!(serde_json::from_str::<Doc<'_>>(r#"[{"a":1,"b":2,"a":3}]"#).is_err());

    // Valid objects still round-trip.
    let ok: Doc<'_> = serde_json::from_str(r#"{"a":1,"b":2}"#).unwrap();
    assert_eq!(ok.get_path("a").unwrap().as_i64(), Some(1));
    ok.validate_strict().unwrap();
}
