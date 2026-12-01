use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::logger;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::AtomicI64;
use crate::internal::bucket::{lifecycle, versioning};
use s3lite_rt::supervisor::spawn_supervised;
use crate::cmd::site_replication_types::sr_error::SRError;
use crate::cmd::site_replication_types::replication_note::ReplicationNote;
use crate::cmd::site_replication_types::constants::{SITE_RESYNC_META_FORMAT, SITE_RESYNC_META_VERSION, SITE_RESYNC_META_VERSION_V1};
use crate::cmd::site_replication_types::sr_stats::SRStats;
use crate::cmd::site_replication_types::sr_site::{get_sr_resync_file_path, sr_cause, time_is_zero, xml_marshal};
use crate::cmd::site_replication_types::site_resync_status::SiteResyncStatus;

pub fn log_bucket_config_replication(ctx: &Ctx, note: ReplicationNote<'_>) {
    let ReplicationNote { bucket, file, reason, source_time, created, detail } = note;
    // LogOnceIf compares error text as well as its key. Keep both stable; changing
    // times and peer errors belong in ReqInfo, not in the error's message.
    let request = logger::ReqInfo { api: "SiteReplicationMetadata".to_string(), bucket_name: bucket.to_string().into(), ..Default::default() };
    request.append_tags("field", file);
    request.append_tags("sourceTime", &source_time.to_rfc3339_nano());
    request.append_tags("created", &created.to_rfc3339_nano());
    request.append_tags("detail", detail);
    repl_log_once_if(&logger::set_req_info(ctx, Arc::new(request)), Some(&anyhow!("{}", "bucket metadata replication: ".to_string() + reason)),
        &("bucket-metadata/".to_string() + bucket + "/" + file + "/" + reason), &[logger::WARNING_KIND]);
}

/// mergeExpiryWithLCConfig merges the given ILM expiry configuration with the
/// supplied current bucket lifecycle document and returns the merged XML. The
/// current document must be read by the caller while holding metadata.lock (see
/// BucketMetadataSys.UpdateExpiryLCConfig) so a concurrent lifecycle transition
/// change cannot be lost between the read and the merged save (issue #105).
pub fn merge_expiry_with_lc_config(_bucket: &str, metadata: &BucketMetadata, exp_lc_cfg: Option<&str>, updated_at: Timestamp) -> Result<Vec<u8>> {
    let mut current_rules: HashMap<String, lifecycle::Rule> = HashMap::new();
    let mut xml_name = Default::default();
    if !metadata.lifecycle_config_xml.is_empty() {
        let current_config = lifecycle::Lifecycle::unmarshal_xml_bytes(&metadata.lifecycle_config_xml)?;
        current_rules = rules_by_id(&current_config);
        xml_name = current_config.xml_name;
    }

    // get latest expiry rules
    let mut latest_rules: HashMap<String, lifecycle::Rule> = HashMap::new();
    if let Some(encoded) = exp_lc_cfg {
        let latest_data = base64::engine::general_purpose::STANDARD.decode(encoded)?;
        let latest_config = lifecycle::Lifecycle::unmarshal_xml_bytes(&latest_data)?;
        latest_rules = rules_by_id(&latest_config);
        xml_name = latest_config.xml_name;
    }

    // check if current expiry rules are there in new one. if not remove the expiration
    // part of rule as they may have been removed from latest updated one
    drop_stale_expiry(&mut current_rules, &latest_rules);
    // append now
    merge_latest_rules(&mut current_rules, &latest_rules);

    // no rules, return
    if current_rules.is_empty() {
        return Ok(Vec::new());
    }

    // get final list for write
    let final_config = lifecycle::Lifecycle { xml_name, rules: current_rules.into_values().collect(), expiry_updated_at: Some(updated_at), ..Default::default() };

    // Validate against the object-lock retention from the locked metadata
    // snapshot rather than re-reading it, which would risk a re-entrant
    // metadata load while metadata.lock is held (issue #105).
    let retention = metadata.object_lock_config.as_ref().map_or_else(objectlock::Retention::default, |config| config.to_retention());
    final_config.ensure_valid(&retention)?;
    final_config.marshal_xml_bytes()
}

/// enablePeerBucketVersioning turns versioning on for a bucket that is being
/// created or adopted. With lockEnabled, Object Lock requires every object to
/// be versioned: the S3 API rejects suspended or prefix-excluded versioning on
/// a locked bucket, so such a configuration is replaced rather than preserved.
pub fn enable_peer_bucket_versioning(metadata: &mut BucketMetadata, lock_enabled: bool) -> Result<()> {
    if metadata.versioning_config_xml.is_empty() {
        metadata.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
        if time_is_zero(&metadata.versioning_config_updated_at) {
            metadata.versioning_config_updated_at = metadata.created;
        }
        return Ok(());
    }
    let mut xml_reader: &[u8] = &metadata.versioning_config_xml[..];
    let parsed = versioning::parse_config(&mut xml_reader);
    let Ok(mut config) = parsed else {
        metadata.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
        metadata.versioning_config_updated_at = local_bucket_config_updated_at(metadata.clone(), BUCKET_VERSIONING_CONFIG, utc_now());
        return Ok(());
    };
    if lock_enabled && (config.suspended() || config.prefixes_excluded()) {
        metadata.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();
        metadata.versioning_config_updated_at = local_bucket_config_updated_at(metadata.clone(), BUCKET_VERSIONING_CONFIG, utc_now());
        return Ok(());
    }
    if config.enabled() {
        return Ok(());
    }
    config.status = versioning::ENABLED.to_string();
    xml_marshal(&config).map(|xml| {
        metadata.versioning_config_xml = xml;
        metadata.versioning_config_updated_at = local_bucket_config_updated_at(metadata.clone(), BUCKET_VERSIONING_CONFIG, utc_now());
    })
}

pub fn get_sr_bucket_delete_op(is_site_replicated: bool) -> SRBucketDeleteOp {
    if !is_site_replicated {
        return NO_OP;
    }
    MARK_DELETE
}

pub fn new_sr_stats() -> SRStats {
    new_sr_stats_with_context(&GLOBAL_CONTEXT).0
}

pub(super) fn new_sr_stats_with_context(ctx: &Ctx) -> (SRStats, tokio::task::JoinHandle<()>) {
    let stats = SRStats {
        replica_size: Arc::new(AtomicI64::new(0)),
        replica_count: Arc::new(AtomicI64::new(0)),
        status_by_deployment: Arc::new(PLRwLock::new(HashMap::new())),
        moving_avg_ticker: Duration::from_secs(2),
        lock: Arc::new(PLRwLock::new(())),
    };
    let tracked = stats.clone();
    let ctx = ctx.clone();
    let worker = spawn_supervised("site replication stats EWMA", ctx.to_token(), move || {
        let tracked = tracked.clone();
        let ctx = ctx.clone();
        async move { tracked.track_ewma_until(&ctx).await }
    });
    (stats, worker)
}

pub fn err_sr_invalid_request(err: impl Into<anyhow::Error>) -> anyhow::Error {
    anyhow::Error::new(SRError {
        cause: sr_cause(err),
        code: ERR_SITE_REPLICATION_INVALID_REQUEST,
    })
}

pub fn wrap_sr_err(err: impl Into<anyhow::Error>) -> SRError {
    SRError { cause: sr_cause(err), code: ERR_INTERNAL_ERROR }
}

/// load site resync metadata from disk
pub async fn load_site_resync_metadata(obj_api: &Arc<dyn ObjectLayer>, deployment_id: &str) -> Result<SiteResyncStatus> {
    let mut status = SiteResyncStatus::default();
    let data = read_config(&GLOBAL_CONTEXT, obj_api, &get_sr_resync_file_path(deployment_id)).await?;
    // (an empty record is no record: read_config reports it as not found)
    if data.len() <= 4 {
        return Err(anyhow!("site resync: no data"));
    }
    // Read resync meta header
    let format = u16::from_le_bytes([data[0], data[1]]);
    if format != SITE_RESYNC_META_FORMAT {
        return Err(anyhow!("resyncMeta: unknown format: {format}"));
    }
    let version = u16::from_le_bytes([data[2], data[3]]);
    if version != SITE_RESYNC_META_VERSION {
        return Err(anyhow!("resyncMeta: unknown version: {version}"));
    }
    // OK, parse data.
    status.unmarshal_msg(&data[4..])?;

    if status.version as u16 != SITE_RESYNC_META_VERSION_V1 {
        return Err(anyhow!("unexpected resync meta version: {}", status.version));
    }
    Ok(status)
}

/// Saves the status to the object layer, leaving it eligible for retry while storage is unavailable.
pub(super) async fn save_status_to_disk(infra: &'static InfraState, status: SiteResyncStatus) -> Result<()> {
    let obj_api = infra.object_layer().ok_or(PeerError::ServerNotInitialized)?;
    save_site_resync_metadata(&status, &obj_api).await
}

/// Marks the buckets of a canceled resync that did not finish as canceled.
pub(super) fn cancel_unfinished_buckets(status: &mut SiteResyncStatus) {
    for bucket_status in status.bucket_statuses.values_mut() {
        if *bucket_status == RESYNC_PENDING || *bucket_status == RESYNC_STARTED {
            *bucket_status = RESYNC_CANCELED;
        }
    }
}

/// save resync status of peer to resync/depl-id.meta
pub async fn save_site_resync_metadata(status: &SiteResyncStatus, object_api: &Arc<dyn ObjectLayer>) -> Result<()> {
    // (objectAPI == nil check: not applicable, objectAPI is a non-null reference)
    let mut data: Vec<u8> = vec![0u8; 4];

    // Initialize the resync meta header.
    data[0..2].copy_from_slice(&SITE_RESYNC_META_FORMAT.to_le_bytes());
    data[2..4].copy_from_slice(&SITE_RESYNC_META_VERSION.to_le_bytes());

    // (The status can always be written as bytes.)
    futures::TryFutureExt::and_then(futures::future::ready(status.marshal_msg(data)), |data| async move { save_config(&GLOBAL_CONTEXT, object_api, &get_sr_resync_file_path(&status.depl_id), &data).await }).await
}

// returns overall resync status from individual bucket resync status map
pub fn site_resync_status(current_status: ResyncStatusType, bucket_statuses: &HashMap<String, ResyncStatusType>) -> ResyncStatusType {
    // avoid overwriting canceled resync status
    if current_status != RESYNC_STARTED {
        return current_status;
    }
    let total_buckets = bucket_statuses.len();
    let completed_count = bucket_statuses.values().filter(|status| **status == RESYNC_COMPLETED).count();
    let failed_count = bucket_statuses.values().filter(|status| **status == RESYNC_FAILED).count();
    if completed_count == total_buckets {
        return RESYNC_COMPLETED;
    }
    if completed_count + failed_count == total_buckets {
        return RESYNC_FAILED;
    }
    RESYNC_STARTED
}

/// The rules of a lifecycle configuration by their ids.
pub fn rules_by_id(config: &lifecycle::Lifecycle) -> HashMap<String, lifecycle::Rule> {
    config.rules.iter().map(|rule| (rule.id.clone(), rule.clone())).collect()
}

/// Removes the expiration of the current rules that are not in the latest expiry rules: they may have been removed from
/// the latest updated configuration.
fn drop_stale_expiry(current_rules: &mut HashMap<String, lifecycle::Rule>, latest_rules: &HashMap<String, lifecycle::Rule>) {
    let ids: Vec<String> = current_rules.keys().cloned().collect();
    for id in ids {
        let mut rule = current_rules[&id].clone();
        let has_expiry = !rule.expiration.is_null() || !rule.noncurrent_version_expiration.is_null();
        if !has_expiry || latest_rules.contains_key(&id) {
            continue;
        }
        // if rule getting removed was pure expiry rule (may be got to this site
        // as part of replication of expiry rules), remove it. Otherwise remove
        // only the expiry part of it
        if rule.transition.is_null() && rule.noncurrent_version_transition.is_null() {
            current_rules.remove(&id);
        } else {
            rule.expiration = lifecycle::Expiration::default();
            rule.noncurrent_version_expiration = lifecycle::NoncurrentVersionExpiration::default();
            current_rules.insert(id, rule);
        }
    }
}

/// Adds the latest expiry rules. A rule that is already in the current rules gets the latest non transition details and
/// keeps its transitions; this may happen if ILM expiry replication was disabled for sometime and rules were updated
/// independently in different sites.
fn merge_latest_rules(current_rules: &mut HashMap<String, lifecycle::Rule>, latest_rules: &HashMap<String, lifecycle::Rule>) {
    for (id, rule) in latest_rules.iter() {
        let merged = match current_rules.get(id) {
            Some(existing) => {
                let mut merged = rule.clone_non_transition();
                merged.transition = existing.transition.clone();
                merged.noncurrent_version_transition = existing.noncurrent_version_transition.clone();
                merged
            }
            None => rule.clone(),
        };
        current_rules.insert(id.clone(), merged);
    }
}
