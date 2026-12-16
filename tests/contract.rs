//! Public API contract assertions and concurrent read tests.

use fh_data::*;
use std::sync::Arc;

fn assert_send_sync<T: Send + Sync>() {}
fn assert_send<T: Send>() {}
fn assert_copy<T: Copy>() {}

#[test]
fn api_type_contracts() {
    assert_eq!(std::mem::size_of::<NodeView<'_>>(), 16);
    assert_eq!(std::mem::size_of::<NodeId>(), 4);
    assert!(std::mem::size_of::<Error>() <= 16);
    assert!(std::mem::size_of::<ValueTag>() <= 4);
    assert_copy::<Error>();
    assert_copy::<NodeView<'_>>();
    assert_copy::<DocView<'_>>();
    assert_send_sync::<Error>();
    assert_send_sync::<Doc<'static>>();
    assert_send_sync::<DocView<'static>>();
    assert_send_sync::<NodeView<'static>>();
    assert_send_sync::<Value>();
    assert_send_sync::<DecodeLimits>();
    assert_send::<DocMut>();
    assert_send::<DocBuilder<'static>>();
}

#[test]
fn concurrent_reads_borrowed_and_owned() {
    // Build a document with strings/arrays/objects and encode it.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"name").unwrap();
    b.str("concurrent-doc").unwrap();
    b.key(b"nums").unwrap();
    b.begin_array().unwrap();
    for i in 0..64i64 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    b.key(b"nested").unwrap();
    b.begin_object().unwrap();
    b.key(b"flag").unwrap();
    b.bool(true).unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    let source = b.finish().unwrap();
    let bytes = source.encode_fhbin().unwrap();

    // Borrowed document shared across scoped threads.
    let borrowed = decode(&bytes).unwrap();
    let shared = Arc::new(borrowed);
    std::thread::scope(|scope| {
        for t in 0..4usize {
            let doc = Arc::clone(&shared);
            scope.spawn(move || {
                for i in 0..2000usize {
                    assert_eq!(
                        doc.get_path("name").unwrap().as_str().unwrap(),
                        "concurrent-doc"
                    );
                    let idx = (i + t) % 64;
                    let v = doc.root().get_key(b"nums").unwrap().get_index(idx).unwrap();
                    assert_eq!(v.as_i64(), Some(idx as i64));
                    assert_eq!(doc.get_path("nested.flag").unwrap().as_bool(), Some(true));
                    doc.validate().unwrap();
                }
            });
        }
    });
    assert!(Arc::try_unwrap(shared).is_ok());

    // Owned document moved into standard threads (requires Send + Sync + 'static).
    let owned: Doc<'static> = source.to_owned();
    let shared_owned = Arc::new(owned);
    let handles: Vec<_> = (0..4usize)
        .map(|t| {
            let doc = Arc::clone(&shared_owned);
            std::thread::spawn(move || {
                for i in 0..1000usize {
                    let idx = (i + t) % 64;
                    assert_eq!(
                        doc.root()
                            .get_key(b"nums")
                            .unwrap()
                            .get_index(idx)
                            .unwrap()
                            .as_i64(),
                        Some(idx as i64)
                    );
                    let _ = doc.to_json_string_when_available();
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
}

trait JsonHelper {
    fn to_json_string_when_available(&self) -> Option<String>;
}

impl JsonHelper for Doc<'_> {
    fn to_json_string_when_available(&self) -> Option<String> {
        #[cfg(feature = "json")]
        {
            self.to_json_string().ok()
        }
        #[cfg(not(feature = "json"))]
        {
            None
        }
    }
}

#[test]
fn builder_and_mut_buffer_contracts_across_freeze() {
    let mut m = DocMut::empty_object();
    m.insert_int(0, b"id", 7).unwrap();
    m.insert_text(0, b"name", "x").unwrap();
    let frozen = m.freeze();
    assert_eq!(frozen.get_path("id").unwrap().as_i64(), Some(7));
    let mut b = frozen.into_builder();
    b.reset();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    assert_eq!(doc.root().len(), 1);
    doc.validate().unwrap();
}
