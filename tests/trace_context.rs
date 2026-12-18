use fh_data::*;

#[test]
fn wire_layout_matches_fh_rpc_25_bytes() {
    // Fixed vector also mirrored in fh_rpc tests: 16B LE trace_id,
    // 8B LE span_id, 1B trace_flags.
    let ctx = TraceContext::from_raw(
        0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10,
        0x1112_1314_1516_1718,
        0x01,
    );
    let wire = ctx.encode();
    assert_eq!(TraceContext::LEN, 25);
    assert_eq!(TraceContext::WIRE_LEN, 25);
    assert_eq!(wire.len(), 25);
    assert_eq!(
        &wire[0..16],
        &[
            0x10, 0x0f, 0x0e, 0x0d, 0x0c, 0x0b, 0x0a, 0x09, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03,
            0x02, 0x01
        ]
    );
    assert_eq!(
        &wire[16..24],
        &[0x18, 0x17, 0x16, 0x15, 0x14, 0x13, 0x12, 0x11]
    );
    assert_eq!(wire[24], 0x01);
    assert_eq!(TraceContext::decode(&wire).unwrap(), ctx);
    assert!(ctx.is_sampled());
    assert!(!TraceContext::from_raw(1, 2, 0).is_sampled());

    assert_eq!(
        TraceContext::decode(&wire[..24]).unwrap_err().code(),
        ErrorCode::Truncated
    );
    assert_eq!(
        TraceContext::decode(&[0u8; 26]).unwrap_err().code(),
        ErrorCode::Truncated
    );
    assert_eq!(
        TraceContext::decode(&[]).unwrap_err().code(),
        ErrorCode::Truncated
    );
}

#[test]
fn hex_fields_and_random_helpers() {
    let ctx = TraceContext::new(0xabc, 0xdef, 1);
    assert_eq!(&ctx.trace_id_hex(), b"00000000000000000000000000000abc");
    assert_eq!(&ctx.span_id_hex(), b"0000000000000def");
    assert_eq!(
        &format_trace_id(u128::MAX),
        b"ffffffffffffffffffffffffffffffff"
    );
    assert_eq!(&format_span_id(0), b"0000000000000000");

    assert_eq!(TraceContext::new(0, 0, 0).trace_id, 1);
    assert_eq!(TraceContext::new(0, 0, 0).span_id, 1);
    let raw = TraceContext::from_raw(0, 0, 0);
    assert_eq!(raw.trace_id, 0);
    assert_eq!(raw.span_id, 0);
    assert_eq!(TraceContext::decode(&raw.encode()).unwrap(), raw);

    let root = TraceContext::random_root();
    assert_ne!(root.trace_id, 0);
    assert_ne!(root.span_id, 0);
    assert!(root.is_sampled());
    let child = root.child();
    assert_eq!(child.trace_id, root.trace_id);
    assert_eq!(child.trace_flags, root.trace_flags);
    assert_ne!(child.span_id, 0);
    assert_ne!(random_trace_id(), 0);
    assert_ne!(random_span_id(), 0);
}

#[test]
fn with_trace_context_works_with_shared_type() {
    let parent = TraceContext::new(7, 8, 1);
    let observed = with_trace_context(parent, || TraceContext::new(9, 10, 1));
    assert_eq!(observed.trace_id, 9);
    let out = with_trace_context(parent, || decode(&[0xff]).err().map(|e| e.code()));
    assert!(out.is_some());
}
