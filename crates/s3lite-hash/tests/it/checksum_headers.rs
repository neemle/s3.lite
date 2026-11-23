//! `GetContentChecksum` and friends: the `x-amz-checksum-*` request headers.
use crate::common::{DIGITS, DIGITS_CRC32C_B64, DIGITS_CRC32_B64, headers};
use s3lite_hash::internal::hash::{
    CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_FULL_OBJECT, CHECKSUM_INVALID, Checksum,
    InvalidChecksumError, get_content_checksum, has_unsupported_checksum_header,
    is_supported_checksum_header, new_checksum_from_data, new_checksum_header,
};
use base64::Engine as _;

#[test]
fn single_checksum_header_is_decoded() {
    let header_map = headers(&[("x-amz-checksum-crc32", DIGITS_CRC32_B64)]);
    let content_checksum = get_content_checksum(&header_map).unwrap().expect("checksum");
    assert_eq!((content_checksum.type_, content_checksum.encoded.as_str(), content_checksum.raw.len()), (CHECKSUM_CRC32, DIGITS_CRC32_B64, 4));
    assert!(get_content_checksum(&http::HeaderMap::new()).unwrap().is_none(), "no header, no checksum");
}

#[test]
fn malformed_values_and_unknown_checksum_headers_are_invalid() {
    let wrong_len = headers(&[("x-amz-checksum-crc32", "AAAA")]);
    let not_b64 = headers(&[("x-amz-checksum-sha256", "%%%")]);
    let unknown = headers(&[("x-amz-checksum-md5", "AAAA")]);
    let algo_only = headers(&[("x-amz-checksum-algorithm", "FOO")]);
    for header_map in [wrong_len, not_b64, unknown, algo_only] {
        let error = get_content_checksum(&header_map).unwrap_err();
        assert!(s3lite_errkit::find::<_, InvalidChecksumError>(&error).is_some(), "{error}");
    }
}

#[test]
fn full_object_type_requires_a_mergeable_algorithm() {
    let ok = headers(&[("x-amz-checksum-algorithm", "CRC32C"), ("x-amz-checksum-type", "FULL_OBJECT"), ("x-amz-checksum-crc32c", DIGITS_CRC32C_B64)]);
    let content_checksum = get_content_checksum(&ok).unwrap().unwrap();
    assert!(content_checksum.type_.full_object_requested() && content_checksum.type_.is(CHECKSUM_CRC32_C));
    let sha = headers(&[("x-amz-checksum-algorithm", "SHA256"), ("x-amz-checksum-type", "FULL_OBJECT"), ("x-amz-checksum-sha256", "AAAA")]);
    assert!(get_content_checksum(&sha).is_err());
    let crc64_composite = headers(&[("x-amz-checksum-algorithm", "CRC64NVME"), ("x-amz-checksum-type", "COMPOSITE")]);
    assert!(get_content_checksum(&crc64_composite).is_err());
}

#[test]
fn trailer_announces_a_trailing_checksum() {
    let header_map = headers(&[("x-amz-trailer", "x-amz-checksum-crc32c")]);
    let content_checksum = get_content_checksum(&header_map).unwrap().unwrap();
    assert!(content_checksum.type_.trailing() && content_checksum.type_.is(CHECKSUM_CRC32_C));
    assert!(content_checksum.encoded.is_empty(), "the value arrives with the trailer");
}

#[test]
fn trailer_with_a_value_already_in_the_headers_uses_it() {
    let header_map = headers(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-crc32", DIGITS_CRC32_B64)]);
    let content_checksum = get_content_checksum(&header_map).unwrap().unwrap();
    assert!(!content_checksum.type_.trailing());
    assert_eq!(content_checksum.encoded, DIGITS_CRC32_B64);
    let bad = headers(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-crc32", "AAAA")]);
    assert!(get_content_checksum(&bad).is_err(), "an unparsable client value is an error, not a skipped check");
}

#[test]
fn trailer_with_duplicate_or_unknown_checksums_is_rejected() {
    let dup = headers(&[("x-amz-trailer", "x-amz-checksum-crc32, x-amz-checksum-crc32c")]);
    assert!(get_content_checksum(&dup).is_err(), "only one checksum may be announced");
    let unknown = headers(&[("x-amz-trailer", "x-amz-checksum-bogus")]);
    assert!(get_content_checksum(&unknown).is_err());
    let bad_type = headers(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-type", "NOPE")]);
    assert!(get_content_checksum(&bad_type).is_err());
}

#[test]
fn header_derived_types() {
    let header_map = headers(&[("x-amz-checksum-algorithm", "crc32"), ("x-amz-checksum-type", "FULL_OBJECT")]);
    assert_eq!(new_checksum_header(&header_map), CHECKSUM_CRC32 | CHECKSUM_FULL_OBJECT);
    assert!(is_supported_checksum_header("X-Amz-Checksum-Mode"));
    assert!(is_supported_checksum_header("x-amz-checksum-sha1"));
    assert!(!is_supported_checksum_header("x-amz-checksum-md5"));
    assert!(has_unsupported_checksum_header(&headers(&[("x-amz-checksum-md5", "x")])));
    assert!(!has_unsupported_checksum_header(&headers(&[("x-amz-checksum-crc32", "x")])));
}

#[test]
fn checksum_map_view_is_empty_for_invalid_checksums() {
    let checksum_from_data = new_checksum_from_data(CHECKSUM_CRC32, DIGITS).unwrap();
    let checksum_map = checksum_from_data.as_map().unwrap();
    assert_eq!(checksum_map["CRC32"], DIGITS_CRC32_B64);
    assert_eq!(checksum_map["x-amz-checksum-type"], "FULL_OBJECT");
    assert!(Checksum { type_: CHECKSUM_INVALID, ..Default::default() }.as_map().is_none());
}
