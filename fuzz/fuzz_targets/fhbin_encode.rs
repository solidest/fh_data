#![no_main]

use fh_data::{decode, decode_with_limits, DecodeLimits, ErrorCode};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = decode(data) {
        doc.validate().expect("decode produced invalid structure");
        // Text/keys may be intentionally unvalidated after FhBin decode; the
        // encoder validates UTF-8 lazily and must reject with InvalidUtf8.
        match doc.encode_fhbin() {
            Ok(encoded) => {
                let back = decode(&encoded).expect("encoded doc must decode");
                assert!(back == doc);
                assert_eq!(back.encode_fhbin().unwrap(), encoded);
                let mut out = Vec::with_capacity(encoded.len() + 64);
                doc.encode_fhbin_into(&mut out).unwrap();
                assert_eq!(out, encoded);
            }
            Err(e) => assert_eq!(e.code(), ErrorCode::InvalidUtf8),
        }
        for node in doc.iter_nodes() {
            match node.encode_fhbin() {
                Ok(sub) => {
                    let sub_doc = decode(&sub).expect("subtree encoding must decode");
                    sub_doc.validate().expect("subtree doc invalid");
                    if let Ok(re) = sub_doc.encode_fhbin() {
                        assert_eq!(re, sub);
                    }
                }
                Err(e) => {
                    assert_eq!(e.code(), ErrorCode::InvalidUtf8, "subtree encode failed: {e:?}");
                }
            }
        }
    }
    let limits = DecodeLimits {
        max_nodes: 32,
        max_keys: 32,
        max_alloc_bytes: 2048,
    };
    if let Ok(doc) = decode_with_limits(data, limits) {
        doc.validate().expect("limited decode produced invalid structure");
        let _ = doc.encode_fhbin();
    }
});
