//! Content checksums (`x-amz-checksum-*`) and server side checksums on `hash::Reader`.
use crate::common::{
    DIGITS, DIGITS_CRC32C_B64, DIGITS_CRC32_B64, DIGITS_CRC64NVME_B64, cause, ctx, headers,
    read_all, src,
};
use s3lite_hash::internal::hash::{
    CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_INVALID, CHECKSUM_NONE, CHECKSUM_SHA256, Checksum,
    ChecksumMismatch, InvalidChecksumError, Options, Reader, new_reader,
};
use base64::Engine as _;

fn reader(data: &[u8]) -> Reader {
    new_reader(&ctx(), src(data), Options { size: data.len() as i64, actual_size: data.len() as i64, ..Default::default() }).unwrap()
}

fn header(name: &str, value: &str) -> http::HeaderMap {
    headers(&[(name, value)])
}

#[test]
fn matching_content_checksums_pass_for_every_algorithm() {
    let cases = [
        ("x-amz-checksum-crc32", DIGITS_CRC32_B64),
        ("x-amz-checksum-crc32c", DIGITS_CRC32C_B64),
        ("x-amz-checksum-crc64nvme", DIGITS_CRC64NVME_B64),
    ];
    for (name, checksum_b64) in cases {
        let test_reader = reader(DIGITS);
        test_reader.add_checksum_no_trailer(&header(name, checksum_b64), false).unwrap();
        assert_eq!(read_all(&mut &test_reader).unwrap(), DIGITS, "{name}");
        let got = test_reader.content_crc().expect("verified checksum is reported");
        assert!(got.values().any(|test_value| test_value == checksum_b64), "{name}: {got:?}");
        assert!(test_reader.content_crc_type().is_set());
    }
}

#[test]
fn a_wrong_checksum_fails_the_read_with_a_typed_mismatch() {
    let test_reader = reader(DIGITS);
    test_reader.add_checksum_no_trailer(&header("x-amz-checksum-crc32", "AAAAAA=="), false).unwrap();
    let error = read_all(&mut &test_reader).expect_err("checksum differs");
    let test_cause = cause::<ChecksumMismatch>(&error).expect("ChecksumMismatch");
    assert_eq!((test_cause.algorithm.as_str(), test_cause.want.as_str(), test_cause.got.as_str()), ("CRC32", "AAAAAA==", DIGITS_CRC32_B64));
}

#[test]
fn a_truncated_stream_fails_a_content_checksum() {
    let reader = new_reader(&ctx(), src(&DIGITS[..5]), Options { size: 9, actual_size: 9, ..Default::default() }).unwrap();
    reader.add_checksum_no_trailer(&header("x-amz-checksum-crc32", DIGITS_CRC32_B64), false).unwrap();
    assert!(cause::<ChecksumMismatch>(&read_all(&mut &reader).unwrap_err()).is_some());
}

#[test]
fn ignore_value_transfers_the_checksum_without_verifying() {
    let test_reader = reader(DIGITS);
    test_reader.add_checksum_no_trailer(&header("x-amz-checksum-crc32", "AAAAAA=="), true).unwrap();
    assert_eq!(read_all(&mut &test_reader).unwrap(), DIGITS);
    assert_eq!(test_reader.checksum().unwrap().encoded, "AAAAAA==");
}

#[test]
fn invalid_checksum_headers_are_rejected_when_added() {
    let test_reader = reader(DIGITS);
    for bad in [header("x-amz-checksum-crc32", "AAAA"), header("x-amz-checksum-bogus", "x")] {
        let error = test_reader.add_checksum_no_trailer(&bad, false).unwrap_err();
        assert!(s3lite_errkit::find::<_, InvalidChecksumError>(&error).is_some());
    }
    assert!(test_reader.add_checksum_no_trailer(&http::HeaderMap::new(), false).is_ok(), "no checksum requested");
    assert!(test_reader.add_non_trailing_checksum(None, false).is_ok());
    let no_hasher = Checksum { type_: CHECKSUM_INVALID, ..Default::default() };
    assert!(test_reader.add_non_trailing_checksum(Some(&no_hasher), false).is_err(), "nothing can hash this type");
}

#[test]
fn trailing_checksum_without_a_trailer_is_a_mismatch() {
    let test_reader = reader(DIGITS);
    test_reader.add_checksum_no_trailer(&header("x-amz-trailer", "x-amz-checksum-crc32"), false).unwrap();
    let error = read_all(&mut &test_reader).expect_err("the trailer never arrived");
    assert!(cause::<ChecksumMismatch>(&error).is_some());
}

#[test]
fn server_side_checksum_is_computed_at_eof() {
    let test_reader = reader(DIGITS);
    assert_eq!(test_reader.server_side_checksum_type(), CHECKSUM_NONE);
    test_reader.add_server_side_checksum_hasher(CHECKSUM_CRC32_C);
    assert_eq!(test_reader.server_side_checksum_type(), CHECKSUM_CRC32_C);
    assert!(test_reader.server_side_checksum_result().is_none(), "not before the stream ended");
    read_all(&mut &test_reader).unwrap();
    assert_eq!(test_reader.server_side_checksum_result().unwrap().encoded, DIGITS_CRC32C_B64);
}

#[test]
fn server_side_hasher_for_an_unset_type_is_ignored() {
    let test_reader = reader(DIGITS);
    test_reader.add_server_side_checksum_hasher(CHECKSUM_NONE);
    assert_eq!(test_reader.server_side_checksum_type(), CHECKSUM_NONE);
    read_all(&mut &test_reader).unwrap();
    assert!(test_reader.server_side_checksum_result().is_none());
}

#[test]
fn a_client_checksum_takes_precedence_over_the_server_side_one() {
    let test_reader = reader(DIGITS);
    test_reader.add_server_side_checksum_hasher(CHECKSUM_SHA256);
    test_reader.add_checksum_no_trailer(&header("x-amz-checksum-crc32", DIGITS_CRC32_B64), false).unwrap();
    read_all(&mut &test_reader).unwrap();
    assert!(test_reader.server_side_checksum_result().is_none(), "only one of the two hashers is fed");
}

#[test]
fn a_checksum_that_does_not_fit_its_algorithm_is_not_reported() {
    let test_reader = reader(DIGITS);
    let short = Checksum { type_: CHECKSUM_CRC32, encoded: "AQ==".into(), raw: vec![1], want_parts: 0 };
    test_reader.add_non_trailing_checksum(Some(&short), true).unwrap();
    assert!(test_reader.content_crc().is_none() && test_reader.checksum().is_none());
    assert_eq!(test_reader.content_crc_type(), CHECKSUM_CRC32, "the type is still what the client asked for");
}
