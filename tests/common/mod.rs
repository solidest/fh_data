#![allow(dead_code)]

use fh_data::*;

/// Builds a typical mixed document used across tests.
pub fn sample_doc() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"id").unwrap();
    b.int(42).unwrap();
    b.key(b"ok").unwrap();
    b.bool(true).unwrap();
    b.key(b"nothing").unwrap();
    b.null().unwrap();
    b.key(b"pi").unwrap();
    b.dec(3.5).unwrap();
    b.key(b"name").unwrap();
    b.str("device-\0-α").unwrap();
    b.key(b"raw").unwrap();
    b.bytes(&[0, 1, 255]).unwrap();
    b.key(b"arr").unwrap();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.int(2).unwrap();
    b.str("three").unwrap();
    b.begin_object().unwrap();
    b.key(b"deep").unwrap();
    b.bool(false).unwrap();
    b.end_object().unwrap();
    b.begin_array().unwrap();
    b.end_array().unwrap();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    b.end_array().unwrap();
    b.key(b"obj").unwrap();
    b.begin_object().unwrap();
    for (i, k) in [&b"a"[..], b"b", b"c", b"d", b"e", b"f", b"g", b"h"]
        .iter()
        .enumerate()
    {
        b.key(k).unwrap();
        b.int((i + 1) as i64).unwrap();
    }
    b.end_object().unwrap();
    b.key(b"emptyA").unwrap();
    b.begin_array().unwrap();
    b.end_array().unwrap();
    b.key(b"emptyO").unwrap();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

pub fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
            out.push(b);
        } else {
            out.push(b);
            break;
        }
    }
}

/// Builds a raw FhBin v2 document from node stream, dict segment and extra segment.
/// Header length fields are emitted according to the flags bits, allowing
/// inconsistent-flag tests to construct malformed headers.
pub fn raw_fhbin(flags: u8, node: &[u8], dict: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(32 + node.len() + dict.len() + extra.len());
    out.extend_from_slice(b"FHB2");
    out.push(2);
    out.push(flags);
    out.extend_from_slice(&(node.len() as u32).to_le_bytes());
    if flags & 0x01 != 0 {
        out.extend_from_slice(&(dict.len() as u32).to_le_bytes());
    }
    if flags & 0x02 != 0 {
        out.extend_from_slice(&(extra.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(node);
    out.extend_from_slice(dict);
    out.extend_from_slice(extra);
    out
}

/// Appends a canonical FhBin v2 integer node.
pub fn push_int_v2(out: &mut Vec<u8>, v: i64) {
    if (-32..=127).contains(&v) {
        out.push(0x49 + (v as i32 + 32) as u8);
    } else {
        out.push(0x03);
        let z = (v.wrapping_shl(1) ^ (v >> 63)) as u64;
        encode_varint(z, out);
    }
}

/// Nested arrays: `containers` short arrays (1 child each) wrapping a null.
pub fn raw_nested_arrays(containers: usize) -> Vec<u8> {
    let mut node = vec![0x2A; containers]; // short array, 1 child
    node.push(0x00);
    raw_fhbin(0, &node, &[], &[])
}
