//! Typed error matching for the server crates.
//!
//! Layers declare their sentinels as `thiserror` enums (unit variants, `PartialEq`). [`has`] asks whether an error
//! chain contains one given variant (compared by value, never by text), [`find`] extracts the first error of a type.
//! Errors whose text travels between nodes implement [`WireCode`] so the frozen strings live next to the variants.
mod chain;
mod set;
mod wire;

pub use chain::{find, has, has_io_kind, ErrMatch, ErrSource};
pub use set::ErrorSet;
pub use wire::WireCode;
