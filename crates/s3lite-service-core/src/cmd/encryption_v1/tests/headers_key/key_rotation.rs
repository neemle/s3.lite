use super::*;

#[tokio::test]
async fn rotating_a_legacy_customer_seal_with_the_same_key_upgrades_it() {
    use sha2::{Digest, Sha256};

    let customer_key = [7u8; 32];
    let object_key = [8u8; 32];
    let iv = [9u8; 32];
    let mut digest = Sha256::new();
    digest.update(customer_key);
    digest.update(iv);
    let mut legacy_seal = Vec::new();
    s3lite_sio::encrypt(
        &mut legacy_seal,
        &mut Cursor::new(object_key),
        s3lite_sio::Config {
            min_version: s3lite_sio::VERSION10,
            max_version: s3lite_sio::VERSION10,
            key: digest.finalize().to_vec(),
            ..Default::default()
        },
    ).unwrap();
    let base64 = base64::engine::general_purpose::STANDARD;
    let mut metadata = HashMap::from([
        (crypto::META_IV.into(), base64.encode(iv)),
        (crypto::META_ALGORITHM.into(), crypto::INSECURE_SEAL_ALGORITHM.into()),
        (crypto::META_SEALED_KEY_SSEC.into(), base64.encode(legacy_seal)),
    ]);
    rotate_key(config(), &Ctx::background(), RotateKeyRequest {
        old_key: &customer_key,
        new_key: &customer_key,
        new_key_id: "",
        bucket: BUCKET,
        object: OBJECT,
        crypto_ctx: kms::Context::default(),
    }, &mut metadata).await.unwrap();

    let sealed = crypto::SSEC.parse_metadata(&metadata).unwrap();
    assert_eq!(sealed.algorithm, crypto::SEAL_ALGORITHM);
    let mut unsealed = crypto::ObjectKey::default();
    unsealed.unseal(&customer_key, &sealed, "SSE-C", crypto::ObjectPath { bucket: BUCKET, object: OBJECT }).unwrap();
    assert_eq!(unsealed.0, object_key);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_key_of_a_server_sealed_object_is_rotated_to_the_default_key_or_to_a_named_one() {
    let config = config();
    let ctx = Ctx::background();
    let rotate = |kind: Option<&'static dyn crypto::Type>, new_key_id: &'static str, context: kms::Context| KeyRotation { old_key: &[], target_kind: kind, new_key_id, new_key: &[], bucket: BUCKET, object: OBJECT, replace_context: !context.is_empty(), crypto_ctx: context };
    let no_context = kms::Context::default;

    let (mut metadata, encrypted) = stored(config, kms_headers(KEY_ID, Some(r#"{"project":"alpha"}"#)), b"sealed by name").await;
    // SSE-KMS to SSE-KMS keeps the context the object had when none is given
    rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3KMS), KEY_ID, no_context()), &mut metadata).await.expect("rotate to the same kind");
    assert!(crypto::S3KMS.is_encrypted(&metadata));
    let (_, _, _, stored_context) = crypto::S3KMS.parse_metadata(&metadata).unwrap();
    assert_eq!(stored_context.unwrap().get("project").map(String::as_str), Some("alpha"));
    // with a context of the caller
    rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3KMS), KEY_ID, kms::Context::from([("team".to_string(), "blue".to_string())])), &mut metadata).await.expect("replace the context");
    let (_, _, _, stored_context) = crypto::S3KMS.parse_metadata(&metadata).unwrap();
    assert_eq!(stored_context.unwrap().get("team").map(String::as_str), Some("blue"));
    let read = decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted)), &no_headers(), &source(&metadata)).await.unwrap();
    assert_eq!(read_all(read).unwrap(), b"sealed by name");

    // SSE-KMS to SSE-S3 with the default key, and to a named key that does not exist
    rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3), "", no_context()), &mut metadata).await.expect("to the default key");
    assert!(crypto::S3.is_encrypted(&metadata) && !crypto::S3KMS.is_encrypted(&metadata));
    let error = rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3KMS), "no-such-key", no_context()), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSKeyNotFound), "{error}");
    // rotating without a target keeps the kind; an SSE-C target is not one the server rotates to
    rotate_key_with_target_with(config, &ctx, rotate(None, "", no_context()), &mut metadata).await.expect("the kind of the object");
    let error = rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::SSEC), "", no_context()), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "{error}");

    // no KMS, and metadata that says nothing about the key
    let error = rotate_key_with_target_with(config_without_kms(), &ctx, rotate(Some(&crypto::S3), "", no_context()), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "{error}");
    let (mut named, _) = stored(config, kms_headers(KEY_ID, None), b"x").await;
    let error = rotate_key_with_target_with(config_without_kms(), &ctx, rotate(Some(&crypto::S3KMS), KEY_ID, no_context()), &mut named).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "{error}");
    let error = rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3), "", no_context()), &mut HashMap::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered), "{error}");
    // through the public entry point the kind of the object is the target
    let request = RotateKeyRequest { old_key: &[], new_key_id: KEY_ID, new_key: &[], bucket: BUCKET, object: OBJECT, crypto_ctx: kms::Context::from([("a".to_string(), "b".to_string())]) };
    rotate_key(config, &ctx, request, &mut named).await.expect("rotate with a context");
}
