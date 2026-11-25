//! The payload containers of the grid (`MSS`, `Bytes`, `URLValues`, `JSON<T>`, `Array<T>`, `NoPayload`) and the serde
//! helpers: the values they hold, what they write and what they refuse to read.

pub(crate) mod assert_round;
pub(crate) mod assert_array_reads;
pub(crate) mod document;
pub(crate) mod unserializable;

pub(crate) mod bandwidth_report_skip;
