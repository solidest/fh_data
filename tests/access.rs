mod common;

use common::*;
use fh_data::*;

#[test]
fn ac04_type_access_and_scalar_defaults() {
    let doc = sample_doc();
    let root = doc.root();
    assert_eq!(root.id(), 0);
    assert_eq!(root.tag(), ValueTag::Object);
    assert!(root.is_object());
    assert!(!root.is_array());
    assert_eq!(root.len(), 10);

    let id = root.get_key(b"id").unwrap();
    assert_eq!(id.tag(), ValueTag::Int);
    assert!(id.is_int());
    assert_eq!(id.as_i64(), Some(42));
    assert_eq!(id.as_f64(), Some(42.0));
    assert_eq!(id.get_i64(), 42);
    assert_eq!(id.as_bool(), None);
    assert_eq!(id.as_str().unwrap_err().code(), ErrorCode::InvalidTag);
    assert_eq!(id.as_bytes(), None);
    assert_eq!(id.as_str_raw_bytes(), None);

    let ok = root.get_key(b"ok").unwrap();
    assert_eq!(ok.as_bool(), Some(true));
    assert!(ok.get_bool());
    assert_eq!(ok.as_i64(), None);
    assert_eq!(ok.get_i64(), 0);
    assert_eq!(ok.get_f64(), 0.0);

    let nothing = root.get_key(b"nothing").unwrap();
    assert!(nothing.is_null());
    assert_eq!(nothing.tag(), ValueTag::Null);
    assert_eq!(nothing.as_bool(), None);
    assert_eq!(nothing.len(), 0);

    let pi = root.get_key(b"pi").unwrap();
    assert_eq!(pi.tag(), ValueTag::Dec);
    assert_eq!(pi.as_f64(), Some(3.5));
    assert_eq!(pi.get_f64(), 3.5);
    assert_eq!(pi.as_i64(), Some(3));
    assert_eq!(pi.get_i64(), 3);

    let name = root.get_key(b"name").unwrap();
    assert_eq!(name.tag(), ValueTag::Text);
    assert_eq!(name.as_str().unwrap(), "device-\0-α");
    assert_eq!(name.len(), "device-\0-α".len());
    assert_eq!(name.as_str_raw_bytes().unwrap(), "device-\0-α".as_bytes());
    assert_eq!(name.as_bytes(), None);
    assert_eq!(name.as_i64(), None);

    let raw = root.get_key(b"raw").unwrap();
    assert_eq!(raw.tag(), ValueTag::Bin);
    assert_eq!(raw.as_bytes(), Some(&[0, 1, 255][..]));
    assert_eq!(raw.as_str_raw_bytes(), None);
    assert!(raw.as_str().is_err());
    assert_eq!(raw.len(), 3);

    let arr = root.get_key(b"arr").unwrap();
    assert_eq!(arr.tag(), ValueTag::Array);
    assert_eq!(arr.len(), 6);
    let obj = root.get_key(b"obj").unwrap();
    assert_eq!(obj.tag(), ValueTag::Object);
    assert_eq!(obj.len(), 8);
    assert!(root.get_key(b"emptyA").unwrap().is_array());
    assert_eq!(root.get_key(b"emptyA").unwrap().len(), 0);
    assert!(root.get_key(b"emptyO").unwrap().is_object());
    assert_eq!(root.get_key(b"emptyO").unwrap().len(), 0);

    // Scalar conversions on Dec: saturating / NaN default.
    for (bits, expect_i) in [
        (1e300f64.to_bits(), i64::MAX),
        ((-1e300f64).to_bits(), i64::MIN),
        (f64::NAN.to_bits(), 0),
        (f64::NEG_INFINITY.to_bits(), i64::MIN),
        (f64::INFINITY.to_bits(), i64::MAX),
    ] {
        let mut b = DocBuilder::new();
        b.dec(f64::from_bits(bits)).unwrap();
        let d = b.finish().unwrap();
        assert_eq!(d.root().as_i64(), Some(expect_i));
    }

    // Numeric coercion of Int to f64.
    let mut b = DocBuilder::new();
    b.int(7).unwrap();
    assert_eq!(b.finish().unwrap().root().as_f64(), Some(7.0));
}

#[test]
fn ac04_array_access_and_views() {
    let doc = sample_doc();
    let root = doc.root();
    let arr = root.get_key(b"arr").unwrap();

    assert_eq!(arr.get_index(0).unwrap().as_i64(), Some(1));
    assert_eq!(arr.get_index(1).unwrap().as_i64(), Some(2));
    assert_eq!(arr.get_index(2).unwrap().as_str().unwrap(), "three");
    let deep = arr.get_index(3).unwrap();
    assert_eq!(deep.get_key(b"deep").unwrap().as_bool(), Some(false));
    assert!(arr.get_index(4).unwrap().is_array());
    assert!(arr.get_index(5).unwrap().is_object());
    assert!(arr.get_index(6).is_none());
    assert!(arr.get_index(usize::MAX).is_none());
    assert!(root.get_index(0).is_none());
    assert!(arr.get_key(b"x").is_none());
    assert!(root.get_key(b"missing").is_none());

    let av = arr.as_array().unwrap();
    assert_eq!(av.len(), 6);
    assert!(!av.is_empty());
    let vals: Vec<NodeView> = av.iter().collect();
    assert_eq!(vals.len(), 6);
    assert_eq!(vals[0].as_i64(), Some(1));
    assert_eq!(vals[2].as_str().unwrap(), "three");
    assert!(root.as_array().is_none());

    let children: Vec<NodeView> = arr.iter().collect();
    assert_eq!(children.len(), 6);
    assert_eq!(children[0].as_i64(), Some(1));
    assert_eq!(doc.root().get_key(b"nothing").unwrap().iter().count(), 0);

    // Array index random access out of bounds via object index method.
    assert!(arr.get_index(usize::MAX).is_none());
}

#[test]
fn ac04_object_access_order_and_iteration() {
    let doc = sample_doc();
    let root = doc.root();
    let obj = root.get_key(b"obj").unwrap();
    let keys: Vec<Vec<u8>> = obj.entries().map(|(k, _)| k.to_vec()).collect();
    assert_eq!(
        keys,
        vec![
            b"a".to_vec(),
            b"b".to_vec(),
            b"c".to_vec(),
            b"d".to_vec(),
            b"e".to_vec(),
            b"f".to_vec(),
            b"g".to_vec(),
            b"h".to_vec()
        ]
    );
    assert_eq!(obj.get_key(b"a").unwrap().as_i64(), Some(1));
    assert_eq!(obj.get_key(b"h").unwrap().as_i64(), Some(8));
    assert!(obj.get_key(b"z").is_none());
    assert!(obj.get_key(b"").is_none());

    let ov = obj.as_object().unwrap();
    assert_eq!(ov.len(), 8);
    assert!(!ov.is_empty());
    assert_eq!(ov.get(b"c").unwrap().as_i64(), Some(3));
    assert!(ov.get(b"zz").is_none());
    assert_eq!(ov.iter().count(), 8);
    assert!(root.get_key(b"id").unwrap().as_object().is_none());

    // Non-UTF-8 keys are preserved as raw bytes in iteration and lookup.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key([0xff, 0xfe]).unwrap();
    b.int(1).unwrap();
    b.key(b"valid").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    let r = d.root();
    let entries: Vec<(&[u8], i64)> = r.entries().map(|(k, v)| (k, v.as_i64().unwrap())).collect();
    assert_eq!(entries, vec![(&[0xff, 0xfe][..], 1), (&b"valid"[..], 2)]);
    assert_eq!(r.get_key([0xff, 0xfe]).unwrap().as_i64(), Some(1));
    let first = r.iter().next().unwrap();
    assert_eq!(first.key_bytes(), Some(&[0xff, 0xfe][..]));
    assert!(first.key_str().is_none());
    assert_eq!(r.get_key(b"valid").unwrap().key_str(), Some("valid"));
    assert_eq!(r.key_bytes(), None);
}

#[test]
fn ac04_paths_and_pointer() {
    let doc = sample_doc();
    assert_eq!(doc.get_path("").unwrap().id(), 0);
    assert_eq!(doc.get_path("id").unwrap().as_i64(), Some(42));
    assert_eq!(doc.get_path("arr[0]").unwrap().as_i64(), Some(1));
    assert_eq!(doc.get_path("arr[2]").unwrap().as_str().unwrap(), "three");
    assert_eq!(doc.get_path("arr[3].deep").unwrap().as_bool(), Some(false));
    assert_eq!(doc.get_path("obj.e").unwrap().as_i64(), Some(5));
    assert!(doc.get_path("missing").is_none());
    assert!(doc.get_path("arr[99]").is_none());
    assert!(doc.get_path("arr[99999999999999999999999999]").is_none());
    assert!(doc.get_path("obj.a.b").is_none());
    assert!(doc.get_path("id[0]").is_none());
    assert!(doc.get_path("a..b").is_none());
    assert!(doc.get_path(".a").is_none());
    assert!(doc.get_path("arr[").is_none());
    assert!(doc.get_path("arr[]").is_none());
    assert!(doc.get_path("arr[x]").is_none());
    assert!(doc.get_path("arr[0]x").is_none());
    assert_eq!(
        doc.root().get_path("arr[3].deep").unwrap().as_bool(),
        Some(false)
    );

    // RFC 6901 pointer.
    assert_eq!(doc.pointer("").unwrap().id(), 0);
    assert_eq!(doc.pointer("/id").unwrap().as_i64(), Some(42));
    assert_eq!(doc.pointer("/arr/2").unwrap().as_str().unwrap(), "three");
    assert_eq!(doc.pointer("/arr/3/deep").unwrap().as_bool(), Some(false));
    assert!(doc.pointer("id").is_none());
    assert!(doc.pointer("/arr/01").is_none());
    assert!(doc.pointer("/arr/99").is_none());
    assert!(doc.pointer("/missing").is_none());
    assert!(doc.pointer("/obj/a/b").is_none());
    assert!(doc.pointer("/arr/x").is_none());
    assert!(doc.pointer("/id/x").is_none());

    // Escaped keys: ~1 -> '/', ~0 -> '~'.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a/b").unwrap();
    b.int(1).unwrap();
    b.key(b"c~d").unwrap();
    b.int(2).unwrap();
    b.key(b"~1").unwrap();
    b.int(3).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(d.pointer("/a~1b").unwrap().as_i64(), Some(1));
    assert_eq!(d.pointer("/c~0d").unwrap().as_i64(), Some(2));
    assert_eq!(d.pointer("/~01").unwrap().as_i64(), Some(3));
    assert!(d.pointer("/~2").is_none());
    assert!(d.pointer("/a~").is_none());
    assert_eq!(d.root().get_path("c~d").unwrap().as_i64(), Some(2));
}

#[test]
fn ac04_object_index_and_batch_indexes() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for i in 0..64 {
        b.key(format!("key_{i}").as_bytes()).unwrap();
        b.int(i).unwrap();
    }
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let idx = doc.object_index(0).unwrap();
    for i in 0..64 {
        assert!(idx.contains(format!("key_{i}").as_bytes()));
        let nid = idx.get(format!("key_{i}").as_bytes()).unwrap();
        assert_eq!(doc.node(nid).as_i64(), Some(i));
    }
    assert!(idx.get(b"missing").is_none());
    assert!(!idx.contains(b"missing"));
    assert!(idx.get(b"key_").is_none());
    assert!(idx.get(b"").is_none());

    // Non-object nodes have no index.
    let arr = doc.node(1);
    assert!(arr.is_int());
    assert!(doc.object_index(1).is_none());

    // Batch indexes.
    let indexes = doc.build_indexes(8);
    assert_eq!(
        indexes.get(0, b"key_33").map(|id| doc.node(id).as_i64()),
        Some(Some(33))
    );
    assert!(indexes.get(0, b"nope").is_none());

    // min_members above object size: falls back to linear lookup.
    let indexes2 = doc.build_indexes(100);
    assert_eq!(
        indexes2.get(0, b"key_10").map(|id| doc.node(id).as_i64()),
        Some(Some(10))
    );
    assert!(indexes2.get(0, b"nope").is_none());

    // Index on nested objects collected by build_indexes.
    let doc = sample_doc();
    let idxs = doc.build_indexes(8);
    let obj_id = doc.get_path("obj").unwrap().id();
    assert_eq!(
        idxs.get(obj_id, b"g").map(|id| doc.node(id).as_i64()),
        Some(Some(7))
    );
    assert_eq!(
        idxs.get(doc.root().id(), b"id")
            .map(|id| doc.node(id).as_i64()),
        Some(Some(42))
    );

    // Empty object index.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    let idx = d.object_index(0).unwrap();
    assert!(idx.get(b"x").is_none());
    assert!(!idx.contains(b"x"));
}

#[test]
fn ac04_sequential_traversal_and_subtree_metadata() {
    let doc = sample_doc();
    assert_eq!(doc.node_count(), doc.iter_nodes().count());
    let ids: Vec<NodeId> = doc.iter_nodes().map(|n| n.id()).collect();
    assert_eq!(ids, (0..doc.node_count() as u32).collect::<Vec<_>>());

    let root = doc.root();
    assert_eq!(root.subtree_size() as usize, doc.node_count());
    assert_eq!(root.subtree_end() as usize, doc.node_count());
    assert_eq!(root.len(), 10);

    let arr = root.get_key(b"arr").unwrap();
    let end = arr.subtree_end();
    assert_eq!(arr.subtree_size(), end - arr.id());
    // Subtree range contains the array node itself plus all descendants.
    assert_eq!(arr.subtree_size(), 8);
    for id in arr.id()..end {
        let d = doc.node(id).id();
        assert_eq!(d, id);
    }
    assert_eq!(doc.node(end).id(), end); // no panic

    // Leaf metadata.
    let idnode = root.get_key(b"id").unwrap();
    assert_eq!(idnode.subtree_size(), 1);
    assert_eq!(idnode.subtree_end(), idnode.id() + 1);

    // NodeView is Copy and key information is tied to node.
    let copy = idnode;
    assert_eq!(copy.as_i64(), Some(42));
    assert!(idnode.key_bytes().is_some());

    // Out-of-range node ids never panic.
    let oob = doc.node(1_000_000);
    assert!(oob.as_i64().is_none());
    assert_eq!(oob.get_i64(), 0);
    assert!(oob.is_null());
    assert!(doc.try_node(1_000_000).is_none());
    assert!(doc.try_node(0).is_some());
}

#[test]
fn ac04_doc_view_from_docmut() {
    let mut m = DocMut::empty_object();
    m.insert(0, b"a", Value::Int(1)).unwrap();
    m.insert(0, b"arr", Value::Array(vec![Value::Int(1), Value::Int(2)]))
        .unwrap();
    let v = m.as_doc();
    assert_eq!(v.root().get_key(b"a").unwrap().as_i64(), Some(1));
    assert_eq!(v.get_path("arr[1]").unwrap().as_i64(), Some(2));
    assert_eq!(v.pointer("/arr/0").unwrap().as_i64(), Some(1));
    v.validate().unwrap();
    v.validate_strict().unwrap();
    assert!(v.object_index(0).is_some());
    v.encode_fhbin().unwrap();
    let owned = v.to_owned();
    assert!(owned == m.as_doc());
    assert_eq!(v.node_count(), 5);
}

#[test]
fn ac04_exact_size_iterator_contract() {
    let doc = sample_doc();
    let arr = doc.root().get_key(b"arr").unwrap();
    let mut it = arr.iter();
    assert_eq!(it.len(), 6);
    assert_eq!(it.size_hint(), (6, Some(6)));
    assert!(it.next().is_some());
    assert_eq!(it.len(), 5);
    assert_eq!(it.size_hint(), (5, Some(5)));
    while it.next().is_some() {}
    assert_eq!(it.len(), 0);
    assert_eq!(it.size_hint(), (0, Some(0)));

    let obj = doc.root().get_key(b"obj").unwrap();
    let mut entries = obj.entries();
    assert_eq!(entries.len(), 8);
    assert_eq!(entries.size_hint(), (8, Some(8)));
    assert!(entries.next().is_some());
    assert_eq!(entries.len(), 7);
    assert_eq!(entries.size_hint(), (7, Some(7)));

    let empty = doc.root().get_key(b"emptyA").unwrap();
    let empty_it = empty.iter();
    assert_eq!(empty_it.len(), 0);
    assert_eq!(empty_it.size_hint(), (0, Some(0)));
    let scalar = doc.root().get_key(b"id").unwrap();
    assert_eq!(scalar.entries().size_hint(), (0, Some(0)));
}
