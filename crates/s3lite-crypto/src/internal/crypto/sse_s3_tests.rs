//! SSE-S3: the object key is sealed under a KMS data key and bound to the bucket/object of the object.
use super::*;
use crate::internal::crypto::key::ObjectKey as Key;
use crate::internal::http as xhttp;
use base64::Engine as _;

fn headers(pairs: &[(&'static str, &str)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(*name, http::HeaderValue::from_str(value).expect("a visible ASCII header value"));
    }
    map
}

/// The associated data the builtin KMS binds a data key to for one object.
fn context_for(bucket: &str, object: &str) -> kms::Context {
    let mut context = kms::Context::default();
    context.insert(bucket.to_string(), path_join(&[bucket, object]));
    context
}

/// Seal a fresh object key for `bucket`/`object` under `k` and return the object key with its metadata.
async fn sealed_object(k: &kms::KMS, master: &str, bucket: &str, object: &str, secret: [u8; 32]) -> (Key, HashMap<String, String>) {
    let mut request = kms::GenerateKeyRequest { name: master.to_string(), associated_data: context_for(bucket, object) };
    let dek = k.generate_key(&mut request).await.expect("a data key from the builtin KMS");
    let object_key = Key(secret);
    let sealed = object_key.seal(&dek.plaintext, [2u8; 32], "SSE-S3", ObjectPath { bucket, object });
    (object_key, S3.create_metadata(None, &dek.key_id, &dek.ciphertext, &sealed))
}

#[test]
fn the_sse_header_asks_for_sse_s3_only_when_it_is_not_kms() {
    assert_eq!(S3.string(), "SSE-S3");

    assert!(!S3.is_requested(&headers(&[])), "no header asks for nothing");
    assert!(S3.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES)])));
    assert!(S3.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aes256")])), "the value is compared case insensitively");
    assert!(!S3.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS)])), "aws:kms is SSE-KMS");
    assert!(!S3.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AWS:KMS")])), "and the KMS value likewise ignores the case");

    assert!(!S3.is_encrypted(&HashMap::new()));
    let mut metadata = HashMap::new();
    metadata.insert(META_SEALED_KEY_S3.to_string(), "a-sealed-key".to_string());
    assert!(S3.is_encrypted(&metadata));
}

#[test]
fn parse_http_accepts_only_the_aes256_value() {
    S3.parse_http(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES)])).expect("AES256 is the only SSE-S3 method");

    for (name, value) in [(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES128"), ("some-other-header", xhttp::AMZ_ENCRYPTION_AES)] {
        let error = S3.parse_http(&headers(&[(name, value)])).err().expect("{value} is not SSE-S3");
        assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidEncryptionMethod);
    }
}

#[tokio::test]
async fn an_sse_s3_object_key_round_trips_through_the_kms() {
    let k = kms::new_builtin("master", &[3u8; 32]).expect("a builtin KMS");
    let (object_key, metadata) = sealed_object(&k, "master", "bucket", "dir/object", [9u8; 32]).await;

    assert_eq!(S3.unseal_object_key(Some(k.as_ref()), &metadata, "bucket", "dir/object").await.expect("the same KMS and path").0, object_key.0);

    let (key_id, kms_key, sealed) = S3.parse_metadata(&metadata).expect("the metadata of the object");
    assert_eq!(key_id, "master", "the KMS key ID is replicated with the object");
    assert!(!kms_key.is_empty(), "the sealed data key travels with the object");
    assert_eq!(sealed.algorithm, super::super::sse::SEAL_ALGORITHM);
}

#[tokio::test]
async fn an_sse_s3_object_key_cannot_be_unsealed_without_a_kms_or_under_another_one() {
    let k = kms::new_builtin("master", &[3u8; 32]).expect("a builtin KMS");
    let (object_key, metadata) = sealed_object(&k, "master", "bucket", "object", [9u8; 32]).await;

    let error = S3.unseal_object_key(None, &metadata, "bucket", "object").await.err().expect("no KMS is configured");
    assert_eq!(error.to_string(), "KMS not configured");

    let other = kms::new_builtin("master", &[4u8; 32]).expect("another builtin KMS");
    let error = S3.unseal_object_key(Some(other.as_ref()), &metadata, "bucket", "object").await.err().expect("another master key");
    assert_eq!(error.to_string(), "failed to decrypt ciphertext", "the data key was sealed under the first KMS key");

    let error = S3.unseal_object_key(Some(k.as_ref()), &metadata, "other", "object").await.err().expect("another bucket");
    assert_eq!(error.to_string(), "failed to decrypt ciphertext", "the KMS binds the data key to the bucket/object context");

    let mut tampered = metadata.clone();
    let mut sealed_bytes = base64::engine::general_purpose::STANDARD.decode(&metadata[META_SEALED_KEY_S3]).expect("the sealed object key of the object");
    sealed_bytes[0] ^= 1;
    tampered.insert(META_SEALED_KEY_S3.to_string(), base64::engine::general_purpose::STANDARD.encode(&sealed_bytes));
    let error = S3.unseal_object_key(Some(k.as_ref()), &tampered, "bucket", "object").await.err().expect("a tampered sealed key");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::SecretKeyMismatch, "the sealed key authenticates the object key");
    assert_eq!(S3.unseal_object_key(Some(k.as_ref()), &metadata, "bucket", "object").await.expect("the right path").0, object_key.0);
}

#[tokio::test]
async fn a_batch_of_object_keys_needs_equal_counts_and_a_live_request() {
    let k = kms::new_builtin("master", &[3u8; 32]).expect("a builtin KMS");
    let (first, first_metadata) = sealed_object(&k, "master", "bucket", "one", [1u8; 32]).await;
    let (second, second_metadata) = sealed_object(&k, "master", "bucket", "two", [2u8; 32]).await;
    let metadata = vec![first_metadata.clone(), second_metadata.clone()];
    let buckets = vec!["bucket".to_string(), "bucket".to_string()];
    let objects = vec!["one".to_string(), "two".to_string()];

    let keys = S3.unseal_object_keys(CancellationToken::new(), Some(k.as_ref()), SealedBatch { metadata: &metadata, buckets: &buckets, objects: &objects }).await.expect("both objects");
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0].0, first.0);
    assert_eq!(keys[1].0, second.0);

    let error = S3.unseal_object_keys(CancellationToken::new(), None, SealedBatch { metadata: &metadata, buckets: &buckets, objects: &objects }).await.err().expect("no KMS");
    assert_eq!(error.to_string(), "KMS not configured");

    let short = vec!["bucket".to_string()];
    let error = S3.unseal_object_keys(CancellationToken::new(), Some(k.as_ref()), SealedBatch { metadata: &metadata, buckets: &short, objects: &objects }).await.err().expect("three different counts");
    assert_eq!(error.to_string(), "invalid metadata/object count: 2 != 1 != 2");

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let error = S3.unseal_object_keys(cancelled.clone(), Some(k.as_ref()), SealedBatch { metadata: &metadata, buckets: &buckets, objects: &objects }).await.err().expect("the request is already over");
    assert_eq!(error.to_string(), "context canceled");

    // Nothing to unseal, but the request was cancelled while the listing was built.
    let error = S3.unseal_object_keys(cancelled, Some(k.as_ref()), SealedBatch { metadata: &Vec::new(), buckets: &Vec::<String>::new(), objects: &Vec::<String>::new() }).await.err().expect("an empty batch of a cancelled request");
    assert_eq!(error.to_string(), "context canceled");
}

#[tokio::test]
async fn a_batch_stops_at_the_first_object_that_cannot_be_unsealed() {
    let k = kms::new_builtin("master", &[3u8; 32]).expect("a builtin KMS");
    let (_, good) = sealed_object(&k, "master", "bucket", "one", [1u8; 32]).await;
    let mut broken = good.clone();
    broken.insert(META_SEALED_KEY_S3.to_string(), "not base64 !".to_string());
    let metadata = vec![broken, good];
    let buckets = vec!["bucket".to_string(), "bucket".to_string()];
    let objects = vec!["one".to_string(), "one".to_string()];

    let error = S3.unseal_object_keys(CancellationToken::new(), Some(k.as_ref()), SealedBatch { metadata: &metadata, buckets: &buckets, objects: &objects }).await.err().expect("a corrupted sealed key");
    assert_eq!(error.to_string(), "The internal sealed key for SSE-S3 is invalid");
}

#[test]
fn create_metadata_writes_the_sealed_key_and_the_kms_pair() {
    let sealed = SealedKey { key: [7u8; 64], iv: [3u8; 32], algorithm: super::super::sse::SEAL_ALGORITHM.to_string() };
    let metadata = S3.create_metadata(None, "master", b"sealed-dek", &sealed);
    assert_eq!(metadata[META_SEALED_KEY_S3], base64::engine::general_purpose::STANDARD.encode(sealed.key));
    assert_eq!(metadata["X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Key-Id"], "master");
    assert_eq!(metadata["X-S3lite-Internal-Server-Side-Encryption-S3-Kms-Sealed-Key"], base64::engine::general_purpose::STANDARD.encode(b"sealed-dek"));
}
#[tokio::test]
async fn a_batch_with_a_short_object_list_is_refused() {
    let k = kms::new_builtin("master", &[3u8; 32]).expect("a builtin KMS");
    let (_, first) = sealed_object(&k, "master", "bucket", "one", [1u8; 32]).await;
    let (_, second) = sealed_object(&k, "master", "bucket", "two", [2u8; 32]).await;
    let metadata = vec![first, second];
    let buckets = vec!["bucket".to_string(), "bucket".to_string()];
    let objects = vec!["one".to_string()];
    let error = S3.unseal_object_keys(CancellationToken::new(), Some(k.as_ref()), SealedBatch { metadata: &metadata, buckets: &buckets, objects: &objects }).await.err().expect("two metadata and only one object");
    assert_eq!(error.to_string(), "invalid metadata/object count: 2 != 2 != 1", "the object list is checked after the bucket list");
}
