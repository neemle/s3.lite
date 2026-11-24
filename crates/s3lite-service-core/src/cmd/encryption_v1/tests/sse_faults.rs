//! The object keys of the objects of the KMS and of the client, sealed and opened with a KMS that fails or does not know the key,
//! and with metadata that cannot be read.
use crate::cmd::*;
use crate::cmd::encryption_v1::tests::constants::{BUCKET, KEY_ID, OBJECT};
use crate::cmd::encryption_v1::tests::headers_key::{customer_headers, sealing_key, stored};
use s3lite_crypto::internal::{crypto, kms};
use s3lite_testkit::kms_faults::{KmsFaults, faulty_kms};
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo};
use std::collections::HashMap;

fn faulty_config() -> (HostPorts<'static>, KmsFaults) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (kms, faults) = faulty_kms(KEY_ID).expect("the faulty KMS");
    *app.cells.cfg.kms.write() = Some(kms);
    (app.host_ports(), faults)
}

fn seal(kind: &'static dyn crypto::Type, key_id: &'static str, context: kms::Context) -> SealRequest<'static> {
    SealRequest { kind: Some(kind), key_id, key: &[], bucket: BUCKET, object: OBJECT, crypto_ctx: context }
}

#[tokio::test]
async fn a_kms_that_fails_or_does_not_know_the_key_fails_the_sealing_of_the_key_of_an_object() {
    let (config, faults) = faulty_config();
    let mut metadata = HashMap::new();
    let missing = new_encrypt_metadata_with(config, seal(&crypto::S3KMS, "no-such-key", kms::Context::default()), &mut metadata).await.err().expect("the key is refused");
    assert!(s3lite_errkit::has(&missing, &EncryptionError::KMSKeyNotFound), "{missing:#}");
    // a context that names the bucket already is kept as the client sent it
    let context = kms::Context::from([(BUCKET.to_string(), "mine".to_string())]);
    new_encrypt_metadata_with(config, seal(&crypto::S3KMS, KEY_ID, context.clone()), &mut metadata).await.unwrap();

    KmsFaults::set(&faults.generate_key, true);
    assert!(new_encrypt_metadata_with(config, seal(&crypto::S3KMS, KEY_ID, context), &mut HashMap::new()).await.is_err());
    assert!(new_encrypt_metadata_with(config, seal(&crypto::S3, KEY_ID, kms::Context::default()), &mut HashMap::new()).await.is_err());
}

#[tokio::test]
async fn a_kms_that_cannot_open_the_key_of_an_object_or_metadata_that_cannot_be_read_fail_the_decryption() {
    let (config, faults) = faulty_config();
    let mut sealed_by_default = HashMap::new();
    sealing_key(config, &crypto::S3, &mut sealed_by_default).await;
    let mut sealed_by_key = HashMap::new();
    new_encrypt_metadata_with(config, seal(&crypto::S3KMS, KEY_ID, kms::Context::default()), &mut sealed_by_key).await.unwrap();
    let (mut sealed_by_client, _) = stored(config, customer_headers(&[1u8; 32]), b"x").await;

    KmsFaults::set(&faults.decrypt, true);
    for metadata in [&sealed_by_default, &sealed_by_key] {
        assert!(decrypt_object_meta_with(config, &[], BUCKET, OBJECT, metadata).await.is_err());
    }
    // the key of the first part of a multipart object is opened with the same key
    let mut multipart = sealed_by_default.clone();
    multipart.insert(crypto::META_MULTIPART.to_string(), String::new());
    let part = ObjectPartInfo { number: 1, size: s3lite_sio::encrypted_size(10).unwrap() as i64, actual_size: 10, ..Default::default() };
    let info = ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), size: part.size, e_tag: "0123456789abcdef0123456789abcdef-1".to_string(), user_defined: multipart, parts: vec![part], ..Default::default() };
    let request = BlocksRequest { seq_number: 0, part_start: 0, object_info: &info, copy_source: false };
    assert!(decrypt_blocks_request_r(config, Box::new(std::io::Cursor::new(vec![0u8; 100])), &::http::HeaderMap::new(), request).await.is_err());
    KmsFaults::set(&faults.decrypt, false);

    sealed_by_client.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "!!not-base64".to_string());
    assert!(decrypt_object_meta_with(config, &[1u8; 32], BUCKET, OBJECT, &sealed_by_client).await.is_err());
}
