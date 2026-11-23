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
use crate::bucket_meta_types::constants::REPLICATED_BUCKET_CONFIGS;
use crate::bucket_meta_types::bucket_config::{effective_bucket_versioning, parse_bucket_quota, replicated_bucket_config};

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

// A document with itself as its comparison key.
pub fn keyed_by_data(data: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    (data.clone(), data)
}

// Policy's established empty-policy semantics are deletion; replication uses explicit null as a tombstone.
// Ordinary policy PUTs validate their JSON before entering this metadata path.
pub fn policy_payload(bucket: &str, data: Vec<u8>) -> Result<(Vec<u8>, Vec<u8>)> {
    if data.trim_ascii() == b"null" {
        return Ok((Vec::new(), Vec::new()));
    }
    let config = parse_bucket_policy_strict_bytes(&data, bucket)?;
    if config.is_blank() {
        return Ok((Vec::new(), Vec::new()));
    }
    let key = canonical_policy_key(&config).unwrap_or_default();
    Ok((data, key))
}

// The canonical form of a policy; none for a blank policy.
pub fn canonical_policy_key(config: &policy::BucketPolicy) -> Option<Vec<u8>> {
    if config.is_blank() {
        return None;
    }
    let mut document = serde_json::Map::new();
    document.insert("Version".to_string(), json_of(&config.version));
    if !config.id.is_empty() {
        document.insert("ID".to_string(), json_of(&config.id));
    }
    let statements: Vec<serde_json::Value> = config.statements.iter().map(|statement| serde_json::Value::Object(canonical_statement(statement))).collect();
    document.insert("Statement".to_string(), serde_json::Value::Array(statements));
    Some(canonical_text(&serde_json::Value::Object(document)).into_bytes())
}

// The fields of one policy statement by their document names; the optional ones only when they are set.
pub fn canonical_statement(statement: &policy::BPStatement) -> serde_json::Map<String, serde_json::Value> {
    let mut fields = serde_json::Map::new();
    fields.insert("Effect".to_string(), json_of(&statement.effect));
    fields.insert("Principal".to_string(), json_of(&statement.principal));
    let optional = [
        ("Sid", statement.sid.is_empty(), json_of(&statement.sid)),
        ("Action", statement.actions.is_empty(), json_of(&statement.actions)),
        ("NotAction", statement.not_actions.is_empty(), json_of(&statement.not_actions)),
        ("Resource", statement.resources.is_empty(), json_of(&statement.resources)),
        ("NotResource", statement.not_resources.is_empty(), json_of(&statement.not_resources)),
        ("Condition", statement.conditions.is_empty(), json_of(&statement.conditions)),
    ];
    for (name, is_empty, value) in optional {
        if !is_empty {
            fields.insert(name.to_string(), value);
        }
    }
    fields
}

// The canonical text of a JSON value: object keys in order, arrays sorted by the text of their canonical elements.
pub fn canonical_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Array(elements) => {
            let mut texts: Vec<String> = elements.iter().map(canonical_text).collect();
            texts.sort();
            format!("[{}]", texts.join(","))
        }
        serde_json::Value::Object(fields) => {
            let sorted: BTreeMap<&String, &serde_json::Value> = fields.iter().collect();
            let texts: Vec<String> = sorted.iter().map(|(name, field)| format!("{}:{}", serde_json::Value::String((*name).clone()), canonical_text(field))).collect();
            format!("{{{}}}", texts.join(","))
        }
        scalar => scalar.to_string(),
    }
}

// The value of a plain data type (strings, sets, maps of strings) as JSON; such a type always serializes.
pub fn json_of<Data: Serialize>(data: &Data) -> serde_json::Value {
    serde_json::to_value(data).unwrap_or_default()
}

// enforceRetentionForDeletion checks if it is appropriate to remove an
// object according to locking configuration when this is lifecycle/ bucket quota asking.
pub fn enforce_retention_for_deletion(ctx: &Ctx, obj_info: &ObjectInfo) -> bool {
    if obj_info.delete_marker {
        return false;
    }
    if objectlock::get_object_legal_hold_meta(&obj_info.user_defined).status == *objectlock::LEGAL_HOLD_ON {
        return true;
    }
    retention_protects(ctx, &objectlock::get_object_retention_meta(&obj_info.user_defined))
}

// Whether the retention of a stored version still protects it; an unreadable clock cannot prove it expired.
pub fn retention_protects(ctx: &Ctx, retention: &objectlock::ObjectRetention) -> bool {
    if retention.mode != *objectlock::RET_COMPLIANCE && retention.mode != *objectlock::RET_GOVERNANCE {
        return false;
    }
    clock_now(ctx).is_none_or(|now| retention_active_at(retention, now))
}

// The NTP clock, or None (and a log entry) when it cannot be read: callers treat that as "cannot prove that the
// retention expired".
pub fn clock_now(ctx: &Ctx) -> Option<Timestamp> {
    match objectlock::utc_now_ntp() {
        Ok(now) => Some(now),
        Err(error) => {
            internal_log_if(ctx, error, &[logger::WARNING_KIND]);
            None
        }
    }
}

// Whether the retention of a stored version protects it from deletion or overwrite at `now`.
pub fn retention_active_at(retention: &objectlock::ObjectRetention, now: Timestamp) -> bool {
    (retention.mode == *objectlock::RET_COMPLIANCE || retention.mode == *objectlock::RET_GOVERNANCE) && retention.retain_until_date.time > Some(now)
}

pub fn rebase_bucket_config_defaults(metadata: &mut BucketMetadata, old_created: Timestamp) {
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

// Encode the validated policy fields explicitly: BPStatement's required
// Action/Resource tags otherwise try to marshal empty sets for the supported
// NotAction/NotResource alternatives. This stays within the existing schema.
pub fn canonical_bucket_policy(config: &policy::BucketPolicy) -> Result<Option<Vec<u8>>> {
    Ok(canonical_policy_key(config))
}
