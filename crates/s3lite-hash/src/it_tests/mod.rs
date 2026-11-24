//! Integration tests of s3lite-hash: public contract only (`crate::internal::{etag, hash}`).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
pub(crate) mod checksum_codec;
pub(crate) mod checksum_headers;
pub(crate) mod checksum_stored_forms;
pub(crate) mod common;
pub(crate) mod crc_combine;
pub(crate) mod etag_codec;
pub(crate) mod etag_dare_streams;
pub(crate) mod etag_edges;
pub(crate) mod etag_headers;
pub(crate) mod etag_reader;
pub(crate) mod hash_errors;
pub(crate) mod hash_reader;
pub(crate) mod hash_reader_checksums;
pub(crate) mod hash_reader_merge;
pub(crate) mod hash_reader_trailers;
pub(crate) mod panics;
