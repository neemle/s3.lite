//! `encoding/gob` wire format (DOS-83) for the few message types that peer REST exchanges with the reference nodes: the object /
//! drive / net / site speedtest results, the replication MRF stream and the profiling data map.
//!
//! A gob stream is a sequence of messages `uint length | int type id | body`. A negative id announces a type
//! (a `wireType` struct), a positive one is a value of that type. Types are described by `Schema`, values are
//! `Val` trees; `vendor::gob` uses this module (`gob::wire`) for the Rust types `schema_for` knows by name (the JSON form of the
//! Rust value is converted to and from the gob value, so this module does not depend on the peer REST types).

#![warn(unused_must_use)]

mod schema;
mod val;
mod constants;
mod put_result;
mod val_json;
mod encoder;
mod def;
mod decoder;
mod cursor;

#[cfg(test)]
mod collection_length_tests;
#[cfg(test)]
mod wire_tests;

pub(crate) use schema::Schema;
pub(crate) use val::Val;
pub(crate) use val_json::{decode_value, encode_value};
pub(crate) use encoder::Encoder;
pub use decoder::Decoder;

