#![no_main]

use fh_data::Doc;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = Doc::from_msgpack(data) {
        doc.validate()
            .expect("MessagePack parser produced invalid structure");
        let encoded = doc
            .to_msgpack_vec()
            .expect("MessagePack document must encode");
        let back = Doc::from_msgpack(&encoded).expect("encoded MessagePack must parse");
        assert!(back == doc);
        assert_eq!(back.to_msgpack_vec().unwrap(), encoded);
        let mut sink = Vec::new();
        doc.write_msgpack(&mut sink).unwrap();
        assert_eq!(sink, encoded);
    }
    if let Ok(doc) = Doc::from_msgpack_owned(data.to_vec()) {
        doc.validate()
            .expect("owned MessagePack parser produced invalid structure");
    }
});
