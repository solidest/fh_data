mod common;

use common::*;
use fh_data::*;

fn invalid_utf8_text_doc() -> Vec<u8> {
    let mut node = Vec::new();
    node.push(0x05); // Text
    encode_varint(2, &mut node);
    node.extend_from_slice(&[0xff, 0xfe]);
    raw_fhbin(0, &node, &[], &[])
}

#[test]
fn invalid_utf8_text_is_lazy_and_never_leaks_as_str() {
    let bytes = invalid_utf8_text_doc();
    let doc = decode(&bytes).unwrap();
    let root = doc.root();
    assert!(root.is_text());
    assert_eq!(root.as_str_raw_bytes(), Some(&[0xff, 0xfe][..]));
    assert_eq!(root.as_str().unwrap_err().code(), ErrorCode::InvalidUtf8);
    assert!(root.as_bytes().is_none());
    assert_eq!(root.len(), 2);
    doc.validate().unwrap();
    assert_eq!(
        doc.validate_strict().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
    assert_eq!(
        doc.encode_fhbin().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
    assert_eq!(doc.to_mut().unwrap_err().code(), ErrorCode::InvalidUtf8);
    assert_eq!(
        doc.to_mut_shallow().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
}

#[test]
fn text_can_contain_nul_and_roundtrips() {
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.str("a\0b").unwrap();
    b.bytes(b"a\0b").unwrap();
    b.end_array().unwrap();
    let doc = b.finish().unwrap();
    let bytes = doc.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    let t = decoded.root().get_index(0).unwrap();
    assert_eq!(t.as_str().unwrap(), "a\0b");
    let bin = decoded.root().get_index(1).unwrap();
    assert_eq!(bin.as_bytes().unwrap(), b"a\0b");
    assert!(t != bin);
}

#[test]
fn bin_and_text_have_no_implicit_conversion() {
    let mut m = DocMut::empty_object();
    m.insert(0, b"t", Value::Text("xy".into())).unwrap();
    m.insert(0, b"b", Value::Bytes(b"xy".to_vec())).unwrap();
    let d = m.freeze();
    let t = d.get_path("t").unwrap();
    let b = d.get_path("b").unwrap();
    assert_eq!(t.as_str().unwrap(), "xy");
    assert_eq!(b.as_bytes().unwrap(), b"xy");
    assert_eq!(t.as_bytes(), None);
    assert_eq!(b.as_str_raw_bytes(), None);
    assert_eq!(b.as_str().unwrap_err().code(), ErrorCode::InvalidTag);
    assert!(t != b);
    let bytes = d.encode_fhbin().unwrap();
    let dd = decode(&bytes).unwrap();
    assert_eq!(dd.get_path("t").unwrap().tag(), ValueTag::Text);
    assert_eq!(dd.get_path("b").unwrap().tag(), ValueTag::Bin);
}

#[test]
fn invalid_utf8_keys_preserved_as_raw_bytes() {
    let mut node = Vec::new();
    node.push(0x08); // Object
    encode_varint(1, &mut node);
    encode_varint(1, &mut node);
    node.push(0xff);
    node.push(0x00); // Null value
    let bytes = raw_fhbin(0, &node, &[], &[]);
    let doc = decode(&bytes).unwrap();
    let root = doc.root();
    assert!(root.is_object());
    let entries: Vec<&[u8]> = root.entries().map(|(k, _)| k).collect();
    assert_eq!(entries, vec![&[0xff][..]]);
    let v = root.get_key([0xff]).unwrap();
    assert!(v.is_null());
    assert_eq!(v.key_bytes(), Some(&[0xff][..]));
    assert!(v.key_str().is_none());
    let first = root.iter().next().unwrap();
    assert_eq!(first.key_bytes(), Some(&[0xff][..]));
    doc.validate().unwrap();
    doc.validate_strict().unwrap();
    // Our explicit to_mut contract rejects non-UTF-8 keys.
    assert_eq!(doc.to_mut().unwrap_err().code(), ErrorCode::InvalidUtf8);
    // Encoding does not require keys to be UTF-8.
    let re = doc.encode_fhbin().unwrap();
    assert!(decode(&re).is_ok());
}

#[test]
fn value_textbytes_allows_lazy_invalid_utf8() {
    let mut m = DocMut::empty_array();
    m.push(0, Value::TextBytes(vec![0xff, 0x00])).unwrap();
    let d = m.freeze();
    let n = d.root().get_index(0).unwrap();
    assert_eq!(n.as_str_raw_bytes(), Some(&[0xff, 0x00][..]));
    assert_eq!(n.as_str().unwrap_err().code(), ErrorCode::InvalidUtf8);
    assert_eq!(d.encode_fhbin().unwrap_err().code(), ErrorCode::InvalidUtf8);
    assert_eq!(
        d.validate_strict().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
}

#[test]
fn malformed_single_bytes_never_panic() {
    for b in 0u8..=255 {
        let input = [b];
        let _ = decode(&input);
    }
    for len in 0..24 {
        let input = vec![0u8; len];
        assert!(decode(&input).is_err());
    }
}
