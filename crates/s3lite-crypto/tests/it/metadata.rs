//! Object metadata written by CreateMetadata (an on-disk contract) and read back by ParseMetadata.
use super::common::*;
use s3lite_crypto::internal::crypto::*;
use s3lite_crypto::internal::kms;
use s3lite_http::internal::http as xhttp;
use std::collections::HashMap;

fn sealed() -> SealedKey {
    let mut s = SealedKey { IV: [4u8; 32], Algorithm: SealAlgorithm.into(), ..Default::default() };
    s.Key = [5u8; 64];
    s
}

#[test]
fn metadata_keys_are_the_persisted_names() {
    assert_eq!(MetaIV, "X-S3lite-Internal-Server-Side-Encryption-Iv");
    assert_eq!(MetaAlgorithm, "X-S3lite-Internal-Server-Side-Encryption-Seal-Algorithm");
    assert_eq!(MetaSealedKeySSEC, "X-S3lite-Internal-Server-Side-Encryption-Sealed-Key");
    assert_eq!(MetaSealedKeyS3, "X-S3lite-Internal-Server-Side-Encryption-S3-Sealed-Key");
    assert_eq!(MetaSealedKeyKMS, "X-S3lite-Internal-Server-Side-Encryption-Kms-Sealed-Key");
    assert_eq!(MetaKeyID, "X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Key-Id");
    assert_eq!(MetaDataEncryptionKey, "X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Sealed-Key");
    assert_eq!(MetaContext, "X-S3lite-Internal-Server-Side-Encryption-Context");
    assert_eq!((MetaMultipart, ARNPrefix), ("X-S3lite-Internal-Encrypted-Multipart", "arn:aws:kms:"));
    assert_eq!((SealAlgorithm, InsecureSealAlgorithm), ("DAREv2-HMAC-SHA256", "DARE-SHA256"));
}

#[test]
fn sse_s3_metadata_round_trips() {
    let md = S3.CreateMetadata(None, "my-key", b"kms-ciphertext", &sealed());
    assert_eq!(md.get(MetaIV), Some(&b64(&[4u8; 32])));
    assert_eq!(md.get(MetaSealedKeyS3), Some(&b64(&[5u8; 64])));
    assert_eq!(md.get(MetaKeyID).map(String::as_str), Some("my-key"));
    let (id, dek, key) = S3.ParseMetadata(&md).unwrap();
    assert_eq!((id.as_str(), dek.as_slice()), ("my-key", &b"kms-ciphertext"[..]));
    assert_eq!((key.Key, key.IV, key.Algorithm.as_str()), ([5u8; 64], [4u8; 32], SealAlgorithm));
    assert!(S3.IsEncrypted(&md) && !SSEC.IsEncrypted(&md) && !S3KMS.IsEncrypted(&md));
}

#[test]
fn sse_s3_without_a_kms_has_no_key_id_entries() {
    let md = S3.CreateMetadata(Some(meta(&[("keep", "me")])), "", &[], &sealed());
    assert!(!md.contains_key(MetaKeyID) && !md.contains_key(MetaDataEncryptionKey));
    assert_eq!(md.get("keep").map(String::as_str), Some("me"));
    let (id, dek, _) = S3.ParseMetadata(&md).unwrap();
    assert!(id.is_empty() && dek.is_empty());
}

#[test]
fn sse_kms_metadata_carries_the_context_as_base64_json() {
    let ctx = kms::Context::from([("k".to_string(), "v".to_string())]);
    let md = S3KMS.CreateMetadata(None, "key-1", b"dek", &sealed(), &ctx);
    assert_eq!(md.get(MetaContext), Some(&b64(br#"{"k":"v"}"#)));
    let (id, dek, _, parsed) = S3KMS.ParseMetadata(&md).unwrap();
    assert_eq!((id.as_str(), dek.as_slice(), parsed), ("key-1", &b"dek"[..], Some(ctx)));
    assert!(S3KMS.IsEncrypted(&md) && !S3.IsEncrypted(&md));
}

#[test]
fn sse_c_metadata_round_trips_and_accepts_the_legacy_algorithm() {
    let mut md = SSEC.CreateMetadata(None, &sealed());
    assert_eq!(md.len(), 3);
    assert_eq!(SSEC.ParseMetadata(&md).unwrap().Algorithm, SealAlgorithm);
    md.insert(MetaAlgorithm.into(), InsecureSealAlgorithm.into());
    assert_eq!(SSEC.ParseMetadata(&md).unwrap().Algorithm, InsecureSealAlgorithm);
    md.insert(MetaAlgorithm.into(), "other".into());
    assert!(text(&SSEC.ParseMetadata(&md).err_of()).contains("seal algorithm is invalid"));
}

fn kind(m: &HashMap<String, String>) -> (Option<String>, bool) {
    let (t, encrypted) = IsEncrypted(m);
    (t.map(s3lite_crypto::internal::crypto::Type::String), encrypted)
}

fn base_s3() -> HashMap<String, String> {
    S3.CreateMetadata(None, "k", b"dek", &sealed())
}

#[test]
fn sse_s3_parse_reports_every_missing_or_malformed_entry() {
    let cases: [(&str, Option<&str>, &str); 8] = [
        (MetaIV, None, "missing the internal encryption IV"),
        (MetaAlgorithm, None, "missing the internal seal algorithm"),
        (MetaSealedKeyS3, None, "missing the internal sealed key"),
        (MetaKeyID, None, "missing the internal KMS key-ID"),
        (MetaDataEncryptionKey, None, "missing the internal sealed KMS data key"),
        (MetaIV, Some("%%%"), "encryption IV is malformed"),
        (MetaAlgorithm, Some("x"), "seal algorithm is invalid"),
        (MetaSealedKeyS3, Some("AAAA"), "sealed key for SSE-S3 is invalid"),
    ];
    for (key, value, want) in cases {
        let mut md = base_s3();
        match value {
            None => md.remove(key),
            Some(v) => md.insert(key.into(), v.into()),
        };
        let got = text(&S3.ParseMetadata(&md).err_of());
        assert!(got.contains(want), "{key}: wanted `{want}`, got `{got}`");
    }
}

#[test]
fn sse_kms_parse_rejects_a_broken_context_entry() {
    let ctx = kms::Context::default();
    let mut md = S3KMS.CreateMetadata(None, "key-1", b"dek", &sealed(), &ctx);
    md.insert(MetaContext.into(), "%%%".into());
    assert!(text(&S3KMS.ParseMetadata(&md).err_of()).contains("not base64-encoded"));
    md.insert(MetaContext.into(), b64(b"[1]"));
    assert!(text(&S3KMS.ParseMetadata(&md).err_of()).contains("sealed KMS context is invalid"));
}

#[test]
fn encrypted_type_is_detected_from_the_metadata() {
    let name = |m: &HashMap<String, String>| kind(m).0;
    assert_eq!(kind(&HashMap::new()), (None, false));
    assert_eq!(name(&base_s3()), Some("SSE-S3".to_string()));
    assert_eq!(name(&SSEC.CreateMetadata(None, &sealed())), Some("SSE-C".to_string()));
    let kms_md = S3KMS.CreateMetadata(None, "k", b"d", &sealed(), &kms::Context::default());
    assert_eq!(name(&kms_md), Some("SSE-KMS".to_string()));
    for key in [MetaIV, MetaAlgorithm, MetaKeyID, MetaDataEncryptionKey, MetaContext, MetaMultipart] {
        assert_eq!(kind(&meta(&[(key, "x")])), (None, true), "{key} alone marks an encrypted object");
    }
}

#[test]
fn multipart_marker_and_cleanup_helpers() {
    let md = CreateMultipartMetadata(Some(meta(&[("a", "b")])));
    assert!(IsMultiPart(&md) && md.contains_key("a"));
    assert!(IsMultiPart(&CreateMultipartMetadata(None)));
    let mut full = base_s3();
    full.extend(CreateMultipartMetadata(None));
    full.insert(MetaSsecCRC.into(), "1".into());
    full.insert("X-Other".into(), "1".into());
    RemoveInternalEntries(&mut full);
    assert_eq!(full.keys().collect::<Vec<_>>(), vec!["X-Other"]);
}

#[test]
fn sse_header_entries_are_removed_from_stored_metadata() {
    let all = [
        xhttp::AmzServerSideEncryption,
        xhttp::AmzServerSideEncryptionKmsID,
        xhttp::AmzServerSideEncryptionKmsContext,
        xhttp::AmzServerSideEncryptionCustomerAlgorithm,
        xhttp::AmzServerSideEncryptionCustomerKey,
        xhttp::AmzServerSideEncryptionCustomerKeyMD5,
        xhttp::AmzServerSideEncryptionCopyCustomerAlgorithm,
        xhttp::AmzServerSideEncryptionCopyCustomerKey,
        xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5,
    ];
    let mut md: HashMap<String, String> = all.iter().map(|k| (k.to_string(), "v".to_string())).collect();
    assert!(IsSourceEncrypted(&md));
    RemoveSSEHeaders(&mut md);
    assert!(md.is_empty() && !IsSourceEncrypted(&md));
    let mut sensitive = meta(&[(xhttp::AmzMetaUnencryptedContentLength, "1"), (xhttp::AmzMetaUnencryptedContentMD5, "2"), ("keep", "3")]);
    RemoveSensitiveEntries(&mut sensitive);
    assert_eq!(sensitive.len(), 1);
}
