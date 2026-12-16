#![no_main]

use fh_data::Doc;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = core::str::from_utf8(data) {
        if let Ok(doc) = Doc::from_toml(text) {
            doc.validate().expect("TOML parser produced invalid structure");
            doc.validate_strict()
                .expect("TOML parser produced invalid UTF-8");
            match doc.to_toml_string() {
                Ok(encoded) => {
                    let back = Doc::from_toml(&encoded).expect("encoded TOML must parse back");
                    assert!(back == doc);
                    assert_eq!(back.to_toml_string().unwrap(), encoded);
                }
                // Nested inline tables inside arrays have no table-array form.
                Err(e) => assert_eq!(e.code(), fh_data::ErrorCode::UnsupportedValue),
            }
        }
    }
});
