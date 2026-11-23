//! Edges of the ETag text and header forms.
use crate::common::{DIGITS_MD5, headers};
use s3lite_hash::internal::etag::{self, ETag};

#[test]
fn a_content_md5_header_without_a_value_is_an_error() {
    let error = etag::from_content_md5(&headers(&[("Content-MD5", "")])).expect_err("present but empty");
    assert!(error.to_string().contains("contains no value"), "{error}");
}

#[test]
fn an_etag_that_is_no_header_value_is_not_set() {
    // 16 digest bytes followed by a suffix with a control character: multipart shaped, but not printable
    let mut raw = hex::decode(DIGITS_MD5).unwrap();
    raw.extend_from_slice(b"-\n3");
    let mut test_headers = headers(&[("ETag", "\"old\"")]);
    etag::set(&ETag(raw), &mut test_headers);
    assert_eq!(test_headers["etag"], "\"old\"", "the header keeps what it had");
}

#[test]
fn quotes_are_only_stripped_in_pairs() {
    assert_eq!(etag::parse_text(&format!("\"{DIGITS_MD5}\"")).unwrap().string(), DIGITS_MD5);
    for unpaired in [format!("\"{DIGITS_MD5}"), format!("{DIGITS_MD5}\"")] {
        assert!(etag::parse_text(&unpaired).is_err(), "{unpaired}");
    }
}

#[test]
fn strict_parsing_accepts_part_numbers_in_range() {
    for part in [1, 10000] {
        let value = etag::get_value(&headers(&[("ETag", &format!("{DIGITS_MD5}-{part}"))])).unwrap();
        assert_eq!(value.parts(), part);
    }
}

#[test]
fn a_multipart_etag_needs_a_hex_digest_before_the_dash() {
    let error = etag::parse_text(&format!("{}-3", "z".repeat(32))).unwrap_err();
    assert!(!error.to_string().is_empty());
}
