#![cfg(feature = "msgpack")]

use fh_data::*;
use std::io::Write;

fn build_sample() -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"nil").unwrap();
    b.null().unwrap();
    b.key(b"t").unwrap();
    b.bool(true).unwrap();
    b.key(b"f").unwrap();
    b.bool(false).unwrap();
    b.key(b"i").unwrap();
    b.int(-1234567).unwrap();
    b.key(b"min").unwrap();
    b.int(i64::MIN).unwrap();
    b.key(b"max").unwrap();
    b.int(i64::MAX).unwrap();
    b.key(b"d").unwrap();
    b.dec(-0.0).unwrap();
    b.key(b"s").unwrap();
    b.str("hello 世界").unwrap();
    b.key(b"bin").unwrap();
    b.bytes(&[0, 1, 255]).unwrap();
    b.key(b"arr").unwrap();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.str("two").unwrap();
    b.null().unwrap();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    b.end_array().unwrap();
    b.key(b"obj").unwrap();
    b.begin_object().unwrap();
    b.key(b"z").unwrap();
    b.int(1).unwrap();
    b.key(b"a").unwrap();
    b.int(2).unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    b.finish().unwrap()
}

#[test]
fn msgpack_roundtrip_all_types_and_order() {
    let doc = build_sample();
    let bytes = doc.to_msgpack_vec().unwrap();
    let back = Doc::from_msgpack(&bytes).unwrap();
    back.validate().unwrap();
    back.validate_strict().unwrap();
    assert!(back == doc);
    assert!(back.eq_ordered(&doc));
    assert_eq!(
        back.get_path("obj")
            .unwrap()
            .entries()
            .map(|(k, _)| k)
            .collect::<Vec<_>>(),
        vec![&b"z"[..], b"a"]
    );
    // Dec bit pattern preserved (negative zero).
    assert!(back
        .get_path("d")
        .unwrap()
        .as_f64()
        .unwrap()
        .is_sign_negative());
    assert_eq!(back.get_path("min").unwrap().as_i64(), Some(i64::MIN));
    assert_eq!(back.get_path("max").unwrap().as_i64(), Some(i64::MAX));
    assert_eq!(
        back.get_path("bin").unwrap().as_bytes(),
        Some(&[0, 1, 255][..])
    );
    assert_eq!(back.get_path("s").unwrap().as_str().unwrap(), "hello 世界");
    assert_eq!(back.get_path("arr").unwrap().len(), 4);
    // Deterministic encoding.
    assert_eq!(back.to_msgpack_vec().unwrap(), bytes);

    let mut out = Vec::new();
    back.write_msgpack(&mut out).unwrap();
    assert_eq!(out, bytes);
}

#[test]
fn msgpack_scalar_roots() {
    let cases: Vec<(&[u8], ValueTag)> = vec![
        (&[0xc0], ValueTag::Null),
        (&[0xc2], ValueTag::Bool),
        (&[0x05], ValueTag::Int),
        (&[0xfb], ValueTag::Int),
        (&[0xca, 0x3f, 0xc0, 0x00, 0x00], ValueTag::Dec),
        (&[0xcb, 0, 0, 0, 0, 0, 0, 0, 0], ValueTag::Dec),
        (&[0xa2, b'h', b'i'], ValueTag::Text),
        (&[0xc4, 0x01, 0xff], ValueTag::Bin),
        (&[0x90], ValueTag::Array),
        (&[0x80], ValueTag::Object),
    ];
    for (src, tag) in cases {
        let d = Doc::from_msgpack(src).unwrap();
        assert_eq!(d.root().tag(), tag, "src={src:?}");
        let out = d.to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&out).unwrap();
        assert_eq!(back.root().tag(), tag);
    }
    let f32_doc = Doc::from_msgpack(&[0xca, 0x3f, 0xc0, 0x00, 0x00]).unwrap();
    assert_eq!(f32_doc.root().as_f64(), Some(1.5));
    // NaN bits are preserved through f64 encoding.
    let nan_bytes = [0xcb, 0x7f, 0xf8, 0, 0, 0, 0, 0, 1];
    let d = Doc::from_msgpack(&nan_bytes).unwrap();
    assert!(d.root().as_f64().unwrap().is_nan());
    assert_eq!(d.to_msgpack_vec().unwrap(), nan_bytes);
}

#[test]
fn msgpack_zero_copy_borrowed_and_owned() {
    // map {"str":"value","bin":bin}
    let mut src = Vec::new();
    src.push(0x82);
    src.push(0xa3);
    src.extend_from_slice(b"str");
    src.push(0xa5);
    src.extend_from_slice(b"value");
    src.push(0xa3);
    src.extend_from_slice(b"bin");
    src.push(0xc4);
    src.push(0x03);
    src.extend_from_slice(&[1, 2, 3]);
    let base = src.as_ptr() as usize;
    let end = base + src.len();
    let doc = Doc::from_msgpack(&src).unwrap();
    let s = doc.get_path("str").unwrap().as_str_raw_bytes().unwrap();
    assert!(s.as_ptr() as usize >= base && (s.as_ptr() as usize + s.len()) <= end);
    let bin = doc.get_path("bin").unwrap().as_bytes().unwrap();
    assert!(bin.as_ptr() as usize >= base && (bin.as_ptr() as usize + bin.len()) <= end);
    for (k, _) in doc.root().entries() {
        let p = k.as_ptr() as usize;
        assert!(p >= base && p + k.len() <= end);
    }
    let cloned = src.clone();
    let base2 = cloned.as_ptr() as usize;
    let end2 = base2 + cloned.len();
    let owned_doc = Doc::from_msgpack_owned(cloned).unwrap();
    let s2 = owned_doc
        .get_path("str")
        .unwrap()
        .as_str_raw_bytes()
        .unwrap();
    assert!((s2.as_ptr() as usize) >= base2 && (s2.as_ptr() as usize + s2.len()) <= end2);
    let bin2 = owned_doc.get_path("bin").unwrap().as_bytes().unwrap();
    assert!((bin2.as_ptr() as usize) >= base2 && (bin2.as_ptr() as usize + bin2.len()) <= end2);
}

#[test]
fn msgpack_owned_moves_buffer_without_copy() {
    let src = {
        let mut v = vec![0x81, 0xa1, b'k', 0xa3]; // map 1, key "k", str len 3
        v.extend_from_slice(b"abc");
        v
    };
    let base = src.as_ptr() as usize;
    let len = src.len();
    let doc = Doc::from_msgpack_owned(src).unwrap();
    let key = doc.root().entries().next().unwrap().0;
    assert!((key.as_ptr() as usize) >= base && (key.as_ptr() as usize + key.len()) <= base + len);
    let val = doc.get_path("k").unwrap().as_str_raw_bytes().unwrap();
    assert!((val.as_ptr() as usize) >= base && (val.as_ptr() as usize + val.len()) <= base + len);
}

#[test]
fn msgpack_bin_and_str_keys_and_duplicates() {
    // map with str key "a" and bin key [0xff].
    let src = [0x82, 0xa1, b'a', 0x01, 0xc4, 0x01, 0xff, 0x02];
    let d = Doc::from_msgpack(&src).unwrap();
    assert_eq!(d.root().len(), 2);
    let keys: Vec<&[u8]> = d.root().entries().map(|(k, _)| k).collect();
    assert_eq!(keys, vec![&b"a"[..], &[0xff][..]]);
    let out = d.to_msgpack_vec().unwrap();
    let back = Doc::from_msgpack(&out).unwrap();
    assert!(back == d);
    assert!(back.eq_ordered(&d));

    // Duplicate str key.
    let e = Doc::from_msgpack(&[0x82, 0xa1, b'a', 0x01, 0xa1, b'a', 0x02]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    // Duplicate bin key.
    let e = Doc::from_msgpack(&[0x82, 0xc4, 0x01, 0xff, 0x01, 0xc4, 0x01, 0xff, 0x02]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
    // Same raw bytes as str and bin key collide in the byte-key model.
    let e = Doc::from_msgpack(&[0x82, 0xa1, b'a', 0x01, 0xc4, 0x01, b'a', 0x02]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DuplicateKey);
}

#[test]
fn msgpack_invalid_keys_and_utf8() {
    for src in [
        vec![0x81, 0x01, 0x02],                         // int key
        vec![0x81, 0xc0, 0x02],                         // nil key
        vec![0x81, 0x90, 0x02],                         // array key
        vec![0x81, 0x80, 0x02],                         // map key
        vec![0x81, 0xc3, 0x02],                         // bool key
        vec![0x81, 0xca, 0x3f, 0xc0, 0x00, 0x00, 0x02], // float key
    ] {
        let e = Doc::from_msgpack(&src).unwrap_err();
        assert_eq!(e.code(), ErrorCode::InvalidKeyType, "src={src:?}");
    }
    // Invalid UTF-8 str value and key.
    let e = Doc::from_msgpack(&[0xa1, 0xff]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidUtf8);
    let e = Doc::from_msgpack(&[0x81, 0xa1, 0xff, 0x01]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidUtf8);
    let e = Doc::from_msgpack(&[0xd9, 0x01, 0xff]).unwrap_err();
    assert_eq!(e.code(), ErrorCode::InvalidUtf8);
}

#[test]
fn msgpack_ranges_exts_and_truncation() {
    // uint64 > i64::MAX
    let mut src = vec![0xcf];
    src.extend_from_slice(&(i64::MAX as u64 + 1).to_be_bytes());
    assert_eq!(
        Doc::from_msgpack(&src).unwrap_err().code(),
        ErrorCode::ValueOutOfRange
    );
    // uint64 == i64::MAX okay
    let mut src = vec![0xcf];
    src.extend_from_slice(&(i64::MAX as u64).to_be_bytes());
    assert_eq!(
        Doc::from_msgpack(&src).unwrap().root().as_i64(),
        Some(i64::MAX)
    );
    // uint32
    let src = [0xce, 0x00, 0x01, 0x00, 0x00];
    assert_eq!(
        Doc::from_msgpack(&src).unwrap().root().as_i64(),
        Some(65536)
    );
    // int64 min
    let mut src = vec![0xd3];
    src.extend_from_slice(&i64::MIN.to_be_bytes());
    assert_eq!(
        Doc::from_msgpack(&src).unwrap().root().as_i64(),
        Some(i64::MIN)
    );

    // ext family unsupported
    for src in [
        vec![0xd4, 0x01, 0x00],                   // fixext1
        vec![0xd5, 0x01, 0, 0],                   // fixext2
        vec![0xd6, 0x01, 0, 0, 0, 0],             // fixext4
        vec![0xd7, 0x01, 0, 0, 0, 0, 0, 0, 0, 0], // fixext8
        vec![
            0xd8, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ], // fixext16
        vec![0xc7, 0x01, 0x02, 0x00],             // ext8
        vec![0xc8, 0x00, 0x01, 0x02, 0x00],       // ext16
        vec![0xc9, 0x00, 0x00, 0x00, 0x01, 0x02, 0x00], // ext32
    ] {
        assert_eq!(
            Doc::from_msgpack(&src).unwrap_err().code(),
            ErrorCode::UnsupportedType,
            "src={src:?}"
        );
    }

    // Truncated inputs.
    let full = build_sample().to_msgpack_vec().unwrap();
    for cut in 1..full.len() {
        let e = Doc::from_msgpack(&full[..cut]).unwrap_err();
        assert!(
            matches!(
                e.code(),
                ErrorCode::Truncated | ErrorCode::UnexpectedEof | ErrorCode::InvalidStructure
            ),
            "cut={cut} err={e:?}"
        );
    }
    // Invalid reserved tag 0xc1.
    let e = Doc::from_msgpack(&[0xc1]).unwrap_err();
    assert!(matches!(
        e.code(),
        ErrorCode::InvalidSyntax | ErrorCode::InvalidTag
    ));
    // Trailing bytes after one complete value.
    assert!(Doc::from_msgpack(&[0x01, 0x02]).is_err());
}

#[test]
fn msgpack_depth_limit() {
    let mut ok = vec![0x91; 128];
    ok.push(0x01);
    assert!(Doc::from_msgpack(&ok).is_ok());
    let mut deep = vec![0x91; 129];
    deep.push(0x01);
    let e = Doc::from_msgpack(&deep).unwrap_err();
    assert_eq!(e.code(), ErrorCode::DepthLimit);
    // Deep maps too.
    let mut deep_map = Vec::new();
    for _ in 0..129 {
        deep_map.extend_from_slice(&[0x81, 0xa1, b'k']);
    }
    deep_map.push(0x01);
    assert_eq!(
        Doc::from_msgpack(&deep_map).unwrap_err().code(),
        ErrorCode::DepthLimit
    );
}

#[test]
fn msgpack_write_invalid_text_and_ordering() {
    let mut b = DocBuilder::new();
    b.text_bytes(&[0xff]).unwrap();
    let d = b.finish().unwrap();
    assert_eq!(
        d.to_msgpack_vec().unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
    let mut out = Vec::new();
    assert_eq!(
        d.write_msgpack(&mut out).unwrap_err().code(),
        ErrorCode::InvalidUtf8
    );
    assert!(out.is_empty());

    // Invalid UTF-8 key is encoded as bin key, preserving raw bytes.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(&[0xff][..]).unwrap();
    b.int(7).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    let bytes = d.to_msgpack_vec().unwrap();
    let back = Doc::from_msgpack(&bytes).unwrap();
    let (k, v) = back.root().entries().next().unwrap();
    assert_eq!(k, &[0xff]);
    assert_eq!(v.as_i64(), Some(7));
}

#[test]
fn msgpack_failing_writer_maps_error() {
    struct Fail;
    impl Write for Fail {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("fail"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let d = build_sample();
    assert_eq!(
        d.write_msgpack(&mut Fail).unwrap_err().code(),
        ErrorCode::InvalidOperation
    );
}

#[test]
fn msgpack_all_standard_tags_decode() {
    // Negative fixint, int8/16/32, uint8/16/32.
    let cases: &[(&[u8], i64)] = &[
        (&[0xff], -1),
        (&[0xe0], -32),
        (&[0xd0, 0x80], -128),
        (&[0xd1, 0x80, 0x00], -32768),
        (&[0xd2, 0x80, 0x00, 0x00, 0x00], i32::MIN as i64),
        (&[0xcc, 0xff], 255),
        (&[0xcd, 0xff, 0xff], 65535),
        (&[0xce, 0xff, 0xff, 0xff, 0xff], u32::MAX as i64),
    ];
    for (src, want) in cases {
        assert_eq!(
            Doc::from_msgpack(src).unwrap().root().as_i64(),
            Some(*want),
            "src={src:?}"
        );
    }
    // str8/str16/str32
    let mut s = vec![0xd9, 3];
    s.extend_from_slice(b"abc");
    assert_eq!(
        Doc::from_msgpack(&s).unwrap().root().as_str().unwrap(),
        "abc"
    );
    let body = vec![b'x'; 300];
    let mut s = vec![0xda, 0x01, 0x2c];
    s.extend_from_slice(&body);
    assert_eq!(
        Doc::from_msgpack(&s)
            .unwrap()
            .root()
            .as_str()
            .unwrap()
            .len(),
        300
    );
    let mut s = vec![0xdb, 0x00, 0x00, 0x01, 0x00];
    s.extend_from_slice(&vec![b'y'; 256]);
    assert_eq!(
        Doc::from_msgpack(&s)
            .unwrap()
            .root()
            .as_str()
            .unwrap()
            .len(),
        256
    );
    // bin8/16/32
    for (header, n) in [
        (vec![0xc4, 2], 2usize),
        (vec![0xc5, 0x01, 0x00], 256),
        (vec![0xc6, 0x00, 0x00, 0x01, 0x00], 256),
    ] {
        let mut b = header;
        b.extend(std::iter::repeat_n(7u8, n));
        let d = Doc::from_msgpack(&b).unwrap();
        assert_eq!(d.root().tag(), ValueTag::Bin);
        assert_eq!(d.root().as_bytes().unwrap().len(), n);
    }
    // array16/array32, map16/map32
    let mut arr16 = vec![0xdc, 0x00, 0x10];
    for i in 0..16u8 {
        arr16.push(i);
    }
    assert_eq!(Doc::from_msgpack(&arr16).unwrap().root().len(), 16);
    let arr32 = vec![0xdd, 0x00, 0x00, 0x00, 0x02, 0x01, 0x02];
    assert_eq!(Doc::from_msgpack(&arr32).unwrap().root().len(), 2);
    let mut map16 = vec![0xde, 0x00, 0x10];
    for i in 0..16u8 {
        map16.extend_from_slice(&[0xa1, b'a' + i, i]);
    }
    assert_eq!(Doc::from_msgpack(&map16).unwrap().root().len(), 16);
    let map32 = vec![0xdf, 0x00, 0x00, 0x00, 0x01, 0xa1, b'k', 0xc3];
    assert_eq!(
        Doc::from_msgpack(&map32)
            .unwrap()
            .get_path("k")
            .unwrap()
            .as_bool(),
        Some(true)
    );
    // float64 negative zero and subnormal bits preserved.
    let mut f64_b = vec![0xcb];
    f64_b.extend_from_slice(&5e-324f64.to_bits().to_be_bytes());
    let d = Doc::from_msgpack(&f64_b).unwrap();
    assert_eq!(d.root().as_f64().unwrap().to_bits(), 5e-324f64.to_bits());
    assert_eq!(d.to_msgpack_vec().unwrap(), f64_b);
    // Float32 NaN converts to a Dec NaN.
    let d = Doc::from_msgpack(&[0xca, 0x7f, 0xc0, 0x00, 0x00]).unwrap();
    assert!(d.root().as_f64().unwrap().is_nan());
    // Empty str/bin/array/map.
    assert_eq!(
        Doc::from_msgpack(&[0xa0]).unwrap().root().as_str().unwrap(),
        ""
    );
    assert_eq!(
        Doc::from_msgpack(&[0xc4, 0x00])
            .unwrap()
            .root()
            .as_bytes()
            .unwrap(),
        b""
    );
    assert_eq!(Doc::from_msgpack(&[0x90]).unwrap().root().len(), 0);
    assert_eq!(Doc::from_msgpack(&[0x80]).unwrap().root().len(), 0);
}

#[test]
fn msgpack_minimal_encoding_headers() {
    let mut b = DocBuilder::new();
    b.int(127).unwrap();
    assert_eq!(b.finish().unwrap().to_msgpack_vec().unwrap(), [0x7f]);
    let mut b = DocBuilder::new();
    b.int(-32).unwrap();
    assert_eq!(b.finish().unwrap().to_msgpack_vec().unwrap(), [0xe0]);
    let mut b = DocBuilder::new();
    b.int(128).unwrap();
    assert_eq!(b.finish().unwrap().to_msgpack_vec().unwrap(), [0xcc, 0x80]);
    let mut b = DocBuilder::new();
    b.int(-33).unwrap();
    assert_eq!(b.finish().unwrap().to_msgpack_vec().unwrap(), [0xd0, 0xdf]);
    let mut b = DocBuilder::new();
    b.str(&"a".repeat(31)).unwrap();
    let out = b.finish().unwrap().to_msgpack_vec().unwrap();
    assert_eq!(out[0], 0xbf);
    let mut b = DocBuilder::new();
    b.str(&"a".repeat(32)).unwrap();
    let out = b.finish().unwrap().to_msgpack_vec().unwrap();
    assert_eq!(&out[..2], &[0xd9, 32]);
    let mut b = DocBuilder::new();
    b.bytes(&[1; 256]).unwrap();
    let out = b.finish().unwrap().to_msgpack_vec().unwrap();
    assert_eq!(&out[..3], &[0xc5, 0x01, 0x00]);
}
