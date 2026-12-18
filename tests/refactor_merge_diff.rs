use fh_data::*;

#[cfg(feature = "json")]
fn merge_pair(a: &Doc<'_>, b: &Doc<'_>) -> Doc<'static> {
    let inputs = [
        MergeInput {
            id: "left",
            doc: a,
            source_map: None,
        },
        MergeInput {
            id: "right",
            doc: b,
            source_map: None,
        },
    ];
    merge(&inputs).unwrap()
}

#[cfg(feature = "json")]
fn j(s: &str) -> Doc<'static> {
    Doc::from_json_owned(s.to_string()).unwrap()
}

#[cfg(feature = "json")]
#[test]
fn merge_objects_overwrite_and_origins() {
    let left = j(r#"{"a":1,"b":{"x":true},"arr":[1,2]}"#);
    let right = j(r#"{"b":{"y":2},"arr":[3],"c":"z"}"#);
    let inputs = [
        MergeInput {
            id: "left.json",
            doc: &left,
            source_map: None,
        },
        MergeInput {
            id: "right.json",
            doc: &right,
            source_map: None,
        },
    ];
    let res = merge_with_origin(&inputs).unwrap();
    assert_eq!(res.doc.get_path("a").unwrap().as_i64(), Some(1));
    assert_eq!(res.doc.get_path("b.x").unwrap().as_bool(), Some(true));
    assert_eq!(res.doc.get_path("b.y").unwrap().as_i64(), Some(2));
    assert_eq!(res.doc.get_path("arr[0]").unwrap().as_i64(), Some(3));
    assert_eq!(res.doc.get_path("arr").unwrap().len(), 1);
    assert_eq!(res.doc.get_path("c").unwrap().as_str().unwrap(), "z");

    assert_eq!(res.origins.len(), res.doc.node_count());
    assert_eq!(
        res.origins.origin_by_path(&res.doc, "a").unwrap().doc_id,
        "left.json"
    );
    assert_eq!(
        res.origins
            .origin_by_pointer(&res.doc, "/b/x")
            .unwrap()
            .doc_id,
        "left.json"
    );
    assert_eq!(
        res.origins
            .origin_by_pointer(&res.doc, "/b/y")
            .unwrap()
            .doc_id,
        "right.json"
    );
    assert_eq!(
        res.origins.origin_by_path(&res.doc, "c").unwrap().doc_id,
        "right.json"
    );

    assert_eq!(res.conflicts.len(), 1);
    let c = &res.conflicts[0];
    assert_eq!(c.pointer, "/arr");
    assert_eq!(c.left.doc_id, "left.json");
    assert_eq!(c.right.doc_id, "right.json");
    assert_eq!(c.left_tag, ValueTag::Array);
    assert_eq!(c.right_tag, ValueTag::Array);
    assert_eq!(c.path(), "/arr");
}

#[cfg(feature = "json")]
#[test]
fn merge_strategies_and_custom_policy() {
    let left = j(r#"{"arr":[1,2],"keep":"L","over":"L"}"#);
    let right = j(r#"{"arr":[3],"keep":"R","over":"R","new":9}"#);
    let inputs = [
        MergeInput {
            id: "l",
            doc: &left,
            source_map: None,
        },
        MergeInput {
            id: "r",
            doc: &right,
            source_map: None,
        },
    ];

    let keep = merge_with_policy(&inputs, &MergeStrategy::KeepExisting).unwrap();
    assert_eq!(keep.doc.get_path("over").unwrap().as_str().unwrap(), "L");
    assert_eq!(keep.doc.get_path("arr").unwrap().len(), 2);
    assert_eq!(keep.doc.get_path("new").unwrap().as_i64(), Some(9));
    assert_eq!(keep.conflicts.len(), 3);

    let append = merge_with_strategy(&inputs, MergeStrategy::AppendArrays).unwrap();
    assert_eq!(append.get_path("arr").unwrap().len(), 3);
    assert_eq!(append.get_path("arr[2]").unwrap().as_i64(), Some(3));
    assert_eq!(append.get_path("over").unwrap().as_str().unwrap(), "R");

    let err = merge_with_strategy(&inputs, MergeStrategy::Error);
    assert_eq!(err.unwrap_err().code(), ErrorCode::KeyExists);

    // Custom policy hook: only keep left for the `/over` pointer otherwise
    // take right.
    let policy = |pointer: &str, _l: ValueTag, _r: ValueTag| {
        if pointer == "/over" {
            ConflictAction::TakeLeft
        } else {
            ConflictAction::TakeRight
        }
    };
    let custom = merge_with_policy(&inputs, &policy).unwrap();
    assert_eq!(custom.doc.get_path("over").unwrap().as_str().unwrap(), "L");
    assert_eq!(custom.doc.get_path("keep").unwrap().as_str().unwrap(), "R");
}

#[cfg(feature = "json")]
#[test]
fn merge_nested_conflicts_and_three_inputs() {
    let a = j(r#"{"a":{"b":{"c":1},"d":[true]},"n":1}"#);
    let b = j(r#"{"a":{"b":{"c":2},"e":"x"}}"#);
    let c = j(r#"{"a":{"b":{"c":3}},"n":4}"#);
    let inputs = [
        MergeInput {
            id: "a",
            doc: &a,
            source_map: None,
        },
        MergeInput {
            id: "b",
            doc: &b,
            source_map: None,
        },
        MergeInput {
            id: "c",
            doc: &c,
            source_map: None,
        },
    ];
    let res = merge_with_policy(&inputs, &MergeStrategy::Error);
    assert_eq!(res.unwrap_err().code(), ErrorCode::KeyExists);

    let res = merge_with_origin(&inputs).unwrap();
    assert_eq!(res.doc.get_path("a.b.c").unwrap().as_i64(), Some(3));
    assert_eq!(res.doc.get_path("a.e").unwrap().as_str().unwrap(), "x");
    assert_eq!(res.doc.get_path("n").unwrap().as_i64(), Some(4));
    let ptrs: Vec<_> = res.conflicts.iter().map(|c| c.pointer.as_str()).collect();
    assert_eq!(ptrs, vec!["/a/b/c", "/a/b/c", "/n"]);
    let n_origin = res.origins.origin_by_path(&res.doc, "n").unwrap();
    assert_eq!(n_origin.doc_id, "c");
    let e_origin = res.origins.origin_by_path(&res.doc, "a.e").unwrap();
    assert_eq!(e_origin.doc_id, "b");

    let empty: [MergeInput<'_, '_, '_>; 0] = [];
    assert_eq!(
        merge(&empty).unwrap_err().code(),
        ErrorCode::InvalidOperation
    );
}

#[cfg(feature = "json")]
#[test]
fn merge_conflict_origins_carry_source_spans() {
    let left_src = "{\n  \"x\": 1\n}\n";
    let right_src = "{\n  \"x\": 2\n}\n";
    let (left, lm) = Doc::from_json_with_source(left_src).unwrap();
    let (right, rm) = Doc::from_json_with_source(right_src).unwrap();
    let inputs = [
        MergeInput {
            id: "left.json",
            doc: &left,
            source_map: Some(&lm),
        },
        MergeInput {
            id: "right.json",
            doc: &right,
            source_map: Some(&rm),
        },
    ];
    let res = merge_with_origin(&inputs).unwrap();
    assert_eq!(res.conflicts.len(), 1);
    let c = &res.conflicts[0];
    let lo = c.left.span.unwrap();
    let ro = c.right.span.unwrap();
    assert_eq!((lo.line_start, lo.column_start), (2, 8));
    assert_eq!((ro.line_start, ro.column_start), (2, 8));
    assert_eq!(&left_src[lo.byte_range()], "1");
    assert_eq!(&right_src[ro.byte_range()], "2");
    let origin = res.origins.origin_by_path(&res.doc, "x").unwrap();
    assert_eq!(origin.doc_id, "right.json");
    assert!(origin.span.is_some());
}

#[cfg(feature = "json")]
fn assert_patch_roundtrip(old: &str, new: &str) {
    let o = j(old);
    let n = j(new);
    let d = diff(&o, &n);
    let patch = d.to_patch();
    patch.validate(&o).unwrap();
    let applied = patch.apply(&o).unwrap();
    assert_eq!(
        applied, n,
        "patch result mismatch for {old} -> {new}: {patch:?}"
    );
    let applied2 = d.apply(&o).unwrap();
    assert_eq!(applied2, n);
    // Deterministic bytes.
    assert_eq!(d.to_bytes(), diff(&o, &n).to_bytes());
    // Recompute diff after patch is empty.
    assert!(diff(&applied, &n).is_empty());
}

#[cfg(feature = "json")]
#[test]
fn diff_patch_objects_arrays_and_determinism() {
    assert_patch_roundtrip(
        r#"{"a":1,"b":[1,2,3],"c":{"d":true}}"#,
        r#"{"c":{"d":false,"e":2},"b":[1,2,3,4],"a":1}"#,
    );
    assert_patch_roundtrip(r#"{"arr":[1,2,3,4,5]}"#, r#"{"arr":[1]}"#);
    assert_patch_roundtrip(r#"{"arr":[1]}"#, r#"{"arr":[1,2,3]}"#);
    assert_patch_roundtrip(r#"{"arr":[1,2,3,4]}"#, r#"{"arr":[1,9,3,8]}"#);
    assert_patch_roundtrip(r#"{"arr":[[1,2],[3,4],[5]]}"#, r#"{"arr":[[1],[3,4,6]]}"#);
    assert_patch_roundtrip(r#"{"o":{"a/b~c":1}}"#, r#"{"o":{"a/b~c":2,"x":3}}"#);
    assert_patch_roundtrip("null", r#"{"a":[true,"x",1.5]}"#);
    assert_patch_roundtrip(r#"{"a":[true,"x",1.5]}"#, "123");

    // Object member order alone is semantically equal.
    let a = j(r#"{"b":1,"a":2}"#);
    let b = j(r#"{"a":2,"b":1}"#);
    assert!(diff(&a, &b).is_empty());
    assert_eq!(diff(&a, &b).to_bytes(), diff(&b, &a).to_bytes());

    // Deterministic entry order by sorted raw key bytes, then array indexes.
    let o = j(r#"{"z":1,"a":2,"arr":[1,2,3]}"#);
    let n = j(r#"{"z":9,"a":8,"arr":[1,7]}"#);
    let d = diff(&o, &n);
    let ptrs: Vec<_> = d.entries.iter().map(|e| e.pointer.as_str()).collect();
    assert_eq!(ptrs, vec!["/a", "/arr/1", "/arr/2", "/z"]);
    assert_eq!(d.len(), 4);
    assert_eq!(d.entries[0].kind, DiffKind::Changed);
    assert_eq!(d.entries[3].kind, DiffKind::Changed);
    assert!(!d.to_string().is_empty());
}

#[cfg(feature = "json")]
#[test]
fn patch_rejects_invalid_operations() {
    let old = j(r#"{"a":1,"arr":[1,2],"s":"x"}"#);
    let v1 = Value::Int(1);
    let v2 = Value::Int(2);
    let patch = Patch {
        ops: vec![PatchOp::Remove {
            pointer: "/a".into(),
            old: v2.clone(),
        }],
    };
    assert_eq!(
        patch.validate(&old).unwrap_err().code(),
        ErrorCode::InvalidOperation
    );

    let patch = Patch {
        ops: vec![PatchOp::Add {
            pointer: "/a".into(),
            value: v1.clone(),
        }],
    };
    assert_eq!(
        patch.validate(&old).unwrap_err().code(),
        ErrorCode::KeyExists
    );

    let patch = Patch {
        ops: vec![PatchOp::Add {
            pointer: "/arr/9".into(),
            value: v1.clone(),
        }],
    };
    assert_eq!(
        patch.validate(&old).unwrap_err().code(),
        ErrorCode::IndexOutOfBounds
    );

    let patch = Patch {
        ops: vec![PatchOp::Remove {
            pointer: "/a/x".into(),
            old: v1.clone(),
        }],
    };
    assert_eq!(
        patch.validate(&old).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );

    let patch = Patch {
        ops: vec![PatchOp::Replace {
            pointer: "bad".into(),
            old: v1.clone(),
            new: v1.clone(),
        }],
    };
    assert_eq!(
        patch.validate(&old).unwrap_err().code(),
        ErrorCode::InvalidPath
    );

    let patch = Patch {
        ops: vec![PatchOp::Remove {
            pointer: "".into(),
            old: v1.clone(),
        }],
    };
    assert_eq!(
        patch.validate(&old).unwrap_err().code(),
        ErrorCode::InvalidOperation
    );

    let patch = Patch {
        ops: vec![PatchOp::Replace {
            pointer: "/s".into(),
            old: Value::Text("x".into()),
            new: v2.clone(),
        }],
    };
    assert_eq!(
        apply_patch(&old, &patch)
            .unwrap()
            .get_path("s")
            .unwrap()
            .as_i64(),
        Some(2)
    );

    // Patch failure leaves the input unchanged (owned apply works on a copy).
    assert_eq!(old.get_path("a").unwrap().as_i64(), Some(1));
}

#[cfg(feature = "json")]
#[test]
fn diff_patch_pseudo_random_roundtrips() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    fn gen(next: &mut impl FnMut() -> u64, depth: u32) -> String {
        if depth > 2 {
            match next() % 4 {
                0 => return "null".into(),
                1 => return format!("{}", (next() % 20) as i64 - 10),
                2 => return "true".into(),
                _ => return format!("\"s{}\"", next() % 5),
            }
        }
        match next() % 7 {
            0 => "null".into(),
            1 => format!("{}", (next() % 40) as i64 - 20),
            2 => format!("{}.{}", (next() % 10) as i64 - 5, next() % 10),
            3 => "false".into(),
            4 => format!("\"k{}\"", next() % 9),
            5 => {
                let n = next() % 4;
                let mut items = Vec::new();
                for _ in 0..n {
                    items.push(gen(next, depth + 1));
                }
                format!("[{}]", items.join(","))
            }
            _ => {
                let n = next() % 4;
                let mut items = Vec::new();
                for i in 0..n {
                    items.push(format!("\"f{i}\":{}", gen(next, depth + 1)));
                }
                format!("{{{}}}", items.join(","))
            }
        }
    }
    for _ in 0..120 {
        let a = gen(&mut next, 0);
        let b = gen(&mut next, 0);
        assert_patch_roundtrip(&a, &b);
    }
}

#[cfg(feature = "json")]
#[test]
fn merge_and_diff_accept_semantic_equal_numbers() {
    let a = j(r#"{"v":-0.0,"n":0.5}"#);
    let b = j(r#"{"v":0.0,"n":0.5}"#);
    let d = diff(&a, &b);
    assert!(d.is_empty());
    let merged = merge_pair(&a, &b);
    assert_eq!(merged.get_path("v").unwrap().as_f64(), Some(0.0));
}

#[test]
fn merge_and_diff_core_without_formats() {
    let build = |a: i64, extra: bool| {
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        b.key(b"a").unwrap();
        b.int(a).unwrap();
        if extra {
            b.key(b"extra").unwrap();
            b.begin_array().unwrap();
            b.int(1).unwrap();
            b.int(2).unwrap();
            b.end_array().unwrap();
        }
        b.end_object().unwrap();
        b.finish().unwrap()
    };
    let left = build(1, false);
    let right = build(2, true);
    let inputs = [
        MergeInput {
            id: "l",
            doc: &left,
            source_map: None,
        },
        MergeInput {
            id: "r",
            doc: &right,
            source_map: None,
        },
    ];
    let res = merge_with_origin(&inputs).unwrap();
    assert_eq!(res.doc.get_path("a").unwrap().as_i64(), Some(2));
    assert_eq!(res.doc.get_path("extra[1]").unwrap().as_i64(), Some(2));
    assert_eq!(res.conflicts.len(), 1);
    assert_eq!(res.conflicts[0].pointer, "/a");
    assert_eq!(
        res.origins.origin_by_path(&res.doc, "a").unwrap().doc_id,
        "r"
    );

    let d = diff(&left, &res.doc);
    let applied = d.apply(&left).unwrap();
    assert_eq!(applied, res.doc);
    assert_eq!(d.to_bytes(), diff(&left, &res.doc).to_bytes());
}
