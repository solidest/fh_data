#![no_main]

use fh_data::Doc;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = Doc::from_json_slice(data) {
        doc.validate().expect("JSON parser produced invalid structure");
        doc.validate_strict()
            .expect("JSON parser produced invalid UTF-8");
        let encoded = doc
            .to_json_vec()
            .expect("JSON-representable document must encode");
        let back = Doc::from_json_slice(&encoded).expect("encoded JSON must parse");
        assert!(back == doc);
        assert_eq!(back.to_json_vec().unwrap(), encoded);
        let mut sink = Vec::new();
        doc.write_json(&mut sink).unwrap();
        assert_eq!(sink, encoded);
    }
    if let Ok(text) = core::str::from_utf8(data) {
        if let Ok(doc) = Doc::from_json(text) {
            doc.validate().expect("JSON parser produced invalid structure");
            let _ = doc.to_json_string();
        }
        if let Ok(doc) = Doc::from_json_owned(text.to_owned()) {
            doc.validate().expect("owned JSON parser produced invalid structure");
            doc.validate_strict()
                .expect("owned JSON parser produced invalid UTF-8");
        }
    }
});
