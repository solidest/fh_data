mod common;

use common::*;
use fh_data::*;

fn encoded(doc: &DocView<'_>) -> Vec<u8> {
    doc.encode_fhbin().unwrap()
}

#[test]
fn ac05_constructors_and_basic_access() {
    let m = DocMut::null();
    assert!(m.as_doc().root().is_null());
    m.as_doc().validate().unwrap();

    let m = DocMut::bool(true);
    assert_eq!(m.as_doc().root().as_bool(), Some(true));

    let m = DocMut::int(-7);
    assert_eq!(m.as_doc().root().as_i64(), Some(-7));

    let m = DocMut::dec(2.5);
    assert_eq!(m.as_doc().root().as_f64(), Some(2.5));

    let m = DocMut::text("abc").unwrap();
    assert_eq!(m.as_doc().root().as_str().unwrap(), "abc");

    let m = DocMut::bytes(&[1, 2, 3]).unwrap();
    assert_eq!(m.as_doc().root().as_bytes(), Some(&[1, 2, 3][..]));

    let m = DocMut::empty_array();
    assert!(m.as_doc().root().is_array());
    assert_eq!(m.as_doc().root().len(), 0);
    m.as_doc().validate().unwrap();

    let m = DocMut::empty_object();
    assert!(m.as_doc().root().is_object());
    assert_eq!(m.as_doc().root().len(), 0);
    m.as_doc().validate().unwrap();
}

#[test]
fn ac05_array_push_insert_remove_take() {
    let mut m = DocMut::empty_array();
    let n1 = m.push(0, Value::Int(1)).unwrap();
    assert_eq!(n1, 1);
    let n2 = m.push(0, Value::Int(3)).unwrap();
    assert_eq!(n2, 2);
    m.insert_at(0, 1, Value::Int(2)).unwrap();
    assert_eq!(m.as_doc().root().len(), 3);
    assert_eq!(m.as_doc().root().get_index(0).unwrap().as_i64(), Some(1));
    assert_eq!(m.as_doc().root().get_index(1).unwrap().as_i64(), Some(2));
    assert_eq!(m.as_doc().root().get_index(2).unwrap().as_i64(), Some(3));
    m.as_doc().validate().unwrap();

    m.insert_at(0, 0, Value::Int(0)).unwrap();
    m.insert_at(0, 4, Value::Int(4)).unwrap();
    let vals: Vec<i64> = m
        .as_doc()
        .root()
        .iter()
        .map(|n| n.as_i64().unwrap())
        .collect();
    assert_eq!(vals, vec![0, 1, 2, 3, 4]);

    m.remove(0, 2).unwrap();
    let vals: Vec<i64> = m
        .as_doc()
        .root()
        .iter()
        .map(|n| n.as_i64().unwrap())
        .collect();
    assert_eq!(vals, vec![0, 1, 3, 4]);
    m.as_doc().validate().unwrap();

    let taken = m.take(0, 1).unwrap();
    assert_eq!(taken, Value::Int(1));
    let vals: Vec<i64> = m
        .as_doc()
        .root()
        .iter()
        .map(|n| n.as_i64().unwrap())
        .collect();
    assert_eq!(vals, vec![0, 3, 4]);

    // Errors leave state untouched.
    let before = encoded(&m.as_doc());
    assert_eq!(
        m.remove(0, 99).unwrap_err().code(),
        ErrorCode::IndexOutOfBounds
    );
    assert_eq!(
        m.insert_at(0, 99, Value::Int(1)).unwrap_err().code(),
        ErrorCode::IndexOutOfBounds
    );
    assert!(m.remove(1, 0).is_err()); // node 1 is scalar
    assert_eq!(encoded(&m.as_doc()), before);

    // Remove a whole nested subtree; no orphan nodes remain.
    let mut m = DocMut::empty_array();
    m.push(0, Value::Int(0)).unwrap();
    let arr_id = m
        .push(
            0,
            Value::Array(vec![
                Value::Int(1),
                Value::Object(vec![(b"k".to_vec(), Value::Int(2))]),
            ]),
        )
        .unwrap();
    m.push(0, Value::Int(9)).unwrap();
    let count_before = m.as_doc().node_count();
    assert!(m.as_doc().node(arr_id).is_array());
    assert_eq!(m.as_doc().node(arr_id).subtree_size(), 4);
    m.remove(0, 1).unwrap();
    assert_eq!(m.as_doc().node_count(), count_before - 4);
    assert_eq!(m.as_doc().root().len(), 2);
    assert_eq!(m.as_doc().root().get_index(1).unwrap().as_i64(), Some(9));
    m.as_doc().validate().unwrap();

    let taken = m.take(0, 0).unwrap();
    assert_eq!(taken, Value::Int(0));
    assert_eq!(m.as_doc().root().len(), 1);

    // push on scalar parent fails.
    let mut scalar = DocMut::int(5);
    assert_eq!(
        scalar.push(0, Value::Int(1)).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );
}

#[test]
fn ac05_object_insert_upsert_order_and_conflict() {
    let mut m = DocMut::empty_object();
    m.insert(0, b"a", Value::Int(1)).unwrap();
    m.insert(0, b"b", Value::Int(2)).unwrap();
    m.insert(0, b"c", Value::Int(3)).unwrap();
    let order = |m: &DocMut| -> Vec<Vec<u8>> {
        m.as_doc()
            .root()
            .entries()
            .map(|(k, _)| k.to_vec())
            .collect()
    };
    assert_eq!(order(&m), vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]);

    // Upsert existing key keeps position, changes value.
    m.insert(0, b"b", Value::Int(22)).unwrap();
    assert_eq!(order(&m), vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]);
    assert_eq!(m.as_doc().root().get_key(b"b").unwrap().as_i64(), Some(22));
    m.as_doc().validate().unwrap();

    // insert_new conflict returns error and does not modify container.
    let before = encoded(&m.as_doc());
    assert_eq!(
        m.insert_new(0, b"a", Value::Int(99)).unwrap_err().code(),
        ErrorCode::KeyExists
    );
    assert_eq!(encoded(&m.as_doc()), before);
    m.insert_new(0, b"d", Value::Int(4)).unwrap();
    assert_eq!(
        order(&m),
        vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec(), b"d".to_vec()]
    );

    // remove_key / take_key preserve remaining order.
    m.remove_key(0, b"b").unwrap();
    assert_eq!(order(&m), vec![b"a".to_vec(), b"c".to_vec(), b"d".to_vec()]);
    assert_eq!(
        m.remove_key(0, b"missing").unwrap_err().code(),
        ErrorCode::KeyNotFound
    );
    let taken = m.take_key(0, b"c").unwrap();
    assert_eq!(taken, Value::Int(3));
    assert_eq!(order(&m), vec![b"a".to_vec(), b"d".to_vec()]);
    assert_eq!(
        m.take_key(0, b"c").unwrap_err().code(),
        ErrorCode::KeyNotFound
    );
    m.as_doc().validate().unwrap();

    // Wrong container types and duplicate keys in Value::Object.
    let mut arr = DocMut::empty_array();
    assert_eq!(
        arr.insert(0, b"a", Value::Int(1)).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );
    let mut obj = DocMut::empty_object();
    obj.insert(0, b"a", Value::Int(1)).unwrap();
    obj.insert(0, b"b", Value::Int(2)).unwrap();
    let before = encoded(&obj.as_doc());
    let dup = Value::Object(vec![
        (b"x".to_vec(), Value::Int(1)),
        (b"x".to_vec(), Value::Int(2)),
    ]);
    assert_eq!(
        obj.insert(0, b"a", dup).unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    assert_eq!(encoded(&obj.as_doc()), before);
    assert_eq!(
        obj.push(0, Value::Int(1)).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );

    // Object Value preserves order and inserts full subtree.
    obj.insert(
        0,
        b"nested",
        Value::Object(vec![
            (
                b"z".to_vec(),
                Value::Array(vec![Value::Int(1), Value::Int(2)]),
            ),
            (b"y".to_vec(), Value::Bool(true)),
        ]),
    )
    .unwrap();
    let nested = obj.as_doc().root().get_key(b"nested").unwrap();
    assert_eq!(
        nested
            .entries()
            .map(|(k, _)| k.to_vec())
            .collect::<Vec<_>>(),
        vec![b"z".to_vec(), b"y".to_vec()]
    );
    assert_eq!(
        nested.get_key(b"z").unwrap().get_index(1).unwrap().as_i64(),
        Some(2)
    );
    obj.as_doc().validate().unwrap();
}

#[test]
fn ac05_set_and_set_path() {
    let mut m = DocMut::empty_object();
    m.insert(0, b"a", Value::Object(vec![(b"b".to_vec(), Value::Int(1))]))
        .unwrap();
    m.insert(
        0,
        b"arr",
        Value::Array(vec![Value::Int(10), Value::Int(20)]),
    )
    .unwrap();
    m.as_doc().validate().unwrap();

    // Positional set on array and object.
    let arr_id = m.as_doc().root().get_key(b"arr").unwrap().id();
    m.set(arr_id, 1, Value::Int(21)).unwrap();
    assert_eq!(
        m.as_doc()
            .root()
            .get_key(b"arr")
            .unwrap()
            .get_index(1)
            .unwrap()
            .as_i64(),
        Some(21)
    );
    m.set(0, 0, Value::Int(5)).unwrap();
    assert_eq!(m.as_doc().root().get_key(b"a").unwrap().as_i64(), Some(5));
    // Object order preserved after positional set.
    assert_eq!(
        m.as_doc()
            .root()
            .entries()
            .map(|(k, _)| k.to_vec())
            .collect::<Vec<_>>(),
        vec![b"a".to_vec(), b"arr".to_vec()]
    );
    assert_eq!(
        m.set(0, 99, Value::Int(1)).unwrap_err().code(),
        ErrorCode::IndexOutOfBounds
    );
    m.as_doc().validate().unwrap();

    // set_path replaces existing nested values, preserving key and order.
    let mut m = DocMut::empty_object();
    m.insert(
        0,
        b"user",
        Value::Object(vec![
            (b"name".to_vec(), Value::Text("x".into())),
            (
                b"scores".to_vec(),
                Value::Array(vec![Value::Int(1), Value::Int(2)]),
            ),
        ]),
    )
    .unwrap();
    m.set_path("user.name", Value::Text("alice".into()))
        .unwrap();
    assert_eq!(
        m.as_doc().get_path("user.name").unwrap().as_str().unwrap(),
        "alice"
    );
    m.set_path("user.scores[1]", Value::Int(20)).unwrap();
    assert_eq!(
        m.as_doc().get_path("user.scores[1]").unwrap().as_i64(),
        Some(20)
    );
    assert_eq!(
        m.as_doc()
            .root()
            .get_key(b"user")
            .unwrap()
            .entries()
            .map(|(k, _)| k.to_vec())
            .collect::<Vec<_>>(),
        vec![b"name".to_vec(), b"scores".to_vec()]
    );
    // Missing final object key inserts at end.
    m.set_path("user.age", Value::Int(30)).unwrap();
    assert_eq!(m.as_doc().get_path("user.age").unwrap().as_i64(), Some(30));
    assert_eq!(
        m.as_doc()
            .root()
            .get_key(b"user")
            .unwrap()
            .entries()
            .map(|(k, _)| k.to_vec())
            .collect::<Vec<_>>(),
        vec![b"name".to_vec(), b"scores".to_vec(), b"age".to_vec()]
    );
    // Append via index == len.
    m.set_path("user.scores[2]", Value::Int(30)).unwrap();
    assert_eq!(
        m.as_doc().get_path("user.scores[2]").unwrap().as_i64(),
        Some(30)
    );

    // Errors are atomic.
    let before = encoded(&m.as_doc());
    assert_eq!(
        m.set_path("user.scores[9]", Value::Int(1))
            .unwrap_err()
            .code(),
        ErrorCode::IndexOutOfBounds
    );
    assert!(m.set_path("missing.x", Value::Int(1)).is_err());
    assert!(m.set_path("user.name.x", Value::Int(1)).is_err());
    assert!(m.set_path("user.scores[x]", Value::Int(1)).is_err());
    assert!(m.set_path("user..name", Value::Int(1)).is_err());
    assert_eq!(encoded(&m.as_doc()), before);
    m.as_doc().validate().unwrap();
}

#[test]
fn ac05_depth_limit_edits() {
    let mut m = DocMut::empty_array();
    let mut cur = 0u32;
    for _ in 0..127 {
        let id = m.push(cur, Value::Array(Vec::new())).unwrap();
        cur = id;
    }
    // 128 open containers; scalar leaf is allowed.
    let leaf = m.push(cur, Value::Int(7)).unwrap();
    assert_eq!(m.as_doc().node(leaf).as_i64(), Some(7));
    m.as_doc().validate().unwrap();

    let before = encoded(&m.as_doc());
    assert_eq!(
        m.push(cur, Value::Array(vec![])).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
    assert_eq!(encoded(&m.as_doc()), before);

    let deep_value = {
        let mut v = Value::Int(1);
        for _ in 0..129 {
            v = Value::Array(vec![v]);
        }
        v
    };
    assert_eq!(
        m.push(0, deep_value).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
    assert_eq!(encoded(&m.as_doc()), before);

    // DocMut::from_value depth rules.
    let mut v = Value::Int(1);
    for _ in 0..128 {
        v = Value::Array(vec![v]);
    }
    assert!(DocMut::from_value(v.clone()).is_ok());
    v = Value::Array(vec![v]);
    assert_eq!(
        DocMut::from_value(v).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
}

#[test]
fn ac05_freeze_to_mut_compact_and_history_independence() {
    // Build equivalent docs using DocMut and DocBuilder.
    let mut m = DocMut::empty_object();
    m.insert(0, b"a", Value::Int(1)).unwrap();
    m.insert(0, b"b", Value::Text("hello".into())).unwrap();
    m.insert(
        0,
        b"c",
        Value::Array(vec![Value::Object(vec![(
            b"x".to_vec(),
            Value::Bool(true),
        )])]),
    )
    .unwrap();
    m.as_doc().validate().unwrap();
    let encoded_before = encoded(&m.as_doc());
    let frozen = m.freeze();
    assert_eq!(frozen.encode_fhbin().unwrap(), encoded_before);
    frozen.validate().unwrap();
    frozen.validate_strict().unwrap();

    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    b.key(b"b").unwrap();
    b.str("hello").unwrap();
    b.key(b"c").unwrap();
    b.begin_array().unwrap();
    b.begin_object().unwrap();
    b.key(b"x").unwrap();
    b.bool(true).unwrap();
    b.end_object().unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    let built = b.finish().unwrap();
    assert!(built == frozen);
    assert_eq!(
        built.encode_fhbin().unwrap(),
        frozen.encode_fhbin().unwrap()
    );

    // Deep copy independence.
    let copy = frozen.to_mut().unwrap();
    let mut copy = copy;
    copy.insert(0, b"a", Value::Int(100)).unwrap();
    assert_eq!(copy.as_doc().get_path("a").unwrap().as_i64(), Some(100));
    assert_eq!(frozen.get_path("a").unwrap().as_i64(), Some(1));
    assert_eq!(frozen.encode_fhbin().unwrap(), encoded_before);

    // Shallow copy: container becomes empty; scalar copies scalar.
    let shallow = frozen.to_mut_shallow().unwrap();
    assert!(shallow.as_doc().root().is_object());
    assert_eq!(shallow.as_doc().root().len(), 0);
    let s = DocMut::int(9).freeze().to_mut_shallow().unwrap();
    assert_eq!(s.as_doc().root().as_i64(), Some(9));
    let text_doc = DocMut::text("hi").unwrap().freeze();
    let s = text_doc.to_mut_shallow().unwrap();
    assert_eq!(s.as_doc().root().as_str().unwrap(), "hi");

    // BR-12: history (dead blobs, replaced values, removed members) does not
    // affect access, comparison, or encoding.
    let mut clean = DocMut::empty_object();
    clean.insert(0, b"a", Value::Int(1)).unwrap();
    clean.insert(0, b"b", Value::Text("b".into())).unwrap();
    clean.insert(0, b"c", Value::Int(3)).unwrap();

    let mut dirty = DocMut::empty_object();
    dirty
        .insert(0, b"a", Value::Text("temporary-long-value".into()))
        .unwrap();
    dirty
        .insert(0, b"x", Value::Array(vec![Value::Int(9), Value::Int(8)]))
        .unwrap();
    dirty.insert(0, b"b", Value::Text("b".into())).unwrap();
    dirty.insert(0, b"c", Value::Int(3)).unwrap();
    dirty.insert(0, b"a", Value::Int(1)).unwrap();
    dirty.remove_key(0, b"x").unwrap();
    let dirty_frozen = dirty.freeze();
    let clean_frozen = clean.freeze();
    assert!(dirty_frozen == clean_frozen);
    assert_eq!(
        dirty_frozen.encode_fhbin().unwrap(),
        clean_frozen.encode_fhbin().unwrap()
    );

    // compact() compacts dead blob bytes and preserves semantics.
    let mut m = dirty_frozen.to_mut().unwrap();
    let enc = encoded(&m.as_doc());
    m.compact();
    assert_eq!(encoded(&m.as_doc()), enc);
    m.as_doc().validate().unwrap();
    assert_eq!(m.as_doc().get_path("a").unwrap().as_i64(), Some(1));
    assert_eq!(m.as_doc().grab_text_for_test(b"b"), Some("b".to_string()));
}

trait GrabText {
    fn grab_text_for_test(&self, key: &[u8]) -> Option<String>;
}
impl GrabText for DocView<'_> {
    fn grab_text_for_test(&self, key: &[u8]) -> Option<String> {
        self.root()
            .get_key(key)
            .and_then(|v| v.as_str().ok())
            .map(|s| s.to_string())
    }
}

#[test]
fn ac05_to_mut_rejects_invalid_utf8() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"t").unwrap();
    b.text_bytes(&[0xff, 0xfe]).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    assert!(doc.validate().is_ok());
    assert_eq!(doc.to_mut().unwrap_err().code(), ErrorCode::InvalidUtf8);
    assert_eq!(
        doc.to_mut_shallow().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );

    // Invalid UTF-8 key also rejected by to_mut.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key([0xff]).unwrap();
    b.int(1).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    assert_eq!(doc.to_mut().unwrap_err().code(), ErrorCode::InvalidUtf8);
}

#[test]
fn ac05_into_builder_and_validate_strict() {
    let mut m = DocMut::empty_array();
    m.push(0, Value::Int(1)).unwrap();
    m.push(0, Value::Text("two".into())).unwrap();
    let mut builder = m.into_builder();
    builder.reset();
    builder.begin_array().unwrap();
    builder.int(1).unwrap();
    builder.str("two").unwrap();
    builder.end_array().unwrap();
    let doc = builder.finish().unwrap();
    assert_eq!(doc.root().get_index(1).unwrap().as_str().unwrap(), "two");
    doc.validate().unwrap();

    let doc = sample_doc();
    let owned = doc.to_owned();
    let mut builder = owned.into_builder();
    builder.begin_object().unwrap();
    builder.key(b"k").unwrap();
    builder.int(7).unwrap();
    builder.end_object().unwrap();
    let doc2 = builder.finish().unwrap();
    assert_eq!(doc2.root().get_key(b"k").unwrap().as_i64(), Some(7));
    assert!(doc == doc);

    let mut m = DocMut::empty_object();
    m.insert(0, b"k", Value::Int(1)).unwrap();
    let d = m.freeze();
    assert_eq!(d.validate_strict(), Ok(()));
}

#[test]
fn ac05_send_sync_bounds() {
    fn assert_send_sync<T: Send + Sync>() {}
    fn assert_send<T: Send>() {}
    assert_send_sync::<Doc<'static>>();
    assert_send::<DocMut>();
}

#[test]
fn ac05_set_path_root_and_wide_value_duplicates() {
    let mut m = DocMut::int(1);
    m.set_path("", Value::Object(vec![(b"a".to_vec(), Value::Int(2))]))
        .unwrap();
    assert_eq!(m.as_doc().get_path("a").unwrap().as_i64(), Some(2));
    m.as_doc().validate().unwrap();

    // Wide Value::Object duplicate detection (>32 uses hash/sort) is atomic.
    let mut obj = DocMut::empty_object();
    let mut entries: Vec<(Vec<u8>, Value)> = (0..40)
        .map(|i| (format!("key_{i}").into_bytes(), Value::Int(i)))
        .collect();
    entries.push((b"key_17".to_vec(), Value::Int(-1)));
    let before = encoded(&obj.as_doc());
    assert_eq!(
        obj.insert(0, b"wide", Value::Object(entries))
            .unwrap_err()
            .code(),
        ErrorCode::DuplicateKey
    );
    assert_eq!(encoded(&obj.as_doc()), before);
    assert_eq!(obj.as_doc().root().len(), 0);
    obj.as_doc().validate().unwrap();
}

#[test]
fn ac05_to_mut_rejects_duplicate_keys_from_builder() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"dup").unwrap();
    b.int(1).unwrap();
    b.key(b"dup").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    assert_eq!(doc.to_mut().unwrap_err().code(), ErrorCode::DuplicateKey);
    assert_eq!(
        doc.to_mut_shallow().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
}

#[test]
fn ac05_batch_scalar_array_constructors() {
    let m = DocMut::int_array(&[1, -2, i64::MIN, i64::MAX]).unwrap();
    let r = m.as_doc().root();
    assert!(r.is_array());
    assert_eq!(r.len(), 4);
    assert_eq!(r.get_index(0).unwrap().as_i64(), Some(1));
    assert_eq!(r.get_index(1).unwrap().as_i64(), Some(-2));
    assert_eq!(r.get_index(2).unwrap().as_i64(), Some(i64::MIN));
    assert_eq!(r.get_index(3).unwrap().as_i64(), Some(i64::MAX));
    m.as_doc().validate().unwrap();

    let m = DocMut::dec_array(&[1.5, -0.0, 1e300]).unwrap();
    assert_eq!(m.as_doc().root().get_index(0).unwrap().as_f64(), Some(1.5));
    assert_eq!(
        m.as_doc()
            .root()
            .get_index(1)
            .unwrap()
            .as_f64()
            .unwrap()
            .to_bits(),
        (-0.0f64).to_bits()
    );
    m.as_doc().validate().unwrap();

    let m = DocMut::f32_array(&[1.5f32, -2.5]).unwrap();
    assert_eq!(m.as_doc().root().get_index(1).unwrap().as_f64(), Some(-2.5));
    let m = DocMut::bool_array(&[true, false, true]).unwrap();
    assert_eq!(
        m.as_doc().root().get_index(0).unwrap().as_bool(),
        Some(true)
    );
    assert_eq!(
        m.as_doc().root().get_index(1).unwrap().as_bool(),
        Some(false)
    );

    // Empty arrays are valid.
    let m = DocMut::int_array(&[]).unwrap();
    assert_eq!(m.as_doc().root().len(), 0);
    m.as_doc().validate().unwrap();

    // Round-trip through FhBin.
    let m = DocMut::int_array(&[10, 20, 30]).unwrap().freeze();
    let bytes = m.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    assert!(decoded == m);
    decoded.validate().unwrap();
}

#[test]
fn ac05_compact_and_shrink_to_fit() {
    let mut m = DocMut::empty_object();
    for i in 0..100 {
        m.insert(
            0,
            format!("k{i:03}").as_bytes(),
            Value::Text(format!("value-{i:03}-payload")),
        )
        .unwrap();
    }
    for i in 0..90 {
        m.remove_key(0, format!("k{i:03}").as_bytes()).unwrap();
    }
    let before = encoded(&m.as_doc());
    m.compact();
    assert_eq!(encoded(&m.as_doc()), before);
    m.as_doc().validate().unwrap();
    assert_eq!(m.as_doc().root().len(), 10);
    assert_eq!(
        m.as_doc()
            .root()
            .get_key(b"k095")
            .unwrap()
            .as_str()
            .unwrap(),
        "value-095-payload"
    );

    // shrink aliases compact semantics and preserves document bytes.
    let mut m2 = DocMut::empty_object();
    m2.insert(0, b"a", Value::Text("hello".into())).unwrap();
    let before2 = encoded(&m2.as_doc());
    m2.shrink_to_fit();
    assert_eq!(encoded(&m2.as_doc()), before2);
    m2.as_doc().validate().unwrap();

    let mut d = m2.freeze();
    let enc = d.encode_fhbin().unwrap();
    let mut owned = d.to_owned();
    owned.shrink_to_fit();
    assert_eq!(owned.encode_fhbin().unwrap(), enc);
    owned.validate().unwrap();
    d.shrink_to_fit();
    assert_eq!(d.encode_fhbin().unwrap(), enc);
}

#[test]
fn ac05_borrowed_scalar_insert_helpers() {
    let mut m = DocMut::empty_object();
    m.insert_int(0, b"id", 42).unwrap();
    m.insert_bool(0, b"active", true).unwrap();
    m.insert_dec(0, b"value", 3.5).unwrap();
    m.insert_text(0, b"name", "device-000001").unwrap();
    m.insert_bytes(0, b"raw", &[0, 255]).unwrap();
    m.insert_text(0, b"empty_text", "").unwrap();
    m.insert_bytes(0, b"empty_bin", &[]).unwrap();
    {
        let root = m.as_doc().root();
        assert_eq!(root.get_key(b"id").unwrap().as_i64(), Some(42));
        assert_eq!(root.get_key(b"active").unwrap().as_bool(), Some(true));
        assert_eq!(root.get_key(b"value").unwrap().as_f64(), Some(3.5));
        assert_eq!(
            root.get_key(b"name").unwrap().as_str().unwrap(),
            "device-000001"
        );
        assert_eq!(
            root.get_key(b"raw").unwrap().as_bytes(),
            Some(&[0u8, 255][..])
        );
        assert_eq!(root.get_key(b"empty_text").unwrap().as_str().unwrap(), "");
        assert_eq!(
            root.get_key(b"empty_bin").unwrap().as_bytes(),
            Some(&[][..])
        );
    }
    let order: Vec<Vec<u8>> = m
        .as_doc()
        .root()
        .entries()
        .map(|(k, _)| k.to_vec())
        .collect();
    assert_eq!(
        order,
        vec![
            b"id".to_vec(),
            b"active".to_vec(),
            b"value".to_vec(),
            b"name".to_vec(),
            b"raw".to_vec(),
            b"empty_text".to_vec(),
            b"empty_bin".to_vec(),
        ]
    );

    // Upsert keeps position and replaces a value of a different subtree shape.
    m.insert(0, b"child", Value::Object(Vec::new())).unwrap();
    let child_id = m.as_doc().root().get_key(b"child").unwrap().id();
    m.insert_text(child_id, b"k", "nested text").unwrap();
    m.insert_int(child_id, b"n", -7).unwrap();
    m.insert_dec(0, b"value", 9.25).unwrap();
    m.insert(
        0,
        b"shaped",
        Value::Array(vec![Value::Int(1), Value::Int(2)]),
    )
    .unwrap();
    m.insert_text(0, b"shaped", "collapsed").unwrap();
    m.insert(0, b"arr", Value::Array(Vec::new())).unwrap();
    let arr_id = m.as_doc().root().get_key(b"arr").unwrap().id();
    {
        let root = m.as_doc().root();
        assert_eq!(root.get_key(b"value").unwrap().as_f64(), Some(9.25));
        assert_eq!(
            root.get_key(b"value")
                .unwrap()
                .as_f64()
                .map(|v| v.to_bits()),
            Some(9.25f64.to_bits())
        );
        let child = root.get_key(b"child").unwrap();
        assert_eq!(
            child.get_key(b"k").unwrap().as_str().unwrap(),
            "nested text"
        );
        assert_eq!(child.get_key(b"n").unwrap().as_i64(), Some(-7));
        assert_eq!(
            root.get_key(b"shaped").unwrap().as_str().unwrap(),
            "collapsed"
        );
    }
    m.as_doc().validate().unwrap();

    // Type mismatch is reported without changing the document.
    let before = m.as_doc().encode_fhbin().unwrap();
    assert_eq!(
        m.insert_int(arr_id, b"x", 1).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );
    assert_eq!(m.as_doc().encode_fhbin().unwrap(), before);
}

#[test]
fn ac05_borrowed_scalar_set_helpers() {
    let mut m = DocMut::empty_array();
    m.push(0, Value::Int(0)).unwrap();
    m.push(0, Value::Int(1)).unwrap();
    m.push(0, Value::Array(vec![Value::Int(9), Value::Int(8)]))
        .unwrap();
    m.set_text(0, 0, "hello").unwrap();
    m.set_bytes(0, 1, &[1, 2, 3]).unwrap();
    m.set_bool(0, 2, true).unwrap();
    {
        let root = m.as_doc().root();
        assert_eq!(root.get_index(0).unwrap().as_str().unwrap(), "hello");
        assert_eq!(
            root.get_index(1).unwrap().as_bytes(),
            Some(&[1u8, 2, 3][..])
        );
        assert_eq!(root.get_index(2).unwrap().as_bool(), Some(true));
    }
    m.set_int(0, 2, -5).unwrap();
    m.set_dec(0, 1, 2.25).unwrap();
    {
        let root = m.as_doc().root();
        assert_eq!(root.get_index(2).unwrap().as_i64(), Some(-5));
        assert_eq!(root.get_index(1).unwrap().as_f64(), Some(2.25));
    }

    // Path helpers: existing member, array index, append, missing object key.
    let mut o = DocMut::empty_object();
    o.insert(
        0,
        b"arr",
        Value::Array(vec![Value::Int(0), Value::Int(1), Value::Int(2)]),
    )
    .unwrap();
    o.set_path_int("a", 1).unwrap();
    o.set_path_text("b", "two").unwrap();
    o.set_path_text("arr[0]", "world").unwrap();
    o.set_path_bytes("arr[1]", &[9]).unwrap();
    o.set_path_int("arr[2]", 77).unwrap();
    o.set_path_dec("arr[0]", 4.5).unwrap();
    o.set_path_bool("arr[1]", false).unwrap();
    o.set_path_int("arr[3]", 3).unwrap(); // append at len
    o.set_path_text("arr[0]", "x").unwrap();
    o.set(0, 1, Value::Int(8)).unwrap(); // scalar set delegates
    {
        let root = o.as_doc().root();
        assert_eq!(root.get_key(b"a").unwrap().as_i64(), Some(8));
        assert_eq!(root.get_key(b"b").unwrap().as_str().unwrap(), "two");
        let arr = root.get_key(b"arr").unwrap();
        assert_eq!(arr.get_index(0).unwrap().as_str().unwrap(), "x");
        assert_eq!(arr.get_index(1).unwrap().as_bool(), Some(false));
        assert_eq!(arr.get_index(2).unwrap().as_i64(), Some(77));
        assert_eq!(arr.get_index(3).unwrap().as_i64(), Some(3));
    }
    o.as_doc().validate().unwrap();
    // Out-of-range path/index does not modify state.
    let before = o.as_doc().encode_fhbin().unwrap();
    assert_eq!(
        o.set_path_int("arr[9]", 1).unwrap_err().code(),
        ErrorCode::IndexOutOfBounds
    );
    assert_eq!(
        o.set_path_int("a.x", 1).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );
    let a_id = o.as_doc().root().get_key(b"a").unwrap().id();
    assert_eq!(
        o.set_bool(a_id, 0, true).unwrap_err().code(),
        ErrorCode::TypeMismatch
    );
    assert_eq!(o.as_doc().encode_fhbin().unwrap(), before);
}
