//! What the stored object metadata says about encryption, and which entries must never leave the server.
use super::*;
use crate::internal::http as xhttp;

fn map(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
}

#[test]
fn a_multipart_object_is_the_one_marked_with_the_multipart_entry() {
    assert!(!is_multi_part(&map(&[])));
    assert!(is_multi_part(&map(&[(META_MULTIPART, "true")])));
    assert!(!is_multi_part(&map(&[(META_IV, "aGVsbG8=")])), "an IV alone is not a multipart upload");
}

#[test]
fn the_sensitive_entries_are_removed_and_the_others_stay() {
    let mut metadata = map(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "a-key"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, "a-copy-key"),
        (xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, "17"),
        (xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5, "Zm9v"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES),
    ]);
    remove_sensitive_entries(&mut metadata);
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata.get(xhttp::AMZ_SERVER_SIDE_ENCRYPTION).map(String::as_str), Some(xhttp::AMZ_ENCRYPTION_AES));
}

#[test]
fn every_sse_header_entry_is_removed() {
    let names = [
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
    let mut metadata = map(&names.iter().map(|name| (*name, "x")).collect::<Vec<_>>());
    metadata.insert("Content-Type".to_string(), "application/octet-stream".to_string());
    remove_sse_headers(&mut metadata);
    for name in names {
        assert!(!metadata.contains_key(name), "{name} is an SSE header");
    }
    assert_eq!(metadata.len(), 1, "an ordinary entry stays");
}

#[test]
fn every_internal_crypto_entry_is_removed() {
    let names = [
        META_MULTIPART, META_ALGORITHM, META_IV, META_SEALED_KEY_SSEC, META_SEALED_KEY_S3,
        META_SEALED_KEY_KMS, META_KEY_ID, META_DATA_ENCRYPTION_KEY, META_SSEC_CRC.get(),
    ];
    let mut metadata = map(&names.iter().map(|name| (*name, "x")).collect::<Vec<_>>());
    metadata.insert("Content-Type".to_string(), "text/plain".to_string());
    remove_internal_entries(&mut metadata);
    for name in names {
        assert!(!metadata.contains_key(name), "{name} is internal");
    }
    assert_eq!(metadata.len(), 1);
}

#[test]
fn a_source_is_encrypted_when_its_metadata_names_an_sse_algorithm() {
    assert!(!is_source_encrypted(&map(&[])));
    assert!(is_source_encrypted(&map(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES)])));
    assert!(is_source_encrypted(&map(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS)])));
    assert!(!is_source_encrypted(&map(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "key-id")])),"a key ID alone does not say the source is encrypted");
}

#[test]
fn the_sse_type_of_a_stored_object_is_found_in_the_order_of_the_reference_server() {
    let (kind, encrypted) = is_encrypted(&map(&[]));
    assert!(!encrypted);
    assert!(kind.is_none());

    let (kind, encrypted) = is_encrypted(&map(&[(META_SEALED_KEY_KMS, "a")]));
    assert!(encrypted);
    assert_eq!(kind.expect("SSE-KMS").string(), "SSE-KMS");

    let (kind, _) = is_encrypted(&map(&[(META_SEALED_KEY_S3, "a")]));
    assert_eq!(kind.expect("SSE-S3").string(), "SSE-S3");

    let (kind, _) = is_encrypted(&map(&[(META_SEALED_KEY_SSEC, "a")]));
    assert_eq!(kind.expect("SSE-C").string(), "SSE-C");

    for name in [META_MULTIPART, META_IV, META_ALGORITHM, META_KEY_ID, META_DATA_ENCRYPTION_KEY, META_CONTEXT] {
        let (kind, encrypted) = is_encrypted(&map(&[(name, "a")]));
        assert!(encrypted, "{name} says the object is encrypted");
        assert!(kind.is_none(), "{name} does not say which SSE type it is");
    }

    // The KMS entry wins over the other two, so a metadata map with all three is classified as SSE-KMS.
    let (kind, _) = is_encrypted(&map(&[(META_SEALED_KEY_SSEC, "a"), (META_SEALED_KEY_S3, "a"), (META_SEALED_KEY_KMS, "a")]));
    assert_eq!(kind.expect("SSE-KMS").string(), "SSE-KMS");
}

#[test]
fn the_internal_metadata_keys_carry_the_canonical_prefix() {
    assert_eq!(META_MULTIPART, "X-S3lite-Internal-Encrypted-Multipart");
    assert_eq!(META_IV, "X-S3lite-Internal-Server-Side-Encryption-Iv");
    assert_eq!(META_ALGORITHM, "X-S3lite-Internal-Server-Side-Encryption-Seal-Algorithm");
    assert_eq!(META_SEALED_KEY_SSEC, "X-S3lite-Internal-Server-Side-Encryption-Sealed-Key");
    assert_eq!(META_SEALED_KEY_S3, "X-S3lite-Internal-Server-Side-Encryption-S3-Sealed-Key");
    assert_eq!(META_SEALED_KEY_KMS, "X-S3lite-Internal-Server-Side-Encryption-Kms-Sealed-Key");
    assert_eq!(META_KEY_ID, "X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Key-Id");
    assert_eq!(META_DATA_ENCRYPTION_KEY, "X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Sealed-Key");
    assert_eq!(META_CONTEXT, "X-S3lite-Internal-Server-Side-Encryption-Context");
    assert_eq!(ARN_PREFIX, "arn:aws:kms:");
}

#[test]
fn an_etag_is_sealed_only_when_it_is_longer_than_16_bytes() {
    assert!(!is_e_tag_sealed(b"0123456789abcdef"));
    assert!(!is_e_tag_sealed(b"0123456789abcde"));
    assert!(is_e_tag_sealed(b"0123456789abcdef0"));
}