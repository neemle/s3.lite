//! Port of the tokenizer half of `encoding/xml` (`Decoder.Token`, `RawToken`, `Skip`) for the S3 Select request decoder (DOS-83);
//! it lives in the select package because nothing else needs it and the request decoder is its only user. quick-xml words its
//! failures differently from the reference and accepts documents the reference rejects (and the other way round), so the request
//! decoder walks the same token stream the reference does: same syntax error texts and line numbers, the `io.EOF` / `unexpected
//! EOF` rules, mismatched end tags, the entity rules and name spaces.
//!
//! The reference reads from an `io.Reader`; the whole request body is in memory here, so `getc` just indexes the slice (a read
//! error other than EOF cannot happen). Strict mode only: `Strict = true`, no `AutoClose`, no `Entity` map, no `CharsetReader`.
#![warn(unused_must_use)]

mod decoder;
pub(crate) mod lexer;
mod names;
mod numparse;
mod rawtoken;
mod tables;
mod unmarshal;

pub use decoder::{Decoder, Name, StartElement, Token, XmlErr};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod token_tests;
