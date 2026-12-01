//! The mutable state of a hash.Reader: what it counts, what it digests, and what it refuses when the stream ends.
use super::*;
use base64::Engine;
use std::sync::Arc;
use crate::internal::hash::checksum::{CHECKSUM_CRC32, CHECKSUM_NONE, CHECKSUM_TRAILING};
use crate::internal::hash::errors::{BadDigest, ChecksumMismatch};
use crate::internal::hash::reader::{AnyReader, EtagReader, PlainReader};
use crate::internal::hash::sha256;

struct Failing;

impl Read for Failing {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("the source is down"))
    }
}

impl AnyReader for Failing {}

struct Tagging;

impl Read for Tagging {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        buffer[0] = 7;
        Ok(1)
    }
}

impl AnyReader for Tagging {
    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        Some(etag::ETag(vec![7u8; 16]))
    }
}

fn source(bytes: &[u8]) -> PlainReader {
    PlainReader(Box::new(std::io::Cursor::new(bytes.to_vec())))
}

fn state_of(source: impl AnyReader + Send + 'static) -> ReaderState {
    ReaderState {
        src: Box::new(source),
        bytes_read: 0,
        expected_min: 0,
        expected_max: 0,
        checksum: etag::ETag(Vec::new()),
        content_sha256: Vec::new(),
        content_hash: Checksum::default(),
        content_hasher: None,
        disable_md5: false,
        server_side_checksum_type: CHECKSUM_NONE,
        server_side_hasher: None,
        server_side_checksum_result: None,
        trailer: None,
        sha256: None,
    }
}

fn read_all(state: &mut ReaderState) -> std::io::Result<Vec<u8>> {
    let mut got = Vec::new();
    let mut buffer = [0u8; 4];
    loop {
        let n = state.read(&mut buffer)?;
        if n == 0 {
            return Ok(got);
        }
        got.extend_from_slice(&buffer[..n]);
    }
}

fn crc32_of(content: &[u8]) -> Vec<u8> {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(content);
    hasher.finalize().to_be_bytes().to_vec()
}

fn b64(raw: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(raw)
}

#[test]
fn the_state_counts_every_byte_and_reports_the_end_of_the_source() {
    let mut state = state_of(source(b"abc"));
    let mut buffer = [0u8; 4];
    assert_eq!(state.read(&mut buffer).unwrap(), 3);
    assert_eq!(&buffer[..3], b"abc");
    assert_eq!(state.bytes_read, 3, "the bytes of both reads are counted");
    assert_eq!(state.read(&mut buffer).unwrap(), 0, "the source is empty and nothing else is expected");
}

#[test]
fn a_source_that_fails_hands_its_error_to_the_caller() {
    let mut state = state_of(Failing);
    let error = state.read(&mut [0u8; 4]).unwrap_err();
    assert_eq!(error.to_string(), "the source is down");
}

#[test]
fn a_failing_etag_verification_of_the_source_becomes_a_bad_digest() {
    let inner = etag::new_reader(
        tokio_util::sync::CancellationToken::new(),
        Box::new(std::io::Cursor::new(b"hello world".to_vec())),
        etag::ETag(vec![0u8; 16]),
        &[],
    );
    let mut state = state_of(EtagReader(inner));
    let mut buffer = [0u8; 32];
    assert_eq!(state.read(&mut buffer).unwrap(), 11, "the content is read before the digest is checked");
    let error = state.read(&mut buffer).unwrap_err();
    let cause = error.get_ref().and_then(|source| source.downcast_ref::<BadDigest>()).expect("a bad digest, not the raw etag failure");
    assert_eq!(cause.to_string(), "Bad digest: Expected 00000000000000000000000000000000 does not match calculated 5eb63bbbe01eeed093cb22bb8f5acdc3");
}

#[test]
fn the_minimum_and_maximum_size_are_checked_when_the_source_ends() {
    let mut state = state_of(source(b"abc"));
    state.expected_min = 10;
    let error = read_all(&mut state).unwrap_err();
    assert_eq!(error.to_string(), "Size small: got 3, want 10");

    let mut state = state_of(source(b"abc"));
    state.expected_max = 2;
    let error = read_all(&mut state).unwrap_err();
    assert_eq!(error.to_string(), "Size large: got 3, want 2");

    let mut state = state_of(source(b"abc"));
    state.expected_min = 3;
    state.expected_max = 3;
    assert_eq!(read_all(&mut state).unwrap(), b"abc", "content inside both limits is accepted");
}

#[test]
fn the_reference_sha256_is_verified_when_the_stream_ends() {
    let mut state = state_of(source(b"abc"));
    state.sha256 = Some(Box::new(sha256::new()));
    state.content_sha256 = sha256::sum256(b"abc").to_vec();
    assert_eq!(read_all(&mut state).unwrap(), b"abc", "the digest of the content is the one the caller promised");

    let mut state = state_of(source(b"abc"));
    state.sha256 = Some(Box::new(sha256::new()));
    state.content_sha256 = sha256::sum256(b"other").to_vec();
    let error = read_all(&mut state).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("Bad sha256: Expected {} does not match calculated {}", hex::encode(sha256::sum256(b"other")), hex::encode(sha256::sum256(b"abc")))
    );
}

#[test]
fn the_content_checksum_the_client_sent_is_computed_and_compared() {
    let raw = crc32_of(b"abc");
    let mut state = state_of(source(b"abc"));
    state.content_hash = Checksum { type_: CHECKSUM_CRC32, encoded: b64(&raw), raw: raw.clone(), want_parts: 0 };
    state.content_hasher = CHECKSUM_CRC32.hasher();
    assert_eq!(read_all(&mut state).unwrap(), b"abc");

    let wrong = crc32_of(b"xyz");
    let mut state = state_of(source(b"abc"));
    state.content_hash = Checksum { type_: CHECKSUM_CRC32, encoded: b64(&wrong), raw: wrong.clone(), want_parts: 0 };
    state.content_hasher = CHECKSUM_CRC32.hasher();
    let error = read_all(&mut state).unwrap_err();
    assert_eq!(error.to_string(), format!("Bad checksum: Want {} does not match calculated {}", b64(&wrong), b64(&crc32_of(b"abc"))));
}

#[test]
fn a_server_side_checksum_is_recorded_when_the_client_sent_none() {
    let mut state = state_of(source(b"abc"));
    state.server_side_checksum_type = CHECKSUM_CRC32;
    state.server_side_hasher = CHECKSUM_CRC32.hasher();
    assert_eq!(read_all(&mut state).unwrap(), b"abc");
    assert_eq!(
        state.server_side_checksum_result.expect("the computed server side checksum"),
        new_checksum_with_type(CHECKSUM_CRC32, &b64(&crc32_of(b"abc"))).expect("a CRC32 checksum of the right length")
    );
}

#[test]
fn a_trailing_content_checksum_is_taken_from_the_trailer_map() {
    let trailer = Arc::new(std::sync::Mutex::new(http::HeaderMap::new()));
    trailer.lock().expect("an unpoisoned trailer").insert("x-amz-checksum-crc32", http::HeaderValue::from_str(&b64(&crc32_of(b"abc"))).expect("visible ASCII"));
    let mut state = state_of(source(b"abc"));
    state.content_hash = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_TRAILING, ..Default::default() };
    state.content_hasher = CHECKSUM_CRC32.hasher();
    state.trailer = Some(trailer);
    assert_eq!(read_all(&mut state).unwrap(), b"abc");
    assert_eq!(state.content_hash.encoded, b64(&crc32_of(b"abc")), "the value read from the trailer is kept");
}

#[test]
fn a_trailing_content_checksum_that_never_arrived_is_a_mismatch() {
    let mut state = state_of(source(b"abc"));
    state.content_hash = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_TRAILING, ..Default::default() };
    state.content_hasher = CHECKSUM_CRC32.hasher();
    let error = read_all(&mut state).unwrap_err();
    let cause = error.get_ref().and_then(|source| source.downcast_ref::<ChecksumMismatch>()).expect("a checksum mismatch");
    assert_eq!(cause.algorithm, "CRC32", "the API error must name the promised algorithm");
    assert_eq!((cause.want.as_str(), cause.got.as_str()), ("", ""), "the trailer carried nothing to compare with");
}

#[test]
fn a_tagging_source_gives_its_tag_and_a_plain_one_an_empty_etag() {
    assert_eq!(state_of(Tagging).e_tag(), etag::ETag(vec![7u8; 16]));
    assert_eq!(state_of(source(b"abc")).e_tag(), etag::ETag::default());
}

#[test]
fn a_non_trailing_checksum_needs_an_algorithm_the_reader_can_hash() {
    let raw = crc32_of(b"abc");
    let crc32 = Checksum { type_: CHECKSUM_CRC32, encoded: b64(&raw), raw: raw.clone(), want_parts: 0 };

    let mut state = state_of(source(b"abc"));
    assert!(state.add_non_trailing_checksum(None, false).is_ok(), "no checksum at all is accepted");
    assert!(state.content_hasher.is_none());

    assert!(state.add_non_trailing_checksum(Some(&crc32), true).is_ok(), "a checksum that is only transferred is recorded without a hasher");
    assert_eq!(state.content_hash, crc32);
    assert!(state.content_hasher.is_none(), "nothing is validated");

    assert!(state.add_non_trailing_checksum(Some(&crc32), false).is_ok());
    assert!(state.content_hasher.is_some(), "the value is computed from now on");

    let mut state = state_of(source(b"abc"));
    let error = state.add_non_trailing_checksum(Some(&Checksum::default()), false).unwrap_err();
    assert_eq!(error.to_string(), "invalid checksum", "CHECKSUM_NONE has no hasher to compute a value with");
}