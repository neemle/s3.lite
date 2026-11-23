//! The payload containers of the grid (`MSS`, `Bytes`, `URLValues`, `JSON<T>`, `Array<T>`, `NoPayload`) and the serde
//! helpers: the values they hold, what they write and what they refuse to read.

mod assert_round;
mod assert_array_reads;
mod document;
mod unserializable;

