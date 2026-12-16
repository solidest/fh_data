#![no_main]

use fh_data::{decode, decode_with_limits, DecodeLimits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = decode(data) {
        doc.validate().expect("decode produced invalid structure");
        let _ = doc.validate_strict();
        let _ = doc.to_mut();
        if let Ok(encoded) = doc.encode_fhbin() {
            let decoded = decode(&encoded).expect("re-encoded document must decode");
            assert!(decoded == doc);
            assert_eq!(decoded.encode_fhbin().unwrap(), encoded);
        }
    }
    let limits = DecodeLimits {
        max_nodes: 64,
        max_keys: 64,
        max_alloc_bytes: 4096,
    };
    if let Ok(doc) = decode_with_limits(data, limits) {
        doc.validate().expect("limited decode produced invalid structure");
    }
});
