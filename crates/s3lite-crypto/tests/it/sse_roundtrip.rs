//! The whole sealing flow: KMS data key -> sealed object key -> metadata -> unsealed object key.
use super::common::*;
use s3lite_crypto::internal::crypto::*;
use s3lite_crypto::internal::kms::{self, Context, GenerateKeyRequest, KMS};
use s3lite_http::internal::http as xhttp;
use tokio_util::sync::CancellationToken;

fn assoc(bucket: &str, object: &str, extra: &[(&str, &str)]) -> Context {
    let mut c = Context::default();
    c.insert(bucket.to_string(), path_Join(&[bucket, object]));
    for (k, v) in extra {
        c.insert(k.to_string(), v.to_string());
    }
    c
}

/// Seals a fresh object key with a KMS data key; returns the key and the SSE-S3 metadata.
async fn seal_s3(k: &KMS, bucket: &str, object: &str) -> (ObjectKey, std::collections::HashMap<String, String>) {
    let dek = k.GenerateKey(&mut GenerateKeyRequest { AssociatedData: assoc(bucket, object, &[]), ..Default::default() }).await.unwrap();
    let key = GenerateKey(&dek.Plaintext, None);
    let sealed = key.Seal(&dek.Plaintext, GenerateIV(None), &S3.String(), bucket, object);
    (key, S3.CreateMetadata(None, &dek.KeyID, &dek.Ciphertext, &sealed))
}

#[tokio::test]
async fn sse_s3_round_trip_through_the_kms() {
    let k = builtin();
    let (key, md) = seal_s3(&k, "bucket", "dir/object").await;
    let got = S3.UnsealObjectKey(Some(&k), &md, "bucket", "dir/object").await.unwrap();
    assert!(got == key);
}

#[tokio::test]
async fn sse_s3_unseal_is_bound_to_bucket_and_object() {
    let k = builtin();
    let (_, md) = seal_s3(&k, "bucket", "object").await;
    for (b, o) in [("bucket", "other"), ("other", "object")] {
        let err = S3.UnsealObjectKey(Some(&k), &md, b, o).await.err_of();
        assert!(s3lite_errkit::find::<_, kms::Error>(&err).is_some(), "{b}/{o}: {}", text(&err));
    }
}

#[tokio::test]
async fn sse_s3_without_a_kms_or_with_foreign_keys_fails_cleanly() {
    let k = builtin();
    let (_, md) = seal_s3(&k, "b", "o").await;
    assert!(text(&S3.UnsealObjectKey(None, &md, "b", "o").await.err_of()).contains("KMS not configured"));
    let other = kms::NewBuiltin("my-key", &[8u8; 32]).unwrap();
    let err = S3.UnsealObjectKey(Some(&other), &md, "b", "o").await.err_of();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ErrDecrypt));
    let renamed = kms::NewBuiltin("other-key", &[7u8; 32]).unwrap();
    let err = S3.UnsealObjectKey(Some(&renamed), &md, "b", "o").await.err_of();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ErrKeyNotFound));
}

#[tokio::test]
async fn sse_s3_batch_unseal_checks_counts_and_cancellation() {
    let k = builtin();
    let (key, md) = seal_s3(&k, "b", "o").await;
    let (buckets, objects) = (vec!["b".to_string()], vec!["o".to_string()]);
    let keys = S3.UnsealObjectKeys(CancellationToken::new(), Some(&k), &[md.clone()], &buckets, &objects).await.unwrap();
    assert!(keys.len() == 1 && keys[0] == key);
    let err = S3.UnsealObjectKeys(CancellationToken::new(), Some(&k), &[md.clone()], &buckets, &[]).await.err_of();
    assert!(text(&err).contains("invalid metadata/object count"));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let err = S3.UnsealObjectKeys(cancelled, Some(&k), &[md], &buckets, &objects).await.err_of();
    assert!(text(&err).contains("context canceled"));
    assert!(S3.UnsealObjectKeys(CancellationToken::new(), None, &[], &[], &[]).await.is_err());
}

#[tokio::test]
async fn sse_kms_round_trip_binds_the_user_context() {
    let k = builtin();
    let user = assoc("bucket", "object", &[("project", "x")]);
    let dek = k.GenerateKey(&mut GenerateKeyRequest { AssociatedData: user.clone(), ..Default::default() }).await.unwrap();
    let key = GenerateKey(&dek.Plaintext, None);
    let sealed = key.Seal(&dek.Plaintext, GenerateIV(None), &S3KMS.String(), "bucket", "object");
    let md = S3KMS.CreateMetadata(None, &dek.KeyID, &dek.Ciphertext, &sealed, &user);
    let got = S3KMS.UnsealObjectKey(Some(&k), &md, "bucket", "object").await.unwrap();
    assert!(got == key);
    let mut tampered = md.clone();
    tampered.insert(MetaContext.into(), b64(br#"{"project":"y"}"#));
    let err = S3KMS.UnsealObjectKey(Some(&k), &tampered, "bucket", "object").await.err_of();
    assert_eq!(s3lite_errkit::find::<_, kms::Error>(&err), Some(&kms::ErrDecrypt));
}

#[test]
fn sse_c_round_trip_from_request_headers() {
    use md5::{Digest, Md5};
    let client = [0x11u8; 32];
    let h = hdr(&[
        (xhttp::AmzServerSideEncryptionCustomerAlgorithm, "AES256"),
        (xhttp::AmzServerSideEncryptionCustomerKey, &b64(&client)),
        (xhttp::AmzServerSideEncryptionCustomerKeyMD5, &b64(&Md5::digest(client))),
    ]);
    let key = GenerateKey(&client, None);
    let md = SSEC.CreateMetadata(None, &key.Seal(&client, GenerateIV(None), &SSEC.String(), "b", "o"));
    assert!(SSEC.UnsealObjectKey(&h, &md, "b", "o").unwrap() == key);
    assert!(SSEC.UnsealObjectKey(&h, &md, "b", "x").is_err());
    let mut no_seal = md.clone();
    no_seal.remove(MetaSealedKeySSEC);
    assert!(SSEC.UnsealObjectKey(&h, &no_seal, "b", "o").is_err());
}

#[test]
fn sse_c_copy_source_unseals_with_the_copy_headers() {
    use md5::{Digest, Md5};
    let client = [0x22u8; 32];
    let h = hdr(&[
        (xhttp::AmzServerSideEncryptionCopyCustomerAlgorithm, "AES256"),
        (xhttp::AmzServerSideEncryptionCopyCustomerKey, &b64(&client)),
        (xhttp::AmzServerSideEncryptionCopyCustomerKeyMD5, &b64(&Md5::digest(client))),
    ]);
    let key = GenerateKey(&client, None);
    let md = SSEC.CreateMetadata(None, &key.Seal(&client, GenerateIV(None), &SSEC.String(), "src", "obj"));
    assert!(SSECopy.UnsealObjectKey(&h, &md, "src", "obj").unwrap() == key);
}
