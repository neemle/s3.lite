//! Request header handling: which SSE type is requested and how the headers parse.
use crate::common::{ErrOf, b64, hdr, text};
use anyhow::anyhow;
use md5::Md5;
use s3lite_crypto::internal::crypto::{
    S3, S3KMS, SSEC, SSE_COPY, Type, error, is_requested, key, remove_sensitive_headers, requested,
};
use base64::Engine as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use http::HeaderMap;
use s3lite_http::internal::http as xhttp;

fn md5_b64(bytes: &[u8]) -> String {
    use md5::{Digest, Md5};
    b64(&Md5::digest(bytes))
}

fn ssec_headers(key: &[u8], md5_of: &[u8]) -> HeaderMap {
    hdr(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &b64(key)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &md5_b64(md5_of)),
    ])
}

fn kind(headers: HeaderMap) -> Option<String> {
    is_requested(&headers).0.map(s3lite_crypto::internal::crypto::Type::string)
}

#[test]
fn requested_type_follows_the_sse_headers() {
    assert_eq!(kind(hdr(&[])), None);
    assert_eq!(kind(hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")])), Some("SSE-S3".into()));
    assert_eq!(kind(hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms")])), Some("SSE-KMS".into()));
    assert_eq!(kind(hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "k")])), Some("SSE-KMS".into()));
    assert_eq!(kind(hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, "e30=")])), Some("SSE-KMS".into()));
    assert_eq!(kind(hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "x")])), Some("SSE-C".into()));
    assert!(requested(&hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256")])));
    assert!(!requested(&hdr(&[("X-Other", "1")])));
}

#[test]
fn sse_s3_accepts_only_aes256() {
    assert!(S3.parse_http(&hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")])).is_ok());
    let error = S3.parse_http(&hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms")])).err_of();
    assert!(text(&error).contains("encryption method is not supported"));
}

#[test]
fn sse_c_parses_the_client_key_and_checks_its_md5() {
    let key = [0x42u8; 32];
    assert_eq!(SSEC.parse_http(&ssec_headers(&key, &key)).unwrap(), key);
    let error = SSEC.parse_http(&ssec_headers(&key, b"other")).err_of();
    assert!(text(&error).contains("does not match the computed MD5"), "{}", text(&error));
}

#[test]
fn sse_c_rejects_each_malformed_header_with_its_own_error() {
    let ok = ssec_headers(&[1u8; 32], &[1u8; 32]);
    let mut wrong_alg = ok.clone();
    wrong_alg.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES128".parse().unwrap());
    let mut no_key = ok.clone();
    no_key.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY);
    let mut no_md5 = ok.clone();
    no_md5.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5);
    let short = ssec_headers(&[1u8; 16], &[1u8; 16]);
    let cases = [
        (wrong_alg, "algorithm is not supported"),
        (no_key, "missing the customer key"),
        (no_md5, "missing the customer key MD5"),
        (short, "client key is invalid"),
    ];
    for (headers, want) in cases {
        let got = text(&SSEC.parse_http(&headers).err_of());
        assert!(got.contains(want), "{want} vs {got}");
    }
}

#[test]
fn sse_copy_uses_the_copy_source_headers() {
    let key = [7u8; 32];
    let header_map = hdr(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, &b64(&key)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5, &md5_b64(&key)),
    ]);
    assert!(SSE_COPY.is_requested(&header_map) && !SSEC.is_requested(&header_map));
    assert_eq!(SSE_COPY.parse_http(&header_map).unwrap(), key);
    assert!(SSE_COPY.parse_http(&hdr(&[])).is_err());
}

#[test]
fn sse_kms_parses_key_id_arn_prefix_and_context() {
    let ctx = b64(br#"{"project":"x"}"#);
    let header_map = hdr(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "arn:aws:kms:my-key"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &ctx),
    ]);
    let (id, context) = S3KMS.parse_http(Some(&header_map)).unwrap();
    assert_eq!(id, "my-key");
    assert_eq!(context.unwrap().get("project").map(String::as_str), Some("x"));
}

#[test]
fn sse_kms_rejects_bad_requests() {
    let base = (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms");
    assert!(S3KMS.parse_http(None).is_err());
    assert!(S3KMS.parse_http(Some(&hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")]))).is_err());
    let spaced = hdr(&[base, (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, " key")]);
    assert!(text(&S3KMS.parse_http(Some(&spaced)).err_of()).contains("unsupported characters"));
    for ctx in ["!!not base64!!".to_string(), b64(b"not json"), b64(&[0xff, 0xfe])] {
        let header_map = hdr(&[base, (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &ctx)]);
        let error = S3KMS.parse_http(Some(&header_map)).err_of();
        assert!(text(&error).contains("KMS context must be valid"), "{ctx}: {}", text(&error));
    }
}

#[test]
fn sensitive_headers_are_removed() {
    let mut header_map = hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "k"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, "k"), ("X-Keep", "1")]);
    remove_sensitive_headers(&mut header_map);
    assert!(!header_map.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY) && !header_map.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY));
    assert_eq!(header_map.get("X-Keep").unwrap(), "1");
}

/// The three SSE-C key headers of a request and of a copy source, as (is_requested, parse_http) pairs.
type Parser = fn(&HeaderMap) -> anyhow::Result<[u8; 32]>;

fn customer_key_parsers() -> [(&'static str, [&'static str; 3], Parser, fn(&HeaderMap) -> bool); 2] {
    [
        (
            "SSE-C",
            [xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5],
            |headers| SSEC.parse_http(headers),
            |headers| SSEC.is_requested(headers),
        ),
        (
            "SSE-C copy source",
            [xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5],
            |headers| SSE_COPY.parse_http(headers),
            |headers| SSE_COPY.is_requested(headers),
        ),
    ]
}

#[test]
fn each_one_of_the_three_customer_key_headers_alone_requests_sse_c() {
    for (what, names, _, is_requested) in customer_key_parsers() {
        assert!(!is_requested(&hdr(&[("X-Other", "1")])), "{what}: no key header");
        for name in names {
            assert!(is_requested(&hdr(&[(name, "x")])), "{what}: {name}");
        }
    }
}

#[test]
fn customer_key_headers_of_the_request_and_of_the_copy_source_are_checked_the_same_way() {
    let key = [3u8; 32];
    for (what, [algorithm, key_name, md5_name], parse, _) in customer_key_parsers() {
        let valid = [(algorithm, "AES256".to_string()), (key_name, b64(&key)), (md5_name, md5_b64(&key))];
        let with = |name: &str, value: Option<String>| {
            let mut pairs: Vec<(&str, String)> = valid.iter().filter(|(candidate, _)| *candidate != name).cloned().collect();
            pairs.extend(value.map(|value| (name, value)));
            let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(name, value)| (*name, value.as_str())).collect();
            hdr(&borrowed)
        };
        assert_eq!(parse(&with(algorithm, Some("AES256".into()))).unwrap(), key, "{what}: the valid headers");
        let cases = [
            (with(algorithm, Some("AES128".into())), "algorithm is not supported"),
            (with(algorithm, None), "algorithm is not supported"),
            (with(key_name, None), "missing the customer key"),
            (with(md5_name, None), "missing the customer key MD5"),
            (with(key_name, Some("!!not base64!!".into())), "client key is invalid"),
            (with(key_name, Some(b64(&[3u8; 31]))), "client key is invalid"),
            (with(md5_name, Some("!!not base64!!".into())), "does not match the computed MD5"),
            (with(md5_name, Some(md5_b64(b"another key"))), "does not match the computed MD5"),
        ];
        for (headers, want) in cases {
            let got = text(&parse(&headers).err_of());
            assert!(got.contains(want), "{what}: wanted `{want}` in `{got}`");
        }
    }
}

#[test]
fn sse_kms_context_headers_without_a_readable_value_are_invalid() {
    let mut headers = hdr(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms")]);
    headers.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, http::HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap());
    let error = S3KMS.parse_http(Some(&headers)).err_of();
    assert!(text(&error).contains("KMS context must be valid base64-encoded JSON"), "{}", text(&error));
}

#[test]
fn every_encryption_request_is_recognised_by_requested() {
    let requests = [
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "k"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "x"),
    ];
    for (name, value) in requests {
        assert!(requested(&hdr(&[(name, value)])), "{name}: {value}");
    }
}
