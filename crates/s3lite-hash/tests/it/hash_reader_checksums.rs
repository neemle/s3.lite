//! Content checksums (`x-amz-checksum-*`) and server side checksums on `hash::Reader`.
use super::common::*;
use s3lite_gostd::vendor::net_http::Header;
use s3lite_hash::internal::hash::*;

fn reader(data: &[u8]) -> Reader {
    NewReader(&ctx(), src(data), data.len() as i64, "", "", data.len() as i64).unwrap()
}

fn header(name: &str, value: &str) -> Header {
    let mut h = Header::new();
    h.Set(name, value);
    h
}

#[test]
fn matching_content_checksums_pass_for_every_algorithm() {
    let cases = [
        ("x-amz-checksum-crc32", DIGITS_CRC32_B64),
        ("x-amz-checksum-crc32c", DIGITS_CRC32C_B64),
        ("x-amz-checksum-crc64nvme", DIGITS_CRC64NVME_B64),
    ];
    for (name, value) in cases {
        let r = reader(DIGITS);
        r.AddChecksumNoTrailer(&header(name, value), false).unwrap();
        assert_eq!(read_all(&mut &r).unwrap(), DIGITS, "{name}");
        let got = r.ContentCRC().expect("verified checksum is reported");
        assert!(got.values().any(|v| v == value), "{name}: {got:?}");
        assert!(r.ContentCRCType().IsSet());
    }
}

#[test]
fn a_wrong_checksum_fails_the_read_with_a_typed_mismatch() {
    let r = reader(DIGITS);
    r.AddChecksumNoTrailer(&header("x-amz-checksum-crc32", "AAAAAA=="), false).unwrap();
    let err = read_all(&mut &r).expect_err("checksum differs");
    let m = cause::<ChecksumMismatch>(&err).expect("ChecksumMismatch");
    assert_eq!((m.Algorithm.as_str(), m.Want.as_str(), m.Got.as_str()), ("CRC32", "AAAAAA==", DIGITS_CRC32_B64));
}

#[test]
fn a_truncated_stream_fails_a_content_checksum() {
    let r = NewReader(&ctx(), src(&DIGITS[..5]), 9, "", "", 9).unwrap();
    r.AddChecksumNoTrailer(&header("x-amz-checksum-crc32", DIGITS_CRC32_B64), false).unwrap();
    assert!(cause::<ChecksumMismatch>(&read_all(&mut &r).unwrap_err()).is_some());
}

#[test]
fn ignore_value_transfers_the_checksum_without_verifying() {
    let r = reader(DIGITS);
    r.AddChecksumNoTrailer(&header("x-amz-checksum-crc32", "AAAAAA=="), true).unwrap();
    assert_eq!(read_all(&mut &r).unwrap(), DIGITS);
    assert_eq!(r.Checksum().unwrap().Encoded, "AAAAAA==");
}

#[test]
fn invalid_checksum_headers_are_rejected_when_added() {
    let r = reader(DIGITS);
    for bad in [header("x-amz-checksum-crc32", "AAAA"), header("x-amz-checksum-bogus", "x")] {
        let err = r.AddChecksumNoTrailer(&bad, false).unwrap_err();
        assert!(s3lite_errkit::find::<_, InvalidChecksumError>(&err).is_some());
    }
    assert!(r.AddChecksumNoTrailer(&Header::new(), false).is_ok(), "no checksum requested");
    assert!(r.AddNonTrailingChecksum(None, false).is_ok());
    let no_hasher = Checksum { Type: ChecksumInvalid, ..Default::default() };
    assert!(r.AddNonTrailingChecksum(Some(&no_hasher), false).is_err(), "nothing can hash this type");
}

#[test]
fn trailing_checksum_without_a_trailer_is_a_mismatch() {
    let r = reader(DIGITS);
    r.AddChecksumNoTrailer(&header("x-amz-trailer", "x-amz-checksum-crc32"), false).unwrap();
    let err = read_all(&mut &r).expect_err("the trailer never arrived");
    assert!(cause::<ChecksumMismatch>(&err).is_some());
}

#[test]
fn server_side_checksum_is_computed_at_eof() {
    let r = reader(DIGITS);
    assert_eq!(r.ServerSideChecksumType(), ChecksumNone);
    r.AddServerSideChecksumHasher(ChecksumCRC32C);
    assert_eq!(r.ServerSideChecksumType(), ChecksumCRC32C);
    assert!(r.ServerSideChecksumResult().is_none(), "not before the stream ended");
    read_all(&mut &r).unwrap();
    assert_eq!(r.ServerSideChecksumResult().unwrap().Encoded, DIGITS_CRC32C_B64);
}

#[test]
fn server_side_hasher_for_an_unset_type_is_ignored() {
    let r = reader(DIGITS);
    r.AddServerSideChecksumHasher(ChecksumNone);
    assert_eq!(r.ServerSideChecksumType(), ChecksumNone);
    read_all(&mut &r).unwrap();
    assert!(r.ServerSideChecksumResult().is_none());
}

#[test]
fn a_client_checksum_takes_precedence_over_the_server_side_one() {
    let r = reader(DIGITS);
    r.AddServerSideChecksumHasher(ChecksumSHA256);
    r.AddChecksumNoTrailer(&header("x-amz-checksum-crc32", DIGITS_CRC32_B64), false).unwrap();
    read_all(&mut &r).unwrap();
    assert!(r.ServerSideChecksumResult().is_none(), "only one of the two hashers is fed");
}
