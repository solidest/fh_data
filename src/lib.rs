//! `fh_data` — a high-performance flat-DOM document tree library with the
//! custom compact binary format **FhBin**.

#[cfg(target_endian = "big")]
compile_error!("fh_data requires a little-endian target");

mod builder;
mod doc;
mod doc_mut;
mod error;
pub mod fhbin;
#[cfg(any(feature = "json", feature = "toml", feature = "msgpack"))]
mod format;
mod index;
mod node;
mod num;
mod path;
#[cfg(feature = "serde")]
mod serde_impl;
mod validate;
mod value;

pub use builder::DocBuilder;
pub use doc::{ArrayView, Children, Doc, DocIter, DocView, Entries, NodeView, ObjectView};
pub use doc_mut::DocMut;
pub use error::{Error, ErrorCode, Result};
pub use fhbin::{
    decode, decode_owned, decode_owned_with_limits, decode_with_limits, encode, DecodeLimits,
};
pub use index::{ObjectIndex, ObjectIndexes};
pub use node::{NodeId, ValueTag};
pub use num::{
    format_f64, format_i64, parse_f64, parse_f64_bytes, parse_i64, parse_i64_bytes, write_f64,
    write_i64,
};
pub use value::Value;
