#![cfg(feature = "json")]

use fh_data::*;
use std::io::Write;

#[test]
fn json_roundtrip_all_types_and_order() {
    let src = r#"{"null":null,"t":true,"f":false,"int":-9223372036854775808,"max":9223372036854775807,"dec":1.5,"exp":1e3,"negzero":-0.0,"text":"hello\n\u0000世界","arr":[1,"two",null,[],{}],"obj":{"a":1,"b":2}}"#;
    let doc = Doc::from_json(src).unwrap();
    doc.validate().unwrap();
    doc.validate_strict().unwrap();
    assert_eq!(doc.get_path("null").unwrap().tag(), ValueTag::Null);
    assert_eq!(doc.get_path("t").unwrap().as_bool(), Some(true));
    assert_eq!(doc.get_path("f").unwrap().as_bool(), Some(false));
    assert_eq!(doc.get_path("int").unwrap().as_i64(), Some(i64::MIN));
    assert_eq!(doc.get_path("max").unwrap().as_i64(), Some(i64::MAX));
    assert_eq!(doc.get_path("dec").unwrap().tag(), ValueTag::Dec);
    assert_eq!(doc.get_path("dec").unwrap().as_f64(), Some(1.5));
    assert_eq!(doc.get_path("exp").unwrap().as_f64(), Some(1000.0));
    assert_eq!(doc.get_path("negzero").unwrap().as_f64(), Some(-0.0));
    assert!(doc
        .get_path("negzero")
        .unwrap()
        .as_f64()
        .unwrap()
        .is_sign_negative());
    assert_eq!(
        doc.get_path("text").unwrap().as_str().unwrap(),
        "hello\n\0世界"
    );
    assert_eq!(doc.get_path("arr").unwrap().len(), 5);
    let keys: Vec<&str> = doc
        .root()
        .entries()
        .map(|(k, _)| std::str::from_utf8(k).unwrap())
        .collect();
    assert_eq!(
        keys,
        vec!["null", "t", "f", "int", "max", "dec", "exp", "negzero", "text", "arr", "obj"]
    );

    let out = doc.to_json_string().unwrap();
    assert_eq!(out.as_bytes(), doc.to_json_vec().unwrap().as_slice());
    let back = Doc::from_json(&out).unwrap();
    // Dec typed numbers survive because output always includes a fractional/exponent marker.
    assert_eq!(back.get_path("dec").unwrap().tag(), ValueTag::Dec);
    assert_eq!(back.get_path("exp").unwrap().tag(), ValueTag::Dec);
    assert!(back
        .get_path("negzero")
        .unwrap()
        .as_f64()
        .unwrap()
        .is_sign_negative());
    assert_eq!(back.to_json_string().unwrap(), out);

    let mut buf = Vec::new();
    doc.write_json(&mut buf).unwrap();
    assert_eq!(buf, doc.to_json_vec().unwrap());
}

#[test]
fn json_scalar_roots_and_empty_containers() {
    for (src, tag) in [
        ("null", ValueTag::Null),
        ("true", ValueTag::Bool),
        ("-42", ValueTag::Int),
        ("1.25", ValueTag::Dec),
        ("\"hi\"", ValueTag::Text),
        ("[]", ValueTag::Array),
        ("{}", ValueTag::Object),
    ] {
        let d = Doc::from_json(src).unwrap();
        assert_eq!(d.root().tag(), tag, "src={src}");
        let out = d.to_json_string().unwrap();
        let d2 = Doc::from_json(&out).unwrap();
        assert!(d == d2);
        assert_eq!(out, d.to_json_string().unwrap());
    }
    let d = Doc::from_json("  123  ").unwrap();
    assert_eq!(d.root().as_i64(), Some(123));
}

#[test]
fn json_zero_copy_strings_and_keys() {
    let src = String::from(r#"{"plain":"hello world","escaped":"a\nb","k":"世界"}"#);
    let doc = Doc::from_json(&src).unwrap();
    let base = src.as_ptr() as usize;
    let end = base + src.len();
    let plain = doc.get_path("plain").unwrap().as_str_raw_bytes().unwrap();
    let p = plain.as_ptr() as usize;
    assert!(
        p >= base && p + plain.len() <= end,
        "unescaped string must borrow input"
    );
    let escaped = doc.get_path("escaped").unwrap().as_str_raw_bytes().unwrap();
    let ep = escaped.as_ptr() as usize;
    assert!(
        !(ep >= base && ep + escaped.len() <= end),
        "escaped string lives in aux"
    );
    let (key, _) = doc.root().entries().next().unwrap();
    let kp = key.as_ptr() as usize;
    assert!(
        kp >= base && kp + key.len() <= end,
        "unescaped key must borrow input"
    );
    let keys: Vec<&[u8]> = doc.root().entries().map(|(k, _)| k).collect();
    let k2 = keys[2].as_ptr() as usize;
    assert!(k2 >= base && k2 + keys[2].len() <= end);
}

#[test]
fn json_owned_does_not_copy_input_buffer() {
    let src = String::from(r#"{"key":"value","arr":[1,2,3]}"#);
    let base = src.as_ptr() as usize;
    let len = src.len();
    let doc = Doc::from_json_owned(src).unwrap();
    let key = doc.root().entries().next().unwrap().0;
    let kp = key.as_ptr() as usize;
    assert!(kp >= base && kp + key.len() <= base + len);
    let val = doc.get_path("key").unwrap().as_str_raw_bytes().unwrap();
    let vp = val.as_ptr() as usize;
    assert!(vp >= base && vp + val.len() <= base + len);
    assert_eq!(doc.get_path("key").unwrap().as_str().unwrap(), "value");
}

#[test]
fn json_strict_syntax_rejections() {
    let bad = [
        "// comment\n{}",
        "/* c */ {}",
        "{\"a\":1,}",
        "[1,]",
        "{'a':1}",
        "NaN",
        "Infinity",
        "-Infinity",
        "01",
        "-01",
        "+1",
        "1.",
        ".1",
        "1e",
        "1e+",
        "tru",
        "nul",
        "\"\\x41\"",
        "\"\\u12\"",
        "\"\\ud800\"",
        "\"\\udc00\"",
        "\"\\ud800\\u0041\"",
        "\"a\nb\"",
        "\"a\tb\"",
        "{\"a\" 1}",
        "{\"a\":1 \"b\":2}",
        "{} trailing",
        "",
        "   ",
    ];
    for src in bad {
        let err = Doc::from_json(src).unwrap_err();
        assert!(
            matches!(
                err.code(),
                ErrorCode::InvalidSyntax
                    | ErrorCode::NumberOutOfRange
                    | ErrorCode::ParseIntOverflow
            ),
            "src={src:?} err={err:?}"
        );
    }
}

#[test]
fn json_duplicate_keys_and_numbers() {
    let e = Doc::from_json(r#"{"a":1,"a":2}"#).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    let e = Doc::from_json(r#"{"a":{"x":1,"x":2}}"#).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    // Duplicate escaped vs raw key still duplicate.
    let e = Doc::from_json(r#"{"\u0061":1,"a":2}"#).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);

    let e = Doc::from_json("9223372036854775808").unwrap_err();
    assert_eq!(e.code(), ErrorCode::ParseIntOverflow);
    let e = Doc::from_json("-9223372036854775809").unwrap_err();
    assert_eq!(e.code(), ErrorCode::ParseIntOverflow);
    let e = Doc::from_json("1e999").unwrap_err();
    assert_eq!(e.code(), ErrorCode::NumberOutOfRange);
    let e = Doc::from_json("1e-400").unwrap_err();
    assert_eq!(e.code(), ErrorCode::NumberOutOfRange);

    // Valid escapes: surrogate pair and all simple escapes.
    let d = Doc::from_json(r#""\b\f\n\r\t\"\\\/\u0041\ud83d\ude00""#).unwrap();
    assert_eq!(d.root().as_str().unwrap(), "\u{8}\u{c}\n\r\t\"\\/A😀");
}

#[test]
fn json_slice_utf8_validation() {
    let bad = [b"\"\xff\"".as_slice(), b"{\"\xff\":1}", &[0x80]];
    for src in bad {
        let e = Doc::from_json_slice(src).unwrap_err();
        assert_eq!(e.code(), ErrorCode::InvalidUtf8);
    }
    let good = Doc::from_json_slice(br#"{"a":1}"#).unwrap();
    assert!(good.root().is_object());
}

#[test]
fn json_depth_limits() {
    let mut ok = String::new();
    for _ in 0..128 {
        ok.push('[');
    }
    ok.push('1');
    for _ in 0..128 {
        ok.push(']');
    }
    let d = Doc::from_json(&ok).unwrap();
    assert!(d.root().is_array());

    let mut deep = String::new();
    for _ in 0..129 {
        deep.push('[');
    }
    deep.push('1');
    for _ in 0..129 {
        deep.push(']');
    }
    let e = Doc::from_json(&deep).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DepthLimit);
}

#[test]
fn json_write_rejections() {
    let mut b = DocBuilder::new();
    b.bytes(&[1, 2]).unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_json_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );
    assert_eq!(
        d.to_json_vec().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );
    let mut sink = Vec::new();
    assert_eq!(
        d.write_json(&mut sink).unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );
    assert!(sink.is_empty(), "validation precedes writing");

    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut b = DocBuilder::new();
        b.dec(v).unwrap();
        let d = b.finish().unwrap();
        assert_eq!(
            d.to_json_string().unwrap_err().code(),
            ErrorCode::UnsupportedValue
        );
    }

    // Bin nested in container.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.bytes(b"x").unwrap();
    b.end_array().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_json_string().unwrap_err().code(),
        ErrorCode::UnsupportedValue
    );

    // Invalid UTF-8 Text.
    let mut b = DocBuilder::new();
    b.text_bytes(&[0xff, 0xfe]).unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_json_string().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );

    // Invalid UTF-8 key.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(&[0xff][..]).unwrap();
    b.int(1).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_json_string().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
}

#[test]
fn json_write_struct_generic_and_escaping() {
    let mut d = Doc::from_json(r#"{"s":"a\"b\\c\u0001\n","n":1.0}"#).unwrap();
    let out = d.to_json_string().unwrap();
    assert_eq!(out, r#"{"s":"a\"b\\c\u0001\n","n":1.0}"#);
    // Write through a generic Write type (not just Vec).
    struct Sink(Vec<u8>);
    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut s = Sink(Vec::new());
    d.write_json(&mut s).unwrap();
    assert_eq!(s.0, d.to_json_vec().unwrap());
    // Repeat writes deterministic.
    assert_eq!(d.to_json_string().unwrap(), out);
    let _ = &mut d;
}

#[test]
fn json_failing_writer_maps_error() {
    struct Fail;
    impl Write for Fail {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("fail"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let d = Doc::from_json(r#"{"a":1}"#).unwrap();
    let e = d.write_json(&mut Fail).unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidOperation);
}

#[test]
fn json_float_precision_and_roundtrip() {
    let values = [
        0.0f64,
        -0.0,
        1.0,
        -1.0,
        0.1,
        f64::MIN_POSITIVE,
        5e-324,
        -5e-324,
        f64::MAX,
        f64::MIN,
        1.7976931348623157e308,
        1e-323,
        std::f64::consts::PI,
    ];
    for v in values {
        let mut b = DocBuilder::new();
        b.dec(v).unwrap();
        let d = b.finish().unwrap();
        let s = d.to_json_string().unwrap();
        // Output always carries a decimal point or exponent so it parses back as Dec.
        assert!(
            s.contains('.') || s.contains('e') || s.contains('E'),
            "s={s}"
        );
        let back = Doc::from_json(&s).unwrap();
        assert_eq!(back.root().tag(), ValueTag::Dec, "v={v:?} s={s}");
        let got = back.root().as_f64().unwrap();
        assert_eq!(got.to_bits(), v.to_bits(), "v={v:?} s={s} got={got:?}");
    }
    // Underflow / overflow JSON numbers are rejected.
    for s in ["1e309", "-1e309", "1e-400", "1e-324"] {
        assert_eq!(
            Doc::from_json(s).unwrap_err().code(),
            ErrorCode::NumberOutOfRange,
            "s={s}"
        );
    }
}

#[test]
fn json_owned_escaped_and_keys() {
    let src = String::from("{\"k\\n\":\"a\\u0041b\"}");
    let doc = Doc::from_json_owned(src).unwrap();
    let (k, v) = doc.root().entries().next().unwrap();
    assert_eq!(k, b"k\n");
    assert_eq!(v.as_str().unwrap(), "aAb");
    let escaped = v.as_str_raw_bytes().unwrap();
    let kbytes = k;
    // Both escaped key/value are decoded; re-encoding escapes them again.
    assert_eq!(doc.to_json_string().unwrap(), "{\"k\\n\":\"aAb\"}");
    // Ensure the key bytes remain accessible after moving the document.
    assert_eq!(kbytes.len(), 2);
    let _ = escaped;
}

#[test]
fn json_control_characters_and_bom() {
    assert_eq!(
        Doc::from_json("\u{feff}{}").unwrap_err().code(),
        ErrorCode::InvalidSyntax
    );
    let mut raw = String::from("\"");
    raw.push('\u{1f}');
    raw.push('"');
    assert_eq!(
        Doc::from_json(&raw).unwrap_err().code(),
        ErrorCode::InvalidSyntax
    );
    let d = Doc::from_json("\"\\u001f\\u007f\"").unwrap();
    assert_eq!(d.root().as_str().unwrap(), "\u{1f}\u{7f}");
    assert_eq!(d.to_json_string().unwrap(), "\"\\u001f\u{7f}\"");
}
