#![no_main]

use fh_data::{decode, DocMut, Value};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() < 5 {
        return;
    }
    let mut m = DocMut::empty_object();
    let mut pos = 0usize;
    while pos + 2 < data.len() {
        let op = data[pos] % 6;
        pos += 1;
        let klen = (data[pos] as usize) % 8;
        pos += 1;
        let key_end = (pos + klen).min(data.len());
        let key = &data[pos..key_end];
        pos = key_end;
        let vlen = if pos < data.len() { (data[pos] as usize) % 8 } else { 0 };
        if pos < data.len() {
            pos += 1;
        }
        let val_end = (pos + vlen).min(data.len());
        let val = &data[pos..val_end];
        pos = val_end;
        match op {
            0 => {
                let _ = m.insert(0, key, Value::Bytes(val.to_vec()));
            }
            1 => {
                let _ = m.insert_new(0, key, Value::Bytes(val.to_vec()));
            }
            2 => {
                let _ = m.remove_key(0, key);
            }
            3 => {
                let _ = m.take_key(0, key);
            }
            4 => {
                let _ = m.insert(0, key, Value::Int(val.first().copied().unwrap_or(0) as i64));
            }
            _ => {
                let _ = m.insert_text(0, key, core::str::from_utf8(val).unwrap_or("x"));
            }
        }
        m.as_doc()
            .validate()
            .expect("DocMut edit sequence broke invariants");
    }
    let frozen = m.freeze();
    frozen.validate().expect("freeze broke invariants");
    let bytes = frozen.encode_fhbin().expect("frozen doc must encode");
    let back = decode(&bytes).expect("encoded frozen doc must decode");
    assert!(back == frozen);
});
