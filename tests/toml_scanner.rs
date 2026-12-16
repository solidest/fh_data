#![cfg(feature = "toml")]

//! Regression tests for the TOML lexical depth pre-scanner and deep-stack path.

use fh_data::*;

#[test]
fn toml_scanner_ignores_brackets_in_strings_and_comments() {
    let brackets = "[".repeat(200);
    let braces = "{".repeat(200);
    let src = format!(
        r#"
# comment {brackets} {braces} "unterminated ''' and [[[[
basic = "text {brackets} {braces} # not a comment"
escaped = "quote \" {brackets} {braces}"
literal = 'literal {brackets} {braces} # not comment'
multi_basic = """
{brackets}
{braces}
# still a string
"""
multi_literal = '''
{braces}
{brackets}
'''
quoted_header = 1
"#,
        brackets = brackets,
        braces = braces,
    );
    let doc = Doc::from_toml(&src).unwrap();
    assert!(doc
        .get_path("basic")
        .unwrap()
        .as_str()
        .unwrap()
        .contains("[".repeat(200).as_str()));
    assert!(doc
        .get_path("escaped")
        .unwrap()
        .as_str()
        .unwrap()
        .contains(&brackets));
    assert!(doc
        .get_path("literal")
        .unwrap()
        .as_str()
        .unwrap()
        .contains(&braces));
    assert_eq!(
        doc.get_path("multi_basic")
            .unwrap()
            .as_str()
            .unwrap()
            .trim(),
        format!("{brackets}\n{braces}\n# still a string")
    );
    assert_eq!(
        doc.get_path("multi_literal")
            .unwrap()
            .as_str()
            .unwrap()
            .trim(),
        format!("{braces}\n{brackets}")
    );
}

#[test]
fn toml_scanner_comments_inside_containers_and_quoted_headers() {
    let src = r#"arr = [
  1, # ]]] {{{ "quote
  2,
]
inline = { a = 1, b = 2 }
["table.with.brackets"]
"key[0]" = "v[1]"
[["array.table"]]
x = 1
[["array.table"]]
x = 2
"#;
    let doc = Doc::from_toml(src).unwrap();
    assert_eq!(doc.get_path("arr").unwrap().len(), 2);
    assert_eq!(doc.get_path("inline.b").unwrap().as_i64(), Some(2));
    assert_eq!(
        doc.root()
            .get_key(b"table.with.brackets")
            .unwrap()
            .get_key(b"key[0]")
            .unwrap()
            .as_str()
            .unwrap(),
        "v[1]"
    );
    assert_eq!(doc.root().get_key(b"array.table").unwrap().len(), 2);
}

#[test]
fn toml_scanner_crlf_and_special_line_endings() {
    let src = "a = 1\r\n[t]\r\n# comment [ [[\r\nb = \"x\"\r\narr = [\r\n1,\r\n2\r\n]\r\n";
    let doc = Doc::from_toml(src).unwrap();
    assert_eq!(doc.get_path("a").unwrap().as_i64(), Some(1));
    assert_eq!(doc.get_path("t.b").unwrap().as_str().unwrap(), "x");
    assert_eq!(doc.get_path("t.arr").unwrap().len(), 2);
}

#[test]
fn toml_scanner_deep_threshold_both_paths() {
    // The parser uses the caller stack up to depth 16 and a dedicated large
    // stack above that; both sides of the threshold must work and round-trip.
    for n in [1usize, 15, 16, 17, 18, 64, 127] {
        let mut src = String::from("a = ");
        for _ in 0..n {
            src.push_str("{ a = ");
        }
        src.push('1');
        for _ in 0..n {
            src.push_str(" }");
        }
        let doc = Doc::from_toml(&src).unwrap_or_else(|e| panic!("depth {n}: {e:?}"));
        doc.validate().unwrap();
        let out = doc.to_toml_string().unwrap();
        let back = Doc::from_toml(&out).unwrap_or_else(|e| panic!("roundtrip depth {n}: {e:?}"));
        assert!(back == doc, "depth {n}");
    }
}

#[test]
fn toml_scanner_depth_rejection_boundaries() {
    // Arrays: root table + 127 nested arrays is allowed; 128 is rejected.
    for (n, ok) in [(127usize, true), (128, false)] {
        let mut src = String::from("a = ");
        src.push_str(&"[".repeat(n));
        src.push('1');
        src.push_str(&"]".repeat(n));
        let res = Doc::from_toml(&src);
        if ok {
            assert!(res.is_ok(), "depth {n} should pass: {:?}", res.err());
        } else {
            assert_eq!(res.unwrap_err().code(), ErrorCode::DepthLimit, "depth {n}");
        }
    }
    // Dotted keys: 128 segments allowed, 129 rejected.
    let ok = format!("{} = 1\n", vec!["a"; 128].join("."));
    assert!(Doc::from_toml(&ok).is_ok());
    let bad = format!("{} = 1\n", vec!["a"; 129].join("."));
    assert_eq!(
        Doc::from_toml(&bad).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
    // Inline paths that exceed depth from inside arrays.
    let bad_arr = format!(
        "a = [{}{}={}]",
        "{ b = ".repeat(127),
        "c.d",
        " }".repeat(127)
    );
    // Depth exceeds 128 due to root + 127 inline tables + dotted key child.
    assert_eq!(
        Doc::from_toml(&bad_arr).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
}

#[test]
fn toml_scanner_unusual_but_valid_documents() {
    for src in [
        "",
        "\n\r\n\t\n",
        "# only a comment [[[[ {{{{{\n",
        "# comment with ''' and \"\"\"\n",
        "a = \"\"\n",
        "a = ''\n",
        "a = \"\"\"\"\"\"\n",
        "a = ''''''\n",
        "a = []\n",
        "a = {}\n",
    ] {
        let doc = Doc::from_toml(src).unwrap_or_else(|e| panic!("src={src:?} err={e:?}"));
        doc.validate().unwrap();
    }
}
