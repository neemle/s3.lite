//! Integration tests of s3lite-hash: public contract only (`s3lite_hash::internal::{etag, hash}`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
mod checksum_codec;
mod checksum_headers;
mod checksum_stored_forms;
mod common;
mod crc_combine;
mod etag_codec;
mod etag_dare_streams;
mod etag_edges;
mod etag_headers;
mod etag_reader;
mod hash_errors;
mod hash_reader;
mod hash_reader_checksums;
mod hash_reader_merge;
mod hash_reader_trailers;
mod panics;
