//! PORT OF go-src/cmd/bucket-metadata-replication.go (335 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::gojson;
use serde_json::value::RawValue;
use crate::s3_client::pkg::tags;
use crate::internal::bucket::encryption as bucketsse;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::versioning;
use crate::pkg::policy;

// Only these fields share the site-replication source-time ordering contract.
// Bulk apply/import process Object Lock before Versioning, whose effective
// document depends on it. Periodic heal retains its existing type order.
pub static replicatedBucketConfigs: [&str; 6] = [
    objectLockConfig, bucketVersioningConfig, bucketPolicyConfig,
    bucketTaggingConfig, bucketSSEConfig, bucketQuotaConfigFile,
];

pub fn replicatedBucketConfig<'a>(meta: &'a mut BucketMetadata, file: &str) -> (Option<&'a mut Vec<u8>>, Option<&'a mut Timestamp>) {
    match file {
        bucketPolicyConfig => {
            return (Some(&mut meta.PolicyConfigJSON), Some(&mut meta.PolicyConfigUpdatedAt));
        }
        bucketTaggingConfig => {
            return (Some(&mut meta.TaggingConfigXML), Some(&mut meta.TaggingConfigUpdatedAt));
        }
        bucketSSEConfig => {
            return (Some(&mut meta.EncryptionConfigXML), Some(&mut meta.EncryptionConfigUpdatedAt));
        }
        bucketQuotaConfigFile => {
            return (Some(&mut meta.QuotaConfigJSON), Some(&mut meta.QuotaConfigUpdatedAt));
        }
        bucketVersioningConfig => {
            return (Some(&mut meta.VersioningConfigXML), Some(&mut meta.VersioningConfigUpdatedAt));
        }
        objectLockConfig => {
            return (Some(&mut meta.ObjectLockConfigXML), Some(&mut meta.ObjectLockConfigUpdatedAt));
        }
        _ => {}
    }
    return (None, None);
}

// Callers that only need to know whether a file is under the contract must not
// probe replicatedBucketConfig with a throwaway BucketMetadata.
pub fn isReplicatedBucketConfig(file: &str) -> bool {
    for replicated in replicatedBucketConfigs.iter() {
        if *replicated == file {
            return true;
        }
    }
    return false;
}

pub fn bucketConfigUpdateOnly(file: &str) -> bool {
    return file == bucketVersioningConfig || file == objectLockConfig;
}

// Reuse the persistence rule before comparison, so an accepted Versioning
// event and the document Save actually writes have the same comparison key.
pub fn effectiveBucketVersioning(data: &[u8], lockEnabled: bool) -> Vec<u8> {
    if lockEnabled {
        match versioning::ParseConfig(&mut std::io::Cursor::new(data)) {
            Err(_) => return enabledBucketVersioningConfig.to_vec(),
            Ok(config) => {
                if !config.Enabled() || config.PrefixesExcluded() {
                    return enabledBucketVersioningConfig.to_vec();
                }
            }
        }
    }
    return data.to_vec();
}

// A parsed policy still contains map-backed sets with nondeterministic Marshal
// order. Sort every set array recursively, including statements and conditions.
// RawMessage keeps integer values intact; decoding through float64 would not.
pub fn canonicalBucketPolicyJSON(data: &[u8]) -> Result<Option<Vec<u8>>> {
    let data = data.trim_ascii();
    if data.len() == 0 {
        return Ok(None);
    }
    match data[0] {
        b'{' => canonicalObject(data).map(Some),
        b'[' => canonicalArray(data).map(Some),
        _ => {
            // a scalar: validate and keep the (already trimmed) token
            serde_json::from_slice::<serde::de::IgnoredAny>(data)?;
            Ok(Some(data.to_vec()))
        }
    }
}

fn canonicalObject(data: &[u8]) -> Result<Vec<u8>> {
    let mut obj: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(data)?;
    for value in obj.values_mut() {
        *value = canonicalRaw(value)?;
    }
    Ok(gojson::to_vec(&obj)?)
}

fn canonicalArray(data: &[u8]) -> Result<Vec<u8>> {
    let mut arr: Vec<Box<RawValue>> = serde_json::from_slice(data)?;
    for value in arr.iter_mut() {
        *value = canonicalRaw(value)?;
    }
    arr.sort_by(|a, b| a.get().cmp(b.get()));
    Ok(gojson::to_vec(&arr)?)
}

// canonicalRaw canonicalizes one raw element; an empty result stands for null.
fn canonicalRaw(value: &RawValue) -> Result<Box<RawValue>> {
    let canonical = canonicalBucketPolicyJSON(value.get().as_bytes())?;
    let text = String::from_utf8(canonical.unwrap_or_default())?;
    Ok(RawValue::from_string(if text.is_empty() { "null".to_string() } else { text })?)
}

// Encode the validated policy fields explicitly: BPStatement's required
// Action/Resource tags otherwise try to marshal empty sets for the supported
// NotAction/NotResource alternatives. This stays within the existing schema.
pub fn canonicalBucketPolicy(cfg: &policy::BucketPolicy) -> Result<Option<Vec<u8>>> {
    if cfg.IsEmpty() {
        return Ok(None);
    }
    let mut doc: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    doc.insert("Version".to_string(), serde_json::to_value(&cfg.Version)?);
    if cfg.ID != "" {
        doc.insert("ID".to_string(), serde_json::to_value(&cfg.ID)?);
    }
    let mut statements: Vec<BTreeMap<String, serde_json::Value>> = Vec::with_capacity(cfg.Statements.len());
    for st in cfg.Statements.iter() {
        let mut statement: BTreeMap<String, serde_json::Value> = BTreeMap::new();
        statement.insert("Effect".to_string(), serde_json::to_value(&st.Effect)?);
        statement.insert("Principal".to_string(), serde_json::to_value(&st.Principal)?);
        if st.SID != "" {
            statement.insert("Sid".to_string(), serde_json::to_value(&st.SID)?);
        }
        if st.Actions.len() != 0 {
            statement.insert("Action".to_string(), serde_json::to_value(&st.Actions)?);
        }
        if st.NotActions.len() != 0 {
            statement.insert("NotAction".to_string(), serde_json::to_value(&st.NotActions)?);
        }
        if st.Resources.len() != 0 {
            statement.insert("Resource".to_string(), serde_json::to_value(&st.Resources)?);
        }
        if st.NotResources.len() != 0 {
            statement.insert("NotResource".to_string(), serde_json::to_value(&st.NotResources)?);
        }
        if st.Conditions.len() != 0 {
            statement.insert("Condition".to_string(), serde_json::to_value(&st.Conditions)?);
        }
        statements.push(statement);
    }
    doc.insert("Statement".to_string(), serde_json::to_value(&statements)?);
    let data = gojson::to_vec(&doc)?;
    return canonicalBucketPolicyJSON(&data);
}

// Validate with the same parsers as Save. Policy's established empty-policy
// semantics are deletion; a parsed zero quota is still a live document.
pub fn bucketConfigPayload(bucket: &str, file: &str, data: Vec<u8>, lockEnabled: bool) -> Result<(Vec<u8>, Vec<u8>)> {
    if data.len() == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut data = data;
    let mut key: Vec<u8> = data.clone();
    match file {
        bucketPolicyConfig => {
            // Replication uses explicit null as a tombstone; ordinary policy PUTs
            // validate their JSON before entering this metadata path.
            if data.trim_ascii() == b"null" {
                return Ok((Vec::new(), Vec::new()));
            }
            let cfg = parseBucketPolicyStrictBytes(&data, bucket)?;
            if cfg.IsEmpty() {
                return Ok((Vec::new(), Vec::new()));
            }
            key = canonicalBucketPolicy(&cfg)?.unwrap_or_default();
        }
        bucketQuotaConfigFile => {
            let cfg = parseBucketQuota(bucket, &data)?;
            key = gojson::to_vec(&cfg)?;
        }
        bucketTaggingConfig => {
            tags::ParseBucketXML(&mut std::io::Cursor::new(&data))?;
        }
        bucketSSEConfig => {
            bucketsse::ParseBucketSSEConfig(&mut std::io::Cursor::new(&data))?;
        }
        objectLockConfig => {
            objectlock::ParseObjectLockConfig(&mut std::io::Cursor::new(&data))?;
        }
        bucketVersioningConfig => {
            data = effectiveBucketVersioning(&data, lockEnabled);
            key = data.clone();
            versioning::ParseConfig(&mut std::io::Cursor::new(&data))?;
        }
        _ => {}
    }
    return Ok((data, key));
}

#[derive(Debug, Clone, Default)]
pub struct bucketConfigState {
    pub data: Vec<u8>,
    pub key: Vec<u8>,
    pub at: Timestamp,
    pub real: bool,
    pub valid: bool,
}

pub fn newBucketConfigState(bucket: &str, file: &str, data: Vec<u8>, at: Timestamp, created: Timestamp, lockEnabled: bool) -> Result<bucketConfigState> {
    let (data, key) = bucketConfigPayload(bucket, file, data, lockEnabled)?;
    let mut at = at;
    if at.is_zero() {
        at = created;
    }
    let valid = !created.is_zero() && !at.is_before(created);
    let mut modified = valid && at.is_after(created);
    if bucketConfigUpdateOnly(file) && data.len() == 0 {
        modified = false;
    }
    return Ok(bucketConfigState { data: data, key: key, at: at, real: modified, valid: valid });
}

impl bucketConfigState {
    pub fn candidate(&self) -> bool {
        return self.valid && (self.real || self.data.len() != 0);
    }
}

pub fn compareBucketConfigStates(a: &bucketConfigState, b: &bucketConfigState) -> i32 {
    if a.valid != b.valid {
        if a.valid {
            return 1;
        }
        return -1;
    }
    if a.real != b.real {
        if a.real {
            return 1;
        }
        return -1;
    }
    if a.real {
        let n = a.at.cmp(&b.at) as i32;
        if n != 0 {
            return n;
        }
        // At equal source time a real deletion wins, preventing resurrection.
        if (a.data.len() == 0) != (b.data.len() == 0) {
            if a.data.len() == 0 {
                return 1;
            }
            return -1;
        }
    }
    return a.key.cmp(&b.key) as i32;
}

pub fn localBucketConfigUpdatedAt(meta: impl std::borrow::Borrow<BucketMetadata>, file: &str, now: Timestamp) -> Timestamp {
    let mut meta: BucketMetadata = meta.borrow().clone();
    let created = meta.Created;
    let (_, at) = replicatedBucketConfig(&mut meta, file);
    let at = *at.unwrap();
    let mut now = now;
    for lower in [created, at] {
        if !now.is_after(lower) {
            now = (lower + std::time::Duration::from_nanos(1));
        }
    }
    return now;
}

// Accepts `&dyn ObjectLayer` as well as `&Arc<dyn ObjectLayer>` (Go: one interface value).
pub trait AsObjLayer {
    fn as_obj_layer(&self) -> &dyn ObjectLayer;
}
impl AsObjLayer for dyn ObjectLayer {
    fn as_obj_layer(&self) -> &dyn ObjectLayer { self }
}
impl AsObjLayer for Arc<dyn ObjectLayer> {
    fn as_obj_layer(&self) -> &dyn ObjectLayer { &**self }
}

pub async fn ensureBucketMetadataCreated(ctx: &Ctx, obj: &(impl AsObjLayer + ?Sized), meta: &mut BucketMetadata) -> Result<()> {
    let obj = obj.as_obj_layer();
    if !meta.Created.is_zero() {
        return Ok(());
    }
    let info = obj.GetBucketInfo(ctx, &meta.Name, BucketOptions { NoMetadata: true, ..Default::default() }).await?;
    if info.Created.is_zero() {
        return Err(anyhow!("bucket metadata creation time is unknown"));
    }
    meta.Created = info.Created;
    return Ok(());
}

// applyBucketConfig runs under metadata.lock, on freshly loaded metadata. It
// changes only the selected field; the caller persists once after all checks.
pub fn applyBucketConfig(meta: &mut BucketMetadata, file: &str, data: impl AsRef<[u8]>, at: Timestamp) -> Result<bool> {
    let data: Vec<u8> = data.as_ref().to_vec();
    if bucketConfigUpdateOnly(file) && data.len() == 0 {
        return Ok(false);
    }
    let lockEnabled = meta.ObjectLockConfigXML.len() != 0;
    let name = meta.Name.clone();
    let created = meta.Created;
    let incoming = newBucketConfigState(&name, file, data, at, created, lockEnabled)?;
    if !incoming.candidate() {
        return Ok(false);
    }
    let (current, currentAt) = replicatedBucketConfig(meta, file);
    let current = current.unwrap();
    let currentAt = currentAt.unwrap();
    let local = newBucketConfigState(&name, file, current.clone(), *currentAt, created, lockEnabled)?;
    if compareBucketConfigStates(&incoming, &local) <= 0 {
        return Ok(false);
    }
    *current = incoming.data.clone();
    *currentAt = incoming.at;
    return Ok(true);
}

pub fn rebaseBucketConfigDefaults(meta: &mut BucketMetadata, oldCreated: Timestamp) {
    if meta.Created.is_equal(oldCreated) {
        return;
    }
    // These six fields alone use Created to distinguish a baseline from a
    // tombstone. Preserve actual source times when adopting an existing bucket.
    let created = meta.Created;
    for file in replicatedBucketConfigs.iter() {
        let (_, at) = replicatedBucketConfig(meta, file);
        let at = at.unwrap();
        if at.is_zero() || at.is_equal(oldCreated) {
            *at = created;
        }
    }
}
