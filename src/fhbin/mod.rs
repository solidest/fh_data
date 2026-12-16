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

/// Optional resource limits for decoding untrusted input.
///
/// `max_alloc_bytes` bounds the peak logical capacity (in bytes) of the
/// decoder's node/key tables plus wide-object validation scratch. `usize::MAX`
/// disables a limit. `decode` uses `DecodeLimits::unlimited()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    pub max_nodes: usize,
    pub max_keys: usize,
    pub max_alloc_bytes: usize,
}

impl DecodeLimits {
    /// No limits (same behavior as [`decode`]).
    pub const fn unlimited() -> Self {
        DecodeLimits {
            max_nodes: usize::MAX,
            max_keys: usize::MAX,
            max_alloc_bytes: usize::MAX,
        }
    }

    #[inline]
    pub(crate) const fn is_unlimited(&self) -> bool {
        self.max_nodes == usize::MAX
            && self.max_keys == usize::MAX
            && self.max_alloc_bytes == usize::MAX
    }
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

/// Decodes a FhBin document with explicit resource limits (zero-copy).
pub fn decode_with_limits(input: &[u8], limits: DecodeLimits) -> Result<Doc<'_>> {
    let (nodes, keys) = decode::decode_into_limits(input, limits)?;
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

/// Decodes an owned FhBin input with explicit resource limits.
pub fn decode_owned_with_limits(input: Vec<u8>, limits: DecodeLimits) -> Result<Doc<'static>> {
    let (nodes, keys) = decode::decode_into_limits(&input, limits)?;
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
