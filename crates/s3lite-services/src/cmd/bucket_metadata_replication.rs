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
        BUCKET_POLICY_CONFIG => {
            return (Some(&mut metadata.policy_config_json), Some(&mut metadata.policy_config_updated_at));
        }
        BUCKET_TAGGING_CONFIG => {
            return (Some(&mut metadata.tagging_config_xml), Some(&mut metadata.tagging_config_updated_at));
        }
        BUCKET_SSE_CONFIG => {
            return (Some(&mut metadata.encryption_config_xml), Some(&mut metadata.encryption_config_updated_at));
        }
        BUCKET_QUOTA_CONFIG_FILE => {
            return (Some(&mut metadata.quota_config_json), Some(&mut metadata.quota_config_updated_at));
        }
        BUCKET_VERSIONING_CONFIG => {
            return (Some(&mut metadata.versioning_config_xml), Some(&mut metadata.versioning_config_updated_at));
        }
        OBJECT_LOCK_CONFIG => {
            return (Some(&mut metadata.object_lock_config_xml), Some(&mut metadata.object_lock_config_updated_at));
        }
        _ => {}
    }
    (None, None)
}

// Callers that only need to know whether a file is under the contract must not
// probe replicatedBucketConfig with a throwaway BucketMetadata.
pub(crate) fn is_replicated_bucket_config(file: &str) -> bool {
    for replicated in REPLICATED_BUCKET_CONFIGS.iter() {
        if *replicated == file {
            return true;
        }
    }
    false
}

pub(crate) fn bucket_config_update_only(file: &str) -> bool {
    file == BUCKET_VERSIONING_CONFIG || file == OBJECT_LOCK_CONFIG
}

// Reuse the persistence rule before comparison, so an accepted Versioning
// event and the document Save actually writes have the same comparison key.
pub(crate) fn effective_bucket_versioning(data: &[u8], lock_enabled: bool) -> Vec<u8> {
    if lock_enabled {
        match versioning::parse_config(&mut std::io::Cursor::new(data)) {
            Err(_) => return ENABLED_BUCKET_VERSIONING_CONFIG.to_vec(),
            Ok(config) => {
                if !config.enabled() || config.prefixes_excluded() {
                    return ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
                }
            }
        }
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
    let mut arr: Vec<Box<RawValue>> = serde_json::from_slice(data)?;
    for value in arr.iter_mut() {
        *value = canonical_raw(value)?;
    }
    arr.sort_by(|a, b| a.get().cmp(b.get()));
    Ok(gojson::to_vec(&arr)?)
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
    let mut statements: Vec<BTreeMap<String, serde_json::Value>> = Vec::with_capacity(config.statements.len());
    for state in config.statements.iter() {
        let mut statement: BTreeMap<String, serde_json::Value> = BTreeMap::new();
        statement.insert("Effect".to_string(), serde_json::to_value(&state.effect)?);
        statement.insert("Principal".to_string(), serde_json::to_value(&state.principal)?);
        if !state.sid.is_empty() {
            statement.insert("Sid".to_string(), serde_json::to_value(&state.sid)?);
        }
        if !state.actions.is_empty() {
            statement.insert("Action".to_string(), serde_json::to_value(&state.actions)?);
        }
        if !state.not_actions.is_empty() {
            statement.insert("NotAction".to_string(), serde_json::to_value(&state.not_actions)?);
        }
        if !state.resources.is_empty() {
            statement.insert("Resource".to_string(), serde_json::to_value(&state.resources)?);
        }
        if !state.not_resources.is_empty() {
            statement.insert("NotResource".to_string(), serde_json::to_value(&state.not_resources)?);
        }
        if !state.conditions.is_empty() {
            statement.insert("Condition".to_string(), serde_json::to_value(&state.conditions)?);
        }
        statements.push(statement);
    }
    doc.insert("Statement".to_string(), serde_json::to_value(&statements)?);
    let data = gojson::to_vec(&doc)?;
    canonical_bucket_policy_json(&data)
}

// Validate with the same parsers as Save. Policy's established empty-policy
// semantics are deletion; a parsed zero quota is still a live document.
pub fn bucket_config_payload(bucket: &str, file: &str, data: Vec<u8>, lock_enabled: bool) -> Result<(Vec<u8>, Vec<u8>)> {
    if data.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut data = data;
    let mut key: Vec<u8> = data.clone();
    match file {
        BUCKET_POLICY_CONFIG => {
            // Replication uses explicit null as a tombstone; ordinary policy PUTs
            // validate their JSON before entering this metadata path.
            if data.trim_ascii() == b"null" {
                return Ok((Vec::new(), Vec::new()));
            }
            let config = parse_bucket_policy_strict_bytes(&data, bucket)?;
            if config.is_blank() {
                return Ok((Vec::new(), Vec::new()));
            }
            key = canonical_bucket_policy(&config)?.unwrap_or_default();
        }
        BUCKET_QUOTA_CONFIG_FILE => {
            let config = parse_bucket_quota(bucket, &data)?;
            key = gojson::to_vec(&config)?;
        }
        BUCKET_TAGGING_CONFIG => {
            tags::parse_bucket_xml(&mut std::io::Cursor::new(&data))?;
        }
        BUCKET_SSE_CONFIG => {
            bucketsse::parse_bucket_sse_config(&mut std::io::Cursor::new(&data))?;
        }
        OBJECT_LOCK_CONFIG => {
            objectlock::parse_object_lock_config(&mut std::io::Cursor::new(&data))?;
        }
        BUCKET_VERSIONING_CONFIG => {
            data = effective_bucket_versioning(&data, lock_enabled);
            key = data.clone();
            versioning::parse_config(&mut std::io::Cursor::new(&data))?;
        }
        _ => {}
    }
    Ok((data, key))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct BucketConfigState {
    pub data: Vec<u8>,
    pub key: Vec<u8>,
    pub at: Timestamp,
    pub real: bool,
    pub valid: bool,
}

pub(crate) fn new_bucket_config_state(bucket: &str, file: &str, data: Vec<u8>, at: Timestamp, created: Timestamp, lock_enabled: bool) -> Result<BucketConfigState> {
    let (data, key) = bucket_config_payload(bucket, file, data, lock_enabled)?;
    let mut at = at;
    if at.is_zero() {
        at = created;
    }
    let valid = !created.is_zero() && !at.is_before(created);
    let mut modified = valid && at.is_after(created);
    if bucket_config_update_only(file) && data.is_empty() {
        modified = false;
    }
    Ok(BucketConfigState { data: data, key: key, at: at, real: modified, valid: valid })
}

impl BucketConfigState {
    pub fn candidate(&self) -> bool {
        self.valid && (self.real || !self.data.is_empty())
    }
}

pub(crate) fn compare_bucket_config_states(a: &BucketConfigState, b: &BucketConfigState) -> i32 {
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
        if (a.data.is_empty()) != (b.data.is_empty()) {
            if a.data.is_empty() {
                return 1;
            }
            return -1;
        }
    }
    a.key.cmp(&b.key) as i32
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
    let lock_enabled = !metadata.object_lock_config_xml.is_empty();
    let name = metadata.name.clone();
    let created = metadata.created;
    let incoming = new_bucket_config_state(&name, file, data, at, created, lock_enabled)?;
    if !incoming.candidate() {
        return Ok(false);
    }
    let (current, current_at) = replicated_bucket_config(metadata, file);
    let current = current.unwrap();
    let current_at = current_at.unwrap();
    let local = new_bucket_config_state(&name, file, current.clone(), *current_at, created, lock_enabled)?;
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
