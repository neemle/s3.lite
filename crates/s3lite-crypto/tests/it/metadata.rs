//! Object metadata written by CreateMetadata (an on-disk contract) and read back by ParseMetadata.
use super::common::*;
use s3lite_crypto::internal::crypto::*;
use s3lite_crypto::internal::kms;
use s3lite_http::internal::http as xhttp;
use std::collections::HashMap;

fn sealed() -> SealedKey {
    let mut s = SealedKey { iv: [4u8; 32], algorithm: SEAL_ALGORITHM.into(), ..Default::default() };
    s.key = [5u8; 64];
    s
}

#[test]
fn metadata_keys_are_the_persisted_names() {
    assert_eq!(META_IV, "X-S3lite-Internal-Server-Side-Encryption-Iv");
    assert_eq!(META_ALGORITHM, "X-S3lite-Internal-Server-Side-Encryption-Seal-Algorithm");
    assert_eq!(META_SEALED_KEY_SSEC, "X-S3lite-Internal-Server-Side-Encryption-Sealed-Key");
    assert_eq!(META_SEALED_KEY_S3, "X-S3lite-Internal-Server-Side-Encryption-S3-Sealed-Key");
    assert_eq!(META_SEALED_KEY_KMS, "X-S3lite-Internal-Server-Side-Encryption-Kms-Sealed-Key");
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

fn kind(m: &HashMap<String, String>) -> (Option<String>, bool) {
    let (t, encrypted) = is_encrypted(m);
    (t.map(s3lite_crypto::internal::crypto::Type::string), encrypted)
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
            Some(v) => md.insert(key.into(), v.into()),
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
    let name = |m: &HashMap<String, String>| kind(m).0;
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
    let md = create_multipart_metadata(Some(meta(&[("a", "b")])));
    assert!(is_multi_part(&md) && md.contains_key("a"));
    assert!(is_multi_part(&create_multipart_metadata(None)));
    let mut full = base_s3();
    full.extend(create_multipart_metadata(None));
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
