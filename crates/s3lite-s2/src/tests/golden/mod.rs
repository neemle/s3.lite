//! Golden tests for the compression codecs that reach disk or the wire (DOS-83): S2/Snappy streams and
//! blocks, the S2 index, zstd and gzip, against vectors written by the reference libraries (the s2 and
//! snappy libraries) with the options s3.lite uses.
//!
//! `tests/fixtures/reference_s2/` holds the vectors the reference libraries wrote.
//!
//! The plain inputs are deterministic (splitmix64 + word list) and mirrored from the reference
//! generator; the manifest carries their SHA-256 so a generator drift fails loudly.

mod constants;
mod sm;
mod gen_reference;
mod rust_roundtrip;
mod plain;
mod find;
mod case;
mod manifest;
mod variant;

