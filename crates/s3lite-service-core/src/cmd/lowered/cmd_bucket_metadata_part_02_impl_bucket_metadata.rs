//! Items lowered out of `cmd/bucket_metadata/part_02_impl_bucket_metadata` so that the crates form a DAG (services split, phase A).

use crate::cmd::AppState;
use crate::cmd::BUCKET_TARGETS_FILE;
use crate::cmd::EncryptionError;
use std::collections::HashMap;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use crate::cmd::Result;
use s3lite_types::cmd::rekey_metadata;
use s3lite_ctx::Ctx;
use s3lite_xmlio as xml;
use s3lite_kernel::domain::kernel::gojson;
use s3lite_kernel::domain::kernel::pathx;
use s3lite_admin_types;
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::cors;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_crypto::internal::crypto;
use s3lite_crypto::internal::kms;
use crate::internal::logger;
use s3lite_sio;
use s3lite_policy::domain::policy;

// The context the remote targets of a bucket are encrypted with.
pub fn bucket_targets_kms_context(bucket: &str) -> kms::Context {
    kms::Context::from([(bucket.to_string(), bucket.to_string()), (BUCKET_TARGETS_FILE.to_string(), BUCKET_TARGETS_FILE.to_string())])
}

// encrypt bucket metadata if kms is configured.
pub async fn encrypt_bucket_metadata(state: &AppState, bucket: &str, input: &[u8], kms_context: kms::Context) -> Result<(Vec<u8>, Vec<u8>)> {
    let Some(kms_service) = state.cfg.kms.as_ref() else {
        return Ok((input.to_vec(), Vec::new()));
    };

    let metadata: HashMap<String, String> = HashMap::new();
    let mut generate_request = kms::GenerateKeyRequest { associated_data: kms_context, ..Default::default() };
    let key = kms_service.generate_key(&mut generate_request).await?;

    let mut outbuf: Vec<u8> = Vec::new();
    let object_key = crypto::generate_key(&key.plaintext, None);
    let sealed_key = object_key.seal(&key.plaintext, crypto::generate_iv(None), &crypto::S3.string(), crypto::ObjectPath { bucket, object: "" });
    let mut metadata = crypto::S3.create_metadata(Some(metadata), &key.key_id, &key.ciphertext, &sealed_key);
    // persisted in the bucket metadata outside xl.meta: stored with the configured prefix of internal keys
    rekey_metadata(&mut metadata, state.rt.meta_prefix());
    sio::encrypt(&mut outbuf, &mut std::io::Cursor::new(input), sio::Config { key: object_key.0.to_vec(), min_version: sio::VERSION20, ..Default::default() })?;
    let metabytes = gojson::to_vec(&metadata)?;
    Ok((outbuf, metabytes))
}

// decrypt bucket metadata if kms is configured.
pub async fn decrypt_bucket_metadata(cfg: &ConfigState, input: &[u8], bucket: &str, metadata: &HashMap<String, String>, kms_context: kms::Context) -> Result<Vec<u8>> {
    let Some(kms_service) = cfg.kms.as_ref() else {
        return Err(EncryptionError::KMSNotConfigured.into());
    };
    // the map was persisted with whichever prefix of internal keys its writer used
    let mut metadata = metadata.clone();
    rekey_metadata(&mut metadata, MetaPrefix::S3lite);
    let (key_id, kms_key, sealed_key) = crypto::S3.parse_metadata(&metadata)?;
    let ext_key = kms_service.decrypt(&kms::DecryptRequest {
        name: key_id,
        ciphertext: kms_key,
        associated_data: kms_context,
        ..Default::default()
    }).await?;
    let mut object_key = crypto::ObjectKey::default();
    object_key.unseal(&ext_key, &sealed_key, &crypto::S3.string(), crypto::ObjectPath { bucket, object: "" })?;

    let mut outbuf: Vec<u8> = Vec::new();
    sio::decrypt(&mut outbuf, &mut std::io::Cursor::new(input), sio::Config { key: object_key.0.to_vec(), min_version: sio::VERSION20, ..Default::default() })?;
    Ok(outbuf)
}
