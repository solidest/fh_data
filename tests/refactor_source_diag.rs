use fh_data::*;

fn sample_doc() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"meta").unwrap();
    b.begin_object().unwrap();
    b.key(b"temp").unwrap();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.str("ok").unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.key(b"a/b~c").unwrap();
    b.bool(true).unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

#[test]
fn path_stack_and_path_of_are_zero_alloc_and_escaped() {
    let doc = sample_doc();
    let node = doc.get_path("meta.temp[1]").unwrap();
    let path = doc.path_of(node.id()).unwrap();
    assert_eq!(path.len(), 3);
    assert_eq!(path.to_pointer_string(), "/meta/temp/1");
    let mut buf = [0u8; 64];
    let n = path.write_pointer(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"/meta/temp/1");

    let escaped = doc.get_path("a/b~c").unwrap();
    let p2 = doc.path_of(escaped.id()).unwrap();
    assert_eq!(p2.to_pointer_string(), "/a~1b~0c");
    assert_eq!(doc.pointer("/a~1b~0c").unwrap().id(), escaped.id());
    assert!(doc.path_of(9999).is_none());
    assert!(doc
        .diagnose_error(Error::simple(ErrorCode::TypeMismatch), None)
        .path
        .is_empty());
}

#[test]
fn diagnostic_display_and_meta() {
    let doc = sample_doc();
    let node = doc.get_path("meta.temp[0]").unwrap();
    let err = Error::new(ErrorCode::TypeMismatch, node.id());
    let diag = doc.diagnose_error(err, None);
    assert_eq!(diag.code, ErrorCode::TypeMismatch);
    assert_eq!(diag.actual, Some(ValueTag::Int));
    assert_eq!(diag.pointer(), "/meta/temp/0");
    let text = diag.to_string();
    assert!(text.contains("TypeMismatch"));
    assert!(text.contains("/meta/temp/0"));
    assert!(text.contains("Int"));

    let d = Diagnostic::new(ErrorCode::TypeMismatch)
        .with_types(Some(ValueTag::Text), Some(ValueTag::Int))
        .with_byte_range(3, 7)
        .with_line_col(
            LineCol { line: 2, column: 4 },
            LineCol { line: 2, column: 8 },
        );
    assert_eq!(d.byte_start, Some(3));
    assert_eq!(d.byte_end, Some(7));
    let s = d.to_string();
    assert!(s.contains("2:4"));
    assert!(s.contains("expected Text"));
    assert!(s.contains("actual Int"));
    let alias: ErrorDetail<'_> = d.clone();
    assert_eq!(alias, d);
}

#[cfg(feature = "json")]
#[test]
fn json_source_map_multiline_multibyte_and_escapes() {
    let src = "{\n  \"名\": \"值\",\n  \"arr\": [\n    true,\n    \"温度\"\n  ],\n  \"esc\": \"a\\nb\"\n}\n";
    let (doc, map) = Doc::from_json_with_source(src).unwrap();
    assert!(!map.is_empty());
    assert_eq!(map.len(), doc.node_count());

    // Multibyte value on line 2: `  "名": "值",`
    let s = map.span_by_path(&doc, "名").unwrap();
    assert_eq!(&src[s.byte_range()], "\"值\"");
    assert_eq!(s.line_start, 2);
    assert_eq!(s.column_start, 8);
    assert_eq!(s.line_end, 2);
    assert_eq!(s.column_end, 11);

    // Nested array value on line 5.
    let leaf = map.span_by_pointer(&doc, "/arr/1").unwrap();
    assert_eq!(&src[leaf.byte_range()], "\"温度\"");
    assert_eq!(leaf.start(), LineCol { line: 5, column: 5 });
    assert_eq!(leaf.end(), LineCol { line: 5, column: 9 });

    let t = map.span_by_path(&doc, "arr[0]").unwrap();
    assert_eq!(&src[t.byte_range()], "true");
    assert_eq!(t.start(), LineCol { line: 4, column: 5 });

    // Escaped newline in source stays on line 7 (escape bytes count as columns).
    let esc = map.span_by_path(&doc, "esc").unwrap();
    assert_eq!(&src[esc.byte_range()], "\"a\\nb\"");
    assert_eq!(esc.start().line, 7);

    // Byte offset lookup counts Unicode scalar columns.
    let glyph_offset = src.find("值").unwrap();
    assert_eq!(
        map.line_col(glyph_offset),
        Some(LineCol { line: 2, column: 9 })
    );
    let temp_offset = src.find("温度").unwrap();
    assert_eq!(
        map.line_col(temp_offset),
        Some(LineCol { line: 5, column: 6 })
    );

    // Root spans the whole value.
    let root = map.span_for_node(doc.root()).unwrap();
    assert_eq!(root.byte_start, 0);

    // Owned and slice variants agree.
    let slice = src.as_bytes();
    let (d2, m2) = Doc::from_json_slice_with_source(slice).unwrap();
    assert_eq!(m2.span_by_path(&d2, "名").unwrap(), s);
    let (d3, m3) = Doc::from_json_owned_with_source(src.to_string()).unwrap();
    assert_eq!(m3.span_by_path(&d3, "arr[1]").unwrap(), leaf);
}

#[cfg(feature = "json")]
#[test]
fn json_source_map_errors_and_diagnostic() {
    let src = "{\n  \"a\": [1, \"x\"]\n}\n";
    let (doc, map) = Doc::from_json_with_source(src).unwrap();
    let node = doc.get_path("a[0]").unwrap();
    let err = Error::new(ErrorCode::ValueOutOfRange, node.id());
    let diag = doc.diagnose_error(err, Some(&map));
    assert_eq!(diag.pointer(), "/a/0");
    assert_eq!(diag.actual, Some(ValueTag::Int));
    assert_eq!(diag.start, Some(LineCol { line: 2, column: 9 }));
    assert_eq!(
        diag.end,
        Some(LineCol {
            line: 2,
            column: 10
        })
    );
    assert_eq!(diag.byte_start, Some(src.find('1').unwrap() as u32));
}

#[cfg(feature = "toml")]
#[test]
fn toml_source_map_locations_and_owned_variants() {
    let src = "# comment\n[server]\nname = \"温度\"\nports = [8080, 9090]\nexpected = true\n";
    let (doc, map) = Doc::from_toml_with_source(src).unwrap();
    assert!(!map.is_empty());
    let name = map.span_by_path(&doc, "server.name").unwrap();
    assert_eq!(&src[name.byte_range()], "\"温度\"");
    assert_eq!(name.start(), LineCol { line: 3, column: 8 });
    assert_eq!(
        name.end(),
        LineCol {
            line: 3,
            column: 12
        }
    );

    let port = map.span_by_pointer(&doc, "/server/ports/1").unwrap();
    assert_eq!(&src[port.byte_range()], "9090");
    assert_eq!(
        port.start(),
        LineCol {
            line: 4,
            column: 16
        }
    );

    let expected = map.span_by_path(&doc, "server.expected").unwrap();
    assert_eq!(&src[expected.byte_range()], "true");
    assert_eq!(expected.start().line, 5);

    let (d2, m2) = Doc::from_toml_slice_with_source(src.as_bytes()).unwrap();
    assert_eq!(m2.span_by_path(&d2, "server.name").unwrap(), name);
    let (d3, m3) = Doc::from_toml_owned_with_source(src.to_string()).unwrap();
    assert_eq!(m3.span_by_path(&d3, "server.ports[1]").unwrap(), port);

    let back = d3.get_path("server.name").unwrap();
    let diag = d3.diagnose_error(Error::new(ErrorCode::TypeMismatch, back.id()), Some(&m3));
    assert_eq!(diag.pointer(), "/server/name");
    assert_eq!(diag.start, Some(LineCol { line: 3, column: 8 }));
}

#[cfg(any(feature = "json", feature = "toml"))]
#[test]
fn malformed_text_sources_never_panic() {
    let mut state = 0x1234_5678_9abc_def0u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut inputs: Vec<String> = vec![
        String::new(),
        "{".into(),
        "{\"a\":".into(),
        "{\"a\":\"\\uD800\"}".into(),
        "[1,2,".into(),
        "[a]\nx = ".into(),
        "a = \"unterminated".into(),
        "[a]\n[a]\n".into(),
    ];
    for _ in 0..300 {
        let len = (next() % 48) as usize;
        let mut s = String::new();
        for _ in 0..len {
            let b = (next() % 96 + 32) as u8;
            s.push(b as char);
        }
        inputs.push(s);
    }
    #[cfg(feature = "json")]
    for s in &inputs {
        if let Ok((doc, map)) = Doc::from_json_with_source(s) {
            for id in 0..doc.node_count() as u32 {
                if let Some(span) = map.span(id) {
                    assert!(span.byte_start <= span.byte_end);
                    assert!(span.byte_end as usize <= s.len());
                    assert!(span.line_start >= 1 && span.column_start >= 1);
                }
            }
        }
        assert!(Doc::from_json(s).is_err() == Doc::from_json_with_source(s).is_err());
    }
    #[cfg(feature = "toml")]
    for s in &inputs {
        if let Ok((doc, map)) = Doc::from_toml_with_source(s) {
            for id in 0..doc.node_count() as u32 {
                if let Some(span) = map.span(id) {
                    assert!(span.byte_start <= span.byte_end);
                    assert!(span.byte_end as usize <= s.len());
                }
            }
        }
        assert!(Doc::from_toml(s).is_err() == Doc::from_toml_with_source(s).is_err());
    }
}
