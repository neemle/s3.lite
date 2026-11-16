//! `GetContentChecksum` and friends: the `x-amz-checksum-*` request headers.
use super::common::*;
use s3lite_gostd::vendor::net_http::Header;
use s3lite_hash::internal::hash::*;

fn headers(pairs: &[(&str, &str)]) -> Header {
    let mut h = Header::new();
    for (k, v) in pairs {
        h.Set(k, v);
    }
    h
}

#[test]
fn single_checksum_header_is_decoded() {
    let h = headers(&[("x-amz-checksum-crc32", DIGITS_CRC32_B64)]);
    let c = GetContentChecksum(&h).unwrap().expect("checksum");
    assert_eq!((c.Type, c.Encoded.as_str(), c.Raw.len()), (ChecksumCRC32, DIGITS_CRC32_B64, 4));
    assert!(GetContentChecksum(&Header::new()).unwrap().is_none(), "no header, no checksum");
}

#[test]
fn malformed_values_and_unknown_checksum_headers_are_invalid() {
    let wrong_len = headers(&[("x-amz-checksum-crc32", "AAAA")]);
    let not_b64 = headers(&[("x-amz-checksum-sha256", "%%%")]);
    let unknown = headers(&[("x-amz-checksum-md5", "AAAA")]);
    let algo_only = headers(&[("x-amz-checksum-algorithm", "FOO")]);
    for h in [wrong_len, not_b64, unknown, algo_only] {
        let err = GetContentChecksum(&h).unwrap_err();
        assert!(s3lite_errkit::find::<_, InvalidChecksumError>(&err).is_some(), "{err}");
    }
}

#[test]
fn full_object_type_requires_a_mergeable_algorithm() {
    let ok = headers(&[("x-amz-checksum-algorithm", "CRC32C"), ("x-amz-checksum-type", "FULL_OBJECT"), ("x-amz-checksum-crc32c", DIGITS_CRC32C_B64)]);
    let c = GetContentChecksum(&ok).unwrap().unwrap();
    assert!(c.Type.FullObjectRequested() && c.Type.Is(ChecksumCRC32C));
    let sha = headers(&[("x-amz-checksum-algorithm", "SHA256"), ("x-amz-checksum-type", "FULL_OBJECT"), ("x-amz-checksum-sha256", "AAAA")]);
    assert!(GetContentChecksum(&sha).is_err());
    let crc64_composite = headers(&[("x-amz-checksum-algorithm", "CRC64NVME"), ("x-amz-checksum-type", "COMPOSITE")]);
    assert!(GetContentChecksum(&crc64_composite).is_err());
}

#[test]
fn trailer_announces_a_trailing_checksum() {
    let h = headers(&[("x-amz-trailer", "x-amz-checksum-crc32c")]);
    let c = GetContentChecksum(&h).unwrap().unwrap();
    assert!(c.Type.Trailing() && c.Type.Is(ChecksumCRC32C));
    assert!(c.Encoded.is_empty(), "the value arrives with the trailer");
}

#[test]
fn trailer_with_a_value_already_in_the_headers_uses_it() {
    let h = headers(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-crc32", DIGITS_CRC32_B64)]);
    let c = GetContentChecksum(&h).unwrap().unwrap();
    assert!(!c.Type.Trailing());
    assert_eq!(c.Encoded, DIGITS_CRC32_B64);
    let bad = headers(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-crc32", "AAAA")]);
    assert!(GetContentChecksum(&bad).is_err(), "an unparsable client value is an error, not a skipped check");
}

#[test]
fn trailer_with_duplicate_or_unknown_checksums_is_rejected() {
    let dup = headers(&[("x-amz-trailer", "x-amz-checksum-crc32, x-amz-checksum-crc32c")]);
    assert!(GetContentChecksum(&dup).is_err(), "only one checksum may be announced");
    let unknown = headers(&[("x-amz-trailer", "x-amz-checksum-bogus")]);
    assert!(GetContentChecksum(&unknown).is_err());
    let bad_type = headers(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-type", "NOPE")]);
    assert!(GetContentChecksum(&bad_type).is_err());
}

#[test]
fn header_derived_types() {
    let h = headers(&[("x-amz-checksum-algorithm", "crc32"), ("x-amz-checksum-type", "FULL_OBJECT")]);
    assert_eq!(NewChecksumHeader(&h), ChecksumCRC32 | ChecksumFullObject);
    assert!(isSupportedChecksumHeader("X-Amz-Checksum-Mode"));
    assert!(isSupportedChecksumHeader("x-amz-checksum-sha1"));
    assert!(!isSupportedChecksumHeader("x-amz-checksum-md5"));
    assert!(hasUnsupportedChecksumHeader(&headers(&[("x-amz-checksum-md5", "x")])));
    assert!(!hasUnsupportedChecksumHeader(&headers(&[("x-amz-checksum-crc32", "x")])));
}

#[test]
fn checksum_map_view_is_empty_for_invalid_checksums() {
    let c = NewChecksumFromData(ChecksumCRC32, DIGITS).unwrap();
    let m = c.AsMap().unwrap();
    assert_eq!(m["CRC32"], DIGITS_CRC32_B64);
    assert_eq!(m["x-amz-checksum-type"], "FULL_OBJECT");
    assert!(Checksum { Type: ChecksumInvalid, ..Default::default() }.AsMap().is_none());
}
