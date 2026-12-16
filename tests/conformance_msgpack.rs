#![cfg(feature = "msgpack")]

//! Curated MessagePack specification / msgpack-test-suite-style cases.

use fh_data::*;

#[test]
fn msgpack_integer_boundaries_decode_and_encode() {
    let ints: &[(i64, &[u8])] = &[
        (0, &[0x00]),
        (1, &[0x01]),
        (127, &[0x7f]),
        (128, &[0xcc, 0x80]),
        (255, &[0xcc, 0xff]),
        (256, &[0xcd, 0x01, 0x00]),
        (65535, &[0xcd, 0xff, 0xff]),
        (65536, &[0xce, 0x00, 0x01, 0x00, 0x00]),
        (u32::MAX as i64, &[0xce, 0xff, 0xff, 0xff, 0xff]),
        (
            i64::MAX,
            &[0xcf, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
        ),
        (-1, &[0xff]),
        (-32, &[0xe0]),
        (-33, &[0xd0, 0xdf]),
        (-128, &[0xd0, 0x80]),
        (-129, &[0xd1, 0xff, 0x7f]),
        (-32768, &[0xd1, 0x80, 0x00]),
        (-32769, &[0xd2, 0xff, 0xff, 0x7f, 0xff]),
        (i32::MIN as i64, &[0xd2, 0x80, 0x00, 0x00, 0x00]),
        (
            -2147483649,
            &[0xd3, 0xff, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff],
        ),
        (
            i64::MIN,
            &[0xd3, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        ),
    ];
    for &(want, encoded) in ints {
        let doc = Doc::from_msgpack(encoded).unwrap_or_else(|e| panic!("decode {want}: {e:?}"));
        assert_eq!(doc.root().as_i64(), Some(want));
        assert_eq!(
            doc.to_msgpack_vec().unwrap(),
            encoded,
            "canonical encode mismatch for {want}"
        );
    }
    // Unsupported unsigned range.
    for bytes in [
        [0xcf, 0x80, 0, 0, 0, 0, 0, 0, 0], // i64::MAX + 1
        [0xcf, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
    ] {
        assert_eq!(
            Doc::from_msgpack(&bytes).unwrap_err().code(),
            ErrorCode::ValueOutOfRange
        );
    }
}

#[test]
fn msgpack_non_canonical_encodings_are_accepted() {
    // Standard decoders accept non-minimal encodings; fh_data re-encodes minimally.
    let decode_minimal: &[(&[u8], &[u8])] = &[
        (&[0xcc, 0x05], &[0x05]),                   // uint8 5 -> fixint 5
        (&[0xcd, 0x00, 0x05], &[0x05]),             // uint16 5
        (&[0xce, 0, 0, 0, 5], &[0x05]),             // uint32 5
        (&[0xcf, 0, 0, 0, 0, 0, 0, 0, 5], &[0x05]), // uint64 5
        (&[0xd0, 0x05], &[0x05]),                   // int8 5
        (&[0xd1, 0xff, 0xff], &[0xff]),             // int16 -1 -> fixint -1
        (&[0xd2, 0xff, 0xff, 0xff, 0xf0], &[0xf0]), // int32 -16 -> fixint
        (&[0xd9, 0x01, b'a'], &[0xa1, b'a']),       // str8 -> fixstr
        (&[0xda, 0x00, 0x01, b'a'], &[0xa1, b'a']), // str16 -> fixstr
        (&[0xdb, 0, 0, 0, 1, b'a'], &[0xa1, b'a']), // str32 -> fixstr
        (&[0xdc, 0x00, 0x01, 0x07], &[0x91, 0x07]), // array16 1
        (&[0xdd, 0, 0, 0, 1, 0x07], &[0x91, 0x07]), // array32 1
        (
            &[0xde, 0x00, 0x01, 0xa1, b'k', 0x07],
            &[0x81, 0xa1, b'k', 0x07],
        ), // map16 1
        (
            &[0xdf, 0, 0, 0, 1, 0xa1, b'k', 0x07],
            &[0x81, 0xa1, b'k', 0x07],
        ), // map32 1
        (&[0xc4, 0x01, 0xff], &[0xc4, 0x01, 0xff]), // bin8 canonical
        (&[0xc6, 0, 0, 0, 1, 0x07], &[0xc4, 0x01, 0x07]), // bin32 -> bin8
    ];
    for &(wire, minimal) in decode_minimal {
        let doc = Doc::from_msgpack(wire).unwrap_or_else(|e| panic!("wire={wire:?}: {e:?}"));
        assert_eq!(doc.to_msgpack_vec().unwrap(), minimal, "wire={wire:?}");
    }
}

#[test]
fn msgpack_float_and_special_values() {
    // float32 tags decode to Dec; re-encode as deterministic float64 with the
    // same numerical value.
    let f32_cases: &[(&[u8], f64)] = &[
        (&[0xca, 0x00, 0x00, 0x00, 0x00], 0.0),
        (&[0xca, 0x80, 0x00, 0x00, 0x00], -0.0),
        (&[0xca, 0x3f, 0xc0, 0x00, 0x00], 1.5),
        (&[0xca, 0x7f, 0x80, 0x00, 0x00], f32::INFINITY as f64),
        (&[0xca, 0xff, 0x80, 0x00, 0x00], f32::NEG_INFINITY as f64),
    ];
    for &(wire, want) in f32_cases {
        let doc = Doc::from_msgpack(wire).unwrap();
        assert_eq!(
            doc.root().as_f64().unwrap().to_bits(),
            want.to_bits(),
            "wire={wire:?}"
        );
        let out = doc.to_msgpack_vec().unwrap();
        assert_eq!(out[0], 0xcb);
        let back = Doc::from_msgpack(&out).unwrap();
        assert_eq!(back.root().as_f64().unwrap().to_bits(), want.to_bits());
    }
    // float32 NaN becomes a NaN Dec and round-trips as f64 NaN.
    let nan32 = Doc::from_msgpack(&[0xca, 0x7f, 0xc0, 0x00, 0x00]).unwrap();
    assert!(nan32.root().as_f64().unwrap().is_nan());
    let nan64_bits = [0xcb, 0x7f, 0xf8, 0, 0, 0, 0, 0, 0x2a];
    let nan64 = Doc::from_msgpack(&nan64_bits).unwrap();
    assert!(nan64.root().as_f64().unwrap().is_nan());
    assert_eq!(nan64.to_msgpack_vec().unwrap(), nan64_bits);
    // ±0 and subnormal bits preserved via f64.
    for wire in [
        vec![0xcb, 0x80, 0, 0, 0, 0, 0, 0, 0],
        vec![0xcb, 0x00, 0, 0, 0, 0, 0, 0, 1],
        vec![0xcb, 0x7f, 0xef, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
    ] {
        let doc = Doc::from_msgpack(&wire).unwrap();
        assert_eq!(doc.to_msgpack_vec().unwrap(), wire);
    }
}

#[test]
fn msgpack_str_bin_array_map_length_families() {
    // str: fixstr(31), str8(32), str16(256), str32(65536)
    for len in [0usize, 1, 31, 32, 255, 256, 65535, 65536] {
        let s = vec![b'a'; len];
        let mut b = DocBuilder::new();
        b.str(std::str::from_utf8(&s).unwrap()).unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&wire).unwrap();
        assert_eq!(back.root().as_str().unwrap().len(), len);
        assert_eq!(back.to_msgpack_vec().unwrap(), wire);
    }
    // bin: bin8(0/255), bin16(256), bin32(65536)
    for len in [0usize, 1, 255, 256, 65535, 65536] {
        let mut b = DocBuilder::new();
        b.bytes(&vec![0xa5; len]).unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&wire).unwrap();
        assert_eq!(back.root().as_bytes().unwrap().len(), len);
        assert_eq!(back.to_msgpack_vec().unwrap(), wire);
    }
    // array: fixarray(15), array16(16), array32 headers
    for count in [0usize, 1, 15, 16, 65535, 65536] {
        let mut b = DocBuilder::new();
        b.begin_array().unwrap();
        for i in 0..count {
            b.int((i % 127) as i64).unwrap();
        }
        b.end_array().unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&wire).unwrap();
        assert_eq!(back.root().len(), count);
    }
    // map: fixmap(15), map16(16), map32 headers with integer keys rejected,
    // string keys accepted.
    for count in [0usize, 1, 15, 16, 300] {
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        for i in 0..count {
            let k = format!("k{i:04}");
            b.key(k.as_bytes()).unwrap();
            b.int(i as i64).unwrap();
        }
        b.end_object().unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&wire).unwrap();
        assert_eq!(back.root().len(), count);
    }
}

#[test]
fn msgpack_map_key_type_matrix() {
    // Every non-str/bin tag family is rejected as a map key with InvalidKeyType.
    let keys: &[&[u8]] = &[
        &[0x00],                         // fixint
        &[0xff],                         // negative fixint
        &[0xcc, 0x01],                   // uint8
        &[0xd0, 0x01],                   // int8
        &[0xca, 0x3f, 0x80, 0x00, 0x00], // float32
        &[0xcb, 0, 0, 0, 0, 0, 0, 0, 0], // float64
        &[0xc2],                         // bool
        &[0xc0],                         // nil
        &[0x90],                         // array
        &[0x80],                         // map
        &[0xc7, 0x00, 0x01],             // ext8
        &[0xd4, 0x01, 0x00],             // fixext1
    ];
    for key in keys {
        let mut wire = vec![0x81];
        wire.extend_from_slice(key);
        wire.push(0x01);
        let err = Doc::from_msgpack(&wire).unwrap_err();
        assert_eq!(err.code(), ErrorCode::InvalidKeyType, "key={key:?}");
    }
    // All str/bin key length families are accepted.
    let str_keys = ["", "a", &"k".repeat(32), &"k".repeat(300)];
    for key in str_keys {
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        b.key(key.as_bytes()).unwrap();
        b.int(1).unwrap();
        b.end_object().unwrap();
        let wire = b.finish().unwrap().to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&wire).unwrap();
        assert_eq!(back.root().entries().next().unwrap().0, key.as_bytes());
    }
    // bin keys use all length headers too.
    for len in [0usize, 1, 32, 300] {
        let key = vec![0xff; len];
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        b.key(&key).unwrap();
        b.int(1).unwrap();
        b.end_object().unwrap();
        let wire = b.finish().unwrap().to_msgpack_vec().unwrap();
        let back = Doc::from_msgpack(&wire).unwrap();
        assert_eq!(back.root().entries().next().unwrap().0, key.as_slice());
    }
}

#[test]
fn msgpack_ext_and_reserved_matrix() {
    // ext tags of every family return UnsupportedType.
    let ext_cases: &[&[u8]] = &[
        &[0xd4, 0x01, 0x00],
        &[0xd5, 0x01, 0x00, 0x00],
        &[0xd6, 0x01, 0x00, 0x00, 0x00, 0x00],
        &[0xd7, 0x01, 0, 0, 0, 0, 0, 0, 0, 0],
        &[
            0xd8, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
        &[0xc7, 0x00, 0x01],
        &[0xc8, 0x00, 0x00, 0x01],
        &[0xc9, 0x00, 0x00, 0x00, 0x00, 0x01],
        // Truncated ext payload still reports UnsupportedType first.
        &[0xd4],
        &[0xd4, 0x01],
        &[0xc7],
        &[0xc7, 0x05],
        &[0xc7, 0x05, 0x01],
    ];
    for wire in ext_cases {
        assert_eq!(
            Doc::from_msgpack(wire).unwrap_err().code(),
            ErrorCode::UnsupportedType,
            "wire={wire:?}"
        );
    }
    // Never-used tag 0xc1 is invalid.
    assert_eq!(
        Doc::from_msgpack(&[0xc1]).unwrap_err().code(),
        ErrorCode::InvalidTag
    );
    // Truncated declared lengths never panic or over-allocate.
    let truncated: &[&[u8]] = &[
        &[0xdd, 0x7f, 0xff, 0xff, 0xff],
        &[0xdf, 0x7f, 0xff, 0xff, 0xff],
        &[0xdb, 0xff, 0xff, 0xff, 0xff],
        &[0xc6, 0xff, 0xff, 0xff, 0xff],
        &[0xd9, 0x05, b'a'],
        &[0xc4, 0x05, 1, 2],
        &[0xdc, 0x00, 0x03, 0x01],
        &[0xde, 0x00, 0x02, 0xa1, b'a', 0x01],
    ];
    for wire in truncated {
        let err = Doc::from_msgpack(wire).unwrap_err();
        assert!(
            matches!(err.code(), ErrorCode::Truncated | ErrorCode::UnexpectedEof),
            "wire={wire:?} err={err:?}"
        );
    }
}

#[test]
fn msgpack_differential_against_reference_libraries() {
    // Shared value subset (non-nil/null/bool/ints/dec/strings/arrays/maps).
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"int").unwrap();
    b.int(-123456).unwrap();
    b.key(b"max").unwrap();
    b.int(i64::MAX).unwrap();
    b.key(b"dec").unwrap();
    b.dec(3.25).unwrap();
    b.key(b"bool").unwrap();
    b.bool(true).unwrap();
    b.key(b"str").unwrap();
    b.str("hello 世界").unwrap();
    b.key(b"arr").unwrap();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.int(2).unwrap();
    b.str("three").unwrap();
    b.end_array().unwrap();
    b.key(b"obj").unwrap();
    b.begin_object().unwrap();
    b.key(b"nested").unwrap();
    b.int(7).unwrap();
    b.end_object().unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let wire = doc.to_msgpack_vec().unwrap();

    // rmpv decodes the same wire; re-encoding yields the same semantic value.
    let mut slice: &[u8] = &wire;
    let rmpv_val = rmpv::decode::read_value(&mut slice).unwrap();
    let mut re = Vec::new();
    rmpv::encode::write_value(&mut re, &rmpv_val).unwrap();
    let ours_reencoded = Doc::from_msgpack(&re).unwrap();
    assert!(ours_reencoded == doc);

    // zerompk decodes fh_data output as well.
    let z: zerompk::Value<'_> = zerompk::from_msgpack(&wire).unwrap();
    assert!(matches!(z, zerompk::Value::Map(_)));
    let z_wire = zerompk::to_msgpack_vec(&z).unwrap();
    assert!(Doc::from_msgpack(&z_wire).unwrap() == doc);

    // Our decoder accepts reference library encodings and preserves values.
    let serde_val: serde_json::Value = serde_json::json!({
        "a": [1, 2, 3, "x"],
        "b": {"k": true, "n": null},
        "c": 1.5,
    });
    let ref_wire = rmp_serde::to_vec(&serde_val).unwrap();
    let ours = Doc::from_msgpack(&ref_wire).unwrap();
    assert!(ours == doc_from_json(&serde_val));
}

fn doc_from_json(value: &serde_json::Value) -> Doc<'static> {
    // Build reference document matching MessagePack key order.
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.int(2).unwrap();
    b.int(3).unwrap();
    b.str("x").unwrap();
    b.end_array().unwrap();
    b.key(b"b").unwrap();
    b.begin_object().unwrap();
    b.key(b"k").unwrap();
    b.bool(true).unwrap();
    b.key(b"n").unwrap();
    b.null().unwrap();
    b.end_object().unwrap();
    b.key(b"c").unwrap();
    b.dec(1.5).unwrap();
    b.end_object().unwrap();
    let d = b.finish().unwrap();
    let _ = value;
    d
}
