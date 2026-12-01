//! The ETag wire form: the hex text, the multipart part suffix, the length rule for an encrypted ETag
//! and the formatting an S3 client expects back.
use super::*;

fn single(value: u8) -> ETag {
    ETag(vec![value; 16])
}

fn with_suffix(prefix: u8, suffix: &str) -> ETag {
    let mut bytes = vec![prefix; 16];
    bytes.extend_from_slice(suffix.as_bytes());
    ETag(bytes)
}

#[test]
fn a_singlepart_etag_is_plain_hex_with_one_part() {
    let etag = single(0xab);
    assert_eq!(etag.string(), "ab".repeat(16));
    assert!(!etag.is_encrypted());
    assert!(!etag.is_multipart());
    assert_eq!(etag.parts(), 1);
    assert_eq!(etag.format(), etag);
}

#[test]
fn the_zero_etag_is_empty_and_prints_as_nothing() {
    let etag = ETag::default();
    assert!(etag.is_empty());
    assert_eq!(etag.string(), "");
    assert_eq!(etag.to_string(), "");
    assert_eq!(etag.parts(), 1);
    assert_eq!(etag.format(), ETag(Vec::new()));
}

#[test]
fn deref_exposes_the_raw_bytes() {
    let etag = single(0x01);
    assert_eq!(etag.len(), 16);
    assert_eq!(&etag[..], &[1u8; 16]);
}

#[test]
fn a_multipart_etag_keeps_its_part_number_suffix() {
    let etag = with_suffix(0x23, "-17");
    assert!(etag.is_multipart());
    assert_eq!(etag.parts(), 17);
    assert_eq!(etag.string(), "23".repeat(16) + "-17");
    assert_eq!(etag.to_string(), etag.string());
    assert_eq!(etag.format(), etag);
}

#[test]
#[should_panic(expected = "invalid digit found in string")]
fn an_invalid_part_number_panics() {
    with_suffix(0x23, "-x").parts();
}

#[test]
fn a_short_etag_with_a_dash_is_multipart_and_a_long_one_is_encrypted() {
    let dashed = ETag(vec![b'-'; 20]);
    assert!(!dashed.is_encrypted());
    assert!(dashed.is_multipart());

    let long = ETag(vec![b'-'; 32]);
    assert!(long.is_encrypted());
    assert!(!long.is_multipart());
    assert_eq!(long.parts(), 1);
    assert_eq!(long.string(), hex::encode(vec![b'-'; 32]));
}

#[test]
fn formatting_an_encrypted_etag_returns_its_last_sixteen_bytes() {
    let bytes: Vec<u8> = (0u8..=39).collect();
    let formatted = ETag(bytes.clone()).format();
    assert_eq!(formatted.len(), 16);
    assert_eq!(&formatted[..], &bytes[24..]);
}