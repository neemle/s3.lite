//! The checksum headers: what a client may promise, what a response may repeat, and what is refused.
use super::*;
use crate::internal::hash::checksum::{CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_INVALID, CHECKSUM_SHA256};
use crate::internal::hash::reader::InvalidChecksumError;

const CRC32_VALUE: &str = "y/Q5Jg==";
const SHA256_VALUE: &str = "LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=";

fn is_invalid_checksum(error: &Error) -> bool {
    s3lite_errkit::find::<_, InvalidChecksumError>(error).is_some()
}

fn header(name: &str, value: &str) -> http::HeaderMap {
    let mut headers = http::HeaderMap::new();
    headers.insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a header name"), http::HeaderValue::from_str(value).expect("a header value"));
    headers
}

#[test]
fn a_value_becomes_a_checksum_only_when_the_algorithm_and_length_fit() {
    assert!(new_checksum_with_type(CHECKSUM_NONE, CRC32_VALUE).is_none(), "no algorithm hashes nothing");
    assert!(new_checksum_with_type(CHECKSUM_INVALID, CRC32_VALUE).is_none());
    assert!(new_checksum_with_type(CHECKSUM_MULTIPART, CRC32_VALUE).is_none(), "a flag without an algorithm is not a checksum");

    let checksum = new_checksum_with_type(CHECKSUM_CRC32, CRC32_VALUE).expect("a CRC32 value");
    assert_eq!((checksum.type_, checksum.encoded.as_str(), checksum.raw.len(), checksum.want_parts), (CHECKSUM_CRC32, CRC32_VALUE, 4, 0));

    let composite = new_checksum_with_type(CHECKSUM_CRC32, "y/Q5Jg==-3").expect("a composite value");
    assert_eq!(composite.type_, CHECKSUM_CRC32 | CHECKSUM_MULTIPART, "a part count makes it multipart");
    assert_eq!((composite.encoded.as_str(), composite.want_parts), (CRC32_VALUE, 3));

    assert!(new_checksum_with_type(CHECKSUM_CRC32, "y/Q5Jg==-3-2").is_none(), "three fields are not a checksum");
    assert!(new_checksum_with_type(CHECKSUM_CRC32, "y/Q5Jg==-x").is_none(), "the part count must be a number");
    assert!(new_checksum_with_type(CHECKSUM_CRC32, "not base64!").is_none(), "the value must decode");
    assert!(new_checksum_with_type(CHECKSUM_CRC32, "AAAA").is_none(), "three bytes are not a CRC32");
    assert!(new_checksum_with_type(CHECKSUM_CRC32, "-3").is_none(), "an empty value has no digest");
}

#[test]
fn the_algorithm_name_and_value_make_a_checksum() {
    let checksum = new_checksum_string("crc32", CRC32_VALUE).expect("a known algorithm, any case");
    assert_eq!(checksum.type_, CHECKSUM_CRC32);
    assert_eq!(new_checksum_string("CRC32C", "4waSgw==").expect("CRC32C").type_, CHECKSUM_CRC32_C);
    assert!(new_checksum_string("MD5", CRC32_VALUE).is_none(), "an unknown algorithm is refused");
    assert!(new_checksum_string("", CRC32_VALUE).is_none(), "no algorithm is no checksum");
    assert_eq!(new_checksum_string("SHA256", SHA256_VALUE).expect("SHA256").raw.len(), 32);
}

#[test]
fn the_stored_bytes_are_read_back_as_one_checksum() {
    assert!(checksum_from_bytes(&[]).is_none(), "nothing was stored");
    assert!(checksum_from_bytes(&[0x80]).is_none(), "the type uvarint never ends");
    assert!(checksum_from_bytes(&[0x40, 0x00]).is_none(), "a type without an algorithm has no digest length");
    assert!(checksum_from_bytes(&[0x08, 1, 2]).is_none(), "the digest is cut short");

    let checksum = checksum_from_bytes(&[0x08, 0xcb, 0xf4, 0x39, 0x26]).expect("a plain CRC32");
    assert_eq!((checksum.type_, checksum.encoded.as_str(), checksum.want_parts), (CHECKSUM_CRC32, CRC32_VALUE, 0));

    let composite = checksum_from_bytes(&[0x48, 0xcb, 0xf4, 0x39, 0x26, 0x03]).expect("a composite CRC32");
    assert_eq!((composite.type_, composite.want_parts), (CHECKSUM_CRC32 | CHECKSUM_MULTIPART, 3));
    assert!(checksum_from_bytes(&[0x48, 0xcb, 0xf4, 0x39, 0x26]).is_none(), "a multipart checksum must carry its count");
    assert!(checksum_from_bytes(&[0x48, 0xcb, 0xf4, 0x39, 0x26, 0x80]).is_none(), "the count uvarint never ends");

    let with_parts = checksum_from_bytes(&[0xc8, 0x01, 0xcb, 0xf4, 0x39, 0x26, 0x02, 1, 1, 1, 1, 2, 2, 2, 2]).expect("the count fits the stored digests");
    assert_eq!((with_parts.type_, with_parts.want_parts), (CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, 2));
    assert!(checksum_from_bytes(&[0xc8, 0x01, 0xcb, 0xf4, 0x39, 0x26, 0x03, 1, 1, 1, 1]).is_none(), "three parts were counted, one was stored");

    let two_algorithms = checksum_from_bytes(&[0x0a, 0xcb, 0xf4, 0x39, 0x26]).expect("a stored type may carry two base algorithms");
    assert_eq!(two_algorithms.type_, CHECKSUM_CRC32 | CHECKSUM_SHA256, "the first algorithm decides the digest length");

    let only_the_first = checksum_from_bytes(&[0x08, 0xcb, 0xf4, 0x39, 0x26, 0x02, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7]);
    assert_eq!(only_the_first.expect("the first checksum of the stream").type_, CHECKSUM_CRC32, "only the first stored checksum is returned");
}

#[test]
fn the_response_repeats_the_checksum_that_was_checked() {
    let source = header(xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE);
    let mut response = http::HeaderMap::new();
    transfer_checksum_header(&mut response, &source, None);
    assert_eq!(response.get(xhttp::AMZ_CHECKSUM_CRC32).expect("the value is transferred"), CRC32_VALUE);

    let mut response = http::HeaderMap::new();
    transfer_checksum_header(&mut response, &http::HeaderMap::new(), None);
    assert!(response.is_empty(), "nothing was promised");
}

#[test]
fn a_trailing_checksum_is_taken_from_the_trailer_that_arrived() {
    let source = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_SHA256);

    let mut response = http::HeaderMap::new();
    transfer_checksum_header(&mut response, &source, None);
    assert!(response.is_empty(), "there is no trailer at all");

    let mut response = http::HeaderMap::new();
    transfer_checksum_header(&mut response, &source, Some(&http::HeaderMap::new()));
    assert!(response.is_empty(), "the trailer never carried the value");

    let mut response = http::HeaderMap::new();
    transfer_checksum_header(&mut response, &source, Some(&header(xhttp::AMZ_CHECKSUM_SHA256, SHA256_VALUE)));
    assert_eq!(response.get(xhttp::AMZ_CHECKSUM_SHA256).expect("the trailer value"), SHA256_VALUE);
}

#[test]
fn an_unsupported_checksum_header_stops_the_transfer() {
    let source = header("x-amz-checksum-md5", "AAA=");
    let mut response = http::HeaderMap::new();
    transfer_checksum_header(&mut response, &source, None);
    assert!(response.is_empty(), "the request is refused, so nothing is answered");
}

#[test]
fn the_supported_checksum_header_names_are_pinned() {
    assert!(is_supported_checksum_header(xhttp::AMZ_CHECKSUM_ALGO));
    assert!(is_supported_checksum_header("X-Amz-Checksum-Type"));
    assert!(is_supported_checksum_header("x-amz-checksum-mode"));
    assert!(is_supported_checksum_header("x-amz-checksum-crc32"));
    assert!(is_supported_checksum_header("X-AMZ-CHECKSUM-CRC32C"));
    assert!(is_supported_checksum_header("x-amz-checksum-sha1"));
    assert!(is_supported_checksum_header("x-amz-checksum-sha256"));
    assert!(is_supported_checksum_header("x-amz-checksum-crc64nvme"));
    assert!(!is_supported_checksum_header("x-amz-checksum-md5"));
    assert!(!is_supported_checksum_header("content-md5"));

    let mut headers = header(xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE);
    assert!(!has_unsupported_checksum_header(&headers));
    headers.insert(http::HeaderName::from_bytes("x-amz-checksum-md5".as_bytes()).expect("a header name"), http::HeaderValue::from_static("AAA="));
    assert!(has_unsupported_checksum_header(&headers), "a checksum this server cannot verify");

    let headers = header("x-amz-meta-checksum", "1");
    assert!(!has_unsupported_checksum_header(&headers), "not a checksum header at all");
}

#[test]
fn only_the_values_that_parse_are_written_to_the_response() {
    let mut checksums = HashMap::new();
    checksums.insert("CRC32".to_string(), CRC32_VALUE.to_string());
    checksums.insert(xhttp::AMZ_CHECKSUM_TYPE.to_string(), xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE.to_string());
    checksums.insert("MD5".to_string(), "AAA=".to_string());

    let mut response = http::HeaderMap::new();
    add_checksum_header(&mut response, &checksums);
    assert_eq!(response.get(xhttp::AMZ_CHECKSUM_CRC32).expect("the checksum"), CRC32_VALUE);
    assert_eq!(response.get(xhttp::AMZ_CHECKSUM_TYPE).expect("the object type"), xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE);
    assert_eq!(response.keys().count(), 2, "an unknown algorithm adds no header");
}

#[test]
fn a_value_http_rejects_is_not_written_to_the_response() {
    let mut checksums = HashMap::new();
    checksums.insert(xhttp::AMZ_CHECKSUM_TYPE.to_string(), "COMPOSITE\n".to_string());
    let mut response = http::HeaderMap::new();
    add_checksum_header(&mut response, &checksums);
    assert!(response.is_empty(), "the guard keeps an unusable value out of the response instead of failing");
}

#[test]
fn a_trailer_header_promises_the_checksum_it_names() {
    let headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_CRC32);
    let checksum = get_content_checksum(&headers).expect("a promise is not an error").expect("one checksum was promised");
    assert!(checksum.type_.is(CHECKSUM_CRC32) && checksum.type_.trailing());
    assert_eq!(checksum.encoded, String::new(), "the value arrives with the body");

    let headers = header(xhttp::AMZ_TRAILER, "content-md5");
    assert!(get_content_checksum(&headers).expect("a non checksum trailer is ignored").is_none());
}

#[test]
fn a_checksum_advertised_as_trailer_but_sent_as_a_header_is_honored() {
    let mut headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_CRC32);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_CRC32.as_bytes()).expect("a header name"), http::HeaderValue::from_static(CRC32_VALUE));
    let checksum = get_content_checksum(&headers).expect("the value is read from the headers").expect("one checksum");
    assert_eq!(checksum.encoded, CRC32_VALUE);
    assert!(!checksum.type_.trailing(), "no trailer is awaited any more");
}

#[test]
fn a_malformed_or_duplicated_trailer_checksum_is_an_error() {
    let mut headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_CRC32);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_CRC32.as_bytes()).expect("a header name"), http::HeaderValue::from_static("not base64!"));
    let error = get_content_checksum(&headers).expect_err("a malformed checksum is not skipped");
    assert!(is_invalid_checksum(&error), "{error}");

    let headers = header(xhttp::AMZ_TRAILER, "x-amz-checksum-crc32,x-amz-checksum-sha1");
    let error = get_content_checksum(&headers).expect_err("two checksums in one trailer");
    assert!(is_invalid_checksum(&error), "{error}");

    let headers = header(xhttp::AMZ_TRAILER, "x-amz-checksum-md5");
    let error = get_content_checksum(&headers).expect_err("an unsupported checksum cannot be trailed");
    assert!(is_invalid_checksum(&error), "{error}");
}

#[test]
fn the_object_type_header_is_merged_into_the_promised_checksum() {
    let mut headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_CRC32);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_TYPE.as_bytes()).expect("a header name"), http::HeaderValue::from_static(xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT));
    let checksum = get_content_checksum(&headers).expect("CRC32 can be a full object").expect("one checksum");
    assert!(checksum.type_.is(CHECKSUM_FULL_OBJECT));

    let mut headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_CRC32);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_TYPE.as_bytes()).expect("a header name"), http::HeaderValue::from_static(xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE));
    let checksum = get_content_checksum(&headers).expect("CRC32 can be composite").expect("one checksum");
    assert!(!checksum.type_.is(CHECKSUM_FULL_OBJECT));

    let mut headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_SHA256);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_TYPE.as_bytes()).expect("a header name"), http::HeaderValue::from_static(xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT));
    let error = get_content_checksum(&headers).expect_err("SHA256 cannot be merged into a full object");
    assert!(is_invalid_checksum(&error), "{error}");

    let mut headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_CRC64_NVME);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_TYPE.as_bytes()).expect("a header name"), http::HeaderValue::from_static(xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE));
    let error = get_content_checksum(&headers).expect_err("CRC64 has no composite form");
    assert!(is_invalid_checksum(&error), "{error}");

    let mut headers = header(xhttp::AMZ_TRAILER, xhttp::AMZ_CHECKSUM_CRC32);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_TYPE.as_bytes()).expect("a header name"), http::HeaderValue::from_static("SOMETHING_ELSE"));
    let error = get_content_checksum(&headers).expect_err("an unknown object type");
    assert!(is_invalid_checksum(&error), "{error}");
}

#[test]
fn a_plain_checksum_header_is_read_without_a_trailer() {
    assert!(get_content_checksum(&http::HeaderMap::new()).expect("no header is no checksum and no error").is_none());

    let headers = header(xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE);
    let checksum = get_content_checksum(&headers).expect("a header checksum").expect("one checksum");
    assert_eq!((checksum.type_, checksum.encoded.as_str()), (CHECKSUM_CRC32, CRC32_VALUE));

    let headers = header(xhttp::AMZ_CHECKSUM_CRC32, "not base64!");
    let error = get_content_checksum(&headers).expect_err("the value cannot be a CRC32");
    assert!(is_invalid_checksum(&error), "{error}");

    let mut headers = header(xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE);
    headers.insert(http::HeaderName::from_bytes(xhttp::AMZ_CHECKSUM_SHA1.as_bytes()).expect("a header name"), http::HeaderValue::from_static("qvTGHdzF6KLavt4PO0gs2a6pQ00="));
    let error = get_content_checksum(&headers).expect_err("two checksum algorithms in one request");
    assert!(is_invalid_checksum(&error), "{error}");
}