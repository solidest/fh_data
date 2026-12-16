#![no_main]

use fh_data::{decode, decode_with_limits, DecodeLimits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = decode(data) {
        doc.validate().expect("decode produced invalid structure");
        let encoded = doc.encode_fhbin().expect("valid doc must encode");
        let back = decode(&encoded).expect("encoded doc must decode");
        assert!(back == doc);
        assert_eq!(back.encode_fhbin().unwrap(), encoded);
        // Reuse path must produce identical bytes.
        let mut out = Vec::with_capacity(encoded.len() + 64);
        doc.encode_fhbin_into(&mut out).unwrap();
        assert_eq!(out, encoded);
        // Every node's subtree encoding must be independently decodable and valid.
        for node in doc.iter_nodes() {
            if let Ok(sub) = node.encode_fhbin() {
                let sub_doc = decode(&sub).expect("subtree encoding must decode");
                sub_doc.validate().expect("subtree doc invalid");
                assert_eq!(sub_doc.encode_fhbin().unwrap(), sub);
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
