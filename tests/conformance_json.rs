#![cfg(feature = "json")]

//! Curated RFC 8259 / JSONTestSuite-style conformance cases.

use fh_data::*;

#[test]
fn json_valid_conformance_cases() {
    let cases: &[(&str, &str)] = &[
        ("{}", "object"),
        ("[]", "array"),
        ("null", "null"),
        ("true", "true"),
        ("false", "false"),
        ("0", "int:0"),
        ("-0", "int:0"),
        ("42", "int:42"),
        ("-9223372036854775808", "int:-9223372036854775808"),
        ("9223372036854775807", "int:9223372036854775807"),
        ("0.0", "dec"),
        ("-0.0", "dec"),
        ("1e2", "dec"),
        ("1E+2", "dec"),
        ("1e-2", "dec"),
        ("-1.2345e+67", "dec"),
        ("\"\"", "str:"),
        ("\"single quoted\"", "str:single quoted"),
        ("\"plain\"", "str:plain"),
        ("\"\\\"\\\\\\/\"", "str:\"\\/"),
        ("\"\\b\\f\\n\\r\\t\"", "str:\u{8}\u{c}\n\r\t"),
        ("\"\\u0000\"", "str:\0"),
        ("\"\\u0041\\u00e9\\u4e16\"", "str:Aé世"),
        ("\"\\ud83d\\ude00\"", "str:😀"),
        ("\"世界\"", "str:世界"),
        (" \t\r\n [ 1 , 2 , { \"a\" : null } ] \n", "array"),
        ("{\"a\":1,\"b\":{\"c\":[true,false,null]}}", "object"),
        ("{\"\":0}", "object"),
        ("{\"a\\u0000b\":1}", "object"),
        (
            "\"the quick brown fox jumps over the lazy dog\"",
            "str:the quick brown fox jumps over the lazy dog",
        ),
    ];
    for &(src, expect) in cases {
        let doc =
            Doc::from_json(src).unwrap_or_else(|e| panic!("valid JSON rejected: {src:?}: {e:?}"));
        doc.validate().unwrap();
        doc.validate_strict().unwrap();
        if let Some(rest) = expect.strip_prefix("int:") {
            assert_eq!(
                doc.root().as_i64(),
                Some(rest.parse().unwrap()),
                "src={src:?}"
            );
        } else if expect == "dec" {
            assert_eq!(doc.root().tag(), ValueTag::Dec, "src={src:?}");
        } else if let Some(rest) = expect.strip_prefix("str:") {
            assert_eq!(doc.root().as_str().unwrap(), rest, "src={src:?}");
        } else if expect == "object" {
            assert!(doc.root().is_object(), "src={src:?}");
        } else if expect == "array" {
            assert!(doc.root().is_array(), "src={src:?}");
        } else if expect == "null" {
            assert!(doc.root().is_null(), "src={src:?}");
        } else {
            assert_eq!(doc.root().as_bool(), Some(expect == "true"), "src={src:?}");
        }
        // Valid inputs must survive output -> reparse and deterministic encoding.
        let out = doc.to_json_string().unwrap();
        let back = Doc::from_json(&out).unwrap();
        assert!(back == doc, "roundtrip mismatch for {src:?}: {out:?}");
        assert_eq!(out, back.to_json_string().unwrap());
    }
}

#[test]
fn json_invalid_conformance_cases() {
    // Syntax errors (strict RFC 8259: no comments, trailing commas, single
    // quotes, non-finite literals, leading zeros, unescaped controls, etc.).
    let syntax_bad = [
        "",
        " ",
        "\u{feff}{}",
        "{} // comment",
        "/* comment */ {}",
        "[1,]",
        "{\"a\":1,}",
        "[,1]",
        "[1,,2]",
        "{,}",
        "{'a':1}",
        "tru",
        "truee",
        "nul",
        "NaN",
        "Infinity",
        "-Infinity",
        "undefined",
        "+1",
        "+0",
        ".5",
        "1.",
        "1.e2",
        "01",
        "-01",
        "00",
        "1e",
        "1e+",
        "1e-",
        "0x10",
        "1_000",
        "1.2.3",
        "{\"a\" 1}",
        "{\"a\":}",
        "{\"a\":1,}",
        "{\"a\":1 \"b\":2}",
        "{a:1}",
        "{\"a\":1} trailing",
        "[1] [2]",
        "[1",
        "{\"a\":",
        "\"unterminated",
        "\"raw\nnewline\"",
        "\"raw\ttab\"",
        "\"raw\u{1f}control\"",
        "\"\\x41\"",
        "\"\\u12\"",
        "\"\\u12g4\"",
        "\"\\uD800\"",
        "\"\\uDC00\"",
        "\"\\uD800\\u0041\"",
        "\"\\uD800x\"",
        "\"\\\"",
        "[-]",
        "[--1]",
        "[1e+]",
        "{\"a\":1,\"b\"}",
        "[\"a\":1]",
    ];
    for src in syntax_bad {
        let err = Doc::from_json(src).unwrap_err();
        assert_eq!(
            err.code(),
            ErrorCode::InvalidSyntax,
            "src={src:?} err={err:?}"
        );
        assert!(
            err.position().is_some(),
            "syntax error must carry position: {src:?}"
        );
        assert!(
            Doc::from_json_owned(src.to_owned()).is_err(),
            "owned path: {src:?}"
        );
        assert!(
            Doc::from_json_slice(src.as_bytes()).is_err(),
            "slice path: {src:?}"
        );
    }
    // u32-style integer overflow and floating range/underflow errors.
    for src in [
        "9223372036854775808",
        "-9223372036854775809",
        "999999999999999999999999999999999999",
        "-999999999999999999999999999999999999",
    ] {
        assert_eq!(
            Doc::from_json(src).unwrap_err().code(),
            ErrorCode::ParseIntOverflow,
            "src={src}"
        );
    }
    for src in ["1e309", "-1e309", "1e-400", "-1e-400", "1e-324"] {
        let err = Doc::from_json(src).unwrap_err();
        assert_eq!(
            err.code(),
            ErrorCode::NumberOutOfRange,
            "src={src} err={err:?}"
        );
    }
}

#[test]
fn json_differential_against_serde_json() {
    let valid = [
        "null",
        "true",
        "false",
        "0",
        "-1",
        "1.5",
        "\"hello\\nworld\"",
        "[1,2,3,[4,5],{\"a\":\"b\"}]",
        "{\"x\":1,\"y\":[true,false,null],\"z\":{\"k\":\"v\"}}",
        "\"\\u4e16\\u754c\\ud83d\\ude00\"",
    ];
    for src in valid {
        let ours = Doc::from_json(src).unwrap();
        let theirs: serde_json::Value = serde_json::from_str(src).unwrap();
        // Compare JSON output semantically via serde_json Value.
        let ours_json: serde_json::Value =
            serde_json::from_str(&ours.to_json_string().unwrap()).unwrap();
        assert_eq!(ours_json, theirs, "src={src}");
    }
    // The same invalid set must be rejected by both strict parsers.
    let invalid = [
        "",
        "01",
        "+1",
        ".5",
        "1.",
        "{\"a\":1,}",
        "[1,]",
        "'x'",
        "{\"a\" 1}",
        "\"\\x41\"",
        "\"\\uD800\"",
        "{} trailing",
    ];
    for src in invalid {
        assert!(Doc::from_json(src).is_err(), "ours accepted {src:?}");
        assert!(
            serde_json::from_str::<serde_json::Value>(src).is_err(),
            "serde_json accepted {src:?}"
        );
    }
}
