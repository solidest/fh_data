#![cfg(any(feature = "json", feature = "toml", feature = "msgpack"))]

//! Allocation, zero-copy ownership, and writer error-path tests for external
//! format adapters. The counting allocator is process-global, so tests in this
//! binary are serialized with a static mutex.

use fh_data::*;
use std::alloc::{GlobalAlloc, Layout, System};
#[cfg(any(feature = "json", feature = "msgpack"))]
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

struct CountingAlloc;
static TRACK: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
static LOCK: Mutex<()> = Mutex::new(());

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(new_size, Ordering::Relaxed);
        }
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    ALLOCS.store(0, Ordering::SeqCst);
    BYTES.store(0, Ordering::SeqCst);
    TRACK.store(true, Ordering::SeqCst);
    let r = f();
    TRACK.store(false, Ordering::SeqCst);
    (
        r,
        ALLOCS.load(Ordering::SeqCst),
        BYTES.load(Ordering::SeqCst),
    )
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writer accepting at most `chunk` bytes per `write` call (exercises write_all
/// short-write looping); optionally fails once `fail_after` bytes were written.
#[cfg(any(feature = "json", feature = "msgpack"))]
struct ChunkWriter {
    data: Vec<u8>,
    chunk: usize,
    fail_after: Option<usize>,
    calls: usize,
}

#[cfg(any(feature = "json", feature = "msgpack"))]
impl ChunkWriter {
    fn new(chunk: usize, fail_after: Option<usize>) -> Self {
        ChunkWriter {
            data: Vec::new(),
            chunk,
            fail_after,
            calls: 0,
        }
    }
}

#[cfg(any(feature = "json", feature = "msgpack"))]
impl Write for ChunkWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.calls += 1;
        if let Some(limit) = self.fail_after {
            if self.data.len() >= limit {
                return Err(io::Error::other("injected write error"));
            }
            let remaining_allowed = limit - self.data.len();
            let n = buf.len().min(self.chunk).min(remaining_allowed);
            if n == 0 {
                return Err(io::Error::other("injected write error"));
            }
            self.data.extend_from_slice(&buf[..n]);
            return Ok(n);
        }
        let n = buf.len().min(self.chunk);
        if n == 0 {
            return Ok(0);
        }
        self.data.extend_from_slice(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(feature = "json")]
#[test]
fn json_allocations_and_zero_copy() {
    let _g = lock();
    // A large unescaped string must not be copied by parsing (allocation bytes
    // stay far below payload size).
    let payload = "a".repeat(64 * 1024);
    let src = format!("{{\"key\":\"{payload}\"}}");
    let (doc, allocs, bytes) = measure(|| Doc::from_json(&src).unwrap());
    assert!(allocs <= 8, "unescaped parse allocs = {allocs}");
    assert!(
        bytes < 4096,
        "unescaped parse copied payload: {bytes} bytes"
    );
    let val = doc.get_path("key").unwrap().as_str_raw_bytes().unwrap();
    let base = src.as_ptr() as usize;
    assert!((val.as_ptr() as usize) >= base && (val.as_ptr() as usize) < base + src.len());
    let key = doc.root().entries().next().unwrap().0;
    assert!((key.as_ptr() as usize) >= base && (key.as_ptr() as usize) < base + src.len());

    // Escaped strings are copied into the scratch/aux buffers (allocated bytes
    // must reflect the decoded payload copy).
    let escaped_payload = "\\n".repeat(4096); // 8 KiB source -> 4 KiB decoded
    let escaped_src = format!("{{\"key\":\"{escaped_payload}\"}}");
    let (esc_doc, b_esc) = {
        let (d, _, b) = measure(|| Doc::from_json(&escaped_src).unwrap());
        (d, b)
    };
    assert_eq!(
        esc_doc.get_path("key").unwrap().as_str().unwrap().len(),
        4096
    );
    assert!(
        b_esc >= 4096,
        "escaped parse unexpectedly avoided copy: {b_esc}"
    );

    // Owned parse moves the String buffer without a second payload copy.
    let owned_src = format!("{{\"key\":\"{payload}\"}}");
    let owned_base = owned_src.as_ptr() as usize;
    let owned_len = owned_src.len();
    let (owned_doc, allocs, bytes) = measure(|| Doc::from_json_owned(owned_src).unwrap());
    assert!(allocs <= 8, "owned parse allocs = {allocs}");
    assert!(bytes < 4096, "owned parse copied payload: {bytes} bytes");
    let v = owned_doc
        .get_path("key")
        .unwrap()
        .as_str_raw_bytes()
        .unwrap();
    let p = v.as_ptr() as usize;
    assert!(p >= owned_base && p + v.len() <= owned_base + owned_len);

    // Generation capacity estimate: one output allocation for a large payload.
    let (out, allocs, _) = measure(|| doc.to_json_string().unwrap());
    assert!(allocs <= 2, "to_json_string allocs = {allocs}");
    assert_eq!(out.len(), doc.to_json_vec().unwrap().len());
    assert_eq!(out.as_bytes(), doc.to_json_vec().unwrap().as_slice());

    // Streaming write into preallocated Vec performs no allocation.
    let mut sink = Vec::with_capacity(out.len() + 16);
    sink.extend_from_slice(b"prefix:");
    let (_, allocs, _) = measure(|| doc.write_json(&mut sink).unwrap());
    assert_eq!(allocs, 0, "write_json into preallocated Vec allocated");
    assert_eq!(&sink[..7], b"prefix:");
    assert_eq!(&sink[7..], out.as_bytes());

    // Unsupported documents are validated before any output is written.
    let mut b = DocBuilder::new();
    b.bytes(b"bin").unwrap();
    let bad = b.finish().unwrap();
    let mut sink = Vec::new();
    let (_, addrs, bytes) = measure(|| {
        let e = bad.write_json(&mut sink).unwrap_err();
        assert_eq!(e.code(), ErrorCode::UnsupportedValue);
    });
    assert_eq!(addrs, 0);
    assert_eq!(bytes, 0);
    assert!(sink.is_empty());

    // Short-write writer still receives complete deterministic output.
    let mut w = ChunkWriter::new(1, None);
    doc.write_json(&mut w).unwrap();
    assert_eq!(w.data, out.as_bytes());
    assert!(w.calls > 1);

    // Mid-stream I/O error maps to InvalidOperation and leaves partial output.
    let mut w = ChunkWriter::new(7, Some(64));
    let err = doc.write_json(&mut w).unwrap_err();
    assert_eq!(err.code(), ErrorCode::InvalidOperation);
    assert_eq!(w.data.len(), 64);
    assert!(out.as_bytes().starts_with(&w.data));

    // Immediate failure is also mapped cleanly.
    let mut w = ChunkWriter::new(1, Some(0));
    assert_eq!(
        doc.write_json(&mut w).unwrap_err().code(),
        ErrorCode::InvalidOperation
    );
    assert!(w.data.is_empty());
}

#[cfg(feature = "msgpack")]
#[test]
fn msgpack_allocations_and_zero_copy() {
    let _g = lock();
    // Build a large-borrow corpus: map {"s": str(64 KiB), "b": bin(8 KiB)}.
    let mut wire = vec![0x82, 0xa1, b's', 0xdb];
    let s_len = 64 * 1024u32;
    wire.extend_from_slice(&s_len.to_be_bytes());
    let s_start = wire.len();
    wire.extend(std::iter::repeat_n(b'x', s_len as usize));
    wire.push(0xa1);
    wire.push(b'b');
    wire.push(0xc6);
    let b_len = 8 * 1024u32;
    wire.extend_from_slice(&b_len.to_be_bytes());
    let b_start = wire.len();
    wire.extend(std::iter::repeat_n(0xab, b_len as usize));

    let (doc, allocs, bytes) = measure(|| Doc::from_msgpack(&wire).unwrap());
    assert!(allocs <= 8, "borrowed msgpack parse allocs = {allocs}");
    assert!(
        bytes < 4096,
        "borrowed msgpack parse copied payload: {bytes} bytes"
    );
    let base = wire.as_ptr() as usize;
    let s = doc.get_path("s").unwrap().as_str_raw_bytes().unwrap();
    let b = doc.get_path("b").unwrap().as_bytes().unwrap();
    assert_eq!(s.as_ptr() as usize, base + s_start);
    assert_eq!(b.as_ptr() as usize, base + b_start);
    for (k, _) in doc.root().entries() {
        assert!((k.as_ptr() as usize) >= base && (k.as_ptr() as usize) < base + wire.len());
    }

    // Owned decode moves the input Vec without copying its payload.
    let clone = wire.clone();
    let owned_base = clone.as_ptr() as usize;
    let (owned, allocs, bytes) = measure(|| Doc::from_msgpack_owned(clone).unwrap());
    assert!(allocs <= 8, "owned msgpack parse allocs = {allocs}");
    assert!(
        bytes < 4096,
        "owned msgpack parse copied payload: {bytes} bytes"
    );
    let s2 = owned.get_path("s").unwrap().as_str_raw_bytes().unwrap();
    assert_eq!(s2.as_ptr() as usize, owned_base + s_start);
    let b2 = owned.get_path("b").unwrap().as_bytes().unwrap();
    assert_eq!(b2.as_ptr() as usize, owned_base + b_start);

    // Output allocation estimate is tight for binary/string-heavy docs.
    let (out, allocs, out_bytes) = measure(|| doc.to_msgpack_vec().unwrap());
    assert!(allocs <= 2, "to_msgpack_vec allocs = {allocs}");
    assert!(
        out_bytes <= out.len() * 2 + 4096,
        "output overallocated: {out_bytes}"
    );
    assert_eq!(out, doc.to_msgpack_vec().unwrap());

    let mut sink = Vec::with_capacity(out.len() + 16);
    sink.extend_from_slice(b"prefix");
    let (_, allocs, _) = measure(|| doc.write_msgpack(&mut sink).unwrap());
    assert_eq!(allocs, 0, "write_msgpack into preallocated Vec allocated");
    assert_eq!(&sink[..6], b"prefix");
    assert_eq!(&sink[6..], out.as_slice());

    // Validation precedes writing: invalid UTF-8 text yields no output.
    let mut tb = DocBuilder::new();
    tb.text_bytes(&[0xff]).unwrap();
    let bad = tb.finish().unwrap();
    let mut sink = Vec::new();
    let (_, a, bytes) = measure(|| {
        assert_eq!(
            bad.write_msgpack(&mut sink).unwrap_err().code(),
            ErrorCode::InvalidUtf8
        );
    });
    assert_eq!(a, 0);
    assert_eq!(bytes, 0);
    assert!(sink.is_empty());

    // Short-write and injected error paths.
    let mut w = ChunkWriter::new(3, None);
    doc.write_msgpack(&mut w).unwrap();
    assert_eq!(w.data, out);
    let mut w = ChunkWriter::new(5, Some(50));
    assert_eq!(
        doc.write_msgpack(&mut w).unwrap_err().code(),
        ErrorCode::InvalidOperation
    );
    assert_eq!(w.data.len(), 50);
    assert!(out.starts_with(&w.data));

    // Huge declared lengths fail before allocating proportional memory.
    let huge_decls: &[&[u8]] = &[
        &[0xdd, 0x7f, 0xff, 0xff, 0xff],
        &[0xdf, 0x7f, 0xff, 0xff, 0xff],
        &[0xdb, 0xff, 0xff, 0xff, 0xff],
        &[0xc6, 0xff, 0xff, 0xff, 0xff],
        &[0xc9, 0xff, 0xff, 0xff, 0xff],
    ];
    for decl in huge_decls {
        let (r, allocs, bytes) = measure(|| Doc::from_msgpack(decl).is_err());
        assert!(r);
        assert!(
            allocs <= 8,
            "huge declared length allocations: {allocs} for {decl:?}"
        );
        assert!(bytes < 4096, "huge declared length allocated {bytes} bytes");
    }
}

#[cfg(feature = "toml")]
#[test]
fn toml_depth_rejection_and_output_allocation() {
    let _g = lock();
    // Depth rejection happens in the lexical scanner before the toml crate
    // builds any intermediate tree.
    let mut bad = String::from("a = ");
    bad.push_str(&"[".repeat(200));
    bad.push('1');
    bad.push_str(&"]".repeat(200));
    let (res, allocs, bytes) = measure(|| Doc::from_toml(&bad).is_err());
    assert!(res);
    assert!(allocs <= 16, "TOML depth rejection allocs = {allocs}");
    assert!(
        bytes < 16 * 1024,
        "TOML depth rejection allocated {bytes} bytes"
    );

    let doc = Doc::from_toml("a = 1\n[t]\nb = \"value\"\n").unwrap();
    let (out, allocs, out_bytes) = measure(|| doc.to_toml_string().unwrap());
    assert!(allocs <= 16, "to_toml_string allocs = {allocs}");
    assert!(out_bytes < out.len() * 4 + 1024);
    assert_eq!(out, "a = 1\n[t]\nb = \"value\"\n");

    // Validation precedes output for unsupported values.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"n").unwrap();
    b.null().unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    let (_, allocs, bytes) = measure(|| {
        assert_eq!(
            d.to_toml_string().unwrap_err().code(),
            ErrorCode::UnsupportedValue
        );
    });
    assert!(
        allocs <= 2,
        "unexpected allocations on TOML error: {allocs}"
    );
    assert!(
        bytes < 1024,
        "unexpected allocation bytes on TOML error: {bytes}"
    );
}
