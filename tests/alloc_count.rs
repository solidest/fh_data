mod common;

use common::*;
use fh_data::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct CountingAlloc;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);
static COUNTING: AtomicBool = AtomicBool::new(false);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(new_size, Ordering::Relaxed);
        }
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_alloc_bytes<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let (r, _, bytes) = measure_inner(f);
    (r, bytes)
}

fn measure_inner<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    ALLOC_BYTES.store(0, Ordering::SeqCst);
    ALLOCS.store(0, Ordering::SeqCst);
    COUNTING.store(true, Ordering::SeqCst);
    let r = f();
    COUNTING.store(false, Ordering::SeqCst);
    (
        r,
        ALLOCS.load(Ordering::SeqCst),
        ALLOC_BYTES.load(Ordering::SeqCst),
    )
}

fn measure<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOCS.store(0, Ordering::SeqCst);
    COUNTING.store(true, Ordering::SeqCst);
    let r = f();
    COUNTING.store(false, Ordering::SeqCst);
    let n = ALLOCS.load(Ordering::SeqCst);
    (r, n)
}

#[test]
fn allocation_budgets() {
    // --- Decode budget: <= 4 allocations for a typical document ---
    let doc = sample_doc();
    let bytes = doc.encode_fhbin().unwrap();
    let (decoded, n) = measure(|| decode(&bytes).unwrap());
    assert!(n <= 4, "decode allocations {n} > 4");
    assert!(decoded == doc);

    let (owned_doc, n) = measure(|| decode_owned(bytes.clone()).unwrap());
    assert!(n <= 4, "decode_owned allocations {n} > 4");
    assert!(owned_doc == doc);

    // Decode with key dictionary.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    for i in 0..60 {
        b.begin_object().unwrap();
        b.key(b"rep_key").unwrap();
        b.int(i).unwrap();
        b.key(b"other_key").unwrap();
        b.int(i).unwrap();
        b.end_object().unwrap();
    }
    b.end_array().unwrap();
    let dict_doc = b.finish().unwrap();
    let dict_bytes = dict_doc.encode_fhbin().unwrap();
    let (dd, n) = measure(|| decode(&dict_bytes).unwrap());
    assert!(n <= 4, "dict decode allocations {n} > 4");
    assert!(dd == dict_doc);

    // --- Access hot paths: zero allocations ---
    let root = decoded.root();
    let idx = decoded.object_index(0).unwrap();
    let obj = root.get_key(b"obj").unwrap();
    let arr = root.get_key(b"arr").unwrap();
    let big = {
        let mut bd = DocBuilder::new();
        bd.begin_object().unwrap();
        for i in 0..64 {
            bd.key(format!("wide_key_{i}").as_bytes()).unwrap();
            bd.int(i).unwrap();
        }
        bd.end_object().unwrap();
        bd.finish().unwrap()
    };
    let big_idx = big.object_index(0).unwrap();

    let (checksum, n) = measure(|| {
        let mut acc = 0i64;
        acc += root.get_key(b"id").unwrap().as_i64().unwrap();
        acc += root.get_key(b"ok").unwrap().as_bool().unwrap() as i64;
        acc += root.get_key(b"pi").unwrap().as_f64().unwrap() as i64;
        acc += root.get_key(b"name").unwrap().as_str().unwrap().len() as i64;
        acc += root.pointer("/arr/2").unwrap().as_str().unwrap().len() as i64;
        acc += root.get_path("arr[3].deep").unwrap().as_bool().unwrap() as i64;
        acc += arr.get_index(2).unwrap().as_i64().unwrap_or(0);
        acc += obj.get_key(b"h").unwrap().as_i64().unwrap();
        acc += decoded.node(0).subtree_size() as i64;
        acc += decoded.node(0).subtree_end() as i64;
        for (k, v) in obj.entries() {
            acc += k.len() as i64 + v.as_i64().unwrap_or(0);
        }
        for node in decoded.iter_nodes() {
            if let Some(v) = node.as_i64() {
                acc += v;
            }
        }
        let nid = idx.get(b"id").unwrap();
        acc += decoded.node(nid).as_i64().unwrap();
        acc = acc.wrapping_add(big_idx.get(b"wide_key_33").unwrap() as i64);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        decoded.hash(&mut h);
        acc = acc.wrapping_add(h.finish() as i64);
        let mut h2 = std::collections::hash_map::DefaultHasher::new();
        obj.hash(&mut h2);
        acc = acc.wrapping_add(h2.finish() as i64);
        acc += validate_no_alloc(&decoded);
        acc
    });
    assert_ne!(checksum, i64::MIN);
    assert_eq!(n, 0, "access hot path allocated {n} times");

    // --- Reuse: builder recycle performs zero new allocations ---
    let build_small = |b: &mut DocBuilder<'static>| {
        b.begin_object().unwrap();
        b.key(b"alpha").unwrap();
        b.int(1).unwrap();
        b.key(b"beta").unwrap();
        b.str("text").unwrap();
        b.key(b"gamma").unwrap();
        b.begin_array().unwrap();
        b.int(2).unwrap();
        b.int(3).unwrap();
        b.end_array().unwrap();
        b.end_object().unwrap();
        b.finish().unwrap()
    };
    let mut builder = DocBuilder::new();
    let first = build_small(&mut builder);
    builder.recycle(first);
    let (second, n) = measure(|| build_small(&mut builder));
    assert_eq!(n, 0, "recycled builder allocated {n} times");
    second.validate().unwrap();

    // Reuse via Doc::into_builder (owned doc).
    let owned = sample_doc();
    let mut builder = owned.into_builder();
    builder.reset();
    let (third, n) = measure(|| {
        builder.begin_object().unwrap();
        builder.key(b"k").unwrap();
        builder.int(5).unwrap();
        builder.end_object().unwrap();
        builder.finish().unwrap()
    });
    assert_eq!(n, 0, "into_builder reuse allocated {n} times");
    assert_eq!(third.get_path("k").unwrap().as_i64(), Some(5));

    // Reuse via DocMut::into_builder.
    let mut m = DocMut::empty_array();
    m.push(0, Value::Int(1)).unwrap();
    let mut builder = m.into_builder();
    builder.reset();
    let (fourth, n) = measure(|| {
        builder.begin_array().unwrap();
        builder.int(9).unwrap();
        builder.end_array().unwrap();
        builder.finish().unwrap()
    });
    assert_eq!(n, 0, "DocMut into_builder reuse allocated {n} times");
    assert_eq!(fourth.root().get_index(0).unwrap().as_i64(), Some(9));

    // --- Borrowed scalar helpers: zero allocation when capacity suffices ---
    let mut sm = DocMut::empty_object();
    let ((), n) = measure(|| {
        sm.insert_int(0, b"id", 1).unwrap();
        sm.insert_text(0, b"name", "abc").unwrap();
        sm.insert_bool(0, b"ok", true).unwrap();
    });
    assert_eq!(n, 0, "borrowed scalar inserts allocated {n} times");
    assert_eq!(
        sm.as_doc()
            .root()
            .get_key(b"name")
            .unwrap()
            .as_str()
            .unwrap(),
        "abc"
    );

    // --- Malformed root count must not trigger oversized preallocation ---
    let mut huge_node = Vec::new();
    huge_node.push(0x07);
    encode_varint(u32::MAX as u64 - 1, &mut huge_node);
    let huge_array = raw_fhbin(0, &huge_node, &[], &[]);
    let (res, allocs) = measure(|| decode(&huge_array));
    assert!(res.is_err());
    assert!(allocs <= 2, "malformed root array allocated {allocs} times");
    let (_, huge_bytes) = measure_alloc_bytes(|| decode(&huge_array));
    assert!(
        huge_bytes <= 4096,
        "malformed root array allocated {huge_bytes} B"
    );
    let mut huge_obj_node = Vec::new();
    huge_obj_node.push(0x08);
    encode_varint(u32::MAX as u64 - 1, &mut huge_obj_node);
    let huge_obj = raw_fhbin(0, &huge_obj_node, &[], &[]);
    let (res, _, bytes) = measure_inner(|| decode(&huge_obj));
    assert!(res.is_err());
    assert!(bytes <= 4096, "malformed root object allocated {bytes} B");

    // --- Borrowed scalar set helpers: zero allocation when capacity suffices ---
    let mut sa = DocMut::empty_object();
    sa.insert_text(0, b"x", "abcdef").unwrap();
    let ((), n) = measure(|| {
        sa.set_text(0, 0, "abc").unwrap();
        sa.set_int(0, 0, 7).unwrap();
    });
    assert_eq!(n, 0, "borrowed scalar set allocated {n} times");

    // --- Error path: lightweight, no heap allocation ---
    let (code, n) = measure(|| {
        let e = Error::new(ErrorCode::InvalidHeader, 3);
        let e2 = Error::simple(ErrorCode::DepthLimit);
        let _ = e.code();
        let _ = e.position();
        format_code(e2.code())
    });
    assert_eq!(n, 0, "error construction allocated {n} times");
    assert_eq!(code, ErrorCode::DepthLimit);

    // --- Small scalar root object decode fast path ---
    let mut sb = DocBuilder::new();
    sb.begin_object().unwrap();
    sb.key(b"id").unwrap();
    sb.int(42).unwrap();
    sb.key(b"flag").unwrap();
    sb.bool(true).unwrap();
    sb.key(b"name").unwrap();
    sb.str("small").unwrap();
    sb.key(b"value").unwrap();
    sb.dec(3.5).unwrap();
    sb.end_object().unwrap();
    let small = sb.finish().unwrap();
    let small_bytes = small.encode_fhbin().unwrap();
    let (small_dec, n) = measure(|| decode(&small_bytes).unwrap());
    assert!(n <= 3, "small scalar root decode allocations {n} > 3");
    assert!(small_dec == small);

    // --- Small root object with nested containers (fast path stack parse) ---
    let mut nb = DocBuilder::new();
    nb.begin_object().unwrap();
    nb.key(b"id").unwrap();
    nb.int(1).unwrap();
    nb.key(b"name").unwrap();
    nb.str("device-000001").unwrap();
    nb.key(b"on").unwrap();
    nb.bool(false).unwrap();
    nb.key(b"level").unwrap();
    nb.int(1).unwrap();
    nb.key(b"voltage").unwrap();
    nb.dec(0.51).unwrap();
    nb.key(b"tags").unwrap();
    nb.begin_array().unwrap();
    nb.str("a").unwrap();
    nb.str("b").unwrap();
    nb.str("c").unwrap();
    nb.end_array().unwrap();
    nb.key(b"nested").unwrap();
    nb.begin_object().unwrap();
    nb.key(b"x").unwrap();
    nb.int(1).unwrap();
    nb.key(b"y").unwrap();
    nb.dec(0.5).unwrap();
    nb.key(b"ok").unwrap();
    nb.bool(true).unwrap();
    nb.end_object().unwrap();
    nb.key(b"desc").unwrap();
    nb.str("normal operation").unwrap();
    nb.end_object().unwrap();
    let small_nested = nb.finish().unwrap();
    let sn_bytes = small_nested.encode_fhbin().unwrap();
    let (sn_dec, n) = measure(|| decode(&sn_bytes).unwrap());
    let (_, sn_alloc_bytes) = measure_alloc_bytes(|| decode(&sn_bytes).unwrap());
    assert!(n <= 3, "small nested decode allocations {n} > 3");
    assert!(
        sn_alloc_bytes <= 600,
        "small nested decode allocated {sn_alloc_bytes} B > 600 B"
    );
    assert!(sn_dec == small_nested);

    // --- Wide inline object decode: <= 4 allocations, modest bytes ---
    const WIDE: usize = 8_000;
    let mut wb = DocBuilder::new();
    wb.begin_object().unwrap();
    for i in 0..WIDE {
        wb.key(format!("distinct_key_{i:05}").as_bytes()).unwrap();
        wb.str(&format!("value-{i:05}-payload")).unwrap();
    }
    wb.end_object().unwrap();
    let wide = wb.finish().unwrap();
    let wide_bytes = wide.encode_fhbin().unwrap();
    let (wide_dec, n) = measure(|| decode(&wide_bytes).unwrap());
    let wide_base = (WIDE + 1) * 16 + WIDE * 8;
    let (_, wide_alloc_bytes) = measure_alloc_bytes(|| decode(&wide_bytes).unwrap());
    assert!(n <= 4, "wide decode allocations {n} > 4");
    assert!(
        wide_alloc_bytes <= wide_base * 3 / 2 + 8192,
        "wide decode allocated {wide_alloc_bytes} B > 1.5x base {wide_base} B"
    );
    assert!(wide_dec == wide);

    // --- Nested wide objects decode: <= 4 allocations (shared scratch) ---
    let mut nwb = DocBuilder::new();
    nwb.begin_array().unwrap();
    for obj in 0..2u32 {
        nwb.begin_object().unwrap();
        for i in 0..50u32 {
            nwb.key(format!("k{}_{i:02}", if obj == 0 { "a" } else { "b" }).as_bytes())
                .unwrap();
            nwb.int(i as i64).unwrap();
        }
        nwb.end_object().unwrap();
    }
    nwb.end_array().unwrap();
    let nested_wide = nwb.finish().unwrap();
    let nw_bytes = nested_wide.encode_fhbin().unwrap();
    let (nw_dec, n) = measure(|| decode(&nw_bytes).unwrap());
    assert!(n <= 4, "nested wide decode allocations {n} > 4");
    assert!(nw_dec == nested_wide);
    nw_dec.validate_strict().unwrap();

    // --- Mixed borrowed-source encode does not size from whole source ---
    let source = vec![b'x'; 100_000];
    let mut bb = DocBuilder::with_source(&source);
    bb.begin_object().unwrap();
    bb.key(b"k").unwrap();
    bb.str_borrowed(&source[10..14]).unwrap();
    bb.end_object().unwrap();
    let borrowed_doc = bb.finish().unwrap();
    let (_, enc_bytes) = measure_alloc_bytes(|| borrowed_doc.encode_fhbin().unwrap().len());
    assert!(
        enc_bytes <= 2048,
        "mixed borrowed encode allocated {enc_bytes} B from 100 KB source"
    );

    // --- Large (>1M nodes) decode: <= 4 allocations, <= 2x node bytes ---
    const LARGE: usize = 1_050_000;
    let mut stream = Vec::with_capacity(LARGE * 3 + 8);
    stream.push(0x07);
    encode_varint(LARGE as u64, &mut stream);
    for i in 0..LARGE {
        push_int_v2(&mut stream, i as i64);
    }
    let large_raw = raw_fhbin(0, &stream, &[], &[]);
    let (large_dec, n) = measure(|| decode(&large_raw).unwrap());
    let large_base = (LARGE + 1) * 16;
    let (_, large_alloc_bytes) = measure_alloc_bytes(|| decode(&large_raw).unwrap());
    assert!(n <= 4, "large decode allocations {n} > 4");
    assert!(
        large_alloc_bytes <= large_base * 2,
        "large decode allocated {large_alloc_bytes} B > 2x base {large_base} B"
    );
    assert_eq!(large_dec.root().len(), LARGE);
}

fn validate_no_alloc(doc: &Doc<'_>) -> i64 {
    doc.validate().unwrap();
    0
}

fn format_code(c: ErrorCode) -> ErrorCode {
    c
}
