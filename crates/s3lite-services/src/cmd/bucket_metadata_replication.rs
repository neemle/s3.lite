//! PORT OF go-src/cmd/bucket-metadata-replication.go (335 lines)
#![warn(unused_must_use)]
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
pub static REPLICATED_BUCKET_CONFIGS: [&str; 6] = [
    OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_TAGGING_CONFIG, BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE,
];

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

// Callers that only need to know whether a file is under the contract must not
// probe replicatedBucketConfig with a throwaway BucketMetadata.
pub(crate) fn is_replicated_bucket_config(file: &str) -> bool {
    REPLICATED_BUCKET_CONFIGS.contains(&file)
}

pub(crate) fn bucket_config_update_only(file: &str) -> bool {
    file == BUCKET_VERSIONING_CONFIG || file == OBJECT_LOCK_CONFIG
}

// Reuse the persistence rule before comparison, so an accepted Versioning
// event and the document Save actually writes have the same comparison key.
pub(crate) fn effective_bucket_versioning(data: &[u8], lock_enabled: bool) -> Vec<u8> {
    let keeps_versioning = |config: versioning::Versioning| config.enabled() && !config.prefixes_excluded();
    if lock_enabled && !versioning::parse_config(&mut std::io::Cursor::new(data)).is_ok_and(keeps_versioning) {
        return ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
    }
    data.to_vec()
}

// A parsed policy still contains map-backed sets with nondeterministic Marshal
// order. Sort every set array recursively, including statements and conditions.
// RawMessage keeps integer values intact; decoding through float64 would not.
pub(crate) fn canonical_bucket_policy_json(data: &[u8]) -> Result<Option<Vec<u8>>> {
    let data = data.trim_ascii();
    if data.is_empty() {
        return Ok(None);
    }
    match data[0] {
        b'{' => canonical_object(data).map(Some),
        b'[' => canonical_array(data).map(Some),
        _ => {
            // a scalar: validate and keep the (already trimmed) token
            serde_json::from_slice::<serde::de::IgnoredAny>(data)?;
            Ok(Some(data.to_vec()))
        }
    }
}

fn canonical_object(data: &[u8]) -> Result<Vec<u8>> {
    let mut object: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(data)?;
    for value in object.values_mut() {
        *value = canonical_raw(value)?;
    }
    Ok(gojson::to_vec(&object)?)
}

fn canonical_array(data: &[u8]) -> Result<Vec<u8>> {
    let mut elements: Vec<Box<RawValue>> = serde_json::from_slice(data)?;
    for value in elements.iter_mut() {
        *value = canonical_raw(value)?;
    }
    elements.sort_by(|left, right| left.get().cmp(right.get()));
    Ok(gojson::to_vec(&elements)?)
}

// canonicalRaw canonicalizes one raw element; an empty result stands for null.
fn canonical_raw(value: &RawValue) -> Result<Box<RawValue>> {
    let canonical = canonical_bucket_policy_json(value.get().as_bytes())?;
    let text = String::from_utf8(canonical.unwrap_or_default())?;
    Ok(RawValue::from_string(if text.is_empty() { "null".to_string() } else { text })?)
}

// Encode the validated policy fields explicitly: BPStatement's required
// Action/Resource tags otherwise try to marshal empty sets for the supported
// NotAction/NotResource alternatives. This stays within the existing schema.
pub fn canonical_bucket_policy(config: &policy::BucketPolicy) -> Result<Option<Vec<u8>>> {
    if config.is_blank() {
        return Ok(None);
    }
    let mut doc: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    doc.insert("Version".to_string(), serde_json::to_value(&config.version)?);
    if !config.id.is_empty() {
        doc.insert("ID".to_string(), serde_json::to_value(&config.id)?);
    }
    let statements = config.statements.iter().map(canonical_statement).collect::<Result<Vec<_>>>()?;
    doc.insert("Statement".to_string(), serde_json::to_value(&statements)?);
    canonical_bucket_policy_json(&gojson::to_vec(&doc)?)
}

// The fields of one policy statement by their document names; the optional ones only when they are set.
fn canonical_statement(statement: &policy::BPStatement) -> Result<BTreeMap<String, serde_json::Value>> {
    let mut fields: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    fields.insert("Effect".to_string(), serde_json::to_value(&statement.effect)?);
    fields.insert("Principal".to_string(), serde_json::to_value(&statement.principal)?);
    let mut put_unless_empty = |name: &str, is_empty: bool, value: std::result::Result<serde_json::Value, serde_json::Error>| -> Result<()> {
        if !is_empty {
            fields.insert(name.to_string(), value?);
        }
        Ok(())
    };
    put_unless_empty("Sid", statement.sid.is_empty(), serde_json::to_value(&statement.sid))?;
    put_unless_empty("Action", statement.actions.is_empty(), serde_json::to_value(&statement.actions))?;
    put_unless_empty("NotAction", statement.not_actions.is_empty(), serde_json::to_value(&statement.not_actions))?;
    put_unless_empty("Resource", statement.resources.is_empty(), serde_json::to_value(&statement.resources))?;
    put_unless_empty("NotResource", statement.not_resources.is_empty(), serde_json::to_value(&statement.not_resources))?;
    put_unless_empty("Condition", statement.conditions.is_empty(), serde_json::to_value(&statement.conditions))?;
    Ok(fields)
}

// A document with itself as its comparison key.
fn keyed_by_data(data: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    (data.clone(), data)
}

// Policy's established empty-policy semantics are deletion; replication uses explicit null as a tombstone.
// Ordinary policy PUTs validate their JSON before entering this metadata path.
fn policy_payload(bucket: &str, data: Vec<u8>) -> Result<(Vec<u8>, Vec<u8>)> {
    if data.trim_ascii() == b"null" {
        return Ok((Vec::new(), Vec::new()));
    }
    let config = parse_bucket_policy_strict_bytes(&data, bucket)?;
    if config.is_blank() {
        return Ok((Vec::new(), Vec::new()));
    }
    let key = canonical_bucket_policy(&config)?.unwrap_or_default();
    Ok((data, key))
}

// Validate with the same parsers as Save. Policy's established empty-policy
// semantics are deletion; a parsed zero quota is still a live document.
pub fn bucket_config_payload(bucket: &str, file: &str, data: Vec<u8>, lock_enabled: bool) -> Result<(Vec<u8>, Vec<u8>)> {
    if data.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    match file {
        BUCKET_POLICY_CONFIG => policy_payload(bucket, data),
        BUCKET_QUOTA_CONFIG_FILE => {
            let key = gojson::to_vec(&parse_bucket_quota(bucket, &data)?)?;
            Ok((data, key))
        }
        BUCKET_TAGGING_CONFIG => {
            tags::parse_bucket_xml(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        BUCKET_SSE_CONFIG => {
            bucketsse::parse_bucket_sse_config(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        OBJECT_LOCK_CONFIG => {
            objectlock::parse_object_lock_config(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        BUCKET_VERSIONING_CONFIG => {
            let data = effective_bucket_versioning(&data, lock_enabled);
            versioning::parse_config(&mut std::io::Cursor::new(&data))?;
            Ok(keyed_by_data(data))
        }
        _ => Ok(keyed_by_data(data)),
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct BucketConfigState {
    pub data: Vec<u8>,
    pub key: Vec<u8>,
    pub at: Timestamp,
    pub real: bool,
    pub valid: bool,
}

/// One configuration file of a bucket, and whether the bucket has object lock (it decides how versioning is normalized).
#[derive(Debug, Clone, Copy)]
pub(crate) struct BucketConfigFile<'file> {
    pub bucket: &'file str,
    pub file: &'file str,
    pub lock_enabled: bool,
}

pub(crate) fn new_bucket_config_state(config: BucketConfigFile<'_>, data: Vec<u8>, at: Timestamp, created: Timestamp) -> Result<BucketConfigState> {
    let (data, key) = bucket_config_payload(config.bucket, config.file, data, config.lock_enabled)?;
    let at = if at.is_zero() { created } else { at };
    let valid = !created.is_zero() && !at.is_before(created);
    let real = valid && at.is_after(created) && !(bucket_config_update_only(config.file) && data.is_empty());
    Ok(BucketConfigState { data, key, at, real, valid })
}

impl BucketConfigState {
    pub fn candidate(&self) -> bool {
        self.valid && (self.real || !self.data.is_empty())
    }

    // The order of two states of one file: a valid state beats an invalid one, a real change beats a baseline,
    // later source time beats earlier, and at equal source time a real deletion wins (it prevents resurrection).
    fn ordering(&self, other: &Self) -> std::cmp::Ordering {
        self.valid.cmp(&other.valid)
            .then(self.real.cmp(&other.real))
            .then_with(|| if self.real { self.at.cmp(&other.at).then(self.data.is_empty().cmp(&other.data.is_empty())) } else { std::cmp::Ordering::Equal })
            .then_with(|| self.key.cmp(&other.key))
    }
}

pub(crate) fn compare_bucket_config_states(left: &BucketConfigState, right: &BucketConfigState) -> i32 {
    left.ordering(right) as i32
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

pub async fn ensure_bucket_metadata_created(ctx: &Ctx, object: &(impl AsObjLayer + ?Sized), metadata: &mut BucketMetadata) -> Result<()> {
    let object = object.as_obj_layer();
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

// applyBucketConfig runs under metadata.lock, on freshly loaded metadata. It
// changes only the selected field; the caller persists once after all checks.
pub(crate) fn apply_bucket_config(metadata: &mut BucketMetadata, file: &str, data: impl AsRef<[u8]>, at: Timestamp) -> Result<bool> {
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

pub(crate) fn rebase_bucket_config_defaults(metadata: &mut BucketMetadata, old_created: Timestamp) {
    if metadata.created.is_equal(old_created) {
        return;
    }
    // These six fields alone use Created to distinguish a baseline from a
    // tombstone. Preserve actual source times when adopting an existing bucket.
    let created = metadata.created;
    for file in REPLICATED_BUCKET_CONFIGS.iter() {
        let (_, at) = replicated_bucket_config(metadata, file);
        let at = at.unwrap();
        if at.is_zero() || at.is_equal(old_created) {
            *at = created;
        }
    }
}
