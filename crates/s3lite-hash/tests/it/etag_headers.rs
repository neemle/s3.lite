//! `etag::{Set, Get, FromContentMD5, ContentMD5Requested}` over `http::HeaderMap`.
use crate::common::{DIGITS_MD5, HELLO_MD5, headers};
use s3lite_hash::internal::etag;

#[test]
fn set_writes_a_quoted_hex_etag_and_overwrites() {
    let mut header_map = http::HeaderMap::new();
    etag::set(&etag::parse_text(DIGITS_MD5).unwrap(), &mut header_map);
    assert_eq!(header_map.get("ETag").unwrap(), format!("\"{DIGITS_MD5}\"").as_str());
    etag::set(&etag::parse_text(HELLO_MD5).unwrap(), &mut header_map);
    assert_eq!(header_map.get_all("ETag").iter().count(), 1, "Set replaces, it never appends");
    assert_eq!(etag::get_value(&header_map).unwrap().string(), HELLO_MD5);
}

#[test]
fn get_reads_either_spelling_and_fails_without_an_etag() {
    let canonical = headers(&[("Etag", &format!("\"{DIGITS_MD5}\""))]);
    assert_eq!(etag::get_value(&canonical).unwrap().string(), DIGITS_MD5);
    let verbatim = headers(&[("ETag", DIGITS_MD5)]);
    assert_eq!(etag::get_value(&verbatim).unwrap().string(), DIGITS_MD5);
    assert!(etag::get_value(&http::HeaderMap::new()).is_err());
    let empty = headers(&[("ETag", "")]);
    assert!(etag::get_value(&empty).is_err(), "an empty value is not a 128 bit etag");
}

#[test]
fn content_md5_header_becomes_the_etag() {
    let mut header_map = http::HeaderMap::new();
    assert!(!etag::content_md5_requested(&header_map));
    assert!(etag::from_content_md5(&header_map).unwrap().0.is_empty(), "no header: empty etag, not an error");
    header_map = headers(&[("Content-MD5", "JfnnlDI7RTiF9RgfG2JNCw==")]);
    assert!(etag::content_md5_requested(&header_map));
    assert_eq!(etag::from_content_md5(&header_map).unwrap().string(), DIGITS_MD5);
}

#[test]
fn malformed_content_md5_is_rejected() {
    for bad in ["!!!notbase64", "AAAA", "JfnnlDI7RTiF9RgfG2JNCwAA"] {
        let header_map = headers(&[("Content-MD5", bad)]);
        assert!(etag::from_content_md5(&header_map).is_err(), "{bad:?}: not 16 base64 decoded bytes");
    }
}

#[test]
fn header_name_constants_match_the_wire_spelling() {
    use s3lite_hash::internal::headers as header_names;
    assert_eq!(header_names::CONTENT_MD5, "Content-Md5");
    assert_eq!(header_names::AMZ_CHECKSUM_CRC32, "x-amz-checksum-crc32");
    assert_eq!(header_names::AMZ_CHECKSUM_TYPE_FULL_OBJECT, "FULL_OBJECT");
}
