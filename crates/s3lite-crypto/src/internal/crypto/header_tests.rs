//! The three SSE-C request headers: what they must carry before a client key is accepted.
use super::*;
use crate::internal::http as xhttp;

const CLIENT_KEY: [u8; 32] = [7u8; 32];

fn request(pairs: &[(&'static str, &str)]) -> http::HeaderMap {
    let mut headers = http::HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(*name, http::HeaderValue::from_str(value).expect("a visible ASCII header value"));
    }
    headers
}

fn b64(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn sse_error(error: &anyhow::Error) -> SseError {
    *error.downcast_ref::<SseError>().expect("an SSE error")
}

#[test]
fn a_missing_or_non_ascii_header_reads_as_the_empty_string() {
    let mut headers = http::HeaderMap::new();
    assert_eq!(header_get(&headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION), "", "a missing header is empty");

    headers.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, http::HeaderValue::from_bytes(&[0xff]).expect("an opaque header value"));
    assert_eq!(header_get(&headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION), "", "a header that is not visible ASCII is empty");

    headers.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, http::HeaderValue::from_static(xhttp::AMZ_ENCRYPTION_AES));
    assert_eq!(header_get(&headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION), xhttp::AMZ_ENCRYPTION_AES);
}

#[test]
fn the_sensitive_headers_are_removed_and_the_others_stay() {
    let mut headers = request(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "a-key"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, "a-copy-key"),
        (xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, "17"),
        (xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5, "Zm9v"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES),
    ]);
    remove_sensitive_headers(&mut headers);
    for name in [
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY,
        xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH,
        xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5,
    ] {
        assert!(!headers.contains_key(name), "{name} is confidential");
    }
    assert_eq!(header_get(&headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION), xhttp::AMZ_ENCRYPTION_AES, "the SSE method is not confidential");
}

#[test]
fn one_of_the_three_headers_makes_the_customer_key_requested() {
    assert!(!CUSTOMER_KEY_HEADERS.is_requested(&request(&[])), "no header is no request");
    for name in [
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5,
    ] {
        assert!(CUSTOMER_KEY_HEADERS.is_requested(&request(&[(name, "anything")])),"{name} alone requests SSE-C");
    }
    assert!(!CUSTOMER_KEY_HEADERS.is_requested(&request(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, "anything")])),"a copy header is not the object's own");
}

#[test]
fn a_copy_header_makes_the_copy_key_requested() {
    assert!(!SSE_COPY.is_requested(&request(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "anything")])),"an SSE-C header is not a copy header");
    for name in [
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5,
    ] {
        assert!(SSE_COPY.is_requested(&request(&[(name, "anything")])),"{name} alone requests SSE-Copy");
    }
}

#[test]
fn a_customer_key_needs_the_algorithm_the_key_and_the_md5_in_that_order() {
    let error = CUSTOMER_KEY_HEADERS.parse(&request(&[])).expect_err("no header at all");
    assert_eq!(sse_error(&error), SseError::InvalidCustomerAlgorithm);

    let error = CUSTOMER_KEY_HEADERS.parse(&request(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES128")])).expect_err("a wrong algorithm");
    assert_eq!(sse_error(&error), SseError::InvalidCustomerAlgorithm);

    let headers = request(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES)]);
    let error = CUSTOMER_KEY_HEADERS.parse(&headers).expect_err("no key");
    assert_eq!(sse_error(&error), SseError::MissingCustomerKey);

    let headers = request(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &b64(CLIENT_KEY)),
    ]);
    let error = CUSTOMER_KEY_HEADERS.parse(&headers).expect_err("no MD5");
    assert_eq!(sse_error(&error), SseError::MissingCustomerKeyMD5);
}

#[test]
fn a_customer_key_must_be_base64_of_exactly_256_bits() {
    let with_md5 = |key: &str| request(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, key),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &b64(md5::Md5::digest(CLIENT_KEY))),
    ]);
    let error = CUSTOMER_KEY_HEADERS.parse(&with_md5("not base64 !")).expect_err("not base64");
    assert_eq!(sse_error(&error), SseError::InvalidCustomerKey);

    let short = b64([0u8; 16]);
    let error = CUSTOMER_KEY_HEADERS.parse(&with_md5(&short)).expect_err("a 128 bit key");
    assert_eq!(sse_error(&error), SseError::InvalidCustomerKey);

    let key = b64(CLIENT_KEY);
    let object_key = CUSTOMER_KEY_HEADERS.parse(&with_md5(&key)).expect("a 256 bit key with its MD5");
    assert_eq!(object_key, CLIENT_KEY);
}

#[test]
fn the_md5_of_the_customer_key_is_checked() {
    let key = b64(CLIENT_KEY);
    let wrong_md5 = b64(md5::Md5::digest([8u8; 32]));
    let headers = request(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &key),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &wrong_md5),
    ]);
    let error = CUSTOMER_KEY_HEADERS.parse(&headers).expect_err("the MD5 of another key");
    assert_eq!(sse_error(&error), SseError::CustomerKeyMD5Mismatch);

    let headers = request(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &key),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, "not base64 !"),
    ]);
    let error = CUSTOMER_KEY_HEADERS.parse(&headers).expect_err("the MD5 is not base64");
    assert_eq!(sse_error(&error), SseError::CustomerKeyMD5Mismatch);
}

#[test]
fn the_copy_source_headers_are_parsed_like_the_object_headers() {
    let key = b64(CLIENT_KEY);
    let md5 = b64(md5::Md5::digest(CLIENT_KEY));
    let headers = request(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, &key),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5, &md5),
    ]);
    assert_eq!(SSE_COPY.parse_http(&headers).expect("a valid copy key"), CLIENT_KEY);

    let error = SSE_COPY.parse_http(&request(&[])).expect_err("no copy header");
    assert_eq!(sse_error(&error), SseError::InvalidCustomerAlgorithm);
}