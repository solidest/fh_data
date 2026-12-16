#![cfg(feature = "toml")]

use fh_data::*;

#[test]
fn toml_parse_types_and_order() {
    let src = r#"
title = "TOML Example"
int = -42
big = 9223372036854775807
flt = 3.5
nan = nan
inf = inf
ninf = -inf
enabled = true
arr = [1, 2, 3]
mixed = [1, "x", true]

[owner]
name = "Tom"
since = 1979-05-27T07:32:00Z

[servers.alpha]
ip = "10.0.0.1"

[[products]]
name = "Hammer"
sku = 738594937

[[products]]
name = "Nail"
sku = 284758393
"#;
    let doc = Doc::from_toml(src).unwrap();
    doc.validate().unwrap();
    doc.validate_strict().unwrap();
    assert!(doc.root().is_object());
    assert_eq!(
        doc.get_path("title").unwrap().as_str().unwrap(),
        "TOML Example"
    );
    assert_eq!(doc.get_path("int").unwrap().as_i64(), Some(-42));
    assert_eq!(doc.get_path("big").unwrap().as_i64(), Some(i64::MAX));
    assert_eq!(doc.get_path("flt").unwrap().tag(), ValueTag::Dec);
    assert_eq!(doc.get_path("flt").unwrap().as_f64(), Some(3.5));
    assert!(doc.get_path("nan").unwrap().as_f64().unwrap().is_nan());
    assert_eq!(doc.get_path("inf").unwrap().as_f64(), Some(f64::INFINITY));
    assert_eq!(
        doc.get_path("ninf").unwrap().as_f64(),
        Some(f64::NEG_INFINITY)
    );
    assert_eq!(doc.get_path("enabled").unwrap().as_bool(), Some(true));
    assert_eq!(doc.get_path("arr[1]").unwrap().as_i64(), Some(2));
    assert_eq!(doc.get_path("mixed[1]").unwrap().as_str().unwrap(), "x");
    assert_eq!(doc.get_path("owner.name").unwrap().as_str().unwrap(), "Tom");
    assert_eq!(doc.get_path("owner.since").unwrap().tag(), ValueTag::Text);
    assert_eq!(
        doc.get_path("owner.since").unwrap().as_str().unwrap(),
        "1979-05-27T07:32:00Z"
    );
    assert_eq!(
        doc.get_path("servers.alpha.ip").unwrap().as_str().unwrap(),
        "10.0.0.1"
    );
    assert_eq!(doc.get_path("products").unwrap().len(), 2);
    assert_eq!(
        doc.get_path("products[1].sku").unwrap().as_i64(),
        Some(284758393)
    );

    let keys: Vec<&str> = doc
        .root()
        .entries()
        .map(|(k, _)| std::str::from_utf8(k).unwrap())
        .collect();
    assert_eq!(
        keys,
        vec![
            "title", "int", "big", "flt", "nan", "inf", "ninf", "enabled", "arr", "mixed", "owner",
            "servers", "products"
        ]
    );
}

#[test]
fn toml_empty_document_is_empty_object() {
    for src in ["", "   \n# only comment\n"] {
        let doc = Doc::from_toml(src).unwrap();
        assert!(doc.root().is_object());
        assert_eq!(doc.root().len(), 0);
        assert_eq!(doc.to_toml_string().unwrap(), "");
    }
}

#[test]
fn toml_roundtrip_and_array_of_tables() {
    let src = r#"
name = "app"
count = 3
ratio = 1.25
flag = false
plain = []
nums = [1, 2, 3]
texts = ["a", "b\n\"c\"", "世界"]

[db]
host = "localhost"
port = 5432

[db.opts]
ssl = true

[[items]]
id = 1
labels = ["x", "y"]

[[items]]
id = 2
nested = { a = 1, b = "two" }
"#;
    let doc = Doc::from_toml(src).unwrap();
    let out = doc.to_toml_string().unwrap();
    assert_eq!(out, doc.to_toml_string().unwrap());
    let back = Doc::from_toml(&out).unwrap();
    assert!(back == doc, "back={back:?}");
    assert!(back.eq_ordered(&doc));
    assert!(out.contains("[[items]]"));
    assert!(out.contains("[db]"));
    assert!(out.contains("[db.opts]"));

    // Parse generated text is valid and semantically equal.
    let again = Doc::from_toml(&back.to_toml_string().unwrap()).unwrap();
    assert!(again == doc);
}

#[test]
fn toml_write_nan_inf_and_float_forms() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"nan").unwrap();
    b.dec(f64::NAN).unwrap();
    b.key(b"inf").unwrap();
    b.dec(f64::INFINITY).unwrap();
    b.key(b"ninf").unwrap();
    b.dec(f64::NEG_INFINITY).unwrap();
    b.key(b"one").unwrap();
    b.dec(1.0).unwrap();
    b.key(b"negzero").unwrap();
    b.dec(-0.0).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let out = doc.to_toml_string().unwrap();
    assert!(out.contains("nan = nan"));
    assert!(out.contains("inf = inf"));
    assert!(out.contains("ninf = -inf"));
    assert!(out.contains("one = 1.0"));
    assert!(out.contains("negzero = -0.0"));
    let back = Doc::from_toml(&out).unwrap();
    assert!(back.get_path("nan").unwrap().as_f64().unwrap().is_nan());
    assert_eq!(back.get_path("one").unwrap().tag(), ValueTag::Dec);
    assert!(back
        .get_path("negzero")
        .unwrap()
        .as_f64()
        .unwrap()
        .is_sign_negative());
}

#[test]
fn toml_keys_bare_and_quoted() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for key in [
        &b"bare"[..],
        b"bare-key",
        b"bare_key",
        b"has space",
        b"dot.key",
        "quot\"e".as_bytes(),
        "line\nbreak".as_bytes(),
        "世界".as_bytes(),
        b"",
    ] {
        b.key(key).unwrap();
        b.int(1).unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let out = doc.to_toml_string().unwrap();
    assert!(out.contains("bare = 1"));
    assert!(out.contains("bare-key = 1"));
    assert!(out.contains("\"has space\" = 1"));
    assert!(out.contains("\"dot.key\" = 1"));
    assert!(out.contains("\"quot\\\"e\" = 1"));
    assert!(out.contains("\"line\\nbreak\" = 1"));
    let back = Doc::from_toml(&out).unwrap();
    assert!(back == doc, "out={out}\nback={back:?}");
}

#[test]
fn toml_error_cases() {
    let e = Doc::from_toml("a = 1\na = 2\n").unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    let e = Doc::from_toml("[a]\nx = 1\n[a]\ny = 2\n").unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);

    let e = Doc::from_toml("a = ").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    assert!(e.position().is_some());
    let e = Doc::from_toml("a = [1, 2").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    let e = Doc::from_toml("= 1").unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidSyntax);
    let e = Doc::from_toml("a = 999999999999999999999999999").unwrap_err();
    assert!(matches!(
        e.code(),
        ErrorCode::InvalidSyntax | ErrorCode::ParseIntOverflow | ErrorCode::NumberOutOfRange
    ));

    // Root must be object on write.
    let mut b = DocBuilder::new();
    b.int(1).unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_toml_string().unwrap_err().code(),
        ErrorCode::UnsupportedType
    );

    // Null unsupported.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"n").unwrap();
    b.null().unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_toml_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );

    // Bin unsupported.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"b").unwrap();
    b.bytes(b"x").unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_toml_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );

    // Invalid UTF-8 key.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(&[0xff][..]).unwrap();
    b.int(1).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_toml_string().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );

    // Invalid UTF-8 text.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"s").unwrap();
    b.text_bytes(&[0xff]).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_toml_string().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );

    // Mixed array holding an object is not representable.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"arr").unwrap();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_toml_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );

    // Object nested inside array-of-arrays is not representable.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"arr").unwrap();
    b.begin_array().unwrap();
    b.begin_array().unwrap();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    b.end_array().unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_toml_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );
}

#[test]
fn toml_strings_and_datetime_roundtrip_behavior() {
    let src = "s = \"a\\nb\\u0000c\\\"d\\\\e\"\nt = 1979-05-27T07:32:00Z\n";
    let doc = Doc::from_toml(src).unwrap();
    assert_eq!(
        doc.get_path("s").unwrap().as_str().unwrap(),
        "a\nb\0c\"d\\e"
    );
    assert_eq!(doc.get_path("t").unwrap().tag(), ValueTag::Text);
    let out = doc.to_toml_string().unwrap();
    assert!(out.contains("t = \"1979-05-27T07:32:00Z\""));
    let back = Doc::from_toml(&out).unwrap();
    assert!(back == doc);
}

#[test]
fn toml_deterministic_output() {
    let src = "b = 2\na = 1\narr = [{ x = 1 }, { y = 2 }]\n[t]\nz = true\n";
    let d = Doc::from_toml(src).unwrap();
    let a = d.to_toml_string().unwrap();
    let b = d.to_toml_string().unwrap();
    assert_eq!(a, b);
    let back = Doc::from_toml(&a).unwrap();
    assert_eq!(back, d);
}

#[test]
fn toml_depth_limits() {
    // Root table + 127 nested value containers = 128 containers.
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

    // Nested inline tables.
    let mut ok = String::from("a = ");
    for _ in 0..127 {
        ok.push_str("{ a = ");
    }
    ok.push('1');
    for _ in 0..127 {
        ok.push_str(" }");
    }
    assert!(Doc::from_toml(&ok).is_ok());
    let mut bad = String::from("a = ");
    for _ in 0..128 {
        bad.push_str("{ a = ");
    }
    bad.push('1');
    for _ in 0..128 {
        bad.push_str(" }");
    }
    assert_eq!(
        Doc::from_toml(&bad).unwrap_err().code(),
        ErrorCode::DepthLimit
    );

    // Dotted key path: 128 segments = root + 127 nested tables; 129 fails.
    let ok = format!("{} = 1", vec!["a"; 128].join("."));
    assert!(Doc::from_toml(&ok).is_ok());
    let bad = format!("{} = 1", vec!["a"; 129].join("."));
    assert_eq!(
        Doc::from_toml(&bad).unwrap_err().code(),
        ErrorCode::DepthLimit
    );

    // Standard table header path.
    let ok = format!("[{}]\nx = 1\n", vec!["a"; 127].join("."));
    assert!(Doc::from_toml(&ok).is_ok());
    let bad = format!("[{}]\nx = 1\n", vec!["a"; 128].join("."));
    assert_eq!(
        Doc::from_toml(&bad).unwrap_err().code(),
        ErrorCode::DepthLimit
    );

    // Array-of-tables header adds an array and an element table.
    let ok = format!("[[{}]]\nx = 1\n", vec!["a"; 126].join("."));
    assert!(Doc::from_toml(&ok).is_ok());
    let bad = format!("[[{}]]\nx = 1\n", vec!["a"; 127].join("."));
    assert_eq!(
        Doc::from_toml(&bad).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
}

#[test]
fn toml_nested_keys_and_tables_roundtrip() {
    let src = r#"
"a.b" = 1
"has space" = 2

["table.dot"]
"inner key" = "v"

[[a.b.arr]]
x = 1
"#;
    // Duplicate between dotted key and table should be rejected.
    let dup = "a.b = 1\n[a]\nb = 2\n";
    let e = Doc::from_toml(dup).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);

    let d = Doc::from_toml(src).unwrap();
    let keys: Vec<&[u8]> = d.root().entries().map(|(k, _)| k).collect();
    assert_eq!(keys, vec![&b"a.b"[..], b"has space", b"table.dot", b"a"]);
    let out = d.to_toml_string().unwrap();
    let back = Doc::from_toml(&out).unwrap();
    assert_eq!(back, d);
    assert!(back.eq_ordered(&d));
}

#[test]
fn toml_duplicate_inline_and_dotted() {
    for src in [
        "t = { a = 1, a = 2 }\n",
        "a.b = 1\na.b = 2\n",
        "[a]\nb = 1\nb = 2\n",
        "[[items]]\nx = 1\n[[items]]\nx = 1\nx = 2\n",
    ] {
        let e = Doc::from_toml(src).unwrap_err();
        assert_eq!(e.code(), ErrorCode::DuplicateKey, "src={src:?}");
    }
}

#[test]
fn toml_deep_inline_roundtrip() {
    let mut s = String::from("a = ");
    for _ in 0..20 {
        s.push_str("{ a = ");
    }
    s.push('1');
    for _ in 0..20 {
        s.push_str(" }");
    }
    let d = Doc::from_toml(&s).unwrap();
    let out = d.to_toml_string().unwrap();
    let back = Doc::from_toml(&out).unwrap();
    assert_eq!(back, d);
}
