//! vendor shim `csvparser` (owner: G3) -- stand-in for csvparser
//! (fork of encoding/csv with configurable Quote runes, QuoteEscape and Comment).
//!
//! Reader: `NewReader(r)`, then set Comma/Comment/Quote/QuoteEscape/FieldsPerRecord/LazyQuotes/
//! TrimLeadingSpace/ReuseRecord, then `Read()` / `ReadAll()`.  EOF is reported as a
//! `std::io::ErrorKind::UnexpectedEof` io::Error (same convention as the s3select csv package's `io_EOF`).
//! Writer: `NewWriter(w)`, set Comma/Quote/QuoteEscape/AlwaysQuote, `Write(record)`, `Flush()`, `Error()`.

#![warn(unused_must_use)]

#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod writer_tests;

mod rune_index;
mod reader;
mod writer;
mod rec_parse;

pub use rune_index::{new_reader, new_writer};
pub use reader::Reader;
pub use writer::Writer;

