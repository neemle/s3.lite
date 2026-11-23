//! The whole sealing flow: KMS data key -> sealed object key -> metadata -> unsealed object key.
use crate::common::{ErrOf, b64, builtin, hdr, meta, text};
use md5::Md5;
use s3lite_crypto::internal::crypto::{
    KmsDataKey, META_CONTEXT, META_SEALED_KEY_KMS, META_SEALED_KEY_S3, META_SEALED_KEY_SSEC,
    ObjectKey, ObjectPath, S3, S3KMS, SSEC, SSE_COPY, SealedBatch, Type, error, generate_iv,
    generate_key, key, path_join,
};
use base64::Engine as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_crypto::internal::kms::{self, Context, GenerateKeyRequest, KMS};
use s3lite_http::internal::http as xhttp;
use tokio_util::sync::CancellationToken;

fn assoc(bucket: &str, object: &str, extra: &[(&str, &str)]) -> Context {
    let mut context = Context::default();
    context.insert(bucket.to_string(), path_join(&[bucket, object]));
    for (k, value) in extra {
        context.insert(k.to_string(), value.to_string());
    }
    context
}

/// Seals a fresh object key with a KMS data key; returns the key and the SSE-S3 metadata.
async fn seal_s3(k: &KMS, bucket: &str, object: &str) -> (ObjectKey, std::collections::HashMap<String, String>) {
    let dek = k.generate_key(&mut GenerateKeyRequest { associated_data: assoc(bucket, object, &[]), ..Default::default() }).await.unwrap();
    let key = generate_key(&dek.plaintext, None);
    let sealed = key.seal(&dek.plaintext, generate_iv(None), &S3.string(), ObjectPath { bucket, object });
    (key, S3.create_metadata(None, &dek.key_id, &dek.ciphertext, &sealed))
}

#[tokio::test]
async fn sse_s3_round_trip_through_the_kms() {
    let k = builtin();
    let (key, md) = seal_s3(&k, "bucket", "dir/object").await;
    let got = S3.unseal_object_key(Some(&k), &md, "bucket", "dir/object").await.unwrap();
    assert!(got == key);
}

#[tokio::test]
async fn sse_s3_unseal_is_bound_to_bucket_and_object() {
    let k = builtin();
    let (_, md) = seal_s3(&k, "bucket", "object").await;
    for (bucket, object) in [("bucket", "other"), ("other", "object")] {
        let err = S3.unseal_object_key(Some(&k), &md, bucket, object).await.err_of();
        assert!(s3lite_errkit::find::<_, kms::Error>(&err).is_some(), "{bucket}/{object}: {}", text(&err));
    }
}

#[tokio::test]
async fn sse_s3_without_a_kms_or_with_foreign_keys_fails_cleanly() {
    let k = builtin();
    let (_, md) = seal_s3(&k, "b", "o").await;
    assert!(text(&S3.unseal_object_key(None, &md, "b", "o").await.err_of()).contains("KMS not configured"));
    let other = kms::new_builtin("my-key", &[8u8; 32]).unwrap();
    let err = S3.unseal_object_key(Some(&other), &md, "b", "o").await.err_of();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ERR_DECRYPT));
    let renamed = kms::new_builtin("other-key", &[7u8; 32]).unwrap();
    let err = S3.unseal_object_key(Some(&renamed), &md, "b", "o").await.err_of();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ERR_KEY_NOT_FOUND));
}

#[tokio::test]
async fn sse_s3_batch_unseal_checks_counts_and_cancellation() {
    let k = builtin();
    let (key, md) = seal_s3(&k, "b", "o").await;
    let (buckets, objects) = (vec!["b".to_string()], vec!["o".to_string()]);
    let keys = S3.unseal_object_keys(CancellationToken::new(), Some(&k), SealedBatch { metadata: &[md.clone()], buckets: &buckets, objects: &objects }).await.unwrap();
    assert!(keys.len() == 1 && keys[0] == key);
    let error = S3.unseal_object_keys(CancellationToken::new(), Some(&k), SealedBatch { metadata: &[md.clone()], buckets: &buckets, objects: &[] }).await.err_of();
    assert!(text(&error).contains("invalid metadata/object count"));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let error = S3.unseal_object_keys(cancelled, Some(&k), SealedBatch { metadata: &[md], buckets: &buckets, objects: &objects }).await.err_of();
    assert!(text(&error).contains("context canceled"));
    assert!(S3.unseal_object_keys(CancellationToken::new(), None, SealedBatch { metadata: &[], buckets: &[], objects: &[] }).await.is_err());
}

#[tokio::test]
async fn sse_kms_round_trip_binds_the_user_context() {
    let k = builtin();
    let user = assoc("bucket", "object", &[("project", "x")]);
    let dek = k.generate_key(&mut GenerateKeyRequest { associated_data: user.clone(), ..Default::default() }).await.unwrap();
    let key = generate_key(&dek.plaintext, None);
    let sealed = key.seal(&dek.plaintext, generate_iv(None), &S3KMS.string(), ObjectPath { bucket: "bucket", object: "object" });
    let md = S3KMS.create_metadata(None, KmsDataKey { key_id: &dek.key_id, ciphertext: &dek.ciphertext }, &sealed, &user);
    let got = S3KMS.unseal_object_key(Some(&k), &md, "bucket", "object").await.unwrap();
    assert!(got == key);
    let mut tampered = md.clone();
    tampered.insert(META_CONTEXT.into(), b64(br#"{"project":"y"}"#));
    let err = S3KMS.unseal_object_key(Some(&k), &tampered, "bucket", "object").await.err_of();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ERR_DECRYPT));
}

#[test]
fn sse_c_round_trip_from_request_headers() {
    use md5::{Digest, Md5};
    let client = [0x11u8; 32];
    let header_map = hdr(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &b64(&client)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &b64(&Md5::digest(client))),
    ]);
    let key = generate_key(&client, None);
    let md = SSEC.create_metadata(None, &key.seal(&client, generate_iv(None), &SSEC.string(), ObjectPath { bucket: "b", object: "o" }));
    assert!(SSEC.unseal_object_key(&header_map, &md, "b", "o").unwrap() == key);
    assert!(SSEC.unseal_object_key(&header_map, &md, "b", "x").is_err());
    let mut no_seal = md;
    no_seal.remove(META_SEALED_KEY_SSEC);
    assert!(SSEC.unseal_object_key(&header_map, &no_seal, "b", "o").is_err());
}

#[test]
fn sse_c_copy_source_unseals_with_the_copy_headers() {
    use md5::{Digest, Md5};
    let client = [0x22u8; 32];
    let header_map = hdr(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, &b64(&client)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5, &b64(&Md5::digest(client))),
    ]);
    let key = generate_key(&client, None);
    let md = SSEC.create_metadata(None, &key.seal(&client, generate_iv(None), &SSEC.string(), ObjectPath { bucket: "src", object: "obj" }));
    assert!(SSE_COPY.unseal_object_key(&header_map, &md, "src", "obj").unwrap() == key);
}

#[tokio::test]
async fn sse_kms_without_a_kms_or_with_a_user_context_naming_the_bucket() {
    let k = builtin();
    let user = assoc("bucket", "other-object", &[("project", "x")]);
    let dek = k.generate_key(&mut GenerateKeyRequest { associated_data: user.clone(), ..Default::default() }).await.unwrap();
    let key = generate_key(&dek.plaintext, None);
    let sealed = key.seal(&dek.plaintext, generate_iv(None), &S3KMS.string(), ObjectPath { bucket: "bucket", object: "object" });
    let md = S3KMS.create_metadata(None, KmsDataKey { key_id: &dek.key_id, ciphertext: &dek.ciphertext }, &sealed, &user);
    assert!(text(&S3KMS.unseal_object_key(None, &md, "bucket", "object").await.err_of()).contains("KMS not configured"));
    // the user context already names the bucket: its value is kept, so it is the one the data key was generated with
    assert!(S3KMS.unseal_object_key(Some(&k), &md, "bucket", "object").await.unwrap() == key);
}

#[tokio::test]
async fn sse_kms_unseal_refuses_metadata_without_the_sealed_key() {
    let k = builtin();
    let error = S3KMS.unseal_object_key(Some(&k), &meta(&[]), "b", "o").await.err_of();
    assert!(text(&error).contains("missing the internal encryption IV"), "{}", text(&error));
}

#[tokio::test]
async fn sse_s3_batch_unseal_notices_a_cancellation_that_happens_during_the_work() {
    let k = builtin();
    let (key, md) = seal_s3(&k, "b", "o").await;
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let error = S3.unseal_object_keys(cancelled.clone(), Some(&k), SealedBatch { metadata: &[], buckets: &[], objects: &[] }).await.err_of();
    assert!(text(&error).contains("context canceled"), "an empty batch is still cancelled: {}", text(&error));
    let (buckets, objects) = (vec!["b".to_string()], vec!["o".to_string()]);
    let before = S3.unseal_object_keys(cancelled, Some(&k), SealedBatch { metadata: &[md.clone()], buckets: &buckets, objects: &objects }).await.err_of();
    assert!(text(&before).contains("context canceled"));
    let wrong_count = S3.unseal_object_keys(CancellationToken::new(), Some(&k), SealedBatch { metadata: &[md.clone(), md.clone()], buckets: &buckets, objects: &objects }).await.err_of();
    assert!(text(&wrong_count).contains("invalid metadata/object count: 2 != 1 != 1"), "{}", text(&wrong_count));
    let wrong_objects = S3.unseal_object_keys(CancellationToken::new(), Some(&k), SealedBatch { metadata: &[md.clone()], buckets: &buckets, objects: &[] }).await.err_of();
    assert!(text(&wrong_objects).contains("invalid metadata/object count"));
    let two = [md.clone(), md];
    let (buckets, objects) = (vec!["b".to_string(); 2], vec!["o".to_string(); 2]);
    let both = S3.unseal_object_keys(CancellationToken::new(), Some(&k), SealedBatch { metadata: &two, buckets: &buckets, objects: &objects }).await.unwrap();
    assert!(both.len() == 2 && both[0] == key && both[1] == key);
}

fn tampered_sealed_key(md: &std::collections::HashMap<String, String>, name: &str) -> std::collections::HashMap<String, String> {
    let mut tampered = md.clone();
    tampered.insert(name.into(), b64(&[0u8; 64]));
    tampered
}

#[tokio::test]
async fn a_sealed_key_that_does_not_open_is_a_secret_key_mismatch_for_every_sse_type() {
    let k = builtin();
    let (_, s3_md) = seal_s3(&k, "b", "o").await;
    let broken = tampered_sealed_key(&s3_md, META_SEALED_KEY_S3);
    assert!(text(&S3.unseal_object_key(Some(&k), &broken, "b", "o").await.err_of()).contains("secret key does not match"));
    let batch = S3.unseal_object_keys(CancellationToken::new(), Some(&k), SealedBatch { metadata: &[broken], buckets: &["b".to_string()], objects: &["o".to_string()] }).await.err_of();
    assert!(text(&batch).contains("secret key does not match"), "a failing element fails the batch: {}", text(&batch));
    assert!(S3.unseal_object_key(Some(&k), &meta(&[]), "b", "o").await.is_err(), "no sealed key entries at all");

    let user = assoc("b", "o", &[]);
    let dek = k.generate_key(&mut GenerateKeyRequest { associated_data: user.clone(), ..Default::default() }).await.unwrap();
    let sealed = generate_key(&dek.plaintext, None).seal(&dek.plaintext, generate_iv(None), &S3KMS.string(), ObjectPath { bucket: "b", object: "o" });
    let kms_md = S3KMS.create_metadata(None, KmsDataKey { key_id: &dek.key_id, ciphertext: &dek.ciphertext }, &sealed, &Context::default());
    let broken = tampered_sealed_key(&kms_md, META_SEALED_KEY_KMS);
    assert!(text(&S3KMS.unseal_object_key(Some(&k), &broken, "b", "o").await.err_of()).contains("secret key does not match"));
    assert!(S3KMS.parse_metadata(&kms_md).unwrap().3.is_none(), "an object sealed without a user context has no context entry");
}

#[test]
fn sse_c_unseal_needs_valid_key_headers() {
    let md = SSEC.create_metadata(None, &generate_key(&[0x11u8; 32], None).seal(&[0x11u8; 32], generate_iv(None), &SSEC.string(), ObjectPath { bucket: "b", object: "o" }));
    assert!(text(&SSEC.unseal_object_key(&hdr(&[]), &md, "b", "o").err_of()).contains("algorithm is not supported"));
    assert!(text(&SSE_COPY.unseal_object_key(&hdr(&[]), &md, "b", "o").err_of()).contains("algorithm is not supported"));
}
