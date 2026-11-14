//! Port of the tokenizer half of Go's `encoding/xml` (`Decoder.Token`, `RawToken`, `Skip`) for the S3 Select request
//! decoder (DOS-83); it lives in the select package because nothing else needs it and the request decoder is its only user. quick-xml words its failures differently from Go and accepts documents Go rejects (and the other way
//! round), so the request decoder walks the same token stream Go does: same syntax error texts and line numbers, the
//! `io.EOF` / `unexpected EOF` rules, mismatched end tags, the entity rules and name spaces.
//!
//! Go reads from an `io.Reader`; the whole request body is in memory here, so `getc` just indexes the slice (a read error
//! other than EOF cannot happen). Strict mode only: `Strict = true`, no `AutoClose`, no `Entity` map, no `CharsetReader`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod decoder;
mod lexer;
mod names;
mod numparse;
mod rawtoken;
mod tables;
mod unmarshal;

pub use decoder::{Attr, Decoder, EndElement, Name, StartElement, Token, XmlErr};
