use crate::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::replication::{
    ReplicateDecision, ReplicateTargetDecision, ReplicationState, replication_statuses_map, version_purge_statuses_map,
};
use crate::admin_types;
use crate::bucket_replication_utils::replicated_infos::ReplicatedInfos;
use crate::bucket_replication_utils::replicate_decision_error::ReplicateDecisionError;
use crate::bucket_replication_utils::heal_candidate::HealCandidate;
use crate::bucket_replication_utils::constants::{CONTENT_RANGE_REGEXP, RESYNC_META_VERSION};
use crate::bucket_replication_utils::bucket_replication_resync_status::BucketReplicationResyncStatus;

/// parse k-v pairs of target ARN to stringified ReplicateTargetDecision delimited by ',' into a
/// ReplicateDecision struct
pub fn parse_replicate_decision(_ctx: &Ctx, _bucket: &str, text: &str) -> (ReplicateDecision, Option<Error>) {
    let mut decision = ReplicateDecision {
        targets_map: HashMap::new(),
    };
    if text.is_empty() {
        return (decision, None);
    }
    for part in text.split(',') {
        if part.is_empty() {
            continue;
        }
        let slc: Vec<&str> = part.split('=').collect();
        if slc.len() != 2 {
            return (decision, Some(anyhow::Error::new(ReplicateDecisionError::InvalidFormat)));
        }
        let tgt_str = slc[1].strip_prefix('"').unwrap_or(slc[1]);
        let tgt_str = tgt_str.strip_suffix('"').unwrap_or(tgt_str);
        let tgt: Vec<&str> = tgt_str.split(';').collect();
        if tgt.len() != 4 {
            return (decision, Some(anyhow::Error::new(ReplicateDecisionError::InvalidFormat)));
        }
        decision.targets_map.insert(slc[0].to_string(), ReplicateTargetDecision { replicate: tgt[0] == "true", synchronous: tgt[1] == "true", arn: tgt[2].to_string(), id: tgt[3].to_string() });
    }
    (decision, None)
}

/// getReplicationState returns replication state using target replicated info for the targets
pub fn get_replication_state(rinfos: &ReplicatedInfos, prev_state: &ReplicationState, _v_id: &str) -> ReplicationState {
    let mut rs = ReplicationState {
        replicate_decision_str: prev_state.replicate_decision_str.clone(),
        reset_statuses_map: prev_state.reset_statuses_map.clone(),
        replica_time_stamp: prev_state.replica_time_stamp,
        replica_status: prev_state.replica_status.clone(),
        ..Default::default()
    };
    let repl_statuses: String;
    let vpurge_statuses: String;
    repl_statuses = rinfos.replication_status_internal();
    rs.targets = replication_statuses_map(&repl_statuses);
    rs.replication_status_internal = repl_statuses;
    rs.replication_time_stamp = rinfos.replication_time_stamp;

    vpurge_statuses = rinfos.version_purge_status_internal();
    rs.purge_targets = version_purge_statuses_map(&vpurge_statuses);
    rs.version_purge_status_internal = vpurge_statuses;

    for rinfo in rinfos.targets.iter() {
        if !rinfo.resync_timestamp.is_empty() {
            // (Go: nil map check; HashMap is always initialised)
            rs.reset_statuses_map.insert(target_reset_header(&rinfo.arn), rinfo.resync_timestamp.clone());
        }
    }
    rs
}

/// getHealReplicateObjectInfo returns info needed by heal replication in ReplicateObjectInfo
pub async fn get_heal_replicate_object_info(app: &'static AppState, oi: ObjectInfo, rcfg: &ReplicationConfig) -> ReplicateObjectInfo {
    HealCandidate::new(app, oi, rcfg).info().await
}

pub fn new_bucket_resync_status(_bucket: &str) -> BucketReplicationResyncStatus {
    BucketReplicationResyncStatus {
        targets_map: HashMap::new(),
        version: RESYNC_META_VERSION,
        ..Default::default()
    }
}

/// parse size from content-range header
pub fn parse_size_from_content_range(headers: &::http::HeaderMap) -> Result<i64> {
    let cr = xhttp::hdr::get(headers, xhttp::CONTENT_RANGE);
    if cr.is_empty() {
        return Err(anyhow!("Content-Range not set"));
    }
    let Some(parts) = CONTENT_RANGE_REGEXP.captures(&cr) else {
        return Err(anyhow!("invalid Content-Range header {cr}"));
    };
    if &parts[3] == "*" {
        return Ok(-1);
    }
    let usz: u64 = parts[3].parse::<u64>()?;
    Ok(usz as i64)
}

pub fn extract_replicate_diff_opts(query: &url::Values) -> admin_types::ReplDiffOpts {
    let mut options = admin_types::ReplDiffOpts::default();
    options.verbose = query.get_value("verbose") == "true";
    options.arn = query.get_value("arn");
    options.prefix = query.get_value("prefix");
    options
}
