//! Typed error matching for the server crates.
//!
//! Layers declare their sentinels as `thiserror` enums (unit variants, `PartialEq`). [`has`] asks whether an error
//! chain contains one given variant (compared by value, never by text), [`find`] extracts the first error of a type.
//! Errors whose text travels between nodes implement [`WireCode`] so the frozen strings live next to the variants.
mod chain;
mod set;
mod shared;
mod stream;
mod wire;

pub use chain::{as_matchers, find, has, has_io_kind, has_where, ErrMatch, ErrSource, ErrText};
pub use set::ErrorSet;
pub use shared::{dup_io, share_slot, share_slots, Shared};
pub use stream::{
    is_end_or_truncated, is_stream_end, is_unexpected_eof, short_write, unexpected_eof, StreamEnd, Truncated,
    SHORT_WRITE_TEXT, STREAM_END_TEXT, UNEXPECTED_EOF_TEXT,
};
pub use wire::WireCode;






#[cfg(test)]
mod canonical_tests;

#[cfg(test)]
mod chain_tests;

#[cfg(test)]
mod shared_tests;

#[cfg(test)]
mod sources_tests;

#[cfg(test)]
mod stream_tests;
