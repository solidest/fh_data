#![cfg(feature = "toml")]

//! Curated TOML specification / toml-test-style conformance cases focused on
//! the fh_data mapping (owned Doc, Object keys/values, normalized datetimes).

use fh_data::*;

#[test]
fn toml_strings_and_escapes_conformance() {
    let src = r#"
basic = "hello\tworld\n\"quoted\"\\"
literal = 'C:\Users\nodejs\templates'
unicode = "\u4e16\u754c \U0001F600"
multiline = """
line1
line2"""
literal_multi = '''
raw \n text
second line'''
quoted_key = { "a.b" = 1, "has space" = 2 }
"quoted.table.key" = 3
"escaped\"key" = 4
"#;
    let doc = Doc::from_toml(src).unwrap();
    doc.validate().unwrap();
    doc.validate_strict().unwrap();
    assert_eq!(
        doc.get_path("basic").unwrap().as_str().unwrap(),
        "hello\tworld\n\"quoted\"\\"
    );
    assert_eq!(
        doc.get_path("literal").unwrap().as_str().unwrap(),
        "C:\\Users\\nodejs\\templates"
    );
    assert_eq!(
        doc.get_path("unicode").unwrap().as_str().unwrap(),
        "世界 😀"
    );
    assert_eq!(
        doc.get_path("multiline").unwrap().as_str().unwrap(),
        "line1\nline2"
    );
    assert_eq!(
        doc.get_path("literal_multi").unwrap().as_str().unwrap(),
        "raw \\n text\nsecond line"
    );
    let quoted_key = doc.get_path("quoted_key").unwrap();
    assert_eq!(quoted_key.get_key(b"a.b").unwrap().as_i64(), Some(1));
    assert_eq!(quoted_key.get_key(b"has space").unwrap().as_i64(), Some(2));
    assert_eq!(
        doc.root().get_key(b"quoted.table.key").unwrap().as_i64(),
        Some(3)
    );
    assert_eq!(doc.get_path("escaped\"key").unwrap().as_i64(), Some(4));
    // Roundtrip through the deterministic writer.
    let out = doc.to_toml_string().unwrap();
    let back = Doc::from_toml(&out).unwrap();
    assert!(back == doc);
}

#[test]
fn toml_numbers_and_datetimes_conformance() {
    let src = r#"
dec_int = +99
neg = -17
hex = 0xdead_beef
oct = 0o755
bin = 0b11010110
underscores = 1_000_000
float1 = +1.0
float2 = 3.1415
float3 = -0.01
float4 = 5e+22
float5 = 1e06
nan1 = nan
nan2 = +nan
nan3 = -nan
inf1 = inf
inf2 = +inf
inf3 = -inf
dt1 = 1979-05-27T07:32:00Z
dt2 = 1979-05-27T00:32:00-07:00
dt3 = 1979-05-27T00:32:00.999999-07:00
ldt1 = 1979-05-27T07:32:00
ldt2 = 1979-05-27 07:32:00
ld1 = 1979-05-27
lt1 = 07:32:00
lt2 = 00:32:00.999999
"#;
    let doc = Doc::from_toml(src).unwrap();
    assert_eq!(doc.get_path("dec_int").unwrap().as_i64(), Some(99));
    assert_eq!(doc.get_path("neg").unwrap().as_i64(), Some(-17));
    assert_eq!(doc.get_path("hex").unwrap().as_i64(), Some(0xdead_beef));
    assert_eq!(doc.get_path("oct").unwrap().as_i64(), Some(0o755));
    assert_eq!(doc.get_path("bin").unwrap().as_i64(), Some(0b1101_0110));
    assert_eq!(
        doc.get_path("underscores").unwrap().as_i64(),
        Some(1_000_000)
    );
    for k in ["nan1", "nan2", "nan3"] {
        assert!(
            doc.get_path(k).unwrap().as_f64().unwrap().is_nan(),
            "key={k}"
        );
    }
    assert_eq!(doc.get_path("inf1").unwrap().as_f64(), Some(f64::INFINITY));
    assert_eq!(doc.get_path("inf2").unwrap().as_f64(), Some(f64::INFINITY));
    assert_eq!(
        doc.get_path("inf3").unwrap().as_f64(),
        Some(f64::NEG_INFINITY)
    );
    assert_eq!(
        doc.get_path("dt1").unwrap().as_str().unwrap(),
        "1979-05-27T07:32:00Z"
    );
    assert_eq!(
        doc.get_path("dt2").unwrap().as_str().unwrap(),
        "1979-05-27T00:32:00-07:00"
    );
    assert_eq!(
        doc.get_path("dt3").unwrap().as_str().unwrap(),
        "1979-05-27T00:32:00.999999-07:00"
    );
    assert_eq!(
        doc.get_path("ldt1").unwrap().as_str().unwrap(),
        "1979-05-27T07:32:00"
    );
    assert_eq!(
        doc.get_path("ldt2").unwrap().as_str().unwrap(),
        "1979-05-27T07:32:00"
    );
    assert_eq!(doc.get_path("ld1").unwrap().as_str().unwrap(), "1979-05-27");
    assert_eq!(doc.get_path("lt1").unwrap().as_str().unwrap(), "07:32:00");
    assert_eq!(
        doc.get_path("lt2").unwrap().as_str().unwrap(),
        "00:32:00.999999"
    );
    // Every datetime is represented as Text; writing emits ordinary strings.
    assert_eq!(doc.get_path("dt1").unwrap().tag(), ValueTag::Text);
    let out = doc.to_toml_string().unwrap();
    assert!(out.contains("dt1 = \"1979-05-27T07:32:00Z\""));
    let back = Doc::from_toml(&out).unwrap();
    assert!(back == doc);
}

#[test]
fn toml_tables_arrays_and_dotted_keys_conformance() {
    let src = r#"
name = "root"
dotted.a.b = 1
arr = [1, "two", 3.0, true, [4, 5], "x"]
inline = { a = 1, b = { c = 2 } }

[table]
x = 1

[table.sub]
y = 2

[[products]]
name = "Hammer"
sku = 738594937

[[products]]
name = "Nail"
sku = 284758393

[products.details]
color = "gray"
"#;
    let doc = Doc::from_toml(src).unwrap();
    assert_eq!(doc.get_path("dotted.a.b").unwrap().as_i64(), Some(1));
    assert_eq!(doc.get_path("arr").unwrap().len(), 6);
    assert_eq!(doc.get_path("inline.b.c").unwrap().as_i64(), Some(2));
    assert_eq!(doc.get_path("table.sub.y").unwrap().as_i64(), Some(2));
    assert_eq!(doc.get_path("products").unwrap().len(), 2);
    assert_eq!(
        doc.get_path("products[1].details.color")
            .unwrap()
            .as_str()
            .unwrap(),
        "gray"
    );
    let out = doc.to_toml_string().unwrap();
    let back = Doc::from_toml(&out).unwrap();
    assert!(back == doc);
}

#[test]
fn toml_invalid_conformance_cases() {
    let dup_cases = [
        "a = 1\na = 2\n",
        "[a]\nx = 1\n[a]\ny = 2\n",
        "a.b = 1\n[a]\nb = 2\n",
        "t = { a = 1, a = 2 }\n",
        "[[items]]\nx = 1\n[[items]]\nx = 2\nx = 3\n",
        "a = 1\n\"a\" = 2\n",
    ];
    for src in dup_cases {
        let e = Doc::from_toml(src).unwrap_err();
        assert_eq!(e.code(), ErrorCode::DuplicateKey, "src={src:?} err={e:?}");
    }
    let syntax_cases = [
        "",
        "= 1\n",
        "a =\n",
        "a = \n1\n",
        "a = 1 trailing\n",
        "a = [1, 2\n",
        "a = { b = 1\n",
        "a = \"unterminated\n",
        "a = '''unterminated\n",
        "a = 01\n",
        "a = 1__0\n",
        "a = 1_\n",
        "a = .5\n",
        "a = 1.\n",
        "a = 2024-13-01T00:00:00Z\n",
        "a = 25:00:00\n",
        "[a\n",
        "[[a]\n",
        "a = \"\\q\"\n",
        "a = { b = 1, }\n",
        "a = [1 2]\n",
        "a..b = 1\n",
    ];
    for src in syntax_cases {
        if src.is_empty() {
            // Empty input is valid TOML and yields an empty object.
            let doc = Doc::from_toml(src).unwrap();
            assert!(doc.root().is_object());
            assert_eq!(doc.root().len(), 0);
            continue;
        }
        let err = Doc::from_toml(src).unwrap_err();
        assert_eq!(
            err.code(),
            ErrorCode::InvalidSyntax,
            "src={src:?} err={err:?}"
        );
        assert!(err.position().is_some(), "missing position for {src:?}");
    }
}
