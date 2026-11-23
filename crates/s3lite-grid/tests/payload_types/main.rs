//! The payload containers of the grid (`MSS`, `Bytes`, `URLValues`, `JSON<T>`, `Array<T>`, `NoPayload`) and the serde
//! helpers: the values they hold, what they write and what they refuse to read.

mod assert_round;
mod assert_round_2;
mod document;
mod unserializable;

use assert_round::{assert_array_builds_and_encodes, recycles_through_the_trait};
use document::{Document};
use unserializable::{Unserializable};
