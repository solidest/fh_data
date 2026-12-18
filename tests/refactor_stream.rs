use fh_data::*;

fn sample() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"meta").unwrap();
    b.begin_object().unwrap();
    b.key(b"name").unwrap();
    b.str("sensor").unwrap();
    b.key(b"tags").unwrap();
    b.begin_array().unwrap();
    b.str("a").unwrap();
    b.str("b").unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.key(b"value").unwrap();
    b.int(42).unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

#[test]
fn cursor_events_depths_and_paths() {
    let doc = sample();
    let mut cursor = DocCursor::new(&doc);
    let mut events = Vec::new();
    while let Some(item) = cursor.next() {
        let ptr = cursor.path().to_pointer_string();
        events.push((item.event, item.node.tag(), item.depth, ptr, item.node.id()));
    }
    use CursorEvent::*;
    let expected = [
        (Enter, ValueTag::Object, 0, ""),
        (Enter, ValueTag::Object, 1, "/meta"),
        (Enter, ValueTag::Text, 2, "/meta/name"),
        (Enter, ValueTag::Array, 2, "/meta/tags"),
        (Enter, ValueTag::Text, 3, "/meta/tags/0"),
        (Enter, ValueTag::Text, 3, "/meta/tags/1"),
        (Leave, ValueTag::Array, 2, "/meta/tags"),
        (Leave, ValueTag::Object, 1, "/meta"),
        (Enter, ValueTag::Int, 1, "/value"),
        (Leave, ValueTag::Object, 0, ""),
    ];
    assert_eq!(events.len(), expected.len(), "{events:?}");
    for (i, (ev, tag, depth, ptr)) in expected.iter().enumerate() {
        assert_eq!(events[i].0, *ev, "event {i}");
        assert_eq!(events[i].1, *tag, "tag {i}");
        assert_eq!(events[i].2, *depth, "depth {i}");
        assert_eq!(events[i].3, *ptr, "path {i}: {events:?}");
        // Path resolves back to the same node id.
        if !ptr.is_empty() && matches!(ev, Enter) {
            assert_eq!(doc.pointer(ptr).unwrap().id(), events[i].4);
        }
    }
    // Enter count equals node count.
    assert_eq!(
        events.iter().filter(|e| e.0 == Enter).count(),
        doc.node_count()
    );
}

#[test]
fn cursor_scalar_root_and_empty_containers() {
    let mut b = DocBuilder::new();
    b.int(7).unwrap();
    let scalar = b.finish().unwrap();
    let items: Vec<_> = DocCursor::new(&scalar).collect();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].event, CursorEvent::Enter);
    assert_eq!(items[0].node.as_i64(), Some(7));

    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    b.begin_array().unwrap();
    b.end_array().unwrap();
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    let mut cursor = DocCursor::new(&doc);
    let mut sequence = Vec::new();
    while let Some(i) = cursor.next() {
        sequence.push((
            i.event,
            i.depth,
            cursor.path().to_pointer_string(),
            i.node.tag(),
        ));
    }
    use CursorEvent::*;
    assert_eq!(
        sequence,
        vec![
            (Enter, 0, "".into(), ValueTag::Array),
            (Enter, 1, "/0".into(), ValueTag::Object),
            (Leave, 1, "/0".into(), ValueTag::Object),
            (Enter, 1, "/1".into(), ValueTag::Array),
            (Leave, 1, "/1".into(), ValueTag::Array),
            (Leave, 0, "".into(), ValueTag::Array),
        ]
    );
}

struct Collector {
    entered: Vec<(String, ValueTag, usize)>,
    left: Vec<String>,
    skip: Option<&'static str>,
    stop_at: Option<&'static str>,
}

impl<'d> DocVisitor<'d> for Collector {
    fn enter(&mut self, node: NodeView<'d>, depth: usize, path: &PathStack<'d>) -> VisitControl {
        let ptr = path.to_pointer_string();
        self.entered.push((ptr.clone(), node.tag(), depth));
        if self.stop_at == Some(ptr.as_str()) {
            return VisitControl::Stop;
        }
        if self.skip == Some(ptr.as_str()) {
            return VisitControl::SkipChildren;
        }
        VisitControl::Continue
    }
    fn leave(&mut self, _node: NodeView<'d>, _depth: usize, path: &PathStack<'d>) {
        self.left.push(path.to_pointer_string());
    }
}

#[test]
fn visitor_skip_and_stop() {
    let doc = sample();
    let mut all = Collector {
        entered: Vec::new(),
        left: Vec::new(),
        skip: None,
        stop_at: None,
    };
    walk_doc(&doc, &mut all);
    assert_eq!(all.entered.len(), doc.node_count());
    assert_eq!(all.left.len(), 3); // root, meta, tags

    let mut skipped = Collector {
        entered: Vec::new(),
        left: Vec::new(),
        skip: Some("/meta"),
        stop_at: None,
    };
    walk_doc(&doc, &mut skipped);
    let ptrs: Vec<_> = skipped.entered.iter().map(|(p, _, _)| p.as_str()).collect();
    assert_eq!(ptrs, vec!["", "/meta", "/value"]);
    assert_eq!(skipped.left, vec!["/meta", ""]);

    let mut stopped = Collector {
        entered: Vec::new(),
        left: Vec::new(),
        skip: None,
        stop_at: Some("/meta/name"),
    };
    walk_doc(&doc, &mut stopped);
    assert_eq!(stopped.entered.len(), 3);

    // walk_view matches walk_doc.
    let mut by_view = Collector {
        entered: Vec::new(),
        left: Vec::new(),
        skip: None,
        stop_at: None,
    };
    walk_view(doc.as_view(), &mut by_view);
    assert_eq!(by_view.entered, all.entered);
    assert_eq!(by_view.left, all.left);
}

#[test]
fn memory_usage_accounts_for_all_parts() {
    let doc = sample();
    let m = doc.memory_usage();
    assert_eq!(m.node_count, doc.node_count());
    assert_eq!(m.node_storage_bytes, m.node_count * 16);
    assert_eq!(m.key_count, 4);
    assert_eq!(m.key_table_bytes, m.key_count * 8);
    assert_eq!(
        m.total_bytes,
        m.node_storage_bytes + m.key_table_bytes + m.primary_bytes + m.aux_bytes
    );
    assert_eq!(doc.logical_size(), m.logical_size);
    assert_eq!(doc.as_view().memory_usage(), m);
    assert_eq!(doc.as_view().logical_size(), m.logical_size);

    // Expected payloads: keys meta/name/tags/value (4+4+4+5=17), text "sensor"(6)
    // + "a"(1) + "b"(1) = 8, one int = 8, object/array containers no payload.
    assert_eq!(m.key_payload_bytes, 4 + 4 + 4 + 5);
    assert_eq!(m.text_bytes, 6 + 1 + 1);
    assert_eq!(m.bin_bytes, 0);
    assert_eq!(m.logical_size, 17 + 8 + 8);
    assert_eq!(m.aux_bytes, 0);
    assert!(m.primary_bytes > 0);

    let limits = DecodeLimits::from_memory_usage(&m);
    assert_eq!(limits.max_nodes, m.node_count);
    assert_eq!(limits.max_keys, m.key_count);
    assert_eq!(
        limits.max_alloc_bytes,
        m.node_storage_bytes + m.key_table_bytes
    );
    assert_eq!(limits, m.to_decode_limits());

    // Binary has no text source map; memory accounting works identically.
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    let dm = decoded.memory_usage();
    assert_eq!(dm.node_count, m.node_count);
    assert_eq!(dm.node_storage_bytes, m.node_storage_bytes);
    assert_eq!(dm.logical_size, m.logical_size);
    assert_eq!(dm.primary_bytes, bytes.len());

    let limited = decode_with_limits(&bytes, limits);
    assert!(
        limited.is_ok(),
        "derived limits rejected source doc: {limited:?}"
    );
}

#[test]
fn hundred_thousand_node_traversal_and_paths() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..100_000i64 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    assert_eq!(doc.node_count(), 100_001);
    let mut cursor = DocCursor::new(&doc);
    let mut ent = 0usize;
    let mut last_i = -1;
    let mut last_ptr = String::new();
    while let Some(item) = cursor.next() {
        if item.event == CursorEvent::Enter {
            ent += 1;
            if let Some(v) = item.node.as_i64() {
                last_i = v;
                last_ptr = cursor.path().to_pointer_string();
            }
        }
    }
    assert_eq!(ent, 100_001);
    assert_eq!(last_i, 99_999);
    assert_eq!(last_ptr, "/99999");
    let m = doc.memory_usage();
    assert_eq!(m.node_count, 100_001);
    assert_eq!(m.node_storage_bytes, 100_001 * 16);
    assert_eq!(m.logical_size, 100_000 * 8);

    struct Count(usize);
    impl<'d> DocVisitor<'d> for Count {
        fn enter(&mut self, _n: NodeView<'d>, _d: usize, _p: &PathStack<'d>) -> VisitControl {
            self.0 += 1;
            VisitControl::Continue
        }
    }
    let mut c = Count(0);
    walk_doc(&doc, &mut c);
    assert_eq!(c.0, 100_001);
}
