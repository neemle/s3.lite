//! Golden tests for the compression codecs that reach disk or the wire (DOS-83): S2/Snappy streams and
//! blocks, the S2 index, zstd and gzip, against vectors written by the real Go libraries
//! (klauspost/compress v1.20.4, golang/snappy v1.0.0) with the options s3.lite uses.
//!
//! `tests/fixtures/go_s2/` holds the vectors the Go libraries wrote.
//!
//! The plain inputs are deterministic (splitmix64 + word list) and mirrored from the Go generator; the
//! manifest carries their SHA-256 so a generator drift fails loudly.

mod constants;
mod sm;
mod gen_go;
mod rust_roundtrip;
mod plain;
mod find;
mod case;
mod manifest;
mod variant;

use constants::{WORDS};
use sm::{Sm};
use gen_go::{decode_all, gen_mixed, gen_random, gen_repeat, gen_text_v, manifest, offsets, range_read, read, rust_compress};
use rust_roundtrip::{mixed};
use plain::{Plain};
use find::{Find};
use case::{Case};
use manifest::{Manifest};
use variant::{Variant};
