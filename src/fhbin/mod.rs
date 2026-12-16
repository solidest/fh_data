mod decode;
mod encode;
mod varint;

use crate::doc::{Doc, Store, View};
use crate::error::Result;
use crate::node::NodeId;

pub(crate) use encode::encode_into;
pub(crate) fn encode_new(view: View<'_>, root: NodeId) -> Result<Vec<u8>> {
    encode::encode_new(view, root)
}

/// Decodes a FhBin document borrowing the input buffer (zero-copy).
pub fn decode(input: &[u8]) -> Result<Doc<'_>> {
    let (nodes, keys) = decode::decode_into(input)?;
    Ok(Doc {
        store: Store {
            nodes,
            keys,
            owned: Vec::new(),
            borrowed: input,
            aux: Vec::new(),
        },
    })
}

/// Decodes a FhBin document, taking ownership of the input buffer.
pub fn decode_owned(input: Vec<u8>) -> Result<Doc<'static>> {
    let (nodes, keys) = decode::decode_into(&input)?;
    Ok(Doc {
        store: Store {
            nodes,
            keys,
            owned: input,
            borrowed: &[],
            aux: Vec::new(),
        },
    })
}

/// Encodes a document to FhBin bytes.
pub fn encode(doc: &Doc<'_>) -> Result<Vec<u8>> {
    doc.encode_fhbin()
}
