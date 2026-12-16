mod common;

use common::*;
use fh_data::*;

#[test]
fn ac06_builder_and_docmut_produce_identical_documents() {
    let built = sample_doc();

    let mut m = DocMut::empty_object();
    m.insert(0, b"id", Value::Int(42)).unwrap();
    m.insert(0, b"ok", Value::Bool(true)).unwrap();
    m.insert(0, b"nothing", Value::Null).unwrap();
    m.insert(0, b"pi", Value::Dec(3.5)).unwrap();
    m.insert(0, b"name", Value::Text("device-\0-α".into()))
        .unwrap();
    m.insert(0, b"raw", Value::Bytes(vec![0, 1, 255])).unwrap();
    m.insert(
        0,
        b"arr",
        Value::Array(vec![
            Value::Int(1),
            Value::Int(2),
            Value::Text("three".into()),
            Value::Object(vec![(b"deep".to_vec(), Value::Bool(false))]),
            Value::Array(vec![]),
            Value::Object(vec![]),
        ]),
    )
    .unwrap();
    let mut obj_entries = Vec::new();
    for (i, k) in [&b"a"[..], b"b", b"c", b"d", b"e", b"f", b"g", b"h"]
        .iter()
        .enumerate()
    {
        obj_entries.push((k.to_vec(), Value::Int((i + 1) as i64)));
    }
    m.insert(0, b"obj", Value::Object(obj_entries)).unwrap();
    m.insert(0, b"emptyA", Value::Array(vec![])).unwrap();
    m.insert(0, b"emptyO", Value::Object(vec![])).unwrap();
    let frozen = m.freeze();

    assert!(built == frozen);
    assert_eq!(
        built.encode_fhbin().unwrap(),
        frozen.encode_fhbin().unwrap()
    );
    built.validate_strict().unwrap();
    frozen.validate_strict().unwrap();
}

#[test]
fn ac06_builder_scalar_roots_empty_and_depth() {
    for build in [
        |b: &mut DocBuilder<'static>| {
            b.null().unwrap();
        },
        |b: &mut DocBuilder<'static>| {
            b.bool(false).unwrap();
        },
        |b: &mut DocBuilder<'static>| {
            b.int(i64::MIN).unwrap();
        },
        |b: &mut DocBuilder<'static>| {
            b.dec(-0.0).unwrap();
        },
        |b: &mut DocBuilder<'static>| {
            b.str("txt").unwrap();
        },
        |b: &mut DocBuilder<'static>| {
            b.bytes(b"bin").unwrap();
        },
    ] {
        let mut b = DocBuilder::new();
        build(&mut b);
        let d = b.finish().unwrap();
        d.validate().unwrap();
        let bytes = d.encode_fhbin().unwrap();
        let dd = decode(&bytes).unwrap();
        assert!(dd == d);
    }

    // 128 nested containers allowed with scalar leaf.
    let mut b = DocBuilder::new();
    for _ in 0..128 {
        b.begin_array().unwrap();
    }
    b.null().unwrap();
    for _ in 0..128 {
        b.end_array().unwrap();
    }
    let d = b.finish().unwrap();
    d.validate().unwrap();
    let bytes = d.encode_fhbin().unwrap();
    assert_eq!(decode(&bytes).unwrap(), d);

    // 129th container rejected.
    let mut b = DocBuilder::new();
    for _ in 0..128 {
        b.begin_array().unwrap();
    }
    assert_eq!(b.begin_array().unwrap_err().code(), ErrorCode::DepthLimit);
}

#[test]
fn ac06_builder_invalid_states_return_errors() {
    // Empty finish.
    let mut b = DocBuilder::new();
    assert!(b.finish().is_err());

    // End without begin.
    let mut b = DocBuilder::new();
    assert!(b.end_array().is_err());
    assert!(b.end_object().is_err());

    // Key outside object.
    let mut b = DocBuilder::new();
    assert!(b.key(b"a").is_err());

    // Key in array.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    assert!(b.key(b"a").is_err());
    b.null().unwrap();
    b.end_array().unwrap();
    let d = b.finish().unwrap();
    assert!(d.root().is_array());

    // Object member without key.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    assert!(b.int(1).is_err());

    // Double key.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    assert!(b.key(b"b").is_err());

    // Pending key at end_object / finish.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    assert!(b.end_object().is_err());

    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    assert!(b.finish().is_err());

    // Mismatched end.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    assert!(b.end_array().is_err());

    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    assert!(b.end_object().is_err());

    // Open container at finish.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.null().unwrap();
    assert!(b.finish().is_err());

    // Second root value.
    let mut b = DocBuilder::new();
    b.null().unwrap();
    assert!(b.int(1).is_err());
    let d = b.finish().unwrap();
    assert!(d.root().is_null());

    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.end_array().unwrap();
    assert!(b.begin_array().is_err());

    // Reset recovers a partially built/erroring builder.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"dangling").unwrap();
    b.reset();
    b.begin_array().unwrap();
    b.int(5).unwrap();
    b.end_array().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(d.root().get_index(0).unwrap().as_i64(), Some(5));
}

#[test]
fn ac06_builder_borrowed_source_zero_copy_and_mixed() {
    let src: Vec<u8> = b"prefix-hello-world-suffix-binary-tail-0123456789".to_vec();

    let mut b = DocBuilder::with_source(&src);
    b.begin_object().unwrap();
    b.key(b"borrowed_text").unwrap();
    b.str_borrowed(&src[7..12]).unwrap(); // "hello"
    b.key(b"borrowed_bin").unwrap();
    b.bytes_borrowed(&src[26..32]).unwrap(); // "binary"
    b.key(b"copied").unwrap();
    b.str("owned text").unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    doc.validate().unwrap();
    doc.validate_strict().unwrap();

    let root = doc.root();
    let hello = root.get_key(b"borrowed_text").unwrap();
    let s = hello.as_str().unwrap();
    assert_eq!(s, "hello");
    let range = src.as_ptr() as usize..src.as_ptr() as usize + src.len();
    assert!(
        range.contains(&(s.as_ptr() as usize)),
        "borrowed text not zero-copy"
    );
    let bin = root.get_key(b"borrowed_bin").unwrap();
    let bs = bin.as_bytes().unwrap();
    assert_eq!(bs, b"binary");
    assert!(
        range.contains(&(bs.as_ptr() as usize)),
        "borrowed bin not zero-copy"
    );
    assert_eq!(
        root.get_key(b"copied").unwrap().as_str().unwrap(),
        "owned text"
    );

    // Encoded output round-trips and matches a normal builder.
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    assert!(decoded == doc);

    let mut b2 = DocBuilder::new();
    b2.begin_object().unwrap();
    b2.key(b"borrowed_text").unwrap();
    b2.str("hello").unwrap();
    b2.key(b"borrowed_bin").unwrap();
    b2.bytes(b"binary").unwrap();
    b2.key(b"copied").unwrap();
    b2.str("owned text").unwrap();
    b2.end_object().unwrap();
    let doc2 = b2.finish().unwrap();
    assert!(doc2 == doc);
    assert_eq!(doc2.encode_fhbin().unwrap(), bytes);

    // Out-of-source slice rejected.
    let other = b"not-in-source".to_vec();
    let mut b = DocBuilder::with_source(&src);
    b.begin_array().unwrap();
    assert!(b.str_borrowed(&other[..]).is_err());
    // Borrowed writes without a bound source rejected.
    static STATIC_SRC: &[u8] = b"static-source-bytes";
    let mut b = DocBuilder::new();
    assert!(b.str_borrowed(STATIC_SRC).is_err());
    let mut b = DocBuilder::new();
    assert!(b.bytes_borrowed(STATIC_SRC).is_err());

    // Slices at source edges are accepted.
    let mut b = DocBuilder::with_source(&src);
    b.begin_array().unwrap();
    b.str_borrowed(&src[0..6]).unwrap();
    b.bytes_borrowed(&src[src.len() - 1..]).unwrap();
    b.end_array().unwrap();
    let d = b.finish().unwrap();
    d.validate().unwrap();
    assert_eq!(d.root().get_index(0).unwrap().as_str().unwrap(), "prefix");
    assert_eq!(d.root().get_index(1).unwrap().as_bytes().unwrap(), b"9");
}

#[test]
fn ac06_builder_duplicate_keys_and_invalid_utf8() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    b.key(b"a").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.validate_strict().unwrap_err().code(),
        ErrorCode::DuplicateKey
    );
    let bytes = d.encode_fhbin().unwrap();
    assert_eq!(decode(&bytes).unwrap_err().code(), ErrorCode::DuplicateKey);

    // Invalid UTF-8 text: lazy validation; raw bytes accessible; strict & encode fail.
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.text_bytes(&[0xff, 0xfe]).unwrap();
    b.end_array().unwrap();
    let d = b.finish().unwrap();
    assert!(d.validate().is_ok());
    assert_eq!(
        d.validate_strict().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
    let n = d.root().get_index(0).unwrap();
    assert_eq!(n.as_str_raw_bytes(), Some(&[0xff, 0xfe][..]));
    assert_eq!(n.as_str().unwrap_err().code(), ErrorCode::InvalidUtf8);
    assert_eq!(d.encode_fhbin().unwrap_err().code(), ErrorCode::InvalidUtf8);
}

#[test]
fn ac06_builder_reset_recycle_and_into_builder() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.int(2).unwrap();
    b.end_array().unwrap();
    let doc1 = b.finish().unwrap();
    assert_eq!(doc1.root().len(), 2);

    // Persistent builder via finish(&mut self) + recycle.
    b.recycle(doc1.to_owned());
    b.begin_object().unwrap();
    b.key(b"k").unwrap();
    b.str("v").unwrap();
    b.end_object().unwrap();
    let doc2 = b.finish().unwrap();
    assert_eq!(doc2.root().get_key(b"k").unwrap().as_str().unwrap(), "v");
    doc2.validate().unwrap();

    // recycle_mut.
    let mut m = DocMut::empty_array();
    m.push(0, Value::Int(7)).unwrap();
    let mut b = DocBuilder::new();
    b.recycle_mut(m);
    b.begin_array().unwrap();
    b.int(8).unwrap();
    b.end_array().unwrap();
    let d = b.finish().unwrap();
    assert_eq!(d.root().get_index(0).unwrap().as_i64(), Some(8));

    // into_builder from owned Doc.
    let doc = sample_doc();
    let mut b = doc.to_owned().into_builder();
    b.reset();
    b.null().unwrap();
    let d = b.finish().unwrap();
    assert!(d.root().is_null());

    // recycle of a borrowed-source doc still yields a valid builder.
    let src = b"source-bytes-abcdefghij".to_vec();
    let mut sb = DocBuilder::with_source(&src);
    sb.begin_array().unwrap();
    sb.str_borrowed(&src[0..6]).unwrap();
    sb.end_array().unwrap();
    let sd = sb.finish().unwrap();
    let mut b2 = DocBuilder::new();
    // sd is Doc<'_> borrowing src, not 'static; to_owned copies to 'static.
    let sd_static = sd.to_owned();
    assert_eq!(sd_static.encode_fhbin().unwrap(), encoded_of(&sd));
    b2.recycle(sd_static);
    b2.int(3).unwrap();
    let d = b2.finish().unwrap();
    assert_eq!(d.root().as_i64(), Some(3));
}

fn encoded_of(doc: &Doc<'_>) -> Vec<u8> {
    doc.encode_fhbin().unwrap()
}
