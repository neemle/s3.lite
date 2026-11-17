//! Request header handling: which SSE type is requested and how the headers parse.
use super::common::*;
use s3lite_crypto::internal::crypto::*;
use http::HeaderMap;
use s3lite_http::internal::http as xhttp;

fn md5_b64(d: &[u8]) -> String {
    use md5::{Digest, Md5};
    b64(&Md5::digest(d))
}

fn ssec_headers(key: &[u8], md5_of: &[u8]) -> HeaderMap {
    hdr(&[
        (xhttp::AmzServerSideEncryptionCustomerAlgorithm, "AES256"),
        (xhttp::AmzServerSideEncryptionCustomerKey, &b64(key)),
        (xhttp::AmzServerSideEncryptionCustomerKeyMD5, &md5_b64(md5_of)),
    ])
}

fn kind(h: HeaderMap) -> Option<String> {
    IsRequested(&h).0.map(s3lite_crypto::internal::crypto::Type::String)
}

#[test]
fn requested_type_follows_the_sse_headers() {
    assert_eq!(kind(hdr(&[])), None);
    assert_eq!(kind(hdr(&[(xhttp::AmzServerSideEncryption, "AES256")])), Some("SSE-S3".into()));
    assert_eq!(kind(hdr(&[(xhttp::AmzServerSideEncryption, "aws:kms")])), Some("SSE-KMS".into()));
    assert_eq!(kind(hdr(&[(xhttp::AmzServerSideEncryptionKmsID, "k")])), Some("SSE-KMS".into()));
    assert_eq!(kind(hdr(&[(xhttp::AmzServerSideEncryptionKmsContext, "e30=")])), Some("SSE-KMS".into()));
    assert_eq!(kind(hdr(&[(xhttp::AmzServerSideEncryptionCustomerKey, "x")])), Some("SSE-C".into()));
    assert!(Requested(&hdr(&[(xhttp::AmzServerSideEncryptionCustomerAlgorithm, "AES256")])));
    assert!(!Requested(&hdr(&[("X-Other", "1")])));
}

#[test]
fn sse_s3_accepts_only_aes256() {
    assert!(S3.ParseHTTP(&hdr(&[(xhttp::AmzServerSideEncryption, "AES256")])).is_ok());
    let err = S3.ParseHTTP(&hdr(&[(xhttp::AmzServerSideEncryption, "aws:kms")])).err_of();
    assert!(text(&err).contains("encryption method is not supported"));
}

#[test]
fn sse_c_parses_the_client_key_and_checks_its_md5() {
    let key = [0x42u8; 32];
    assert_eq!(SSEC.ParseHTTP(&ssec_headers(&key, &key)).unwrap(), key);
    let err = SSEC.ParseHTTP(&ssec_headers(&key, b"other")).err_of();
    assert!(text(&err).contains("does not match the computed MD5"), "{}", text(&err));
}

#[test]
fn sse_c_rejects_each_malformed_header_with_its_own_error() {
    let ok = ssec_headers(&[1u8; 32], &[1u8; 32]);
    let mut wrong_alg = ok.clone();
    wrong_alg.insert(xhttp::AmzServerSideEncryptionCustomerAlgorithm, "AES128".parse().unwrap());
    let mut no_key = ok.clone();
    no_key.remove(xhttp::AmzServerSideEncryptionCustomerKey);
    let mut no_md5 = ok.clone();
    no_md5.remove(xhttp::AmzServerSideEncryptionCustomerKeyMD5);
    let short = ssec_headers(&[1u8; 16], &[1u8; 16]);
    let cases = [
        (wrong_alg, "algorithm is not supported"),
        (no_key, "missing the customer key"),
        (no_md5, "missing the customer key MD5"),
        (short, "client key is invalid"),
    ];
    for (h, want) in cases {
        let got = text(&SSEC.ParseHTTP(&h).err_of());
        assert!(got.contains(want), "{want} vs {got}");
    }
}

#[test]
fn sse_copy_uses_the_copy_source_headers() {
    let key = [7u8; 32];
    let h = hdr(&[
        (xhttp::AmzServerSideEncryptionCopyCustomerAlgorithm, "AES256"),
        (xhttp::AmzServerSideEncryptionCopyCustomerKey, &b64(&key)),
        (xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5, &md5_b64(&key)),
    ]);
    assert!(SSECopy.IsRequested(&h) && !SSEC.IsRequested(&h));
    assert_eq!(SSECopy.ParseHTTP(&h).unwrap(), key);
    assert!(SSECopy.ParseHTTP(&hdr(&[])).is_err());
}

#[test]
fn sse_kms_parses_key_id_arn_prefix_and_context() {
    let ctx = b64(br#"{"project":"x"}"#);
    let h = hdr(&[
        (xhttp::AmzServerSideEncryption, "aws:kms"),
        (xhttp::AmzServerSideEncryptionKmsID, "arn:aws:kms:my-key"),
        (xhttp::AmzServerSideEncryptionKmsContext, &ctx),
    ]);
    let (id, context) = S3KMS.ParseHTTP(Some(&h)).unwrap();
    assert_eq!(id, "my-key");
    assert_eq!(context.unwrap().get("project").map(String::as_str), Some("x"));
}

#[test]
fn sse_kms_rejects_bad_requests() {
    let base = (xhttp::AmzServerSideEncryption, "aws:kms");
    assert!(S3KMS.ParseHTTP(None).is_err());
    assert!(S3KMS.ParseHTTP(Some(&hdr(&[(xhttp::AmzServerSideEncryption, "AES256")]))).is_err());
    let spaced = hdr(&[base, (xhttp::AmzServerSideEncryptionKmsID, " key")]);
    assert!(text(&S3KMS.ParseHTTP(Some(&spaced)).err_of()).contains("unsupported characters"));
    for ctx in ["!!not base64!!".to_string(), b64(b"not json"), b64(&[0xff, 0xfe])] {
        let h = hdr(&[base, (xhttp::AmzServerSideEncryptionKmsContext, &ctx)]);
        let err = S3KMS.ParseHTTP(Some(&h)).err_of();
        assert!(text(&err).contains("KMS context must be valid"), "{ctx}: {}", text(&err));
    }
}

#[test]
fn sensitive_headers_are_removed() {
    let mut h = hdr(&[(xhttp::AmzServerSideEncryptionCustomerKey, "k"), (xhttp::AmzServerSideEncryptionCopyCustomerKey, "k"), ("X-Keep", "1")]);
    RemoveSensitiveHeaders(&mut h);
    assert!(!h.contains_key(xhttp::AmzServerSideEncryptionCustomerKey) && !h.contains_key(xhttp::AmzServerSideEncryptionCopyCustomerKey));
    assert_eq!(h.get("X-Keep").unwrap(), "1");
}
