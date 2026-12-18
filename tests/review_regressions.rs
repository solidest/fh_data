//! Regression tests for the 0.4.1 review findings (all 10 items).

mod common;

use fh_data::*;

fn arrange_keys(b: &mut DocBuilder<'static>, keys: &[&[u8]], value: i64) {
    b.begin_object().unwrap();
    for k in keys {
        b.key(k).unwrap();
        b.int(value).unwrap();
    }
    b.end_object().unwrap();
}

#[test]
fn skip_children_on_scalar_is_noop_and_does_not_truncate_parent() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 1..=3 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    let doc = b.finish().unwrap();

    struct SkipScalars {
        ints: Vec<i64>,
        non_container_skips: usize,
    }
    impl<'d> DocVisitor<'d> for SkipScalars {
        fn enter(
            &mut self,
            node: NodeView<'d>,
            _depth: usize,
            _path: &PathStack<'d>,
        ) -> VisitControl {
            if let Some(v) = node.as_i64() {
                self.ints.push(v);
                self.non_container_skips += 1;
                VisitControl::SkipChildren
            } else {
                VisitControl::Continue
            }
        }
    }
    let mut v = SkipScalars {
        ints: Vec::new(),
        non_container_skips: 0,
    };
    walk_doc(&doc, &mut v);
    assert_eq!(v.ints, vec![1, 2, 3]);
    assert_eq!(v.non_container_skips, 3);

    // Direct cursor usage: SkipChildren on scalar Enters must not clear the
    // parent frame's remaining count.
    let mut cursor = DocCursor::new(&doc);
    let mut entered = Vec::new();
    while let Some(item) = cursor.next_item() {
        if item.event == CursorEvent::Enter {
            entered.push(item.node.as_i64());
            if item.node.as_i64().is_some() {
                cursor.skip_children();
            }
        }
    }
    assert_eq!(entered, vec![None, Some(1), Some(2), Some(3)]);
}

#[test]
fn memory_derived_decode_limits_allow_wide_object_scratch() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..40 {
        b.key(format!("key_{i:02}")).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let mem = doc.memory_usage();
    let limits = DecodeLimits::from_memory_usage(&mem);
    let base = mem.node_storage_bytes + mem.key_table_bytes;
    // 40 keys need cap = 40 + 20 = 60 u64 slots = 480 bytes worst-case scratch.
    assert!(limits.max_alloc_bytes >= base + 480);
    let decoded =
        decode_with_limits(&bytes, limits).expect("derived limits must accept the source doc");
    assert_eq!(decoded, doc);

    // A nested wide object is also accepted with derived limits.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"outer").unwrap();
    b.begin_object().unwrap();
    for i in 0..64 {
        b.key(format!("nested_{i:02}")).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let limits = DecodeLimits::from_memory_usage(&doc.memory_usage());
    assert_eq!(decode_with_limits(&bytes, limits).unwrap(), doc);
}

#[test]
fn path_stack_equality_ignores_popped_and_cleared_slots() {
    let mut a = PathStack::new();
    let key = b"x";
    let idx = 3;
    assert!(a.push_key(key));
    assert!(a.push_index(idx));
    assert!(a.pop().is_some());
    assert!(a.pop().is_some());
    let empty = PathStack::new();
    assert_eq!(a, empty);
    assert_eq!(a.as_slice(), empty.as_slice());

    let mut b = PathStack::new();
    assert!(b.push_key(b"a"));
    assert!(b.push_index(1));
    let mut c = PathStack::new();
    assert!(c.push_key(b"a"));
    assert!(c.push_index(1));
    assert_eq!(b, c);
    c.pop();
    c.push_index(2);
    assert_ne!(b, c);
    b.clear();
    c.clear();
    assert_eq!(b, c);

    let d1 = Diagnostic::new(ErrorCode::NotFound).with_path({
        let mut p = PathStack::new();
        p.push_key(b"t");
        p.pop();
        p
    });
    let d2 = Diagnostic::new(ErrorCode::NotFound);
    assert_eq!(d1, d2);
}

#[test]
fn non_utf8_keys_are_lossless_in_pointers_diff_patch_and_merge() {
    let key: &[u8] = &[0xff, b'/', b'~', 0x80];
    let mut b1 = DocBuilder::new();
    arrange_keys(&mut b1, &[key], 1);
    let old = b1.finish().unwrap();
    let mut b2 = DocBuilder::new();
    arrange_keys(&mut b2, &[key], 2);
    let new = b2.finish().unwrap();

    // Document pointer round-trip with lossless ~xx encoding.
    let node = old.root().entries().next().unwrap().1;
    let path = old.path_of(node.id()).unwrap();
    let ptr = path.to_pointer_string();
    assert!(!ptr.contains('\u{FFFD}'), "lossy pointer: {ptr}");
    assert_eq!(ptr, "/~ff~1~0~80");
    let mut buf = [0u8; 64];
    let n = path.write_pointer(&mut buf).unwrap();
    assert_eq!(&buf[..n], ptr.as_bytes());
    assert_eq!(old.pointer(&ptr).unwrap().as_i64(), Some(1));
    let diag = Diagnostic::new(ErrorCode::KeyNotFound).with_path(path.clone());
    assert!(diag.to_string().contains(&ptr));

    // Invalid standard escapes remain rejected.
    assert!(old.pointer("/~2f").is_none());
    assert!(old.pointer("/~8g").is_none());

    // Diff/patch locate the real raw key.
    let d = diff(&old, &new);
    assert_eq!(d.len(), 1);
    assert!(d.entries[0].pointer.contains("~ff"), "{:?}", d.entries[0]);
    assert!(!d.entries[0].pointer.contains('\u{FFFD}'));
    let patched = d.apply(&old).unwrap();
    assert_eq!(patched, new);
    let patch = d.to_patch();
    patch.validate(&old).unwrap();
    assert_eq!(patch.apply(&old).unwrap(), new);

    // Invalid pointer syntax is rejected by patch.
    let bad = Patch {
        ops: vec![PatchOp::Add {
            pointer: "/~2f".into(),
            value: Value::Int(1),
        }],
    };
    assert_eq!(
        bad.validate(&old).unwrap_err().code(),
        ErrorCode::InvalidPath
    );

    // Merge conflict pointer and OriginMap lookup work for raw keys.
    let inputs = [
        MergeInput {
            id: "l",
            doc: &old,
            source_map: None,
        },
        MergeInput {
            id: "r",
            doc: &new,
            source_map: None,
        },
    ];
    let res = merge_with_origin(&inputs).unwrap();
    assert_eq!(res.conflicts.len(), 1);
    let cp = &res.conflicts[0].pointer;
    assert_eq!(cp, "/~ff~1~0~80");
    assert_eq!(res.doc.pointer(cp).unwrap().as_i64(), Some(2));
    assert_eq!(
        res.origins.origin_by_pointer(&res.doc, cp).unwrap().doc_id,
        "r"
    );
}

#[test]
fn wide_object_diff_and_merge_are_correct_and_not_quadratic() {
    let n = if cfg!(miri) { 64usize } else { 2000usize };
    let mut keys: Vec<Vec<u8>> = (0..n).map(|i| format!("k{i:04}").into_bytes()).collect();
    // Build old in ascending order, new in reverse order with a few changes.
    let mut b1 = DocBuilder::new();
    b1.begin_object().unwrap();
    for (i, k) in keys.iter().enumerate() {
        b1.key(k).unwrap();
        b1.int(i as i64).unwrap();
    }
    b1.end_object().unwrap();
    let old = b1.finish().unwrap();
    keys.reverse();
    let mut b2 = DocBuilder::new();
    b2.begin_object().unwrap();
    let last_idx = n - 1;
    for k in &keys {
        let idx: usize = core::str::from_utf8(&k[1..]).unwrap().parse().unwrap();
        b2.key(k).unwrap();
        b2.int(if idx == 10 || idx == last_idx {
            idx as i64 + 10000
        } else {
            idx as i64
        })
        .unwrap();
    }
    b2.end_object().unwrap();
    let new = b2.finish().unwrap();

    let d = diff(&old, &new);
    assert_eq!(d.len(), 2);
    let ptrs: Vec<_> = d.entries.iter().map(|e| e.pointer.as_str()).collect();
    let last_ptr = format!("/k{last_idx:04}");
    assert_eq!(ptrs, vec!["/k0010".to_string(), last_ptr]);
    let round = d.apply(&old).unwrap();
    assert_eq!(round, new);

    // Merge wide objects, including overwriting every key and appending one.
    let mut b3 = DocBuilder::new();
    b3.begin_object().unwrap();
    for k in &keys {
        let idx: usize = core::str::from_utf8(&k[1..]).unwrap().parse().unwrap();
        b3.key(k).unwrap();
        b3.int(idx as i64 + 1).unwrap();
    }
    b3.key(b"new_key").unwrap();
    b3.int(7).unwrap();
    b3.end_object().unwrap();
    let overlay = b3.finish().unwrap();
    let inputs = [
        MergeInput {
            id: "base",
            doc: &old,
            source_map: None,
        },
        MergeInput {
            id: "overlay",
            doc: &overlay,
            source_map: None,
        },
    ];
    let merged = merge_with_origin(&inputs).unwrap();
    assert_eq!(merged.doc.root().len(), n + 1);
    assert_eq!(merged.conflicts.len(), n);
    assert_eq!(merged.doc.get_path("k0000").unwrap().as_i64(), Some(1));
    assert_eq!(merged.doc.get_path("new_key").unwrap().as_i64(), Some(7));
    let mid_key = format!("k{:04}", n / 2);
    assert_eq!(
        merged
            .origins
            .origin_by_path(&merged.doc, &mid_key)
            .unwrap()
            .doc_id,
        "overlay"
    );
    // Original object member order is preserved for existing keys; new key appended.
    assert_eq!(merged.doc.root().entries().next().unwrap().0, b"k0000");
    assert_eq!(merged.doc.root().entries().last().unwrap().0, b"new_key");

    // Wide value equality through patch validation (replace whole object).
    let mut expected_entries = Vec::with_capacity(n + 1);
    for k in &keys {
        let idx: usize = core::str::from_utf8(&k[1..]).unwrap().parse().unwrap();
        expected_entries.push((k.clone(), Value::Int(idx as i64 + 1)));
    }
    expected_entries.push((b"new_key".to_vec(), Value::Int(7)));
    let expected_value = Value::Object(expected_entries);
    let patch = Patch {
        ops: vec![PatchOp::Replace {
            pointer: String::new(),
            old: expected_value,
            new: Value::Int(1),
        }],
    };
    let replaced = patch.apply(&merged.doc).unwrap();
    assert_eq!(replaced.root().as_i64(), Some(1));
}

#[cfg(feature = "json")]
#[test]
fn source_map_length_and_multibyte_boundary_rules() {
    let src = "\"é\"";
    let (doc, map) = Doc::from_json_with_source(src).unwrap();
    assert_eq!(map.source_len(), src.len());
    assert_eq!(map.line_col(0), Some(LineCol { line: 1, column: 1 }));
    // é is two bytes at offsets 1..3; offset 2 is a continuation byte.
    assert_eq!(map.line_col(1), Some(LineCol { line: 1, column: 2 }));
    assert_eq!(map.line_col(2), None);
    assert_eq!(map.line_col(3), Some(LineCol { line: 1, column: 3 }));
    assert_eq!(
        map.line_col(src.len()),
        Some(LineCol { line: 1, column: 4 })
    );
    assert_eq!(map.line_col(src.len() + 1), None);
    assert_eq!(map.line_col(100), None);
    assert_eq!(
        map.span(doc.root().id()).unwrap().byte_end as usize,
        src.len()
    );
}

#[cfg(feature = "toml")]
#[test]
fn toml_root_and_implicit_table_spans_cover_members() {
    let root_src = "[server]\nname = \"x\"\n";
    let (doc, map) = Doc::from_toml_with_source(root_src).unwrap();
    let root = map.span_for_node(doc.root()).unwrap();
    assert_eq!(root.byte_start, 0);
    assert_eq!(root.byte_end as usize, root_src.len());
    assert_eq!(root.start(), LineCol { line: 1, column: 1 });

    let dotted = "a.b = 1\n";
    let (doc, map) = Doc::from_toml_with_source(dotted).unwrap();
    let a = map
        .span_by_path(&doc, "a")
        .expect("implicit table a must have a span");
    assert_eq!(&dotted[a.byte_range()], "a.b = 1");
    assert_eq!(a.start(), LineCol { line: 1, column: 1 });
    let b = map.span_by_path(&doc, "a.b").unwrap();
    assert_eq!(&dotted[b.byte_range()], "1");

    let nested = "a.b.c = 1\na.d = 2\n";
    let (doc, map) = Doc::from_toml_with_source(nested).unwrap();
    let a = map
        .span_by_path(&doc, "a")
        .expect("nested implicit table span");
    assert_eq!(a.byte_start, 0);
    assert_eq!(&nested[a.byte_range()], nested.trim_end());
    let mid = map
        .span_by_path(&doc, "a.b")
        .expect("nested implicit table b span");
    assert!(mid.byte_end > mid.byte_start);

    // Root span for a table-only document no longer 0..0.
    let table_src = "[a.b]\nx = 1\n[a]\ny = 2\n";
    let (doc, map) = Doc::from_toml_with_source(table_src).unwrap();
    let root = map.span_for_node(doc.root()).unwrap();
    assert_eq!(root.byte_start, 0);
    assert_eq!(root.byte_end as usize, table_src.len());
    let a_span = map.span_by_path(&doc, "a").unwrap();
    assert_eq!(a_span.byte_start, 0);
    assert_eq!(&table_src[a_span.byte_range()], table_src.trim_end());
}

fn deep_object_chain(containers: usize) -> Doc<'static> {
    let mut b = DocBuilder::new();
    for i in 0..containers {
        b.begin_object().unwrap();
        if i + 1 < containers {
            b.key(b"a").unwrap();
        }
    }
    b.key(b"x").unwrap();
    b.int(1).unwrap();
    for _ in 0..containers {
        b.end_object().unwrap();
    }
    b.finish().unwrap()
}

#[test]
fn docmut_prepared_empty_containers_respect_depth_limit() {
    let deep = deep_object_chain(128);
    let deepest_id = 127u32; // 128th object (depth 128)
    let mut m = deep.to_mut().unwrap();

    // Replacing the leaf inside the depth-128 container with an empty
    // container would create depth 129 and must fail.
    assert_eq!(
        m.set(deepest_id, 0, Value::Array(vec![]))
            .unwrap_err()
            .code(),
        ErrorCode::DepthLimit
    );
    assert_eq!(
        m.insert(deepest_id, b"y", Value::Object(vec![]))
            .unwrap_err()
            .code(),
        ErrorCode::DepthLimit
    );
    let path = format!("{}.x", vec!["a"; 127].join("."));
    assert_eq!(
        m.set_path(&path, Value::Array(vec![])).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
    // Failed operations left the document valid at depth 128.
    m.as_doc().validate().unwrap();
    assert_eq!(m.as_doc().root().get_path(&path).unwrap().as_i64(), Some(1));

    // Equivalent scalar writes and push continue to work.
    m.set(deepest_id, 0, Value::Int(2)).unwrap();
    m.insert(deepest_id, b"z", Value::Int(3)).unwrap();
    m.set_path(&path, Value::Int(4)).unwrap();
    m.as_doc().validate().unwrap();
    assert_eq!(m.as_doc().root().get_path(&path).unwrap().as_i64(), Some(4));

    // Scalar container creation one level shallower is allowed (depth 128).
    let mut shallow = deep_object_chain(127).to_mut().unwrap();
    let shallow_id = 126u32;
    shallow.set(shallow_id, 0, Value::Array(vec![])).unwrap();
    shallow.as_doc().validate().unwrap();

    // Push path already checks depth; confirm parity.
    let mut p = deep.to_mut().unwrap();
    let _ = p.push(deepest_id, Value::Int(1)); // type mismatch: object parent
    assert_eq!(
        p.push(deepest_id, Value::Int(1)).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );
}

#[test]
fn dictionary_scratch_is_bounded_and_counted_in_derived_limits() {
    use crate::common::{encode_varint, push_int_v2, raw_fhbin};
    let mut dict = Vec::new();
    encode_varint(40, &mut dict);
    for i in 0..40 {
        let k = format!("dict_key_{i:02}");
        encode_varint(k.len() as u64, &mut dict);
        dict.extend_from_slice(k.as_bytes());
    }
    let mut node = Vec::new();
    push_int_v2(&mut node, 1);
    let raw = raw_fhbin(0x01, &node, &dict, &[]);

    // keys table 40*8 = 320; dict validation scratch 40*24 = 960.
    let too_small = DecodeLimits {
        max_nodes: 1,
        max_keys: 40,
        max_alloc_bytes: 320 + 960 - 1,
    };
    assert_eq!(
        decode_with_limits(&raw, too_small).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    let enough = DecodeLimits {
        max_nodes: 1,
        max_keys: 40,
        max_alloc_bytes: 320 + 960,
    };
    assert!(decode_with_limits(&raw, enough).is_ok());

    // Derived limits from a wide document include both wide-object and
    // dictionary-scratch worst-case budgets.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..40 {
        b.key(format!("key_{i:02}")).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let mem = doc.memory_usage();
    let limits = DecodeLimits::from_memory_usage(&mem);
    let base = mem.node_storage_bytes + mem.key_table_bytes;
    assert!(limits.max_alloc_bytes >= base + 480 + 40 * 24 + 64 * 8);
    assert_eq!(decode_with_limits(&bytes, limits).unwrap(), doc);
}

#[cfg(feature = "json")]
#[test]
fn json_scratch_is_bounded_during_escaped_string_and_key_parsing() {
    let n_escapes = if cfg!(miri) { 1_000 } else { 100_000 };
    let escapes = "\\n".repeat(n_escapes);
    let src = format!("{{\"k\":\"{escapes}\"}}");
    let limits = DecodeLimits {
        max_nodes: 10,
        max_keys: 10,
        max_alloc_bytes: 1024,
    };
    assert_eq!(
        Doc::from_json_with_limits(&src, limits).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    let key_src = format!("{{\"{escapes}\":1}}");
    assert_eq!(
        Doc::from_json_with_limits(&key_src, limits)
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );
    // A limit sufficient for the escaped payload still succeeds.
    assert!(Doc::from_json_with_limits(
        &src,
        DecodeLimits {
            max_nodes: 10,
            max_keys: 10,
            max_alloc_bytes: 4 * 1024 * 1024,
        }
    )
    .is_ok());

    // Budget accounts for both retained scratch capacity and the pending copy
    // into aux: a ~50 KB escaped payload needs > 100 KB peak, not 50 KB.
    let mid_len = if cfg!(miri) { 500 } else { 50_000 };
    let mid_escapes = "\\n".repeat(mid_len);
    let mid_src = format!("\"{mid_escapes}\"");
    let base = 16usize; // one scalar root node
    let tight = DecodeLimits {
        max_nodes: 2,
        max_keys: 0,
        max_alloc_bytes: base + mid_len * 8 / 5,
    };
    assert_eq!(
        Doc::from_json_with_limits(&mid_src, tight)
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );
    let roomy = DecodeLimits {
        max_nodes: 2,
        max_keys: 0,
        max_alloc_bytes: base + mid_len * 4,
    };
    let decoded = Doc::from_json_with_limits(&mid_src, roomy).unwrap();
    assert_eq!(decoded.root().as_str().unwrap().len(), mid_len);

    // Pending Node/KeyRef metadata is included in the reserve peak:
    // a 100-byte escaped scalar root needs 16 (node) + 100 (aux) + 100
    // (retained scratch capacity) = 216 bytes.
    let small = format!("\"{}\"", "\\n".repeat(100));
    let tight_scalar = DecodeLimits {
        max_nodes: 1,
        max_keys: 0,
        max_alloc_bytes: 215,
    };
    assert_eq!(
        Doc::from_json_with_limits(&small, tight_scalar)
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );
    let exact_scalar = DecodeLimits {
        max_nodes: 1,
        max_keys: 0,
        max_alloc_bytes: 216,
    };
    assert_eq!(
        Doc::from_json_with_limits(&small, exact_scalar)
            .unwrap()
            .root()
            .as_str()
            .unwrap()
            .len(),
        100
    );
}

#[cfg(feature = "toml")]
#[test]
fn toml_limits_reject_oversized_input_before_parsing() {
    let big_len = if cfg!(miri) { 8_000 } else { 1_000_000 };
    let big = format!("a = \"{}\"\n", "x".repeat(big_len));
    let limits = DecodeLimits {
        max_nodes: 10,
        max_keys: 10,
        max_alloc_bytes: 1024,
    };
    assert_eq!(
        Doc::from_toml_with_limits(&big, limits).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    // Comments/whitespace do not count toward the effective-byte heuristic:
    // a small document with a moderately large comment is accepted.
    let commented = format!("a = 1\n{}", "#".repeat(7000));
    let small_limits = DecodeLimits {
        max_nodes: 10,
        max_keys: 10,
        max_alloc_bytes: 1024,
    };
    let doc = Doc::from_toml_with_limits(&commented, small_limits).unwrap();
    assert_eq!(doc.get_path("a").unwrap().as_i64(), Some(1));

    // An independent total-length hard cap still rejects huge comment padding.
    let huge_comment = format!("a = 1\n{}", "#".repeat(600_000));
    assert_eq!(
        Doc::from_toml_with_limits(&huge_comment, small_limits)
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );

    // Strings count by estimated decoded bytes, not escaped source length:
    // 1000 `\u0041` escapes decode to 1000 bytes and fit the logical budget.
    let escaped = format!("a = \"{}\"\n", "\\u0041".repeat(1000));
    assert_eq!(escaped.len(), 6007);
    let logical = Doc::from_toml_with_limits(
        &escaped,
        DecodeLimits {
            max_nodes: 2,
            max_keys: 1,
            max_alloc_bytes: 1041,
        },
    )
    .unwrap();
    assert_eq!(logical.get_path("a").unwrap().as_str().unwrap().len(), 1000);

    // Syntax errors on small inputs still take priority over limit checks.
    assert_eq!(
        Doc::from_toml_with_limits(
            "a = \n",
            DecodeLimits {
                max_nodes: 1,
                max_keys: 1,
                max_alloc_bytes: 16,
            }
        )
        .unwrap_err()
        .code(),
        ErrorCode::InvalidSyntax
    );
}

#[cfg(feature = "toml")]
#[test]
fn toml_dotted_inline_tables_have_source_spans() {
    let src = "x = { a.b = 1 }\n";
    let (doc, map) = Doc::from_toml_with_source(src).unwrap();
    let a = map
        .span_by_path(&doc, "x.a")
        .expect("dotted inline table x.a must have span");
    assert!(a.byte_end > a.byte_start);
    assert!(src[a.byte_range()].contains("a.b = 1"));
    assert_eq!(a.start().line, 1);

    let nested = "x = { a = { b.c = 2 } }\n";
    let (doc, map) = Doc::from_toml_with_source(nested).unwrap();
    let b = map
        .span_by_path(&doc, "x.a.b")
        .expect("nested dotted inline table must have span");
    assert!(b.byte_end > b.byte_start);
    assert!(nested[b.byte_range()].contains("b.c = 2"));

    let arr = "arr = [{ a.b = 1 }]\n";
    let (doc, map) = Doc::from_toml_with_source(arr).unwrap();
    let a = map
        .span_by_path(&doc, "arr[0].a")
        .expect("inline table inside array must have span");
    assert!(a.byte_end > a.byte_start);
    assert!(arr[a.byte_range()].contains("a.b = 1"));
}

#[test]
fn diff_to_bytes_preserves_raw_bytes_and_duplicate_keys() {
    let text_doc = |bytes: &[u8]| {
        let mut b = DocBuilder::new();
        b.text_bytes(bytes).unwrap();
        b.finish().unwrap()
    };
    let d_ff = text_doc(&[0xff]);
    let d_fe = text_doc(&[0xfe]);
    let d_fd = text_doc(&[0xfd]);
    let bytes1 = diff(&d_ff, &d_fe).to_bytes();
    let bytes2 = diff(&d_ff, &d_fd).to_bytes();
    assert!(bytes1.starts_with(b"fh_data.diff.v2\0"));
    assert!(!bytes1.starts_with(b"fh_data.diff.v1\0"));
    assert_ne!(bytes1, bytes2);
    assert_eq!(bytes1, diff(&d_ff, &d_fe).to_bytes());

    let dup_old = Value::Object(vec![
        (b"a".to_vec(), Value::Int(1)),
        (b"a".to_vec(), Value::Int(2)),
    ]);
    let dup_new1 = Value::Object(vec![
        (b"a".to_vec(), Value::Int(1)),
        (b"a".to_vec(), Value::Int(3)),
    ]);
    let dup_new2 = Value::Object(vec![
        (b"a".to_vec(), Value::Int(1)),
        (b"a".to_vec(), Value::Int(4)),
    ]);
    let make_diff = |old: Value, new: Value| Diff {
        entries: vec![DiffEntry {
            kind: DiffKind::Changed,
            pointer: "/k".into(),
            old: Some(old),
            new: Some(new),
        }],
    };
    let b1 = make_diff(dup_old.clone(), dup_new1).to_bytes();
    let b2 = make_diff(dup_old, dup_new2).to_bytes();
    assert_ne!(b1, b2);

    let invalid_old = Value::TextBytes(vec![0xff]);
    let invalid_new = Value::TextBytes(vec![0xfe]);
    let b_invalid = make_diff(invalid_old, invalid_new).to_bytes();
    assert_ne!(
        b_invalid,
        make_diff(Value::TextBytes(vec![0xff]), Value::TextBytes(vec![0xfd])).to_bytes()
    );
}

#[test]
fn patch_and_defaults_reject_duplicate_object_keys() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"k").unwrap();
    b.int(1).unwrap();
    b.end_object().unwrap();
    let old = b.finish().unwrap();
    let dup = Value::Object(vec![
        (b"a".to_vec(), Value::Int(1)),
        (b"a".to_vec(), Value::Int(2)),
    ]);
    let patch = Patch {
        ops: vec![PatchOp::Replace {
            pointer: "/k".into(),
            old: Value::Int(1),
            new: dup.clone(),
        }],
    };
    assert_eq!(
        patch.validate(&old).unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    assert_eq!(
        patch.apply(&old).unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    // Nested duplicate keys are rejected recursively.
    let nested = Value::Object(vec![(
        b"n".to_vec(),
        Value::Object(vec![
            (b"x".to_vec(), Value::Int(1)),
            (b"x".to_vec(), Value::Int(2)),
        ]),
    )]);
    let patch2 = Patch {
        ops: vec![PatchOp::Replace {
            pointer: "/k".into(),
            old: Value::Int(1),
            new: nested,
        }],
    };
    assert_eq!(
        patch2.apply(&old).unwrap_err().code(),
        ErrorCode::DuplicateKey
    );

    #[cfg(feature = "schema")]
    {
        use fh_data::schema::Schema;
        let schema = Schema::object(
            vec![(b"a".to_vec(), Schema::any().with_default(dup))],
            vec![],
            true,
        );
        let mut eb = DocBuilder::new();
        eb.begin_object().unwrap();
        eb.end_object().unwrap();
        let empty = eb.finish().unwrap();
        assert_eq!(
            schema.apply_defaults(&empty).unwrap_err().code(),
            ErrorCode::DuplicateKey
        );
    }
}

#[cfg(feature = "json")]
#[test]
fn json_wide_object_unique_validation_scratch_is_budgeted() {
    let mut src = String::from("{");
    for i in 0..40 {
        if i > 0 {
            src.push(',');
        }
        src.push_str(&format!("\"key_{i:02}\":{i}"));
    }
    src.push('}');
    // root + 40 values nodes (41*16) + 40 key refs (40*8) = 976.
    let base = 41 * 16 + 40 * 8;
    let scratch = 64 * 8; // (40*3/2).next_power_of_two() slots
    let tight = DecodeLimits {
        max_nodes: 41,
        max_keys: 40,
        max_alloc_bytes: base,
    };
    assert_eq!(
        Doc::from_json_with_limits(&src, tight).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    let enough = DecodeLimits {
        max_nodes: 41,
        max_keys: 40,
        max_alloc_bytes: base + scratch,
    };
    assert!(Doc::from_json_with_limits(&src, enough).is_ok());
}

#[cfg(feature = "msgpack")]
#[test]
fn msgpack_wide_object_unique_validation_scratch_is_budgeted() {
    let mut buf = vec![0xde, 0x00, 0x28]; // map16 with 40 entries
    for i in 0..40 {
        let k = format!("key_{i:02}");
        buf.push(0xa0 + k.len() as u8);
        buf.extend_from_slice(k.as_bytes());
        buf.push(0); // fixint 0
    }
    let base = 41 * 16 + 40 * 8;
    let scratch = 64 * 8;
    let tight = DecodeLimits {
        max_nodes: 41,
        max_keys: 40,
        max_alloc_bytes: base,
    };
    assert_eq!(
        Doc::from_msgpack_with_limits(&buf, tight)
            .unwrap_err()
            .code(),
        ErrorCode::LimitExceeded
    );
    let enough = DecodeLimits {
        max_nodes: 41,
        max_keys: 40,
        max_alloc_bytes: base + scratch,
    };
    assert!(Doc::from_msgpack_with_limits(&buf, enough).is_ok());
}

#[cfg(feature = "toml")]
#[test]
fn toml_wide_object_unique_validation_scratch_is_budgeted() {
    let mut src = String::new();
    for i in 0..40 {
        src.push_str(&format!("k{i} = {i}\n"));
    }
    // Key payload written into aux: keys k0..k9 (2 bytes) + k10..k39 (3 bytes).
    let aux = 10 * 2 + 30 * 3;
    let base = 41 * 16 + 40 * 8 + aux;
    let scratch = 64 * 8;
    let tight = DecodeLimits {
        max_nodes: 41,
        max_keys: 40,
        max_alloc_bytes: base,
    };
    assert_eq!(
        Doc::from_toml_with_limits(&src, tight).unwrap_err().code(),
        ErrorCode::LimitExceeded
    );
    let enough = DecodeLimits {
        max_nodes: 41,
        max_keys: 40,
        max_alloc_bytes: base + scratch,
    };
    assert!(Doc::from_toml_with_limits(&src, enough).is_ok());
}

#[cfg(feature = "toml")]
#[test]
fn toml_array_child_spans_do_not_inherit_parent_array_span() {
    let src = "arr = [{ a = 1 }, { a = 2 }]\nports = [8080, 9090]\n";
    let (doc, map) = Doc::from_toml_with_source(src).unwrap();
    let arr = map.span_by_path(&doc, "arr").unwrap();
    assert_eq!(&src[arr.byte_range()], "[{ a = 1 }, { a = 2 }]");
    let e0 = map.span_by_path(&doc, "arr[0]").unwrap();
    let e1 = map.span_by_path(&doc, "arr[1]").unwrap();
    assert_eq!(&src[e0.byte_range()], "{ a = 1 }");
    assert_eq!(&src[e1.byte_range()], "{ a = 2 }");
    let ports = map.span_by_path(&doc, "ports").unwrap();
    assert_eq!(&src[ports.byte_range()], "[8080, 9090]");
    let p0 = map.span_by_path(&doc, "ports[0]").unwrap();
    let p1 = map.span_by_path(&doc, "ports[1]").unwrap();
    assert_eq!(&src[p0.byte_range()], "8080");
    assert_eq!(&src[p1.byte_range()], "9090");
    assert!(!src[p0.byte_range()].contains("ports"));
    let a0 = map.span_by_path(&doc, "arr[0].a").unwrap();
    assert_eq!(&src[a0.byte_range()], "1");
}

#[cfg(feature = "toml")]
#[test]
fn toml_array_of_tables_span_covers_appended_subtables() {
    let src = "[[fruits]]\nname = \"apple\"\n[fruits.physical]\ncolor = \"red\"\n[[fruits]]\nname = \"banana\"\n";
    let (doc, map) = Doc::from_toml_with_source(src).unwrap();
    let aot = map.span_by_path(&doc, "fruits").unwrap();
    let slice = &src[aot.byte_range()];
    assert!(slice.contains("[fruits.physical]"), "span slice: {slice:?}");
    assert!(slice.contains("banana"), "span slice: {slice:?}");
    assert_eq!(aot.byte_end as usize, src.trim_end().len());
    let color = map.span_by_path(&doc, "fruits[0].physical.color").unwrap();
    assert_eq!(&src[color.byte_range()], "\"red\"");
}
