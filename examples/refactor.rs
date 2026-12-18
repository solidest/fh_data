//! Example of the 0.4.0 refactor APIs: SourceMap positions, diagnostics,
//! merge/origin/diff/patch, canonical streaming hash, cursor/memory accounting.
//!
//! Run with: `cargo run --example refactor`

use fh_data::{
    diff, merge_with_origin, stable_hash, walk_doc, Doc, DocCursor, DocVisitor, MergeInput,
    MergeStrategy, NodeView, PathStack, TraceContext, VisitControl,
};

struct Count(usize);
impl<'d> DocVisitor<'d> for Count {
    fn enter(&mut self, _node: NodeView<'d>, _depth: usize, _path: &PathStack<'d>) -> VisitControl {
        self.0 += 1;
        VisitControl::Continue
    }
}

fn main() -> Result<(), fh_data::Error> {
    // 1. SourceMap + structured diagnostics.
    let src = "{\n  \"name\": \"sensor\",\n  \"port\": \"not-an-int\"\n}\n";
    let (doc, map) = Doc::from_json_with_source(src)?;
    let port = doc.get_path("port").unwrap();
    let span = map.span_for_node(port).unwrap();
    assert_eq!(&src[span.byte_range()], "\"not-an-int\"");
    let diag = doc.diagnose_error(
        fh_data::Error::new(fh_data::ErrorCode::TypeMismatch, port.id()),
        Some(&map),
    );
    println!("diagnostic: {diag}");

    // 2. Merge with origins and conflicts, then deterministic diff/patch.
    let base = Doc::from_json(r#"{"name":"a","ports":[1,2]}"#)?;
    let overlay = Doc::from_json(r#"{"name":"b","ports":[3],"enabled":true}"#)?;
    let inputs = [
        MergeInput {
            id: "base.json",
            doc: &base,
            source_map: None,
        },
        MergeInput {
            id: "overlay.json",
            doc: &overlay,
            source_map: None,
        },
    ];
    let merged = merge_with_origin(&inputs)?;
    assert_eq!(
        merged
            .origins
            .origin_by_path(&merged.doc, "name")
            .unwrap()
            .doc_id,
        "overlay.json"
    );
    println!(
        "merged conflicts: {:?}",
        merged
            .conflicts
            .iter()
            .map(|c| c.pointer.as_str())
            .collect::<Vec<_>>()
    );
    let appended = fh_data::merge_with_strategy(&inputs, MergeStrategy::AppendArrays)?;
    assert_eq!(appended.get_path("ports[2]").unwrap().as_i64(), Some(3));
    let patch = diff(&base, &overlay).to_patch();
    patch.validate(&base)?;
    let patched = patch.apply(&base)?;
    assert!(diff(&patched, &overlay).is_empty());

    // 3. Canonical bytes and streaming digest (order/format independent).
    let reordered = Doc::from_json(r#"{"ports":[1,2],"name":"a"}"#)?;
    assert_eq!(stable_hash(&base)?, stable_hash(&reordered)?);
    let _canonical = base.canonical_bytes()?;

    // 4. Streaming traversal and memory accounting.
    let mut cursor = DocCursor::new(&merged.doc);
    let mut enters = 0usize;
    while let Some(item) = cursor.next_item() {
        if item.event == fh_data::CursorEvent::Enter {
            enters += 1;
        }
    }
    assert_eq!(enters, merged.doc.node_count());
    let mut count = Count(0);
    walk_doc(&merged.doc, &mut count);
    assert_eq!(count.0, merged.doc.node_count());
    let mem = merged.doc.memory_usage();
    let limits = fh_data::DecodeLimits::from_memory_usage(&mem);
    println!(
        "nodes={} logical={} total_storage={} limits.max_nodes={}",
        mem.node_count, mem.logical_size, mem.total_bytes, limits.max_nodes
    );

    // 5. Shared TraceContext 25-byte helper.
    let ctx = TraceContext::random_root();
    let wire = ctx.encode();
    assert_eq!(TraceContext::decode(&wire)?, ctx);
    println!("trace wire bytes: {}", wire.len());
    Ok(())
}
