use s3lite_xmlio as xml;
use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_sio as sio;
use s3lite_host_ports::host::HostPorts;
use s3lite_types::cmd::{BucketOptions, ObjectExistsAsDirectory, ObjectInfo, rekey_metadata};
use s3lite_ports::cmd::ObjectOptions;
use crate::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, EncryptionError, OBJECT_LOCK_CONFIG,
    delete_config, internal_log_if, parse_bucket_policy_strict_bytes, parse_bucket_target_config,
    read_config, read_config_with_metadata, save_config,
};
use anyhow::{Error, Result, anyhow};
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::{Arc, LazyLock};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_etcd::cmd::ConfigError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use s3lite_types::domain::types::RequestError;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{gojson, pathx};
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::{cors, lifecycle, replication, versioning};
use crate::internal::{event, logger};
use s3lite_policy::domain::policy;
use s3lite_crypto::internal::crypto::Type;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_crypto::internal::{crypto, kms};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::bucket_meta_types::bucket_metadata::BucketMetadata;
use crate::bucket_meta_types::constants::{BUCKET_METADATA_FILE, ENABLED_BUCKET_VERSIONING_CONFIG, REPLICATED_BUCKET_CONFIGS};
use crate::bucket_meta_types::bucket_canonical::bucket_config_payload;
use crate::bucket_meta_types::bucket_metadata_locked_bucket::BucketMetadataLockedBucket;
use crate::bucket_meta_types::bucket_config_file::BucketConfigFile;
use crate::bucket_meta_types::bucket_config_state::BucketConfigState;

// Load - loads the metadata of bucket by name from ObjectLayer api.
// If an error is returned the returned metadata will be default initialized.
// TODO(port): Go returns (b, err) with both populated; Rust returns (b, Option<Error>).
pub async fn read_bucket_metadata(ctx: &Ctx, api: &Arc<dyn ObjectLayer>, name: &str) -> (BucketMetadata, Option<Error>) {
    if name.is_empty() {
        internal_log_if(ctx, anyhow!("bucket name cannot be empty"), &[logger::WARNING_KIND]);
        return (BucketMetadata::default(), Some(RequestError::InvalidArgument.into()));
    }
    let mut metadata = new_bucket_metadata(name);
    let config_file = pathx::join(&[BUCKET_META_PREFIX, name, BUCKET_METADATA_FILE]);
    let error = match read_config(ctx, api, &config_file).await {
        Ok(data) => metadata.decode_file(&data).err(),
        Err(error) => Some(error),
    };
    (metadata, error)
}

// decrypt bucket metadata if kms is configured.
pub async fn decrypt_bucket_metadata(cfg: HostPorts<'_>, input: &[u8], bucket: &str, metadata: &HashMap<String, String>, kms_context: kms::Context) -> Result<Vec<u8>> {
    let Some(kms_service) = cfg.kms.kms() else {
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

pub fn local_bucket_config_updated_at(metadata: impl std::borrow::Borrow<BucketMetadata>, file: &str, now: Timestamp) -> Timestamp {
    let mut metadata: BucketMetadata = metadata.borrow().clone();
    let created = metadata.created;
    let (_, at) = replicated_bucket_config(&mut metadata, file);
    let at = *at.unwrap();
    let mut now = now;
    for lower in [created, at] {
        if !now.is_after(lower) {
            now = lower + std::time::Duration::from_nanos(1);
        }
    }
    now
}

// getBucketQuotaSize returns the effective enforced hard-quota size.
pub fn get_bucket_quota_size(quota: Option<&admin_types::BucketQuota>) -> u64 {
    let Some(quota) = quota.filter(|candidate| candidate.type_ == admin_types::HARD_QUOTA) else {
        return 0;
    };
    if quota.size > 0 {
        return quota.size;
    }
    quota.quota
}

// newBucketMetadata creates BucketMetadata with the supplied name and Created to Now.
pub fn new_bucket_metadata(name: &str) -> BucketMetadata {
    BucketMetadata {
        name: name.to_string(),
        notification_config: Some(Arc::new(event::Config {
            xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(),
            ..Default::default()
        })),
        quota_config: Some(Arc::new(admin_types::BucketQuota::default())),
        versioning_config: Some(Arc::new(versioning::Versioning {
            xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(),
            ..Default::default()
        })),
        bucket_target_config: Some(Arc::new(admin_types::BucketTargets::default())),
        bucket_target_config_meta: HashMap::new(),
        ..Default::default()
    }
}

pub fn replicated_bucket_config<'a>(metadata: &'a mut BucketMetadata, file: &str) -> (Option<&'a mut Vec<u8>>, Option<&'a mut Timestamp>) {
    match file {
        BUCKET_POLICY_CONFIG => (Some(&mut metadata.policy_config_json), Some(&mut metadata.policy_config_updated_at)),
        BUCKET_TAGGING_CONFIG => (Some(&mut metadata.tagging_config_xml), Some(&mut metadata.tagging_config_updated_at)),
        BUCKET_SSE_CONFIG => (Some(&mut metadata.encryption_config_xml), Some(&mut metadata.encryption_config_updated_at)),
        BUCKET_QUOTA_CONFIG_FILE => (Some(&mut metadata.quota_config_json), Some(&mut metadata.quota_config_updated_at)),
        BUCKET_VERSIONING_CONFIG => (Some(&mut metadata.versioning_config_xml), Some(&mut metadata.versioning_config_updated_at)),
        OBJECT_LOCK_CONFIG => (Some(&mut metadata.object_lock_config_xml), Some(&mut metadata.object_lock_config_updated_at)),
        _ => (None, None),
    }
}

// The context the remote targets of a bucket are encrypted with.
pub fn bucket_targets_kms_context(bucket: &str) -> kms::Context {
    kms::Context::from([(bucket.to_string(), bucket.to_string()), (BUCKET_TARGETS_FILE.to_string(), BUCKET_TARGETS_FILE.to_string())])
}

// Reuse the persistence rule before comparison, so an accepted Versioning
// event and the document Save actually writes have the same comparison key.
pub fn effective_bucket_versioning(data: &[u8], lock_enabled: bool) -> Vec<u8> {
    let keeps_versioning = |config: versioning::Versioning| config.enabled() && !config.prefixes_excluded();
    if lock_enabled && !versioning::parse_config(&mut std::io::Cursor::new(data)).is_ok_and(keeps_versioning) {
        return ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
    }
    data.to_vec()
}

// encrypt bucket metadata if kms is configured.
pub async fn encrypt_bucket_metadata(cfg: HostPorts<'_>, rt: HostPorts<'_>, bucket: &str, input: &[u8], kms_context: kms::Context) -> Result<(Vec<u8>, Vec<u8>)> {
    let Some(kms_service) = cfg.kms.kms() else {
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
    rekey_metadata(&mut metadata, rt.node.meta_prefix());
    sio::encrypt(&mut outbuf, &mut std::io::Cursor::new(input), sio::Config { key: object_key.0.to_vec(), min_version: sio::VERSION20, ..Default::default() })?;
    let metabytes = gojson::to_vec(&metadata)?;
    Ok((outbuf, metabytes))
}

// parseBucketQuota parses BucketQuota from json
// TODO(port): Go returns (quotaCfg, err) with both populated; Rust returns Result<BucketQuota>.
pub fn parse_bucket_quota(_bucket: &str, data: &[u8]) -> Result<admin_types::BucketQuota> {
    let quota_cfg: admin_types::BucketQuota = serde_json::from_slice(data)?;
    if !quota_cfg.is_valid() {
        if quota_cfg.type_ == "fifo" {
            internal_log_if(&GLOBAL_CONTEXT, anyhow!("Detected older 'fifo' quota config, 'fifo' feature is removed and not supported anymore. Please clear your quota configs using 'mc quota clear alias/bucket' and use 'mc ilm add' for expiration of objects"), &[logger::WARNING_KIND]);
            return Err(anyhow!("invalid quota type 'fifo'"));
        }
        return Err(anyhow!("Invalid quota config {quota_cfg:#?}"));
    }
    Ok(quota_cfg)
}

// The parsed form of a configuration document; None when the document is absent.
pub(super) fn parse_present<T>(document: &[u8], parse: impl FnOnce(&[u8]) -> Result<T>) -> Result<Option<Arc<T>>> {
    if document.is_empty() {
        return Ok(None);
    }
    Ok(Some(Arc::new(parse(document)?)))
}

pub fn bucket_metadata_lock_held(ctx: &Ctx, bucket: &str) -> bool {
    let locked_bucket = ctx.value::<BucketMetadataLockedBucket>().map_or_default(|locked| locked.0);
    locked_bucket == bucket
}

// applyBucketConfig runs under metadata.lock, on freshly loaded metadata. It
// changes only the selected field; the caller persists once after all checks.
pub fn apply_bucket_config(metadata: &mut BucketMetadata, file: &str, data: impl AsRef<[u8]>, at: Timestamp) -> Result<bool> {
    let data: Vec<u8> = data.as_ref().to_vec();
    if bucket_config_update_only(file) && data.is_empty() {
        return Ok(false);
    }
    let name = metadata.name.clone();
    let created = metadata.created;
    let config = BucketConfigFile { bucket: &name, file, lock_enabled: !metadata.object_lock_config_xml.is_empty() };
    let incoming = new_bucket_config_state(config, data, at, created)?;
    if !incoming.candidate() {
        return Ok(false);
    }
    let (current, current_at) = replicated_bucket_config(metadata, file);
    let current = current.unwrap();
    let current_at = current_at.unwrap();
    let local = new_bucket_config_state(config, current.clone(), *current_at, created)?;
    if compare_bucket_config_states(&incoming, &local) <= 0 {
        return Ok(false);
    }
    *current = incoming.data.clone();
    *current_at = incoming.at;
    Ok(true)
}

pub fn bucket_config_update_only(file: &str) -> bool {
    file == BUCKET_VERSIONING_CONFIG || file == OBJECT_LOCK_CONFIG
}

pub async fn ensure_bucket_metadata_created(ctx: &Ctx, object: &dyn ObjectLayer, metadata: &mut BucketMetadata) -> Result<()> {
    if !metadata.created.is_zero() {
        return Ok(());
    }
    let info = object.get_bucket_info(ctx, &metadata.name, BucketOptions { no_metadata: true, ..Default::default() }).await?;
    if info.created.is_zero() {
        return Err(anyhow!("bucket metadata creation time is unknown"));
    }
    metadata.created = info.created;
    Ok(())
}

// Callers that only need to know whether a file is under the contract must not
// probe replicatedBucketConfig with a throwaway BucketMetadata.
pub fn is_replicated_bucket_config(file: &str) -> bool {
    REPLICATED_BUCKET_CONFIGS.contains(&file)
}

pub fn compare_bucket_config_states(left: &BucketConfigState, right: &BucketConfigState) -> i32 {
    left.ordering(right) as i32
}

pub fn new_bucket_config_state(config: BucketConfigFile<'_>, data: Vec<u8>, at: Timestamp, created: Timestamp) -> Result<BucketConfigState> {
    let (data, key) = bucket_config_payload(config.bucket, config.file, data, config.lock_enabled)?;
    let at = if at.is_zero() { created } else { at };
    let valid = !created.is_zero() && !at.is_before(created);
    let real = valid && at.is_after(created) && !(bucket_config_update_only(config.file) && data.is_empty());
    Ok(BucketConfigState { data, key, at, real, valid })
}
