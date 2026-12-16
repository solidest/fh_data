//! Minimal end-to-end example for `fh_data`.
//!
//! Run with: `cargo run --example basic`

use fh_data::{decode, DocBuilder, DocMut};

fn main() -> Result<(), fh_data::Error> {
    // 1. Build a document with the append-only builder.
    let mut b = DocBuilder::new();
    b.begin_object()?;
    b.key(b"device")?;
    b.str("sensor-1")?;
    b.key(b"values")?;
    b.begin_array()?;
    b.int(1)?;
    b.dec(2.5)?;
    b.end_array()?;
    b.end_object()?;
    let doc = b.finish()?;

    // 2. Encode to FhBin and decode zero-copy from the returned buffer.
    let bytes = doc.encode_fhbin()?;
    let decoded = decode(&bytes)?;
    assert_eq!(decoded.get_path("values[1]").unwrap().as_f64(), Some(2.5));
    decoded.validate_strict()?;

    // 3. Edit a copy using borrowed scalar helpers (no intermediate String).
    let mut m: DocMut = decoded.to_mut()?;
    m.insert_bool(0, b"online", true)?;
    m.insert_text(0, b"label", "indoor")?;
    {
        let root = m.as_doc().root();
        assert_eq!(root.get_key(b"online").unwrap().as_bool(), Some(true));
        assert_eq!(root.get_key(b"label").unwrap().as_str().unwrap(), "indoor");
    }
    m.as_doc().validate_strict()?;

    // 4. Freeze back into an immutable document and re-encode.
    let frozen = m.freeze();
    let bytes2 = frozen.encode_fhbin()?;
    let roundtrip = decode(&bytes2)?;
    assert_eq!(
        roundtrip
            .root()
            .get_key(b"label")
            .unwrap()
            .as_str()
            .unwrap(),
        "indoor"
    );

    println!("basic example ok: {} bytes", bytes2.len());
    Ok(())
}
