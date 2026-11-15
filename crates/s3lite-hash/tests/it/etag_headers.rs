//! `etag::{Set, Get, FromContentMD5, ContentMD5Requested}` over `net/http` style headers.
use super::common::*;
use s3lite_gostd::vendor::net_http::Header;
use s3lite_hash::internal::etag;

#[test]
fn set_writes_a_quoted_hex_etag_and_overwrites() {
    let mut h = Header::new();
    etag::Set(&etag::Parse(DIGITS_MD5).unwrap(), &mut h);
    assert_eq!(h.get("ETag").unwrap(), &vec![format!("\"{DIGITS_MD5}\"")]);
    etag::Set(&etag::Parse(HELLO_MD5).unwrap(), &mut h);
    assert_eq!(h.get("ETag").unwrap().len(), 1, "Set replaces, it never appends");
    assert_eq!(etag::Get(&h).unwrap().String(), HELLO_MD5);
}

#[test]
fn get_reads_either_spelling_and_fails_without_an_etag() {
    let mut canonical = Header::new();
    canonical.Set("Etag", format!("\"{DIGITS_MD5}\""));
    assert_eq!(etag::Get(&canonical).unwrap().String(), DIGITS_MD5);
    let mut verbatim = Header::new();
    verbatim.insert("ETag".to_string(), vec![DIGITS_MD5.to_string()]);
    assert_eq!(etag::Get(&verbatim).unwrap().String(), DIGITS_MD5);
    assert!(etag::Get(&Header::new()).is_err());
    let mut empty = Header::new();
    empty.insert("ETag".to_string(), vec![String::new()]);
    assert!(etag::Get(&empty).is_err(), "an empty value is not a 128 bit etag");
}

#[test]
fn content_md5_header_becomes_the_etag() {
    let mut h = Header::new();
    assert!(!etag::ContentMD5Requested(&h));
    assert!(etag::FromContentMD5(&h).unwrap().0.is_empty(), "no header: empty etag, not an error");
    h.Set("Content-MD5", "JfnnlDI7RTiF9RgfG2JNCw==");
    assert!(etag::ContentMD5Requested(&h));
    assert_eq!(etag::FromContentMD5(&h).unwrap().String(), DIGITS_MD5);
}

#[test]
fn malformed_content_md5_is_rejected() {
    for bad in ["!!!notbase64", "AAAA", "JfnnlDI7RTiF9RgfG2JNCwAA"] {
        let mut h = Header::new();
        h.Set("Content-MD5", bad);
        assert!(etag::FromContentMD5(&h).is_err(), "{bad:?}: not 16 base64 decoded bytes");
    }
}

#[test]
fn header_name_constants_match_the_wire_spelling() {
    use s3lite_hash::internal::headers as h;
    assert_eq!(h::ContentMD5, "Content-Md5");
    assert_eq!(h::AmzChecksumCRC32, "x-amz-checksum-crc32");
    assert_eq!(h::AmzChecksumTypeFullObject, "FULL_OBJECT");
}
