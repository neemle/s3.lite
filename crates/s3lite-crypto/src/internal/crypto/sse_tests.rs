//! The SSE type table: which headers ask for which SSE, and how a sealed object key travels through the metadata.
use super::*;
use crate::internal::http as xhttp;
use crate::internal::crypto::header::SSE_COPY;
use crate::internal::crypto::metadata::{META_SEALED_KEY_KMS, META_SEALED_KEY_S3};
use md5::Digest as _;

fn b64(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn headers(pairs: &[(&'static str, &str)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(*name, http::HeaderValue::from_str(value).expect("a visible ASCII header value"));
    }
    map
}

fn sealed_under(ext_key: [u8; 32], domain: &str, bucket: &str, object: &str) -> (ObjectKey, SealedKey) {
    let object_key = ObjectKey([9u8; 32]);
    let sealed = object_key.seal(&ext_key, [2u8; 32], domain, ObjectPath { bucket, object });
    (object_key, sealed)
}

// CriticalIf panics with the ErrCriticalT payload, which is not a string, so the panic is caught and its payload checked.
fn panics_critically<T>(what: impl FnOnce() -> T) {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(what)).err().expect("the critical call panics");
    assert!(payload.downcast_ref::<logger::ErrCriticalT>().is_some(), "the panic payload is ErrCritical");
}

#[test]
fn the_headers_name_at_most_one_sse_type_and_the_order_is_s3_kms_then_c() {
    let (kind, asked) = is_requested(&headers(&[]));
    assert!(!asked, "no header asks for nothing");
    assert!(kind.is_none());
    assert!(!requested(&headers(&[])));

    let (kind, asked) = is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES)]));
    assert!(asked && kind == S3, "the SSE header with AES256 is SSE-S3");
    assert!(requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES)])));

    let (kind, _) = is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS)]));
    assert!(kind == S3KMS, "the SSE header with aws:kms is SSE-KMS, not SSE-S3");

    let (kind, _) = is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "a-key")]));
    assert!(kind == SSEC, "an SSE-C key header is SSE-C");

    // Every type is requested at once: the first one in the order wins.
    let all = headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "a-key-id"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "a-key"),
    ]);
    assert!(is_requested(&all).0 == S3, "SSE-S3 is checked first");

    let kms_and_c = headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "a-key-id"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "a-key"),
    ]);
    assert!(is_requested(&kms_and_c).0 == S3KMS, "SSE-KMS is checked before SSE-C");
}

#[test]
fn a_type_equals_only_the_same_sse_variant() {
    let (kind, _) = is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES)]));
    assert!(kind == S3);
    assert!(kind != SSEC && kind != S3KMS, "SSE-S3 is neither SSE-C nor SSE-KMS");

    let (none, _) = is_requested(&headers(&[]));
    assert!(none != S3 && none != SSEC && none != S3KMS, "no type equals no variant");
}

#[test]
fn a_kms_key_id_and_a_sealed_data_key_come_only_as_a_pair() {
    check_key_pair_consistent(false, false).expect("no KMS at all is a key/value setup");
    check_key_pair_consistent(true, true).expect("both halves is a KMS setup");

    let error = check_key_pair_consistent(false, true).err().expect("a data key without its key ID");
    assert_eq!(error.to_string(), "The object metadata is missing the internal KMS key-ID for SSE-S3");

    let error = check_key_pair_consistent(true, false).err().expect("a key ID without its data key");
    assert_eq!(error.to_string(), "The object metadata is missing the internal sealed KMS data key for SSE-S3");
}

#[test]
fn a_sealed_key_needs_a_256_bit_iv_a_named_algorithm_and_a_512_bit_key() {
    let (_, sealed) = sealed_under([1u8; 32], "SSE-S3", "bucket", "object");
    let (b64_iv, b64_key) = (b64(sealed.iv), b64(sealed.key));

    let decoded = decode_sealed_key(&b64_iv, SEAL_ALGORITHM, &b64_key, "SSE-C", &[SEAL_ALGORITHM]).expect("a well formed sealed key");
    assert_eq!(decoded.key, sealed.key);
    assert_eq!(decoded.iv, sealed.iv);
    assert_eq!(decoded.algorithm, SEAL_ALGORITHM);

    for iv in ["not base64 !", &b64([0u8; 31]), &b64([0u8; 33])] {
        let error = decode_sealed_key(iv, SEAL_ALGORITHM, &b64_key, "SSE-C", &[SEAL_ALGORITHM]).err().expect("a malformed IV");
        assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidInternalIV, "{iv} is not a 256 bit IV");
    }

    for algorithm in ["", "DAREv3-HMAC-SHA256", INSECURE_SEAL_ALGORITHM] {
        let error = decode_sealed_key(&b64_iv, algorithm, &b64_key, "SSE-C", &[SEAL_ALGORITHM]).err().expect("an algorithm that is not accepted");
        assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidInternalSealAlgorithm, "{algorithm} is not accepted here");
    }
    decode_sealed_key(&b64_iv, INSECURE_SEAL_ALGORITHM, &b64_key, "SSE-C", &[SEAL_ALGORITHM, INSECURE_SEAL_ALGORITHM]).expect("the legacy algorithm when the caller accepts it");

    for key in ["not base64 !", &b64([0u8; 63]), &b64([0u8; 65])] {
        let error = decode_sealed_key(&b64_iv, SEAL_ALGORITHM, key, "SSE-C", &[SEAL_ALGORITHM]).err().expect("a malformed sealed key");
        assert_eq!(error.to_string(), "The internal sealed key for SSE-C is invalid", "{key} is not a 512 bit sealed key");
    }
}

#[test]
fn sealing_metadata_writes_the_iv_the_algorithm_and_the_sealed_key() {
    let (_, sealed) = sealed_under([1u8; 32], "SSE-S3", "bucket", "object");

    let metadata = seal_metadata(None, "SSE-S3", META_SEALED_KEY_S3, &sealed, KmsDataKey { key_id: "", ciphertext: &[] });
    assert_eq!(metadata.len(), 3, "a key/value setup stores exactly the three SSE entries");
    assert_eq!(metadata[META_ALGORITHM], SEAL_ALGORITHM);
    assert_eq!(metadata[META_IV], b64(sealed.iv));
    assert_eq!(metadata[META_SEALED_KEY_S3], b64(sealed.key));
    assert!(!metadata.contains_key(META_KEY_ID) && !metadata.contains_key(META_DATA_ENCRYPTION_KEY), "no KMS, no KMS entries");

    let mut stored = HashMap::new();
    stored.insert("Content-Type".to_string(), "text/plain".to_string());
    let metadata = seal_metadata(Some(stored), "SSE-KMS", META_SEALED_KEY_KMS, &sealed, KmsDataKey { key_id: "master-key", ciphertext: b"sealed-dek" });
    assert_eq!(metadata.len(), 6, "the caller's entries stay and the KMS pair is added");
    assert_eq!(metadata["Content-Type"], "text/plain");
    assert_eq!(metadata[META_SEALED_KEY_KMS], b64(sealed.key));
    assert_eq!(metadata[META_KEY_ID], "master-key");
    assert_eq!(metadata[META_DATA_ENCRYPTION_KEY], b64(b"sealed-dek"));
}

#[test]
fn sealing_metadata_refuses_a_legacy_seal_algorithm() {
    let sealed = SealedKey { key: [0u8; 64], iv: [0u8; 32], algorithm: INSECURE_SEAL_ALGORITHM.to_string() };
    panics_critically(|| seal_metadata(None, "SSE-S3", META_SEALED_KEY_S3, &sealed, KmsDataKey { key_id: "", ciphertext: &[] }));
}

#[test]
fn sealing_metadata_refuses_a_data_key_without_a_key_id() {
    let (_, sealed) = sealed_under([1u8; 32], "SSE-S3", "bucket", "object");
    panics_critically(|| seal_metadata(None, "SSE-S3", META_SEALED_KEY_S3, &sealed, KmsDataKey { key_id: "", ciphertext: b"sealed-dek" }));
}

#[test]
fn sealing_metadata_refuses_a_key_id_without_a_data_key() {
    let (_, sealed) = sealed_under([1u8; 32], "SSE-S3", "bucket", "object");
    panics_critically(|| seal_metadata(None, "SSE-S3", META_SEALED_KEY_S3, &sealed, KmsDataKey { key_id: "master-key", ciphertext: &[] }));
}

#[test]
fn sealed_metadata_is_read_back_as_the_same_sealed_key() {
    let (object_key, sealed) = sealed_under([1u8; 32], "SSE-S3", "bucket", "object");
    let metadata = seal_metadata(None, "SSE-S3", META_SEALED_KEY_S3, &sealed, KmsDataKey { key_id: "", ciphertext: &[] });

    let (key_id, kms_key, decoded) = S3.parse_metadata(&metadata).expect("the metadata just written");
    assert_eq!(key_id, "");
    assert_eq!(kms_key, Vec::<u8>::new());
    assert_eq!(decoded.key, sealed.key);
    let mut unsealed = ObjectKey::default();
    unsealed.unseal(&[1u8; 32], &decoded, "SSE-S3", ObjectPath { bucket: "bucket", object: "object" }).expect("the sealed key survives the metadata");
    assert_eq!(unsealed.0, object_key.0);

    let with_kms = seal_metadata(None, "SSE-S3", META_SEALED_KEY_S3, &sealed, KmsDataKey { key_id: "master-key", ciphertext: b"sealed-dek" });
    let (key_id, kms_key, _) = S3.parse_metadata(&with_kms).expect("a complete KMS pair");
    assert_eq!(key_id, "master-key");
    assert_eq!(kms_key, b"sealed-dek".to_vec());
}

#[test]
fn incomplete_or_corrupted_sealed_metadata_is_refused() {
    let (_, sealed) = sealed_under([1u8; 32], "SSE-S3", "bucket", "object");
    let complete = seal_metadata(None, "SSE-S3", META_SEALED_KEY_S3, &sealed, KmsDataKey { key_id: "", ciphertext: &[] });

    let empty = HashMap::new();
    let error = parse_sealed_metadata(&empty, META_SEALED_KEY_S3, "SSE-S3").err().expect("nothing at all");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalIV);

    let mut only_iv = HashMap::new();
    only_iv.insert(META_IV.to_string(), b64(sealed.iv));
    let error = parse_sealed_metadata(&only_iv, META_SEALED_KEY_S3, "SSE-S3").err().expect("an IV alone");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalSealAlgorithm);

    let mut iv_and_algorithm = only_iv.clone();
    iv_and_algorithm.insert(META_ALGORITHM.to_string(), SEAL_ALGORITHM.to_string());
    let error = parse_sealed_metadata(&iv_and_algorithm, META_SEALED_KEY_S3, "SSE-S3").err().expect("no sealed key");
    assert_eq!(error.to_string(), "The object metadata is missing the internal sealed key for SSE-S3");

    // The sealed key is there, but only one half of the KMS pair.
    let mut half_kms = complete.clone();
    half_kms.insert(META_KEY_ID.to_string(), "master-key".to_string());
    let error = parse_sealed_metadata(&half_kms, META_SEALED_KEY_S3, "SSE-S3").err().expect("a key ID without a data key");
    assert_eq!(error.to_string(), "The object metadata is missing the internal sealed KMS data key for SSE-S3");

    let mut other_half = complete.clone();
    other_half.insert(META_DATA_ENCRYPTION_KEY.to_string(), b64(b"sealed-dek"));
    let error = parse_sealed_metadata(&other_half, META_SEALED_KEY_S3, "SSE-S3").err().expect("a data key without a key ID");
    assert_eq!(error.to_string(), "The object metadata is missing the internal KMS key-ID for SSE-S3");

    // Both halves, but the stored data key is not base64.
    let mut pair = complete.clone();
    pair.insert(META_KEY_ID.to_string(), "master-key".to_string());
    pair.insert(META_DATA_ENCRYPTION_KEY.to_string(), "not base64 !".to_string());
    let error = parse_sealed_metadata(&pair, META_SEALED_KEY_S3, "SSE-S3").err().expect("a corrupted data key");
    assert_eq!(error.to_string(), "The internal sealed KMS data key for SSE-S3 is invalid");

    // A stored object may carry the legacy seal algorithm, but SSE-S3 does not read it.
    let mut legacy = complete.clone();
    legacy.insert(META_ALGORITHM.to_string(), INSECURE_SEAL_ALGORITHM.to_string());
    let error = parse_sealed_metadata(&legacy, META_SEALED_KEY_S3, "SSE-S3").err().expect("the legacy algorithm");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidInternalSealAlgorithm);
}

#[test]
fn an_sse_c_object_key_is_unsealed_with_the_client_key() {
    let client_key = [7u8; 32];
    let (object_key, sealed) = sealed_under(client_key, "SSE-C", "bucket", "dir/object");
    let metadata = SSEC.create_metadata(None, &sealed);

    let unsealed = unseal_stored_object_key(&client_key[..], &metadata, "bucket", "dir/object").expect("the client key that sealed the object");
    assert_eq!(unsealed.0, object_key.0);

    let error = unseal_stored_object_key(&[8u8; 32][..], &metadata, "bucket", "dir/object").err().expect("another client key");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::SecretKeyMismatch);

    let error = unseal_stored_object_key(&client_key[..], &metadata, "other", "dir/object").err().expect("another bucket");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::SecretKeyMismatch, "the sealed key is bound to the path");
}

#[test]
fn a_copy_request_unseals_with_the_copy_source_headers() {
    let client_key = [7u8; 32];
    let (object_key, sealed) = sealed_under(client_key, "SSE-C", "bucket", "object");
    let metadata = SSEC.create_metadata(None, &sealed);
    let copy_headers = headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, xhttp::AMZ_ENCRYPTION_AES),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, &b64(client_key)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5, &b64(md5::Md5::digest(client_key))),
    ]);
    assert_eq!(SSE_COPY.unseal_object_key(&copy_headers, &metadata, "bucket", "object").expect("the copy key of the source").0, object_key.0);

    let error = SSE_COPY.unseal_object_key(&headers(&[]), &metadata, "bucket", "object").err().expect("no copy header");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidCustomerAlgorithm, "the copy headers are parsed first");
}
#[test]
fn requested_accepts_a_kms_only_and_an_sse_c_only_request() {
    assert!(requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS)])), "an SSE-KMS PUT asks for encryption");
    assert!(requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, "a-key")])), "an SSE-C PUT asks for encryption");
    assert!(requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aes256")])), "any SSE header that is not the KMS value asks for SSE-S3");
}

#[test]
fn an_sse_c_object_without_its_internal_iv_cannot_be_unsealed() {
    let error = unseal_stored_object_key(&[7u8; 32][..], &HashMap::new(), "bucket", "object").err().expect("metadata without the sealed SSE-C key");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalIV);
}
