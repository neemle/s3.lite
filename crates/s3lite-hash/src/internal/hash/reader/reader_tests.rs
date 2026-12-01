//! The Reader a request handler drives: the bounds it enforces, the checksums it accepts, and what it reports afterwards.
use base64::Engine as _;
use std::sync::{Arc, Mutex};
use super::*;
use crate::internal::hash::checksum::{CHECKSUM_CRC32, CHECKSUM_TRAILING};
use crate::internal::hash::reader::{Options, create_reader};
use crate::internal::hash::sha256;
use tokio_util::sync::CancellationToken;

fn b64(raw: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(raw)
}

fn crc32_b64(content: &[u8]) -> String {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(content);
    b64(&hasher.finalize().to_be_bytes())
}

fn sha256_hex_of(content: &[u8]) -> String {
    hex::encode(sha256::sum256(content))
}

fn header(name: &str, value: &str) -> http::HeaderMap {
    let mut headers = http::HeaderMap::new();
    headers.insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a header name"), http::HeaderValue::from_str(value).expect("a header value"));
    headers
}

fn trailer_with(name: &str, value: &str) -> Arc<Mutex<http::HeaderMap>> {
    let trailer = Arc::new(Mutex::new(http::HeaderMap::new()));
    trailer.lock().expect("an unused trailer").insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a header name"), http::HeaderValue::from_str(value).expect("a header value"));
    trailer
}

fn reader_with(content: &[u8], opts: Options) -> Reader {
    let source = PlainReader(Box::new(std::io::Cursor::new(content.to_vec())));
    create_reader(CancellationToken::new(), Box::new(source), &opts).expect("a plain source of unknown size")
}

fn reader_for(content: &[u8]) -> Reader {
    reader_with(content, Options { size: -1, actual_size: -1, ..Default::default() })
}

fn read_all(reader: &mut Reader) -> std::io::Result<Vec<u8>> {
    let mut got = Vec::new();
    std::io::Read::read_to_end(reader, &mut got)?;
    Ok(got)
}

#[test]
fn the_size_bounds_a_caller_sets_are_enforced_when_the_source_ends() {
    let mut reader = reader_for(b"abc");
    reader.set_expected_min(10);
    let error = read_all(&mut reader).err().expect("three bytes are fewer than ten");
    assert_eq!(error.to_string(), "Size small: got 3, want 10", "the body is shorter than the promised minimum");

    let mut reader = reader_for(b"abcdef");
    reader.set_expected_max(4);
    let error = read_all(&mut reader).err().expect("six bytes are more than four");
    assert_eq!(error.to_string(), "Size large: got 6, want 4", "the body is longer than the promised maximum");

    let mut reader = reader_for(b"abc");
    reader.set_expected_min(3);
    reader.set_expected_max(3);
    assert_eq!(read_all(&mut reader).unwrap(), b"abc", "bounds the content meets stay silent");
}

#[test]
fn a_checksum_the_client_sends_becomes_the_one_the_reader_checks() {
    let mut reader = reader_for(b"hello");
    let headers = header("x-amz-checksum-crc32", &crc32_b64(b"hello"));
    reader.add_checksum(&headers, None, false).expect("a CRC32 the reader can check");
    assert_eq!(reader.content_crc_type(), CHECKSUM_CRC32, "the algorithm of the header");

    assert_eq!(read_all(&mut reader).unwrap(), b"hello", "the promised digest is met");
    let crc = reader.content_crc().expect("a non-trailing checksum is reported from the header value");
    assert_eq!(crc.get("CRC32").expect("the CRC32 entry"), &crc32_b64(b"hello"));

    let checksum = reader.checksum().expect("a valid checksum is returned as a struct");
    assert_eq!((checksum.type_, checksum.encoded.as_str(), checksum.want_parts), (CHECKSUM_CRC32, crc32_b64(b"hello").as_str(), 0));
}

#[test]
fn a_checksum_advertised_as_a_trailer_is_taken_from_the_trailer_map() {
    let mut headers = header("x-amz-trailer", "x-amz-checksum-crc32");
    let trailer = trailer_with("x-amz-checksum-crc32", &crc32_b64(b"hello"));
    let mut reader = reader_for(b"hello");
    reader.add_checksum(&headers, Some(trailer), false).expect("a promised trailer");
    assert_eq!(reader.content_crc_type(), CHECKSUM_CRC32 | CHECKSUM_TRAILING, "the checksum arrives after the body");

    assert_eq!(read_all(&mut reader).unwrap(), b"hello", "the trailer digest is met");
    let crc = reader.content_crc().expect("the trailing checksum is reported from the trailer");
    assert_eq!(crc.get("CRC32").expect("the CRC32 entry"), &crc32_b64(b"hello"));
    assert_eq!(reader.checksum().expect("the trailer checksum is a valid checksum").encoded, crc32_b64(b"hello"));

    headers.insert(http::HeaderName::from_bytes(b"x-amz-checksum-crc32").expect("a header name"), http::HeaderValue::from_str(&crc32_b64(b"hello")).expect("a header value"));
    let reader = reader_for(b"hello");
    reader.add_checksum(&headers, None, false).expect("the value came in the headers instead");
    assert!(!reader.content_crc_type().trailing(), "a value in the headers is not a trailer");
}

#[test]
fn a_checksum_that_cannot_be_checked_is_refused() {
    let reader = reader_for(b"hello");
    let unsupported = header("x-amz-checksum-sha512", "AAA=");
    assert_eq!(reader.add_checksum(&unsupported, None, false).err().expect("the reader is refused").to_string(), "invalid checksum", "an algorithm this server does not support");

    assert!(reader.add_checksum(&http::HeaderMap::new(), None, false).is_ok(), "no checksum header is no checksum");
    assert_eq!(reader.content_crc_type(), CHECKSUM_NONE, "nothing was added");
    assert!(reader.content_crc().is_none(), "an unset checksum has no headers");
    assert!(reader.checksum().is_none(), "an unset checksum has no struct");
}

#[test]
fn a_checksum_added_without_a_trailer_is_checked_from_the_headers() {
    let mut reader = reader_for(b"hello");
    let headers = header("x-amz-checksum-crc32", &crc32_b64(b"hello"));
    reader.add_checksum_no_trailer(&headers, false).expect("a CRC32 in the headers");
    assert!(!reader.content_crc_type().trailing(), "the checksum stays a header checksum");
    assert_eq!(read_all(&mut reader).unwrap(), b"hello", "the promised digest is met");

    let reader = reader_for(b"hello");
    let unsupported = header("x-amz-checksum-sha512", "AAA=");
    assert_eq!(reader.add_checksum_no_trailer(&unsupported, false).err().expect("the reader is refused").to_string(), "invalid checksum");
    assert!(reader.add_checksum_no_trailer(&http::HeaderMap::new(), false).is_ok(), "no checksum header is no checksum");
}

#[test]
fn a_checksum_carried_without_its_value_is_never_checked() {
    let mut reader = reader_for(b"hello");
    let carried = Checksum { type_: CHECKSUM_CRC32, encoded: crc32_b64(b"hello"), raw: Vec::new(), want_parts: 0 };
    reader.add_non_trailing_checksum(Some(&carried), true).expect("ignore_value carries it without validating");
    assert_eq!(reader.content_crc_type(), CHECKSUM_CRC32, "the type is still the one the caller gave");
    assert!(reader.content_crc().is_none(), "an unvalidated checksum is not reportable");
    assert!(reader.checksum().is_none(), "an unvalidated checksum is not returned as a struct");
    assert_eq!(read_all(&mut reader).unwrap(), b"hello", "nothing is verified when the stream ends");

    let reader = reader_for(b"hello");
    reader.add_non_trailing_checksum(None, false).expect("no checksum is nothing to do");

    let no_hasher = Checksum { type_: CHECKSUM_NONE, encoded: crc32_b64(b"hello"), raw: vec![0u8; 4], want_parts: 0 };
    assert_eq!(reader.add_non_trailing_checksum(Some(&no_hasher), false).err().expect("the reader is refused").to_string(), "invalid checksum", "an algorithm without a hasher cannot be checked");
}

#[test]
fn the_server_side_checksum_is_computed_when_the_client_promised_none() {
    let mut reader = reader_for(b"hello");
    reader.add_server_side_checksum_hasher(CHECKSUM_NONE);
    assert_eq!(reader.server_side_checksum_type(), CHECKSUM_NONE, "no algorithm means no hasher at all");
    assert!(reader.server_side_checksum_result().is_none());

    let mut reader = reader_for(b"hello");
    reader.add_server_side_checksum_hasher(CHECKSUM_CRC32);
    assert_eq!(reader.server_side_checksum_type(), CHECKSUM_CRC32);
    assert!(reader.server_side_checksum_result().is_none(), "the result exists only once the stream ended");
    assert_eq!(read_all(&mut reader).unwrap(), b"hello");
    let result = reader.server_side_checksum_result().expect("the server computed one");
    assert_eq!((result.type_, result.encoded.as_str()), (CHECKSUM_CRC32, crc32_b64(b"hello").as_str()));
}

#[test]
fn a_reader_with_md5_disabled_reports_the_digest_it_was_given() {
    let opts = Options { size: -1, actual_size: -1, md5_hex: "900150983cd24fb0d6963f7d28e17f72".into(), disable_md5: true, ..Default::default() };
    let mut reader = reader_with(b"abc", opts);
    assert_eq!(read_all(&mut reader).unwrap(), b"abc");
    assert_eq!(hex::encode(reader.md5_current()), "900150983cd24fb0d6963f7d28e17f72", "the reference digest is reported, not a calculated one");
    assert_eq!(reader.e_tag(), etag::ETag::default(), "no tagger sits under a reader with md5 disabled");
}

#[test]
fn the_sha256_a_caller_promises_is_the_one_the_reader_reports() {
    let opts = Options { size: -1, actual_size: -1, sha256_hex: sha256_hex_of(b"hello"), ..Default::default() };
    let reader = reader_with(b"hello", opts);
    assert_eq!(reader.sha256(), sha256::sum256(b"hello").to_vec(), "the value the caller promised, not the calculated one");
    assert_eq!(reader.sha256_hex_string(), sha256_hex_of(b"hello"));
    assert_eq!((reader.size(), reader.actual_size()), (-1, -1), "both sizes stay unknown");
}

#[test]
fn the_same_reader_is_read_through_a_shared_handle() {
    let reader = reader_for(b"abc");
    let mut buffer = [0u8; 4];
    assert_eq!(reader.read_shared(&mut buffer).expect("a shared read needs no mutable borrow"), 3);
    assert_eq!(&buffer[..3], b"abc");

    let mut shared = &reader;
    assert_eq!(std::io::Read::read(&mut shared, &mut buffer).expect("the source is at its end"), 0, "the bytes went to the first shared read");
}