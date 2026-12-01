//! Which checksum the request headers ask for, and the CRC-64/NVMe table update behind it.
use super::*;
use crate::internal::hash::checksum::{CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_SHA1, CHECKSUM_SHA256};

const CRC32_VALUE: &str = "y/Q5Jg==";
const SHA256_VALUE: &str = "LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=";

fn headers(pairs: &[(&str, &str)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a header name"), http::HeaderValue::from_str(value).expect("a header value"));
    }
    map
}

#[test]
fn the_algorithm_header_selects_the_checksum() {
    let asked = headers(&[(xhttp::AMZ_CHECKSUM_ALGO, "CRC32"), (xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_CRC32, CRC32_VALUE.to_string()));

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_ALGO, "crc64nvme"), (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT), (xhttp::AMZ_CHECKSUM_CRC64_NVME, "rosUhgp5mIg=")]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_CRC64_NVME | CHECKSUM_FULL_OBJECT, "rosUhgp5mIg=".to_string()));

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_ALGO, "SHA256"), (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT), (xhttp::AMZ_CHECKSUM_SHA256, SHA256_VALUE)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_INVALID, String::new()), "SHA256 cannot be a full object checksum");

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_ALGO, "CRC64NVME"), (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE), (xhttp::AMZ_CHECKSUM_CRC64_NVME, "rosUhgp5mIg=")]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_INVALID, String::new()), "CRC64 has no composite form");

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_ALGO, "CRC32")]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_NONE, String::new()), "an algorithm without a value asks for nothing");

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_ALGO, "MD5"), (xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_INVALID, String::new()), "an unknown algorithm is invalid, and no value is picked up");
}

#[test]
fn the_checksum_headers_are_scanned_when_no_algorithm_is_named() {
    assert_eq!(read_content_checksum(&http::HeaderMap::new()), (CHECKSUM_NONE, String::new()));

    let cases = [
        (xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE, CHECKSUM_CRC32),
        (xhttp::AMZ_CHECKSUM_CRC32_C, "4waSgw==", CHECKSUM_CRC32_C),
        (xhttp::AMZ_CHECKSUM_SHA1, "qvTGHdzF6KLavt4PO0gs2a6pQ00=", CHECKSUM_SHA1),
        (xhttp::AMZ_CHECKSUM_SHA256, SHA256_VALUE, CHECKSUM_SHA256),
        (xhttp::AMZ_CHECKSUM_CRC64_NVME, "rosUhgp5mIg=", CHECKSUM_CRC64_NVME),
    ];
    for (name, value, expected) in cases {
        let asked = headers(&[(name, value)]);
        assert_eq!(read_content_checksum(&asked), (expected, value.to_string()), "{name} names one checksum");
    }

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE), (xhttp::AMZ_CHECKSUM_SHA256, SHA256_VALUE)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_INVALID, String::new()), "two checksums in one request are refused");

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_CRC32, CRC32_VALUE), (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_CRC32 | CHECKSUM_FULL_OBJECT, CRC32_VALUE.to_string()));

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_SHA1, "qvTGHdzF6KLavt4PO0gs2a6pQ00="), (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_INVALID, String::new()), "SHA1 cannot be merged");

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_CRC64_NVME, "rosUhgp5mIg="), (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_INVALID, String::new()), "CRC64 has no composite form");

    let asked = headers(&[(xhttp::AMZ_CHECKSUM_CRC32, ""), (xhttp::AMZ_CHECKSUM_TYPE, xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT)]);
    assert_eq!(read_content_checksum(&asked), (CHECKSUM_NONE, String::new()), "an empty value is no checksum at all");
}

#[test]
fn the_crc64_nvme_table_updates_the_state_of_a_stream() {
    assert_eq!(crc64_update(0, b""), 0, "no content leaves the state alone");
    assert_eq!(crc64_update(0, b"123456789"), 0xae8b14860a799888, "the CRC-64/NVMe check value");

    let first = crc64_update(0, b"12345");
    assert_ne!(first, 0xae8b14860a799888);
    assert_eq!(crc64_update(first, b"6789"), 0xae8b14860a799888, "the state continues where the first part ended");
    assert_eq!(crc64_update(crc64_update(0, b"a"), b"bc"), crc64_update(0, b"abc"), "byte by byte equals all at once");
    assert_eq!(crc64_update(crc64_update(0, b"123456789"), b""), 0xae8b14860a799888, "an empty part changes nothing");
}