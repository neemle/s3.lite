//! SSE-KMS: the key ID and the KMS context arrive in headers, the sealed data key and the context in the metadata.
use super::*;
use crate::internal::crypto::metadata::META_KEY_ID;
use crate::internal::http as xhttp;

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

fn kms_headers(pairs: &[(&'static str, &str)]) -> http::HeaderMap {
    let mut all = vec![(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS)];
    all.extend_from_slice(pairs);
    headers(&all)
}

fn context_for(bucket: &str, object: &str) -> kms::Context {
    let mut context = kms::Context::default();
    context.insert(bucket.to_string(), path_join(&[bucket, object]));
    context
}

fn kms_error(error: &anyhow::Error) -> &kms::Error {
    s3lite_errkit::find::<_, kms::Error>(error).expect("a KMS error")
}

#[test]
fn any_sse_kms_header_asks_for_sse_kms() {
    assert_eq!(S3KMS.string(), "SSE-KMS");

    assert!(!S3KMS.is_requested(&headers(&[])));
    assert!(S3KMS.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "a-key-id")])));
    assert!(S3KMS.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, "a-context")])));
    assert!(S3KMS.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS)])));
    assert!(!S3KMS.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aes256")])), "AES256 in any case is SSE-S3");
    assert!(S3KMS.is_requested(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "something-else")])));

    assert!(!S3KMS.is_encrypted(&HashMap::new()));
    let mut metadata = HashMap::new();
    metadata.insert(META_SEALED_KEY_KMS.to_string(), "a-sealed-key".to_string());
    assert!(S3KMS.is_encrypted(&metadata));
}

#[test]
fn the_context_header_is_base64_of_a_json_object_of_strings() {
    assert_eq!(parse_context_header(&headers(&[])).expect("no context header"), None, "an absent header is no context");

    let text = serde_json::to_vec(&std::collections::BTreeMap::from([("bucket".to_string(), "bucket/object".to_string())])).expect("a JSON object");
    let parsed = parse_context_header(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &b64(&text))])).expect("a valid context").expect("a context");
    assert_eq!(parsed, context_for("bucket", "object"));

    // Two values: the first one wins, as in Go.
    let mut two = http::HeaderMap::new();
    two.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, http::HeaderValue::from_str(&b64(&text)).expect("a header value"));
    two.append(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, http::HeaderValue::from_str("not base64 !").expect("a header value"));
    assert_eq!(parse_context_header(&two).expect("the first value").expect("a context"), context_for("bucket", "object"));

    assert_eq!(parse_context_header(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &b64(b"null"))])).expect("JSON null is no context"), None);

    for value in ["not base64 !", ""] {
        let error = parse_context_header(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, value)])).err().expect("{value} is not base64");
        let found = kms_error(&error);
        assert_eq!((found.code, found.api_code), (400, "InvalidArgument"));
        assert_eq!(found.err, "KMS context must be valid base64-encoded JSON with string values");
    }

    let mut opaque = http::HeaderMap::new();
    opaque.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, http::HeaderValue::from_bytes(&[0xff]).expect("an opaque header value"));
    assert!(parse_context_header(&opaque).is_err(), "a header that is not visible ASCII is no context");

    let error = parse_context_header(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &b64([0xc3u8, 0x28]))])).err().expect("invalid UTF-8");
    let found = kms_error(&error);
    assert_eq!((found.code, found.api_code), (400, "InvalidArgument"));
    assert_eq!(found.err, "KMS context must be valid UTF-8", "replacing bytes would change the associated data of the object");

    let error = parse_context_header(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &b64(br#"{"bucket": 7}"#))])).err().expect("a value that is not a string");
    assert_eq!(kms_error(&error).err, "KMS context must be valid base64-encoded JSON with string values");
}

#[test]
fn the_key_id_must_not_be_padded_and_loses_its_arn_prefix() {
    let error = S3KMS.parse_http(None).err().expect("no headers at all");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidEncryptionMethod);

    let error = S3KMS.parse_http(Some(&headers(&[]))).err().expect("no SSE header");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidEncryptionMethod);

    let error = S3KMS.parse_http(Some(&headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES)]))).err().expect("SSE-S3 is not SSE-KMS");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidEncryptionMethod);

    let (key_id, context) = S3KMS.parse_http(Some(&kms_headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "my-key")]))).expect("a plain key ID");
    assert_eq!(key_id, "my-key");
    assert_eq!(context, None);

    let (key_id, _) = S3KMS.parse_http(Some(&kms_headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "arn:aws:kms:eu-west-1:1234:key/my-key")]))).expect("an ARN");
    assert_eq!(key_id, "eu-west-1:1234:key/my-key", "the ARN prefix is not part of the KMS key name");

    for padded in [" my-key", "my-key "] {
        let error = S3KMS.parse_http(Some(&kms_headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, padded)]))).err().expect("a padded key ID");
        assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::InvalidEncryptionKeyID, "{padded} cannot be a key name");
    }

    let text = br#"{"bucket":"bucket/object"}"#;
    let (key_id, context) = S3KMS.parse_http(Some(&kms_headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "my-key"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &b64(text)),
    ]))).expect("a key ID and a context");
    assert_eq!(key_id, "my-key");
    assert_eq!(context.expect("the client context"), context_for("bucket", "object"));
}

#[test]
fn a_stored_context_is_read_back_or_refused() {
    assert_eq!(parse_context_metadata(&HashMap::new()).expect("no stored context"), None);

    let mut metadata = HashMap::new();
    metadata.insert(META_CONTEXT.to_string(), "not base64 !".to_string());
    let error = parse_context_metadata(&metadata).err().expect("a corrupted context");
    assert_eq!(error.to_string(), "The internal KMS context is not base64-encoded");

    metadata.insert(META_CONTEXT.to_string(), b64(b"{not json"));
    let error = parse_context_metadata(&metadata).err().expect("not JSON");
    assert!(error.to_string().starts_with("The internal sealed KMS context is invalid "), "{error}");

    metadata.insert(META_CONTEXT.to_string(), b64(b"null"));
    assert_eq!(parse_context_metadata(&metadata).expect("JSON null"), None);

    metadata.insert(META_CONTEXT.to_string(), b64(br#"{"bucket":"bucket/object"}"#));
    assert_eq!(parse_context_metadata(&metadata).expect("a stored context").expect("a context"), context_for("bucket", "object"));
}

#[test]
fn the_context_travels_in_the_metadata_only_when_it_is_not_empty() {
    let sealed = SealedKey { key: [7u8; 64], iv: [3u8; 32], algorithm: super::super::sse::SEAL_ALGORITHM.to_string() };
    let data_key = KmsDataKey { key_id: "master", ciphertext: b"sealed-dek" };

    let without = S3KMS.create_metadata(None, data_key, &sealed, &kms::Context::default());
    assert!(!without.contains_key(META_CONTEXT), "an empty context is not stored");
    assert_eq!(without[META_KEY_ID], "master");
    assert_eq!(without[META_SEALED_KEY_KMS], b64(sealed.key));

    let context = context_for("bucket", "object");
    let with = S3KMS.create_metadata(None, data_key, &sealed, &context);
    assert_eq!(with[META_CONTEXT], b64(context.marshal_text().expect("the canonical context")));
}

#[tokio::test]
async fn an_sse_kms_object_key_round_trips_and_keeps_its_context() {
    let k = kms::new_builtin("master", &[3u8; 32]).expect("a builtin KMS");
    let object_key = ObjectKey([9u8; 32]);

    // A client that sent no context: the bucket/object is added while unsealing.
    let mut request = kms::GenerateKeyRequest { name: "master".to_string(), associated_data: context_for("bucket", "dir/object") };
    let dek = k.generate_key(&mut request).await.expect("a data key");
    let sealed = object_key.seal(&dek.plaintext, [2u8; 32], "SSE-KMS", ObjectPath { bucket: "bucket", object: "dir/object" });
    let metadata = S3KMS.create_metadata(None, KmsDataKey { key_id: &dek.key_id, ciphertext: &dek.ciphertext }, &sealed, &kms::Context::default());
    assert_eq!(S3KMS.unseal_object_key(Some(k.as_ref()), &metadata, "bucket", "dir/object").await.expect("the object path as context").0, object_key.0);

    // A client that sent its own context: it is stored and reused, never overwritten.
    let context: kms::Context = [("bucket".to_string(), "bucket/object".to_string()), ("tenant".to_string(), "acme".to_string())].into();
    let mut with_context = kms::GenerateKeyRequest { name: "master".to_string(), associated_data: context.clone() };
    let dek = k.generate_key(&mut with_context).await.expect("a data key bound to the context");
    let sealed = object_key.seal(&dek.plaintext, [2u8; 32], "SSE-KMS", ObjectPath { bucket: "bucket", object: "object" });
    let metadata = S3KMS.create_metadata(None, KmsDataKey { key_id: &dek.key_id, ciphertext: &dek.ciphertext }, &sealed, &context);
    let (key_id, _, _, stored) = S3KMS.parse_metadata(&metadata).expect("the metadata of the object");
    assert_eq!(key_id, "master");
    assert_eq!(stored.expect("the stored context"), context);
    assert_eq!(S3KMS.unseal_object_key(Some(k.as_ref()), &metadata, "bucket", "object").await.expect("the stored context").0, object_key.0);

    // The same object under another context cannot be read.
    let mut other = context.clone();
    other.insert("bucket".to_string(), "other/object".to_string());
    let metadata = S3KMS.create_metadata(None, KmsDataKey { key_id: &dek.key_id, ciphertext: &dek.ciphertext }, &sealed, &other);
    let error = S3KMS.unseal_object_key(Some(k.as_ref()), &metadata, "bucket", "object").await.err().expect("another context");
    assert_eq!(error.to_string(), "failed to decrypt ciphertext");

    let error = S3KMS.unseal_object_key(None, &metadata, "bucket", "object").await.err().expect("no KMS");
    assert_eq!(error.to_string(), "KMS not configured");
}
use crate::internal::crypto::metadata::{META_ALGORITHM, META_DATA_ENCRYPTION_KEY, META_IV};

#[test]
fn a_corrupted_context_header_refuses_the_request_before_the_key_id() {
    let error = S3KMS.parse_http(Some(&kms_headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, "not base64")]))).err().expect("a context header that is not base64");
    let found = kms_error(&error);
    assert_eq!((found.code, found.api_code), (400, "InvalidArgument"), "the context belongs to the request syntax");
    assert_eq!(found.err, "KMS context must be valid base64-encoded JSON with string values");
}

#[test]
fn stored_sse_kms_metadata_is_checked_as_a_whole() {
    // Metadata that does not even carry the sealed object key.
    let error = S3KMS.parse_metadata(&HashMap::new()).err().expect("metadata without an IV");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalIV);

    // A KMS key ID without the sealed KMS data key: the pair must come together.
    let sealed = SealedKey { key: [7u8; 64], iv: [3u8; 32], algorithm: super::super::sse::SEAL_ALGORITHM.to_string() };
    let data_key = KmsDataKey { key_id: "master", ciphertext: b"sealed-dek" };
    let mut metadata = S3KMS.create_metadata(None, data_key, &sealed, &kms::Context::default());
    metadata.remove(META_DATA_ENCRYPTION_KEY);
    let error = S3KMS.parse_metadata(&metadata).err().expect("half of the KMS pair");
    assert_eq!(error.to_string(), "The object metadata is missing the internal sealed KMS data key for SSE-S3");

    // A sealed KMS data key without the KMS key ID is the other half of the same mistake.
    let mut metadata = S3KMS.create_metadata(None, data_key, &sealed, &kms::Context::default());
    metadata.remove(META_KEY_ID);
    let error = S3KMS.parse_metadata(&metadata).err().expect("the other half of the KMS pair");
    assert_eq!(error.to_string(), "The object metadata is missing the internal KMS key-ID for SSE-S3");

    let error = S3KMS.parse_metadata(&HashMap::new()).err().expect("metadata without an IV");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalIV);

    let mut metadata = HashMap::new();
    metadata.insert(META_IV.to_string(), b64([1u8; 32]));
    metadata.insert(META_ALGORITHM.to_string(), super::super::sse::SEAL_ALGORITHM.to_string());
    metadata.insert(META_SEALED_KEY_KMS.to_string(), "not base64".to_string());
    let error = S3KMS.parse_metadata(&metadata).err().expect("a sealed key that is not base64");
    assert!(error.to_string().starts_with("The internal sealed key for SSE-KMS is invalid"), "{error}");

    // The sealed object key is fine but the stored context is not.
    let sealed = SealedKey { key: [7u8; 64], iv: [3u8; 32], algorithm: super::super::sse::SEAL_ALGORITHM.to_string() };
    let data_key = KmsDataKey { key_id: "master", ciphertext: b"sealed-dek" };
    let mut metadata = S3KMS.create_metadata(None, data_key, &sealed, &kms::Context::default());
    metadata.insert(META_CONTEXT.to_string(), "not base64".to_string());
    let error = S3KMS.parse_metadata(&metadata).err().expect("a corrupted stored context");
    assert_eq!(error.to_string(), "The internal KMS context is not base64-encoded");
}

#[tokio::test]
async fn unsealing_refuses_incomplete_metadata_and_a_rewritten_object_key() {
    let k = kms::new_builtin("master", &[3u8; 32]).expect("a builtin KMS");

    let error = S3KMS.unseal_object_key(Some(k.as_ref()), &HashMap::new(), "bucket", "object").await.err().expect("metadata without a sealed key");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::MissingInternalIV, "the KMS is never asked for broken metadata");

    // The KMS data key opens, but the sealed object key was rewritten.
    let object_key = ObjectKey([9u8; 32]);
    let mut request = kms::GenerateKeyRequest { name: "master".to_string(), associated_data: context_for("bucket", "object") };
    let dek = k.generate_key(&mut request).await.expect("a data key");
    let sealed = object_key.seal(&dek.plaintext, [2u8; 32], "SSE-KMS", ObjectPath { bucket: "bucket", object: "object" });
    let mut metadata = S3KMS.create_metadata(None, KmsDataKey { key_id: &dek.key_id, ciphertext: &dek.ciphertext }, &sealed, &kms::Context::default());
    metadata.insert(META_SEALED_KEY_KMS.to_string(), b64([0u8; 64]));
    let error = S3KMS.unseal_object_key(Some(k.as_ref()), &metadata, "bucket", "object").await.err().expect("a sealed object key that was rewritten");
    assert_eq!(*error.downcast_ref::<SseError>().expect("an SSE error"), SseError::SecretKeyMismatch, "the rewritten key does not authenticate");
}
