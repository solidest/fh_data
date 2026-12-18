//! Allocation-regression tests for refactor APIs: traversal, path/diagnostic
//! construction, memory accounting and streaming canonical hashing.

use fh_data::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Mutex;

struct CountingAlloc;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

static LOCK: Mutex<()> = Mutex::new(());

fn count_alloc(size: usize) {
    let _ = TRACK.try_with(|t| {
        if t.get() {
            let _ = ALLOCS.try_with(|a| a.set(a.get() + 1));
            let _ = BYTES.try_with(|b| b.set(b.get() + size));
        }
    });
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_alloc(layout.size());
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count_alloc(new_size);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    ALLOCS.with(|a| a.set(0));
    BYTES.with(|b| b.set(0));
    TRACK.with(|t| t.set(true));
    let r = f();
    TRACK.with(|t| t.set(false));
    (r, ALLOCS.with(|a| a.get()), BYTES.with(|b| b.get()))
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct FmtBuf {
    buf: [u8; 512],
    len: usize,
}
impl core::fmt::Write for FmtBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        if self.len + b.len() > self.buf.len() {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..self.len + b.len()].copy_from_slice(b);
        self.len += b.len();
        Ok(())
    }
}

fn nested_doc() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"meta").unwrap();
    b.begin_object().unwrap();
    b.key(b"name").unwrap();
    b.str("sensor").unwrap();
    b.key(b"ports").unwrap();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.int(2).unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.key(b"flag").unwrap();
    b.bool(true).unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

#[test]
fn diagnostic_and_memory_paths_allocate_nothing() {
    let _g = lock();
    let doc = nested_doc();
    let node = doc.get_path("meta.ports[1]").unwrap();

    let (path, allocs, _) = measure(|| doc.path_of(node.id()).unwrap());
    assert_eq!(allocs, 0, "path_of allocated {allocs}");
    let (diag, allocs, _) = measure(|| {
        let err = Error::new(ErrorCode::TypeMismatch, node.id());
        doc.diagnose_error(err, None)
    });
    assert_eq!(allocs, 0, "diagnose_error allocated {allocs}");
    let (_, allocs, _) = measure(|| {
        let mut buf = [0u8; 64];
        let n = path.write_pointer(&mut buf).unwrap();
        diag.write_pointer(&mut buf[..n]).unwrap()
    });
    assert_eq!(allocs, 0, "pointer write allocated {allocs}");
    let (_, allocs, _) = measure(|| {
        let mut out = FmtBuf {
            buf: [0; 512],
            len: 0,
        };
        use core::fmt::Write;
        write!(out, "{diag}").unwrap();
        out.len
    });
    assert_eq!(allocs, 0, "diagnostic display allocated {allocs}");

    let (m, allocs, _) = measure(|| doc.memory_usage());
    assert_eq!(allocs, 0, "memory_usage allocated {allocs}");
    assert!(m.node_count > 0);
    let (_, allocs, _) = measure(|| {
        let mut stack = PathStack::new();
        stack.push_key(b"key");
        assert!(stack.push_index(3));
        let _ = stack.pop();
        Diagnostic::new(ErrorCode::KeyNotFound)
            .with_path(stack)
            .with_types(Some(ValueTag::Int), Some(ValueTag::Null))
            .with_byte_range(1, 2)
            .with_line_col(
                LineCol { line: 1, column: 2 },
                LineCol { line: 1, column: 3 },
            );
    });
    assert_eq!(allocs, 0, "diagnostic construction allocated {allocs}");
    let (err, allocs, _) = measure(|| doc.encode_node_fhbin(9999).unwrap_err());
    assert_eq!(err.code(), ErrorCode::IndexOutOfBounds);
    assert_eq!(allocs, 0, "miss path lookup allocated {allocs}");
}

#[test]
fn streaming_traversal_and_canonical_hashing_allocate_nothing() {
    let _g = lock();
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..100_000i64 {
        b.int(i).unwrap();
    }
    b.end_array().unwrap();
    let doc = b.finish().unwrap();

    struct Count {
        seen: usize,
        checksum: u64,
    }
    impl<'d> DocVisitor<'d> for Count {
        fn enter(&mut self, node: NodeView<'d>, _d: usize, path: &PathStack<'d>) -> VisitControl {
            self.seen += 1;
            let mut buf = [0u8; 16];
            let n = path.write_pointer(&mut buf).unwrap_or(0);
            self.checksum = self.checksum.wrapping_add(n as u64);
            if let Some(v) = node.as_i64() {
                self.checksum = self.checksum.wrapping_add(v as u64);
            }
            VisitControl::Continue
        }
    }

    let (count, allocs, _) = measure(|| {
        let mut c = Count {
            seen: 0,
            checksum: 0,
        };
        walk_doc(&doc, &mut c);
        c
    });
    assert_eq!(allocs, 0, "walk_doc allocated {allocs}");
    assert_eq!(count.seen, 100_001);
    assert!(count.checksum > 0);

    let (enters, allocs, _) = measure(|| {
        let mut cursor = DocCursor::new(&doc);
        let mut enters = 0usize;
        while let Some(item) = cursor.next() {
            if item.event == CursorEvent::Enter {
                enters += 1;
            }
            let mut buf = [0u8; 32];
            let _ = cursor.path().write_pointer(&mut buf);
        }
        enters
    });
    assert_eq!(allocs, 0, "DocCursor allocated {allocs}");
    assert_eq!(enters, 100_001);

    let (digest, allocs, _) = measure(|| {
        let mut h = StableHasher::new();
        h.write_doc(&doc).unwrap();
        h.finalize()
    });
    assert_eq!(allocs, 0, "streaming stable hash allocated {allocs}");
    assert!(digest.iter().any(|&b| b != 0));

    // Canonical bytes one-shot is allowed to allocate the output buffer.
    let (bytes, allocs, bytes_allocated) = measure(|| doc.canonical_bytes().unwrap());
    assert!(allocs >= 1);
    assert!(bytes.len() > 900_000);
    assert!(bytes_allocated >= bytes.len());
}

#[cfg(feature = "json")]
#[test]
fn source_map_is_opt_in_and_parse_without_source_stays_lean() {
    let _g = lock();
    let payload = "a".repeat(32 * 1024);
    let src = format!("{{\"k\":\"{payload}\"}}");
    let (doc, allocs, bytes) = measure(|| Doc::from_json(&src).unwrap());
    assert!(allocs <= 8, "plain parse allocs = {allocs}");
    assert!(bytes < 4096, "plain parse copied payload: {bytes}");
    assert_eq!(
        doc.get_path("k").unwrap().as_str().unwrap().len(),
        payload.len()
    );

    let ((doc2, map), allocs, bytes) = measure(|| Doc::from_json_with_source(&src).unwrap());
    assert!(allocs > 0);
    assert!(bytes > 0);
    assert!(!map.is_empty());
    let span = map.span_by_path(&doc2, "k").unwrap();
    assert_eq!(span.byte_end as usize, src.len() - 1);
    // Parsed payload still borrows the source (no payload copy).
    let v = doc2.get_path("k").unwrap().as_str_raw_bytes().unwrap();
    let base = src.as_ptr() as usize;
    assert!((v.as_ptr() as usize) >= base && (v.as_ptr() as usize) < base + src.len());
    assert!(bytes < 32 * 1024 + 8192);
}

#[cfg(all(feature = "json", any(feature = "toml", feature = "msgpack")))]
#[test]
fn source_map_diagnostic_allocates_nothing() {
    let _g = lock();
    let src = "{\"a\": [1, \"x\"]}";
    let (doc, map) = Doc::from_json_with_source(src).unwrap();
    let node = doc.get_path("a[0]").unwrap();
    let (diag, allocs, _) = measure(|| {
        doc.diagnose_error(
            Error::new(ErrorCode::ValueOutOfRange, node.id()),
            Some(&map),
        )
    });
    assert_eq!(
        allocs, 0,
        "diagnose_error with source map allocated {allocs}"
    );
    assert_eq!(diag.start, Some(LineCol { line: 1, column: 8 }));
    let (_, allocs, _) = measure(|| map.span_by_pointer(&doc, "/a/1").unwrap());
    assert_eq!(allocs, 0, "source lookup allocated {allocs}");
}

#[cfg(feature = "toml")]
#[test]
fn toml_source_map_is_opt_in() {
    let _g = lock();
    let src = "name = \"sensor\"\nport = 8080\n";
    let (_doc, allocs_plain, _) = measure(|| Doc::from_toml(src).unwrap());
    let ((_doc2, map), allocs_src, bytes_src) =
        measure(|| Doc::from_toml_with_source(src).unwrap());
    assert!(!map.is_empty());
    assert!(allocs_src > 0);
    assert!(bytes_src > allocs_plain);
}

#[cfg(feature = "json")]
#[test]
fn json_limit_bounds_scratch_allocation() {
    let _g = lock();
    let escapes = "\\n".repeat(100_000);
    let src = format!("{{\"k\":\"{escapes}\"}}");
    let limits = DecodeLimits {
        max_nodes: 10,
        max_keys: 10,
        max_alloc_bytes: 1024,
    };
    let (res, _allocs, bytes) = measure(|| Doc::from_json_with_limits(&src, limits));
    assert_eq!(res.unwrap_err().code(), ErrorCode::LimitExceeded);
    assert!(
        bytes < 16 * 1024,
        "scratch grew beyond bounded budget: {bytes} bytes allocated"
    );
}
