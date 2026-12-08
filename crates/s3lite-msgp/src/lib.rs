//! s3lite-msgp: MessagePack codec with the tinylib/msgp encoding rules; rank R0, a wire/disk boundary.
//!
//! Byte-slice helpers (`read_*_bytes`, `append_*`) follow tinylib encodings exactly (smallest-width choices, the signed
//! and unsigned markers, the time extension 5, bin versus str) so xl.meta, the storage/peer/grid REST bodies, the
//! persisted usage cache and the bucket metadata stay byte compatible with the reference nodes. All `read_*_bytes`
//! helpers return the decoded value together with the remaining slice. Generated codecs (`*_gen.rs`) reach this crate
//! through one `use s3lite_msgp as msgp;` seam per module tree.
#![warn(unused_must_use)]
mod append;
mod codec_helpers;
mod error;
mod values;
mod read;

pub use append::*;
pub use codec_helpers::*;
pub use error::{err_short_bytes, wrap_error, ArrayError};
pub use values::*;
pub use read::*;

/// Size hints of the fixed headers, for the `msgsize` estimates of the generated codecs.
pub const UINT32_SIZE: usize = 5;
pub const ARRAY_HEADER_SIZE: usize = 5;
pub const MAP_HEADER_SIZE: usize = 5;
pub const STRING_PREFIX_SIZE: usize = 5;






#[cfg(test)]
mod codec_helpers_tests;

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod decode_errors_tests;

#[cfg(test)]
mod wire_values_tests;

#[cfg(test)]
mod golden_msgp_primitives_tests;
