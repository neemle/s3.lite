use crate::prelude::{Error, Result};
use base64::Engine;
use crate::{
    BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_VERSIONING_CONFIG, BucketMetadata, ERR_SITE_REPLICATION_BACKEND_ISSUE,
    ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR, ERR_SITE_REPLICATION_BUCKET_META_ERROR,
    ERR_SITE_REPLICATION_CONFIG_MISSING, ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH,
    ERR_SITE_REPLICATION_IAM_ERROR, ERR_SITE_REPLICATION_PEER_RESP,
    ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR, GLOBAL_CONTEXT, MakeBucketOptions,
    OBJECT_LOCK_CONFIG, REPLICATED_BUCKET_CONFIGS, ReplicationNote, SLASH_SEPARATOR, SRError,
    admin_types, apply_bucket_config, err_sr_invalid_request, iam_replication_error,
    log_bucket_config_replication, parse_policy_snapshot_bytes, repl_log_once_if, sr_cause,
    time_is_zero, wrap_sr_err,
};
use anyhow::anyhow;
use std::collections::HashMap;
use crate::s3_client::pkg::{replication, set};
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::site_replication::cors_replication::{compare_cors_replication_states, get_missing_site_names};
use crate::site_replication::constants::{CORS_REPLICATION_BASELINE, CORS_REPLICATION_LIVE, CORS_REPLICATION_TOMBSTONE, ERR_SR_CANNOT_JOIN, SR_STATE_FILE, SR_STATE_PREFIX};
use crate::site_replication::cors_replication_state::CorsReplicationState;

// ---- small local helpers standing in for Go `errors.Is` / `err == errX` / `errors.As` ----
pub fn err_eq(error: &anyhow::Error, target: &dyn std::fmt::Display) -> bool {
    error.to_string() == target.to_string()
}

pub fn error_matches(error: &anyhow::Error, target: &dyn std::fmt::Display) -> bool {
    error.chain().any(|cause| cause.to_string() == target.to_string())
}

pub fn err_sr_peer_resp(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_PEER_RESP,
    })
}

pub fn err_sr_backend_issue(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_BACKEND_ISSUE,
    })
}

pub fn err_sr_service_account(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_SERVICE_ACCOUNT_ERROR,
    })
}

pub fn err_sr_bucket_config_error(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_BUCKET_CONFIG_ERROR,
    })
}

pub fn err_sr_bucket_meta_error(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_BUCKET_META_ERROR,
    })
}

pub fn err_sriam_error(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_IAM_ERROR,
    })
}

pub fn err_sr_config_missing_error(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_CONFIG_MISSING,
    })
}

pub fn err_sriam_config_mismatch(peer1: &str, peer2: &str, s1: admin_types::IDPSettings, s2: admin_types::IDPSettings) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(anyhow!("IAM/IDP settings mismatch between {peer1} and {peer2}: {s1:#?} vs {s2:#?}")),
        code: ERR_SITE_REPLICATION_IAM_CONFIG_MISMATCH,
    })
}

pub fn get_sr_state_file_path() -> String {
    format!("{SR_STATE_PREFIX}{SLASH_SEPARATOR}{SR_STATE_FILE}")
}

/// Checks that an add request names all the sites of the existing setup and at least one more.
pub(super) fn check_existing_sites_are_named(current_deployment_ids: &set::StringSet, deployment_ids: &set::StringSet, current_sites: &[admin_types::PeerInfo]) -> Result<()> {
    if current_deployment_ids.is_blank() {
        return Ok(());
    }
    // If current cluster is already SR enabled and no new site being added ,fail.
    if current_deployment_ids.equals(deployment_ids) {
        return Err(ERR_SR_CANNOT_JOIN.clone().into());
    }
    if current_deployment_ids.intersection(deployment_ids).len() != current_deployment_ids.len() {
        let missing = get_missing_site_names(current_deployment_ids, deployment_ids, current_sites);
        return Err(err_sr_invalid_request(anyhow!("all existing replicated sites must be specified - missing {}", missing.join(" "))));
    }
    Ok(())
}

pub fn xml_unmarshal<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    Ok(quick_xml::de::from_str(std::str::from_utf8(bytes)?)?)
}

/// The options of a bucket creation as the peers get them.
pub(super) fn make_bucket_options_map(options: &MakeBucketOptions) -> HashMap<String, String> {
    let mut options_map: HashMap<String, String> = HashMap::new();
    if options.lock_enabled {
        options_map.insert("lockEnabled".to_string(), "true".to_string());
        options_map.insert("versioningEnabled".to_string(), "true".to_string());
    }
    if options.versioning_enabled {
        options_map.insert("versioningEnabled".to_string(), "true".to_string());
    }
    if options.force_create {
        options_map.insert("forceCreate".to_string(), "true".to_string());
    }
    options_map.insert("createdAt".to_string(), options.created_at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true));
    options_map
}

/// Adds the replication rule to the configuration, or edits it when it exists; a rule that points to another target
/// than the one in `spec` is replaced.
pub(super) fn apply_replication_rule(config: &mut replication::Config, existing_rule_arn: Option<&str>, spec: &replication::RuleSpec) -> Result<()> {
    let Some(rule_arn) = existing_rule_arn else {
        return config.add_rule(spec);
    };
    if rule_arn == spec.destination_arn {
        return config.edit_rule(spec);
    }
    // remove stale replication rule and replace rule with correct target ARN
    if config.rules.len() > 1 {
        config.remove_rule(&spec.id)?;
    } else {
        *config = replication::Config::default();
    }
    config.add_rule(spec)
}

// iamReplicationResult is `return iamReplicationError(err)`: a stale update (nil) maps to Ok.
pub fn iam_replication_result(err: Error) -> Result<()> {
    iam_replication_error(err).map_or(Ok(()), Err)
}

/// The session policy of a service account change: absent when empty or "null".
pub(super) fn parse_session_policy(raw: &[u8]) -> Result<Option<policy::Policy>> {
    let trimmed = raw.trim_ascii();
    if trimmed.is_empty() || trimmed == b"null" {
        return Ok(None);
    }
    parse_policy_snapshot_bytes(trimmed).map(Some)
}

/// The bytes of a base64 encoded bucket configuration a peer sent; empty when the peer sent none (a delete).
pub fn decode_peer_payload(encoded: Option<&str>) -> Result<Vec<u8>> {
    match encoded {
        Some(encoded) => base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|error| anyhow::Error::from(wrap_sr_err(error))),
        None => Ok(Vec::new()),
    }
}

/// The configuration documents a bucket metadata event replicates, by configuration file. Presence is separate from
/// content: an omitted RawMessage is not a delete; an explicit JSON null still goes through the existing policy/quota parser.
pub(super) fn replicated_config_updates(item: &admin_types::SRBucketMeta) -> Result<HashMap<String, Vec<u8>>> {
    let mut updates: HashMap<String, Vec<u8>> = HashMap::with_capacity(REPLICATED_BUCKET_CONFIGS.len());
    if !item.policy.is_empty() {
        updates.insert(BUCKET_POLICY_CONFIG.to_string(), item.policy.clone());
    }
    if !item.quota.is_empty() {
        updates.insert(BUCKET_QUOTA_CONFIG_FILE.to_string(), item.quota.clone());
    }
    for (file, payload) in [
        (OBJECT_LOCK_CONFIG, &item.object_lock_config),
        (BUCKET_VERSIONING_CONFIG, &item.versioning),
        (BUCKET_TAGGING_CONFIG, &item.tags),
        (BUCKET_SSE_CONFIG, &item.sse_config),
    ] {
        if let Some(payload) = payload {
            updates.insert(file.to_string(), decode_peer_payload(Some(payload))?);
        }
    }
    Ok(updates)
}

/// Drops the CORS document of an event that is older than the bucket, with a log.
pub(super) fn drop_cors_before_creation(item: &mut admin_types::SRBucketMeta, created: Timestamp) {
    if created <= item.updated_at {
        return;
    }
    if item.cors.is_some() {
        repl_log_once_if(
            &GLOBAL_CONTEXT,
            anyhow!("ignoring CORS event for bucket {} from {:?} before bucket creation at {:?}", item.bucket, item.updated_at, created),
            &format!("cors-event-before-bucket-creation-{}", item.bucket),
            &[],
        );
    }
    item.cors = None;
}

/// Applies the replicated configuration documents to the bucket metadata; whether any of them changed it.
pub(super) fn apply_config_updates(item: &admin_types::SRBucketMeta, metadata: &mut BucketMetadata, updates: &HashMap<String, Vec<u8>>) -> Result<bool> {
    let mut changed = false;
    for file in REPLICATED_BUCKET_CONFIGS.iter() {
        let Some(data) = updates.get(*file).cloned() else { continue };
        if item.updated_at < metadata.created {
            log_bucket_config_replication(&GLOBAL_CONTEXT, ReplicationNote { bucket: &item.bucket, file, reason: "before-created", source_time: item.updated_at, created: metadata.created, detail: "bulk event" });
            continue;
        }
        let applied = apply_bucket_config(metadata, file, data, item.updated_at).map_err(|error| anyhow::Error::from(wrap_sr_err(error)))?;
        changed = changed || applied;
    }
    Ok(changed)
}

/// Takes over the CORS document of the event when it is newer than the local one; whether the metadata changed.
pub(super) fn apply_cors_update(item: &admin_types::SRBucketMeta, metadata: &mut BucketMetadata, cors_config_data: Option<&[u8]>) -> bool {
    if item.cors.is_none() {
        return false;
    }
    let local_state = new_cors_replication_state(&metadata.cors_config_xml, metadata.cors_config_updated_at);
    let incoming = new_cors_replication_state(cors_config_data.unwrap_or(&[]), item.updated_at);
    if compare_cors_replication_states(&local_state, &incoming) >= 0 {
        return false;
    }
    metadata.cors_config_xml = cors_config_data.map(<[u8]>::to_vec).unwrap_or_default();
    metadata.cors_config_updated_at = item.updated_at;
    true
}

pub fn new_sr_bucket_object_lock_meta(bucket: &str, config: Option<String>, updated_at: Timestamp) -> admin_types::SRBucketMeta {
    admin_types::SRBucketMeta {
        type_: admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG.to_string(),
        bucket: bucket.to_string(),
        object_lock_config: config,
        updated_at: updated_at,
        ..Default::default()
    }
}

pub fn sr_object_lock_payload(item: &admin_types::SRBucketMeta) -> Option<String> {
    if item.object_lock_config.is_some() {
        return item.object_lock_config.clone();
    }
    item.tags.clone()
}

pub fn new_cors_replication_state(payload: &[u8], updated_at: Timestamp) -> CorsReplicationState {
    let mut state = CorsReplicationState { updated_at, ..Default::default() };
    if !payload.is_empty() {
        state.kind = CORS_REPLICATION_LIVE;
        state.payload = payload.to_vec();
    } else if time_is_zero(&updated_at) {
        state.kind = CORS_REPLICATION_BASELINE;
    } else {
        state.kind = CORS_REPLICATION_TOMBSTONE;
    }
    state
}
