#![cfg(any(feature = "json", feature = "toml", feature = "msgpack"))]

//! Cross-format consistency and feature-combination regression tests.

use fh_data::*;

#[allow(dead_code)]
fn sample_doc() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"name").unwrap();
    b.str("matrix").unwrap();
    b.key(b"count").unwrap();
    b.int(7).unwrap();
    b.key(b"ratio").unwrap();
    b.dec(2.5).unwrap();
    b.key(b"flag").unwrap();
    b.bool(true).unwrap();
    b.key(b"text").unwrap();
    b.str("line\n\"quoted\" 世界").unwrap();
    b.key(b"nums").unwrap();
    b.begin_array().unwrap();
    for i in [1, 2, 3] {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    b.key(b"nested").unwrap();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    b.key(b"b").unwrap();
    b.str("x").unwrap();
    b.end_object().unwrap();
    b.key(b"items").unwrap();
    b.begin_array().unwrap();
    for i in 0..2i64 {
        b.begin_object().unwrap();
        b.key(b"id").unwrap();
        b.int(i).unwrap();
        b.key(b"tags").unwrap();
        b.begin_array().unwrap();
        b.str("alpha").unwrap();
        b.str("beta").unwrap();
        b.end_array().unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

#[test]
fn format_feature_dependencies() {
    // PRD FR-09 (3): each format feature activates the generic `serde` feature.
    #[cfg(feature = "json")]
    const {
        assert!(cfg!(feature = "serde"));
    }
    #[cfg(feature = "toml")]
    const {
        assert!(cfg!(feature = "serde"));
    }
    #[cfg(feature = "msgpack")]
    const {
        assert!(cfg!(feature = "serde"));
    }
    #[cfg(feature = "formats")]
    const {
        assert!(cfg!(feature = "json"));
        assert!(cfg!(feature = "toml"));
        assert!(cfg!(feature = "msgpack"));
    }
}

#[cfg(feature = "json")]
#[test]
fn json_output_is_deterministic_across_runs() {
    let doc = sample_doc();
    let a = doc.to_json_string().unwrap();
    let b = doc.to_json_string().unwrap();
    assert_eq!(a, b);
    let mut vec = Vec::new();
    doc.write_json(&mut vec).unwrap();
    assert_eq!(vec.as_slice(), a.as_bytes());
    let back = Doc::from_json(&a).unwrap();
    assert!(back == doc);
    assert!(back.eq_ordered(&doc));
}

#[cfg(feature = "json")]
#[cfg(feature = "msgpack")]
#[test]
fn json_msgpack_cross_roundtrip() {
    let doc = sample_doc();
    let json = doc.to_json_string().unwrap();
    let from_json = Doc::from_json(&json).unwrap();
    assert!(from_json.eq_ordered(&doc));

    let mp = from_json.to_msgpack_vec().unwrap();
    let from_mp = Doc::from_msgpack(&mp).unwrap();
    assert!(from_mp == doc);
    assert!(from_mp.eq_ordered(&doc));
    assert_eq!(from_mp.to_json_string().unwrap(), json);

    let mp2 = doc.to_msgpack_vec().unwrap();
    let back = Doc::from_msgpack(&mp2).unwrap();
    assert_eq!(back.to_json_string().unwrap(), json);
}

#[cfg(feature = "json")]
#[cfg(feature = "toml")]
#[test]
fn json_toml_cross_roundtrip() {
    let doc = sample_doc();
    let json = doc.to_json_string().unwrap();
    let j = Doc::from_json(&json).unwrap();
    let toml_text = j.to_toml_string().unwrap();
    let t = Doc::from_toml(&toml_text).unwrap();
    assert!(t == doc);
    // Converting the TOML-parsed document back through JSON preserves values.
    let json2 = t.to_json_string().unwrap();
    let j2 = Doc::from_json(&json2).unwrap();
    assert!(j2 == doc);
}

#[cfg(feature = "toml")]
#[cfg(feature = "msgpack")]
#[test]
fn toml_msgpack_cross_roundtrip() {
    let doc = sample_doc();
    let toml_text = doc.to_toml_string().unwrap();
    let t = Doc::from_toml(&toml_text).unwrap();
    assert!(t == doc);
    let mp = t.to_msgpack_vec().unwrap();
    let m = Doc::from_msgpack(&mp).unwrap();
    assert!(m == doc);
    let t2 = Doc::from_toml(&m.to_toml_string().unwrap()).unwrap();
    assert!(t2 == doc);
}

#[cfg(feature = "json")]
#[cfg(feature = "msgpack")]
#[test]
fn scalar_root_cross_roundtrip() {
    for json_src in ["null", "true", "-42", "1.5", "\"text\"", "[]", "{}"] {
        let j = Doc::from_json(json_src).unwrap();
        let mp = j.to_msgpack_vec().unwrap();
        let m = Doc::from_msgpack(&mp).unwrap();
        assert!(m == j);
        let json2 = m.to_json_string().unwrap();
        let j2 = Doc::from_json(&json2).unwrap();
        assert!(j2 == j);
    }
}

#[test]
fn duplicate_keys_error_consistency() {
    #[cfg(feature = "json")]
    assert_eq!(
        Doc::from_json(r#"{"a":1,"a":2}"#).unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    #[cfg(feature = "toml")]
    assert_eq!(
        Doc::from_toml("a = 1\na = 2\n").unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    #[cfg(feature = "msgpack")]
    assert_eq!(
        Doc::from_msgpack(&[0x82, 0xa1, b'a', 0x01, 0xa1, b'a', 0x02])
            .unwrap_err()
            .code(),
        ErrorCode::DuplicateKey
    );

    // Documents built without key-uniqueness validation are also rejected on output.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"dup").unwrap();
    b.int(1).unwrap();
    b.key(b"dup").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    #[cfg(feature = "json")]
    assert_eq!(
        doc.to_json_string().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    #[cfg(feature = "toml")]
    assert_eq!(
        doc.to_toml_string().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    #[cfg(feature = "msgpack")]
    assert_eq!(
        doc.to_msgpack_vec().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
}

#[test]
fn depth_limit_error_consistency() {
    #[cfg(feature = "json")]
    {
        let mut ok = String::new();
        for _ in 0..128 {
            ok.push('[');
        }
        ok.push('1');
        for _ in 0..128 {
            ok.push(']');
        }
        assert!(Doc::from_json(&ok).is_ok());
        let mut bad = String::new();
        for _ in 0..129 {
            bad.push('[');
        }
        bad.push('1');
        for _ in 0..129 {
            bad.push(']');
        }
        assert_eq!(
            Doc::from_json(&bad).unwrap_err().code(),
            ErrorCode::DepthLimit
        );
    }
    #[cfg(feature = "toml")]
    {
        // Root table counts as container 1: 127 nested arrays are the maximum.
        let mut ok = String::from("a = ");
        ok.push_str(&"[".repeat(127));
        ok.push('1');
        ok.push_str(&"]".repeat(127));
        assert!(Doc::from_toml(&ok).is_ok());
        let mut bad = String::from("a = ");
        bad.push_str(&"[".repeat(128));
        bad.push('1');
        bad.push_str(&"]".repeat(128));
        assert_eq!(
            Doc::from_toml(&bad).unwrap_err().code(),
            ErrorCode::DepthLimit
        );
    }
    #[cfg(feature = "msgpack")]
    {
        let mut ok = vec![0x91; 128];
        ok.push(0x01);
        assert!(Doc::from_msgpack(&ok).is_ok());
        let mut bad = vec![0x91; 129];
        bad.push(0x01);
        assert_eq!(
            Doc::from_msgpack(&bad).unwrap_err().code(),
            ErrorCode::DepthLimit
        );
    }
}

#[test]
fn representability_error_matrix() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"bin").unwrap();
    b.bytes(&[1, 2]).unwrap();
    b.key(b"null").unwrap();
    b.null().unwrap();
    b.key(b"nan").unwrap();
    b.dec(f64::NAN).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();

    #[cfg(feature = "json")]
    assert_eq!(
        doc.to_json_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );
    #[cfg(feature = "toml")]
    assert_eq!(
        doc.to_toml_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );
    #[cfg(feature = "msgpack")]
    {
        // MessagePack represents all three values; NaN bits and Bin survive.
        let bytes = doc.to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&bytes).unwrap();
        assert_eq!(back.get_path("bin").unwrap().as_bytes(), Some(&[1, 2][..]));
        assert!(back.get_path("null").unwrap().is_null());
        assert!(back.get_path("nan").unwrap().as_f64().unwrap().is_nan());
    }

    // TOML root write type check.
    #[cfg(feature = "toml")]
    {
        let mut b = DocBuilder::new();
        b.int(1).unwrap();
        let scalar = b.finish().unwrap();
        assert_eq!(
            scalar.to_toml_string().unwrap_err().code(),
            ErrorCode::UnsupportedType
        );
    }
}

#[cfg(feature = "toml")]
#[test]
fn toml_datetime_text_mapping_is_documented() {
    let doc = Doc::from_toml("t = 1979-05-27 07:32:00.500Z\n").unwrap();
    assert_eq!(
        doc.get_path("t").unwrap().as_str().unwrap(),
        "1979-05-27T07:32:00.5Z"
    );
    let out = doc.to_toml_string().unwrap();
    assert!(out.contains("t = \"1979-05-27T07:32:00.5Z\""));
    let back = Doc::from_toml(&out).unwrap();
    assert!(back == doc);
}
