//! Object metadata written by CreateMetadata (an on-disk contract) and read back by ParseMetadata.
use crate::common::{ErrOf, b64, meta, text};
use s3lite_crypto::internal::crypto::{
    ARN_PREFIX, INSECURE_SEAL_ALGORITHM, KmsDataKey, META_ALGORITHM, META_CONTEXT,
    META_DATA_ENCRYPTION_KEY, META_IV, META_KEY_ID, META_MULTIPART, META_SEALED_KEY_KMS,
    META_SEALED_KEY_S3, META_SEALED_KEY_SSEC, META_SSEC_CRC, S3, S3KMS, SEAL_ALGORITHM, SSEC,
    SealedKey, Type, error, is_encrypted, is_multi_part, is_source_encrypted, key,
    remove_internal_entries, remove_sensitive_entries, remove_sse_headers,
};
use base64::Engine as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_crypto::internal::kms;
use s3lite_http::internal::http as xhttp;
use std::collections::HashMap;

fn sealed() -> SealedKey {
    let mut sealed_key = SealedKey { iv: [4u8; 32], algorithm: SEAL_ALGORITHM.into(), ..Default::default() };
    sealed_key.key = [5u8; 64];
    sealed_key
}

fn assert_sealed_key_names() {
    assert_eq!(META_IV, "X-S3lite-Internal-Server-Side-Encryption-Iv");
    assert_eq!(META_ALGORITHM, "X-S3lite-Internal-Server-Side-Encryption-Seal-Algorithm");
    assert_eq!(META_SEALED_KEY_SSEC, "X-S3lite-Internal-Server-Side-Encryption-Sealed-Key");
    assert_eq!(META_SEALED_KEY_S3, "X-S3lite-Internal-Server-Side-Encryption-S3-Sealed-Key");
    assert_eq!(META_SEALED_KEY_KMS, "X-S3lite-Internal-Server-Side-Encryption-Kms-Sealed-Key");
}

#[test]
fn metadata_keys_are_the_persisted_names() {
    assert_sealed_key_names();
    assert_eq!(META_KEY_ID, "X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Key-Id");
    assert_eq!(META_DATA_ENCRYPTION_KEY, "X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Sealed-Key");
    assert_eq!(META_CONTEXT, "X-S3lite-Internal-Server-Side-Encryption-Context");
    assert_eq!((META_MULTIPART, ARN_PREFIX), ("X-S3lite-Internal-Encrypted-Multipart", "arn:aws:kms:"));
    assert_eq!((SEAL_ALGORITHM, INSECURE_SEAL_ALGORITHM), ("DAREv2-HMAC-SHA256", "DARE-SHA256"));
}

#[test]
fn sse_s3_metadata_round_trips() {
    let md = S3.create_metadata(None, "my-key", b"kms-ciphertext", &sealed());
    assert_eq!(md.get(META_IV), Some(&b64(&[4u8; 32])));
    assert_eq!(md.get(META_SEALED_KEY_S3), Some(&b64(&[5u8; 64])));
    assert_eq!(md.get(META_KEY_ID).map(String::as_str), Some("my-key"));
    let (id, dek, key) = S3.parse_metadata(&md).unwrap();
    assert_eq!((id.as_str(), dek.as_slice()), ("my-key", &b"kms-ciphertext"[..]));
    assert_eq!((key.key, key.iv, key.algorithm.as_str()), ([5u8; 64], [4u8; 32], SEAL_ALGORITHM));
    assert!(S3.is_encrypted(&md) && !SSEC.is_encrypted(&md) && !S3KMS.is_encrypted(&md));
}

#[test]
fn sse_s3_without_a_kms_has_no_key_id_entries() {
    let md = S3.create_metadata(Some(meta(&[("keep", "me")])), "", &[], &sealed());
    assert!(!md.contains_key(META_KEY_ID) && !md.contains_key(META_DATA_ENCRYPTION_KEY));
    assert_eq!(md.get("keep").map(String::as_str), Some("me"));
    let (id, dek, _) = S3.parse_metadata(&md).unwrap();
    assert!(id.is_empty() && dek.is_empty());
}

#[test]
fn sse_kms_metadata_carries_the_context_as_base64_json() {
    let ctx = kms::Context::from([("k".to_string(), "v".to_string())]);
    let md = S3KMS.create_metadata(None, KmsDataKey { key_id: "key-1", ciphertext: b"dek" }, &sealed(), &ctx);
    assert_eq!(md.get(META_CONTEXT), Some(&b64(br#"{"k":"v"}"#)));
    let (id, dek, _, parsed) = S3KMS.parse_metadata(&md).unwrap();
    assert_eq!((id.as_str(), dek.as_slice(), parsed), ("key-1", &b"dek"[..], Some(ctx)));
    assert!(S3KMS.is_encrypted(&md) && !S3.is_encrypted(&md));
}

#[test]
fn sse_c_metadata_round_trips_and_accepts_the_legacy_algorithm() {
    let mut md = SSEC.create_metadata(None, &sealed());
    assert_eq!(md.len(), 3);
    assert_eq!(SSEC.parse_metadata(&md).unwrap().algorithm, SEAL_ALGORITHM);
    md.insert(META_ALGORITHM.into(), INSECURE_SEAL_ALGORITHM.into());
    assert_eq!(SSEC.parse_metadata(&md).unwrap().algorithm, INSECURE_SEAL_ALGORITHM);
    md.insert(META_ALGORITHM.into(), "other".into());
    assert!(text(&SSEC.parse_metadata(&md).err_of()).contains("seal algorithm is invalid"));
}

fn kind(map: &HashMap<String, String>) -> (Option<String>, bool) {
    let (crypto_type, encrypted) = is_encrypted(map);
    (crypto_type.map(s3lite_crypto::internal::crypto::Type::string), encrypted)
}

fn base_s3() -> HashMap<String, String> {
    S3.create_metadata(None, "k", b"dek", &sealed())
}

#[test]
fn sse_s3_parse_reports_every_missing_or_malformed_entry() {
    let cases: [(&str, Option<&str>, &str); 8] = [
        (META_IV, None, "missing the internal encryption IV"),
        (META_ALGORITHM, None, "missing the internal seal algorithm"),
        (META_SEALED_KEY_S3, None, "missing the internal sealed key"),
        (META_KEY_ID, None, "missing the internal KMS key-ID"),
        (META_DATA_ENCRYPTION_KEY, None, "missing the internal sealed KMS data key"),
        (META_IV, Some("%%%"), "encryption IV is malformed"),
        (META_ALGORITHM, Some("x"), "seal algorithm is invalid"),
        (META_SEALED_KEY_S3, Some("AAAA"), "sealed key for SSE-S3 is invalid"),
    ];
    for (key, value, want) in cases {
        let mut md = base_s3();
        match value {
            None => md.remove(key),
            Some(new_value) => md.insert(key.into(), new_value.into()),
        };
        let got = text(&S3.parse_metadata(&md).err_of());
        assert!(got.contains(want), "{key}: wanted `{want}`, got `{got}`");
    }
}

#[test]
fn sse_kms_parse_rejects_a_broken_context_entry() {
    let ctx = kms::Context::default();
    let mut md = S3KMS.create_metadata(None, KmsDataKey { key_id: "key-1", ciphertext: b"dek" }, &sealed(), &ctx);
    md.insert(META_CONTEXT.into(), "%%%".into());
    assert!(text(&S3KMS.parse_metadata(&md).err_of()).contains("not base64-encoded"));
    md.insert(META_CONTEXT.into(), b64(b"[1]"));
    assert!(text(&S3KMS.parse_metadata(&md).err_of()).contains("sealed KMS context is invalid"));
}

#[test]
fn encrypted_type_is_detected_from_the_metadata() {
    let name = |map: &HashMap<String, String>| kind(map).0;
    assert_eq!(kind(&HashMap::new()), (None, false));
    assert_eq!(name(&base_s3()), Some("SSE-S3".to_string()));
    assert_eq!(name(&SSEC.create_metadata(None, &sealed())), Some("SSE-C".to_string()));
    let kms_md = S3KMS.create_metadata(None, KmsDataKey { key_id: "k", ciphertext: b"d" }, &sealed(), &kms::Context::default());
    assert_eq!(name(&kms_md), Some("SSE-KMS".to_string()));
    for key in [META_IV, META_ALGORITHM, META_KEY_ID, META_DATA_ENCRYPTION_KEY, META_CONTEXT, META_MULTIPART] {
        assert_eq!(kind(&meta(&[(key, "x")])), (None, true), "{key} alone marks an encrypted object");
    }
}

#[test]
fn multipart_marker_and_cleanup_helpers() {
    let marked = meta(&[(META_MULTIPART, ""), ("a", "b")]);
    assert!(is_multi_part(&marked) && !is_multi_part(&base_s3()));
    let mut full = base_s3();
    full.extend(meta(&[(META_MULTIPART, "")]));
    full.insert(META_SSEC_CRC.into(), "1".into());
    full.insert("X-Other".into(), "1".into());
    remove_internal_entries(&mut full);
    assert_eq!(full.keys().collect::<Vec<_>>(), vec!["X-Other"]);
}

#[test]
fn sse_header_entries_are_removed_from_stored_metadata() {
    let all = [
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5,
    ];
    let mut md: HashMap<String, String> = all.iter().map(|k| (k.to_string(), "v".to_string())).collect();
    assert!(is_source_encrypted(&md));
    remove_sse_headers(&mut md);
    assert!(md.is_empty() && !is_source_encrypted(&md));
    let mut sensitive = meta(&[(xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, "1"), (xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5, "2"), ("keep", "3")]);
    remove_sensitive_entries(&mut sensitive);
    assert_eq!(sensitive.len(), 1);
}

#[test]
fn sse_c_parse_reports_every_missing_or_malformed_entry() {
    let base = || SSEC.create_metadata(None, &sealed());
    let cases: [(&str, Option<&str>, &str); 7] = [
        (META_IV, None, "missing the internal encryption IV"),
        (META_ALGORITHM, None, "missing the internal seal algorithm"),
        (META_SEALED_KEY_SSEC, None, "missing the internal sealed key for SSE-C"),
        (META_IV, Some("%%%"), "encryption IV is malformed"),
        (META_IV, Some("AAAA"), "encryption IV is malformed"),
        (META_ALGORITHM, Some("x"), "seal algorithm is invalid"),
        (META_SEALED_KEY_SSEC, Some("AAAA"), "sealed key for SSE-C is invalid"),
    ];
    for (key, value, want) in cases {
        let mut md = base();
        match value {
            None => md.remove(key),
            Some(test_value) => md.insert(key.into(), test_value.into()),
        };
        let got = text(&SSEC.parse_metadata(&md).err_of());
        assert!(got.contains(want), "{key}: wanted `{want}`, got `{got}`");
    }
}

#[test]
fn sse_s3_and_sse_kms_parse_refuse_a_sealed_kms_data_key_that_is_not_base64() {
    let mut s3 = base_s3();
    s3.insert(META_DATA_ENCRYPTION_KEY.into(), "%%%".into());
    assert!(text(&S3.parse_metadata(&s3).err_of()).contains("sealed KMS data key for SSE-S3 is invalid"));
    let mut kms_md = S3KMS.create_metadata(None, KmsDataKey { key_id: "k", ciphertext: b"d" }, &sealed(), &kms::Context::default());
    kms_md.insert(META_DATA_ENCRYPTION_KEY.into(), "%%%".into());
    assert!(text(&S3KMS.parse_metadata(&kms_md).err_of()).contains("sealed KMS data key for SSE-KMS is invalid"));
}

#[test]
fn a_context_that_is_not_json_keeps_its_parse_error_as_the_source() {
    use std::error::Error as _;
    let mut md = S3KMS.create_metadata(None, KmsDataKey { key_id: "k", ciphertext: b"d" }, &sealed(), &kms::Context::default());
    md.insert(META_CONTEXT.into(), b64(b"[1]"));
    let error = S3KMS.parse_metadata(&md).err_of();
    let crypto_error = s3lite_errkit::find::<_, s3lite_crypto::internal::crypto::Error>(&error).expect("a crypto::Error");
    assert!(crypto_error.source().expect("the JSON error").to_string().contains("invalid type"), "{}", text(&error));
    let without_cause = S3.parse_metadata(&meta(&[])).err_of();
    let plain = s3lite_errkit::find::<_, s3lite_crypto::internal::crypto::Error>(&without_cause);
    assert!(plain.is_none(), "a missing entry is a typed SseError: {}", text(&without_cause));
    let bad_ciphertext = SSEC.parse_metadata(&meta(&[(META_IV, &b64(&[0u8; 32])), (META_ALGORITHM, SEAL_ALGORITHM), (META_SEALED_KEY_SSEC, "AAAA")])).err_of();
    let message_only = s3lite_errkit::find::<_, s3lite_crypto::internal::crypto::Error>(&bad_ciphertext).expect("a crypto::Error");
    assert!(message_only.source().is_none() && message_only.to_string().contains("sealed key for SSE-C is invalid"));
}

#[test]
fn the_detected_type_compares_with_the_type_singletons() {
    let md_s3 = base_s3();
    let md_c = SSEC.create_metadata(None, &sealed());
    let (detected_s3, _) = is_encrypted(&md_s3);
    let (detected_c, _) = is_encrypted(&md_c);
    let (nothing, _) = is_encrypted(&HashMap::new());
    assert!(detected_s3 == S3 && detected_c == SSEC);
    assert!(detected_s3 != SSEC && detected_s3 != S3KMS && detected_c != S3);
    assert!(nothing != S3 && nothing != S3KMS && nothing != SSEC, "no type is detected");
}

#[test]
fn an_sse_header_alone_marks_the_source_of_a_copy_as_encrypted() {
    assert!(is_source_encrypted(&meta(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")])));
    assert!(is_source_encrypted(&meta(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256")])));
    assert!(!is_source_encrypted(&meta(&[("X-Other", "1")])));
}
