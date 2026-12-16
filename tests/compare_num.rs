mod common;

use common::*;
use fh_data::*;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn hash_of<T: Hash>(v: &T) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

fn object_doc(entries: &[(&str, i64)]) -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    for (k, v) in entries {
        b.key(k.as_bytes()).unwrap();
        b.int(*v).unwrap();
    }
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn scalar_doc(build: impl FnOnce(&mut DocBuilder<'static>)) -> Doc<'static> {
    let mut b = DocBuilder::new();
    build(&mut b);
    b.finish().unwrap()
}

#[test]
fn ac07_equality_semantics() {
    let a = object_doc(&[("x", 1), ("y", 2)]);
    let b = object_doc(&[("y", 2), ("x", 1)]);
    assert!(a == b);
    assert!(!a.eq_ordered(&b));

    let c = object_doc(&[("x", 1), ("y", 2)]);
    assert!(a.eq_ordered(&c));
    assert_eq!(a.root(), c.root());
    assert!(!a.eq_ordered(&object_doc(&[("x", 1), ("y", 3)])));

    // Nested objects are order-insensitive by default.
    let n1 = {
        let mut bd = DocBuilder::new();
        bd.begin_array().unwrap();
        bd.begin_object().unwrap();
        bd.key(b"a").unwrap();
        bd.int(1).unwrap();
        bd.key(b"b").unwrap();
        bd.int(2).unwrap();
        bd.end_object().unwrap();
        bd.end_array().unwrap();
        bd.finish().unwrap()
    };
    let n2 = {
        let mut bd = DocBuilder::new();
        bd.begin_array().unwrap();
        bd.begin_object().unwrap();
        bd.key(b"b").unwrap();
        bd.int(2).unwrap();
        bd.key(b"a").unwrap();
        bd.int(1).unwrap();
        bd.end_object().unwrap();
        bd.end_array().unwrap();
        bd.finish().unwrap()
    };
    assert!(n1 == n2);
    assert!(!n1.eq_ordered(&n2));

    // Array order is sensitive.
    let arr1 = scalar_doc(|b| {
        b.begin_array().unwrap();
        b.int(1).unwrap();
        b.int(2).unwrap();
        b.end_array().unwrap();
    });
    let arr2 = scalar_doc(|b| {
        b.begin_array().unwrap();
        b.int(2).unwrap();
        b.int(1).unwrap();
        b.end_array().unwrap();
    });
    assert!(arr1 != arr2);

    // Type mismatches never equal.
    let int_doc = scalar_doc(|b| {
        b.int(1).unwrap();
    });
    let dec_doc = scalar_doc(|b| {
        b.dec(1.0).unwrap();
    });
    let bool_doc = scalar_doc(|b| {
        b.bool(true).unwrap();
    });
    let null_doc = scalar_doc(|b| {
        b.null().unwrap();
    });
    assert!(int_doc != dec_doc);
    assert!(bool_doc != null_doc);
    assert!(int_doc.root() != dec_doc.root());

    let text_doc = scalar_doc(|b| {
        b.str("ab").unwrap();
    });
    let bin_doc = scalar_doc(|b| {
        b.bytes(b"ab").unwrap();
    });
    assert!(text_doc != bin_doc);
    assert!(text_doc.root() != bin_doc.root());

    // Size/content distinctions for arrays and objects.
    assert!(object_doc(&[("x", 1)]) != object_doc(&[("x", 1), ("y", 2)]));
    assert!(object_doc(&[("x", 1)]) != object_doc(&[("z", 1)]));

    // Dec exact comparison: -0.0 == +0.0, NaN == NaN, no tolerance.
    let d_neg_zero = scalar_doc(|b| {
        b.dec(-0.0).unwrap();
    });
    let d_pos_zero = scalar_doc(|b| {
        b.dec(0.0).unwrap();
    });
    assert!(d_neg_zero.root() == d_pos_zero.root());
    let nan1 = scalar_doc(|b| {
        b.dec(f64::from_bits(0x7ff8_0000_0000_0001)).unwrap();
    });
    let nan2 = scalar_doc(|b| {
        b.dec(f64::from_bits(0xfff8_0000_0000_0002)).unwrap();
    });
    assert!(nan1.root() == nan2.root());
    let near = scalar_doc(|b| {
        b.dec(1.0 + f64::EPSILON).unwrap();
    });
    let one = scalar_doc(|b| {
        b.dec(1.0).unwrap();
    });
    assert!(near.root() != one.root());
}

#[test]
fn ac07_hash_consistent_with_equality() {
    let a = object_doc(&[("x", 1), ("y", 2)]);
    let b = object_doc(&[("y", 2), ("x", 1)]);
    assert_eq!(hash_of(&a), hash_of(&b));
    assert_eq!(hash_of(&a.root()), hash_of(&b.root()));

    let neg_zero = scalar_doc(|b| {
        b.dec(-0.0).unwrap();
    });
    let pos_zero = scalar_doc(|b| {
        b.dec(0.0).unwrap();
    });
    assert_eq!(hash_of(&neg_zero.root()), hash_of(&pos_zero.root()));
    assert_eq!(hash_of(&neg_zero), hash_of(&pos_zero));

    let nan1 = scalar_doc(|b| {
        b.dec(f64::from_bits(0x7ff8_0000_0000_0001)).unwrap();
    });
    let nan2 = scalar_doc(|b| {
        b.dec(f64::from_bits(0xfff8_0000_0000_0002)).unwrap();
    });
    assert_eq!(hash_of(&nan1.root()), hash_of(&nan2.root()));

    let one = scalar_doc(|b| {
        b.int(1).unwrap();
    });
    let two = scalar_doc(|b| {
        b.int(2).unwrap();
    });
    assert_ne!(hash_of(&one.root()), hash_of(&two.root()));

    let text = scalar_doc(|b| {
        b.str("ab").unwrap();
    });
    let bin = scalar_doc(|b| {
        b.bytes(b"ab").unwrap();
    });
    assert_ne!(hash_of(&text.root()), hash_of(&bin.root()));

    // Hash of a doc equals hash of its root view.
    assert_eq!(hash_of(&a), hash_of(&a.root()));

    // Nested equal docs hash equal.
    let bytes = sample_doc().encode_fhbin().unwrap();
    let d1 = decode(&bytes).unwrap();
    let d2 = decode(&bytes).unwrap();
    assert_eq!(hash_of(&d1), hash_of(&d2));
    assert_eq!(hash_of(&d1.root()), hash_of(&d2.root()));
}

#[test]
fn ac07_numeric_parse_i64() {
    assert_eq!(parse_i64("0").unwrap(), 0);
    assert_eq!(parse_i64("-0").unwrap(), 0);
    assert_eq!(parse_i64("+42").unwrap(), 42);
    assert_eq!(parse_i64("9223372036854775807").unwrap(), i64::MAX);
    assert_eq!(parse_i64("-9223372036854775808").unwrap(), i64::MIN);
    assert_eq!(parse_i64_bytes(b"000123").unwrap(), 123);

    assert_eq!(
        parse_i64("9223372036854775808").unwrap_err().code(),
        ErrorCode::ParseIntOverflow
    );
    assert_eq!(
        parse_i64("-9223372036854775809").unwrap_err().code(),
        ErrorCode::ParseIntOverflow
    );
    assert_eq!(
        parse_i64("999999999999999999999999").unwrap_err().code(),
        ErrorCode::ParseIntOverflow
    );
    assert!(parse_i64("").is_err());
    assert!(parse_i64("-").is_err());
    assert!(parse_i64("+").is_err());
    assert!(parse_i64("12x").is_err());
    assert!(parse_i64(" 1").is_err());
    assert!(parse_i64("1 ").is_err());
    assert!(parse_i64_bytes(&[0xff]).is_err());
    assert_eq!(format_i64(i64::MIN), "-9223372036854775808");
    assert_eq!(format_i64(123), "123");
}

#[test]
fn ac07_numeric_parse_format_f64() {
    assert_eq!(parse_f64("0").unwrap(), 0.0);
    let neg0 = parse_f64("-0.0").unwrap();
    assert_eq!(neg0.to_bits(), (-0.0f64).to_bits());
    assert_eq!(parse_f64("3.5").unwrap(), 3.5);
    assert_eq!(parse_f64_bytes(b"1.25").unwrap(), 1.25);
    let neg = parse_f64("-2.5e-3").unwrap();
    assert_eq!(neg, -0.0025);

    // Non-finite results and underflow-to-zero with nonzero significand rejected.
    for bad in [
        "1e999",
        "-1e999",
        "1e-400",
        "-1e-400",
        "5e-324000",
        "NaN",
        "nan",
        "inf",
        "-inf",
        "+inf",
        "Infinity",
        "-Infinity",
    ] {
        assert_eq!(
            parse_f64(bad).unwrap_err().code(),
            ErrorCode::NumberOutOfRange,
            "input {bad:?}"
        );
    }
    // Valid zero significands do not count as underflow.
    assert_eq!(parse_f64("0e-400").unwrap(), 0.0);
    let neg0 = parse_f64("-0e-400").unwrap();
    assert_eq!(neg0.to_bits(), (-0.0f64).to_bits());
    // Smallest subnormal survives.
    let smallest = parse_f64("5e-324").unwrap();
    assert_eq!(smallest.to_bits(), 1);

    for bad in ["", "abc", "1.2.3", " 1.0", "1.0 ", "1e", "0x1p0"] {
        assert!(parse_f64(bad).is_err(), "input {bad:?}");
    }

    // Shortest round-trip formatting for finite values.
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.1,
        1.0 / 3.0,
        std::f64::consts::PI,
        f64::MAX,
        f64::MIN,
        f64::MIN_POSITIVE,
        5e-324,
        1e-300,
        1e300,
        123456789.125,
        -987654321.0625,
    ];
    for v in values {
        let s = format_f64(v);
        let back = parse_f64(&s).unwrap();
        assert_eq!(back.to_bits(), v.to_bits(), "format {s:?} for {v:?}");
        let mut out = String::new();
        write_f64(v, &mut out).unwrap();
        assert_eq!(out, s);
    }

    assert_eq!(format_f64(1.0), "1");
    assert_eq!(format_f64(0.1), "0.1");
    assert_eq!(format_f64(1e300), "1e300");
    assert_eq!(format_f64(1e-300), "1e-300");
    assert_eq!(format_f64(-0.0), "-0");
    assert_eq!(format_f64(f64::NAN), "NaN");
    assert_eq!(format_f64(f64::INFINITY), "inf");
    assert_eq!(format_f64(f64::NEG_INFINITY), "-inf");
    let s = format_f64(-0.0);
    assert!(s.starts_with('-'), "negative zero sign lost: {s:?}");
}

#[test]
fn ac07_error_is_lightweight_and_reusable() {
    let e = Error::new(ErrorCode::InvalidHeader, 12);
    assert_eq!(e.code(), ErrorCode::InvalidHeader);
    assert_eq!(e.position(), Some(12));
    let copy = e;
    assert_eq!(copy, e);
    assert!(std::mem::size_of::<Error>() <= 16);
    let e2 = Error::new(ErrorCode::InvalidStructure, 0);
    assert_eq!(e2.position(), Some(0));
    let msg = format!("{e}");
    assert!(!msg.is_empty());
    let _: &dyn std::error::Error = &e;

    let no_pos = Error::simple(ErrorCode::DepthLimit);
    assert_eq!(no_pos.position(), None);
    assert_eq!(no_pos.code(), ErrorCode::DepthLimit);
}

#[test]
fn ac04_subtree_encoding() {
    let doc = sample_doc();
    let obj = doc.root().get_key(b"obj").unwrap();
    let bytes = obj.encode_fhbin().unwrap();
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.root(), obj);
    decoded.validate().unwrap();

    // Same as encoding the node by its id.
    let bytes2 = doc.encode_node_fhbin(obj.id()).unwrap();
    assert_eq!(bytes, bytes2);

    let idnode = doc.root().get_key(b"id").unwrap();
    let scalar_bytes = idnode.encode_fhbin().unwrap();
    assert_eq!(decode(&scalar_bytes).unwrap().root().as_i64(), Some(42));

    let mut out = b"junk".to_vec();
    obj.encode_fhbin_into(&mut out).unwrap();
    assert_eq!(out, bytes);
}
