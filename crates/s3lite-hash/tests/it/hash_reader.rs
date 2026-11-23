//! `hash::NewReader`: MD5/SHA-256 computation and verification, size limits, truncated streams.
use crate::common::{ABC_SHA256, DIGITS, DIGITS_MD5, EMPTY_MD5, EMPTY_SHA256, HELLO_MD5, cause, ctx, read_all, src};
use s3lite_hash::internal::hash::{self, BadDigest, Options, SHA256Mismatch, SizeTooLarge, SizeTooSmall};
use std::io::Read;

fn reader(data: &[u8], size: i64, md5: &str, sha: &str) -> anyhow::Result<hash::Reader> {
    hash::new_reader(&ctx(), src(data), hash::Options { size, md5_hex: md5.to_string(), sha256_hex: sha.to_string(), actual_size: size, ..Default::default() })
}

#[test]
fn computes_etag_and_passes_the_content_through() {
    let mut test_reader = reader(DIGITS, 9, "", "").unwrap();
    assert_eq!(read_all(&mut test_reader).unwrap(), DIGITS);
    assert_eq!(test_reader.e_tag().string(), DIGITS_MD5);
    assert_eq!(test_reader.md5_current(), hex::decode(DIGITS_MD5).unwrap());
    assert_eq!((test_reader.size(), test_reader.actual_size()), (9, 9));
}

#[test]
fn unknown_size_is_minus_one_and_still_hashes() {
    let mut reader = hash::new_reader(&ctx(), src(DIGITS), hash::Options { size: -1, actual_size: -1, ..Default::default() }).unwrap();
    assert_eq!(read_all(&mut reader).unwrap(), DIGITS);
    assert_eq!(reader.e_tag().string(), DIGITS_MD5);
    assert_eq!((reader.size(), reader.actual_size()), (-1, -1));
}

#[test]
fn empty_content_hashes_to_the_well_known_empty_digests() {
    let mut test_reader = reader(b"", 0, EMPTY_MD5, EMPTY_SHA256).unwrap();
    assert!(read_all(&mut test_reader).unwrap().is_empty());
    assert_eq!(test_reader.e_tag().string(), EMPTY_MD5);
    assert_eq!(test_reader.sha256_hex_string(), EMPTY_SHA256);
}

#[test]
fn expected_md5_and_sha256_are_verified_at_eof() {
    let mut test_reader = reader(b"abc", 3, "900150983cd24fb0d6963f7d28e17f72", ABC_SHA256).unwrap();
    assert_eq!(read_all(&mut test_reader).unwrap(), b"abc");
    assert_eq!(test_reader.sha256_hex_string(), ABC_SHA256);
    assert_eq!(test_reader.sha256(), hex::decode(ABC_SHA256).unwrap());
}

#[test]
fn md5_mismatch_reports_both_digests() {
    let mut test_reader = reader(DIGITS, 9, HELLO_MD5, "").unwrap();
    let error = read_all(&mut test_reader).expect_err("content differs");
    let bad = cause::<BadDigest>(&error).expect("BadDigest");
    assert_eq!((bad.expected_md5.as_str(), bad.calculated_md5.as_str()), (HELLO_MD5, DIGITS_MD5));
}

#[test]
fn sha256_mismatch_reports_both_digests() {
    let mut test_reader = reader(DIGITS, 9, "", ABC_SHA256).unwrap();
    let error = read_all(&mut test_reader).expect_err("content differs");
    let bad = cause::<SHA256Mismatch>(&error).expect("SHA256Mismatch");
    assert_eq!(bad.expected_sha256, ABC_SHA256);
    assert_eq!(bad.calculated_sha256.len(), 64);
    assert_ne!(bad.calculated_sha256, ABC_SHA256);
}

#[test]
fn truncated_stream_fails_md5_and_sha256_verification() {
    let mut md5 = reader(&DIGITS[..4], 9, DIGITS_MD5, "").unwrap();
    assert!(cause::<BadDigest>(&read_all(&mut md5).unwrap_err()).is_some());
    let sha = "8b2d7a4e9f8e4a0c2b7c8b0d4b3c1e7a0d6f5b4a39281706f5e4d3c2b1a09f8e";
    let mut sha256 = reader(&DIGITS[..4], 9, "", sha).unwrap();
    assert!(cause::<SHA256Mismatch>(&read_all(&mut sha256).unwrap_err()).is_some());
}

#[test]
fn invalid_hex_references_are_rejected_up_front() {
    let md5 = reader(DIGITS, 9, "not-hex", "").map(|_| ()).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, BadDigest>(&md5).unwrap().expected_md5, "not-hex");
    let sha = reader(DIGITS, 9, "", "zz").map(|_| ()).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, SHA256Mismatch>(&sha).unwrap().expected_sha256, "zz");
}

#[test]
fn content_longer_than_the_declared_size_is_an_error() {
    let mut test_reader = reader(DIGITS, 4, "", "").unwrap();
    let error = read_all(&mut test_reader).expect_err("9 bytes behind a size of 4");
    assert!(error.to_string().contains("more bytes"), "{error}");
}

#[test]
fn expected_min_and_max_are_enforced_at_eof() {
    let test_reader = reader(DIGITS, -1, "", "").unwrap();
    test_reader.set_expected_min(10);
    let error = read_all(&mut &test_reader).expect_err("9 bytes < 10");
    let test_cause = cause::<SizeTooSmall>(&error).expect("SizeTooSmall");
    assert_eq!((test_cause.want, test_cause.got), (10, 9));

    let test_reader = reader(DIGITS, -1, "", "").unwrap();
    test_reader.set_expected_max(5);
    let error = read_all(&mut &test_reader).expect_err("9 bytes > 5");
    let test_cause = cause::<SizeTooLarge>(&error).expect("SizeTooLarge");
    assert_eq!((test_cause.want, test_cause.got), (5, 9));
}

#[test]
fn expected_limits_inside_the_range_pass() {
    let test_reader = reader(DIGITS, -1, "", "").unwrap();
    test_reader.set_expected_min(9);
    test_reader.set_expected_max(9);
    assert_eq!(read_all(&mut &test_reader).unwrap(), DIGITS);
}

#[test]
fn disabling_md5_keeps_the_declared_digest_and_computes_none() {
    let opts = Options { md5_hex: HELLO_MD5.to_string(), size: 9, actual_size: 9, disable_md5: true, ..Default::default() };
    let mut reader = hash::new_reader(&ctx(), src(DIGITS), opts).unwrap();
    assert_eq!(read_all(&mut reader).unwrap(), DIGITS, "no verification, the content passes");
    assert!(reader.e_tag().0.is_empty(), "no md5 was computed");
    assert_eq!(reader.md5_current(), hex::decode(HELLO_MD5).unwrap(), "the declared value is reported");
}

#[test]
fn forced_md5_is_reported_as_the_etag() {
    let opts = Options { size: 9, actual_size: 9, force_md5: hex::decode(HELLO_MD5).unwrap(), ..Default::default() };
    let mut reader = hash::new_reader(&ctx(), src(DIGITS), opts).unwrap();
    assert_eq!(read_all(&mut reader).unwrap(), DIGITS);
    assert_eq!(reader.e_tag().string(), HELLO_MD5);
}

#[test]
fn reading_into_an_empty_buffer_is_not_eof() {
    let mut test_reader = reader(DIGITS, 9, "", "").unwrap();
    assert_eq!(test_reader.read(&mut []).unwrap(), 0);
    assert_eq!(read_all(&mut test_reader).unwrap(), DIGITS, "the content is still complete");
}

#[test]
fn an_arc_handle_reads_the_same_state() {
    let value = std::sync::Arc::new(reader(DIGITS, 9, "", "").unwrap());
    let io = hash::ArcReaderIo(value.clone());
    let mut io = io;
    assert_eq!(read_all(&mut io).unwrap(), DIGITS);
    assert_eq!(value.e_tag().string(), DIGITS_MD5);
}
