use crate::prelude::Result;
use crate::{
    AppState, BucketInfo, BucketOptions, ERR_SR_NO_RESYNC, GLOBAL_CONTEXT, NO_RESYNC,
    ObjectLayer, RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_PENDING, RESYNC_STARTED, ReplState,
    SITE_RESYNC_META_VERSION, SRMetric, SRMetricsSummary, SiteResyncStatus, TIME_SENTINEL,
    admin_types, is_err_bucket_not_found, must_get_uuid, time_is_zero, utc_now,
};
use s3lite_service_core::cmd::SrDeps;
use std::collections::HashMap;
use std::sync::Arc;
use crate::s3_client::pkg::replication;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::cors_replication::{compare_cors_replication_states, cors_replication_state_from_info};
use crate::site_replication::constants::{CORS_REPLICATION_BASELINE, ERR_SR_RESYNC_CANCELED, ERR_SR_STALE_BUCKET_CREATE};
use crate::site_replication::cors_replication_state::CorsReplicationState;
use crate::site_replication::sr_policy_mapping::SrPolicyMapping;
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;
use crate::site_replication::latest_entity::LatestEntity;

pub fn latest_cors_config(bs: &HashMap<String, SrBucketStatsSummary>) -> (String, CorsReplicationState, bool) {
    let mut latest_id = String::new();
    let mut latest = CorsReplicationState::default();
    let mut ok = false;
    // In the order of the ids: the sites that are equal to the latest one so far are later in it, and the larger id wins the tie.
    let mut sites: Vec<(&String, &SrBucketStatsSummary)> = bs.iter().collect();
    sites.sort_by(|left, right| left.0.cmp(right.0));
    for (d_id, status) in sites {
        let Ok(state) = cors_replication_state_from_info(&status.meta.sr_bucket_info) else { continue };
        if state.kind == CORS_REPLICATION_BASELINE {
            continue;
        }
        let cmp = compare_cors_replication_states(&latest, &state);
        if !ok || cmp <= 0 {
            latest_id = d_id.clone();
            latest = state;
            ok = true;
        }
    }
    (latest_id, latest, ok)
}

/// The more recent one of two times, ignoring a zero time.
pub(super) fn most_recent_time(first: Timestamp, second: Timestamp) -> Timestamp {
    if time_is_zero(&first) {
        return second;
    }
    if time_is_zero(&second) || first > second {
        return first;
    }
    second
}

/// The item that heals a service account: the hook sends the account as it is stored (see replicationItem), not as this
/// server has it cached.
pub(super) fn service_account_heal_item(creds: &crate::internal::auth::Credentials, updated_at: Timestamp) -> admin_types::SRIAMItem {
    admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_SVC_ACC.to_string(),
        svc_acc_change: Some(admin_types::SRSvcAccChange {
            create: Some(admin_types::SRSvcAccCreate { access_key: creds.access_key.clone(), ..Default::default() }),
            ..Default::default()
        }),
        updated_at,
        ..Default::default()
    }
}

/// The item that heals the credentials of an STS session.
pub(super) fn sts_credential_heal_item(creds: &crate::internal::auth::Credentials, parent_policy: String, updated_at: Timestamp) -> admin_types::SRIAMItem {
    let credential = admin_types::SRSTSCredential {
        access_key: creds.access_key.clone(),
        secret_key: creds.secret_key.clone(),
        session_token: creds.session_token.clone(),
        parent_user: creds.parent_user.clone(),
        parent_policy_mapping: parent_policy,
    };
    admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_STS_ACC.to_string(), sts_credential: Some(credential), updated_at, ..Default::default() }
}

/// Finds the site with the most recent update of an entity among its per site stats.
pub fn latest_entity<Stat: Clone + Default>(stats: &std::collections::HashMap<String, Stat>, updated_at_of: impl Fn(&Stat) -> Timestamp) -> LatestEntity<Stat> {
    let mut latest = LatestEntity { deployment_id: String::new(), updated_at: Timestamp::default(), stat: Stat::default() };
    // In the order of the ids, so that of sites that updated the entity at the same time it is always the same one that heals.
    let mut sites: Vec<(&String, &Stat)> = stats.iter().collect();
    sites.sort_by(|left, right| left.0.cmp(right.0));
    for (deployment_id, stat) in sites {
        let updated_at = updated_at_of(stat);
        if time_is_zero(&latest.updated_at) || (!time_is_zero(&updated_at) && updated_at > latest.updated_at) {
            latest = LatestEntity { deployment_id: deployment_id.clone(), updated_at, stat: stat.clone() };
        }
    }
    latest
}

pub fn is_group_desc_equal(first: &admin_types::GroupDesc, second: &admin_types::GroupDesc) -> bool {
    first.name == second.name && first.status == second.status && first.policy == second.policy && first.members.len() == second.members.len() && first.members.iter().all(|member| second.members.contains(member))
}

pub fn is_user_info_equal(first: &admin_types::UserInfo, second: &admin_types::UserInfo) -> bool {
    // Full-site summaries omit secrets and claims. Equal status alone cannot
    // distinguish a recreated identity or an edited service-account policy.
    first.updated_at == second.updated_at
        && first.policy_name == second.policy_name
        && first.status == second.status
        && first.secret_key == second.secret_key
        && first.member_of.len() == second.member_of.len()
        && first.member_of.iter().all(|group| second.member_of.contains(group))
}

pub fn is_policy_mapping_equal(p1: &SrPolicyMapping, p2: &SrPolicyMapping) -> bool {
    p1.policy == p2.policy && p1.is_group == p2.is_group && p1.user_or_group == p2.user_or_group
}

/// Checks that the resync of the status is running and so can be canceled.
pub(super) fn check_cancellable(status: &SiteResyncStatus) -> Result<()> {
    if status.status == RESYNC_CANCELED {
        return Err(ERR_SR_RESYNC_CANCELED.clone().into());
    }
    if status.status == RESYNC_COMPLETED || status.status == NO_RESYNC {
        return Err(ERR_SR_NO_RESYNC.clone().into());
    }
    Ok(())
}

pub fn new_site_resync_status(deployment_id: &str, buckets: &[BucketInfo]) -> SiteResyncStatus {
    let now = utc_now();
    let mut status = SiteResyncStatus {
        version: SITE_RESYNC_META_VERSION as _,
        status: RESYNC_STARTED,
        depl_id: deployment_id.to_string(),
        tot_buckets: buckets.len() as _,
        bucket_statuses: HashMap::new(),
        ..Default::default()
    };
    for bucket_info in buckets.iter() {
        status.bucket_statuses.insert(bucket_info.name.clone(), RESYNC_PENDING);
    }
    status.resync_id = must_get_uuid();
    status.start_time = now;
    status.last_update = now;
    status
}

/// Adds the metrics of one peer to the summary of all peers.
pub(super) fn add_peer_metrics(summary: &mut admin_types::SRMetricsSummary, peer: &SRMetricsSummary) {
    summary.active_workers.avg += peer.active_workers.avg;
    summary.active_workers.curr += peer.active_workers.curr;
    if peer.active_workers.max > summary.active_workers.max {
        summary.active_workers.max += peer.active_workers.max;
    }
    summary.queued.avg.bytes += peer.queued.avg.bytes;
    summary.queued.avg.count += peer.queued.avg.count;
    summary.queued.curr.bytes += peer.queued.curr.bytes;
    summary.queued.curr.count += peer.queued.curr.count;
    if peer.queued.max.count > summary.queued.max.count {
        summary.queued.max.bytes = peer.queued.max.bytes;
        summary.queued.max.count = peer.queued.max.count;
    }
    summary.replica_count += peer.replica_count;
    summary.replica_size += peer.replica_size;
    summary.proxied.add_entry(admin_types::ReplProxyMetric::from(peer.proxied.clone()));
    for (deployment_id, metric) in peer.metrics.iter() {
        let merged = merge_target_metric(summary.metrics.get(deployment_id).cloned(), metric);
        summary.metrics.insert(deployment_id.clone(), merged);
    }
}

/// Merges the metric of a replication target as one peer reports it into what the other peers reported.
pub(super) fn merge_target_metric(known: Option<admin_types::SRMetric>, reported: &SRMetric) -> admin_types::SRMetric {
    let mut merged = known.unwrap_or_else(|| {
        let mut metric = admin_types::SRMetric::default();
        metric.failed.err_counts = HashMap::new();
        metric
    });

    // use target endpoint metrics from node which has been up the longest
    if merged.last_online > reported.last_online || time_is_zero(&merged.last_online) {
        merged.endpoint = reported.endpoint.clone();
        merged.last_online = reported.last_online;
        merged.latency = reported.latency.clone();
        merged.online = reported.online;
        merged.total_downtime = reported.total_downtime;
        merged.deployment_id = reported.deployment_id.clone();
    }
    merged.replicated_count += reported.replicated_count;
    merged.replicated_size += reported.replicated_size;
    merged.failed = merged.failed.add_entry(reported.failed.clone());
    for (error_kind, count) in reported.failed.err_counts.iter() {
        *merged.failed.err_counts.entry(error_kind.clone()).or_default() += *count;
    }
    merge_transfer_stats(&mut merged, reported);
    merged
}

/// Adds the transfer rates a peer reports to the merged metric.
fn merge_transfer_stats(merged: &mut admin_types::SRMetric, reported: &SRMetric) {
    if merged.xfer_stats.is_nil() {
        merged.xfer_stats = crate::admin_types::nullable_map::WireMap::make();
    }
    for (metric_name, stats) in reported.xfer_stats.iter() {
        let name = replication::MetricName::from(metric_name.clone());
        let mut transfer = merged.xfer_stats.get(&name).cloned().unwrap_or_default();
        transfer.avg_rate += stats.avg;
        transfer.curr_rate += stats.curr;
        if stats.peak > transfer.peak_rate {
            transfer.peak_rate = stats.peak;
        }
        merged.xfer_stats.insert(name, transfer);
    }
}

pub fn ilm_expiry_replication_enabled(sites: &HashMap<String, admin_types::PeerInfo>) -> bool {
    sites.values().all(|peer| peer.replicate_ilm_expiry)
}

/// isStaleBucketCreate decides whether a create stamped `createdAt` lost against a deletion at `deletedAt`
/// (a zero `deletedAt` means no tombstone). The same order as the status view: a bucket is deleted when the deletion is
/// newer than the creation. A create without a usable timestamp (zero, or the Unix epoch sentinel a peer sends when
/// `createdAt` does not parse) cannot prove it is newer, so it is stale whenever a tombstone exists.
pub fn is_stale_bucket_create(created_at: Timestamp, deleted_at: Timestamp) -> bool {
    if time_is_zero(&deleted_at) {
        return false;
    }
    time_is_zero(&created_at) || created_at <= *TIME_SENTINEL || deleted_at > created_at
}

/// checkBucketCreateNotStale reads the deletion tombstone of `bucket` on this site and rejects a create that predates it.
pub async fn check_bucket_create_not_stale(obj_api: &Arc<dyn ObjectLayer>, bucket: &str, created_at: Timestamp) -> Result<()> {
    let options = BucketOptions { deleted: true, ..Default::default() };
    let deleted_at = match obj_api.get_bucket_info(&GLOBAL_CONTEXT, bucket, options).await {
        Ok(bi) if time_is_zero(&bi.created) => bi.deleted,
        Ok(_) => return Ok(()), // the bucket exists: the create is an idempotent update, there is nothing to resurrect
        Err(err) if is_err_bucket_not_found(&err) => return Ok(()),
        Err(err) => return Err(err),
    };
    if is_stale_bucket_create(created_at, deleted_at) {
        return Err(anyhow::Error::new(ERR_SR_STALE_BUCKET_CREATE.clone()));
    }
    Ok(())
}

/// Install the site replication system into the process state (the composition root and the test beds call this once the
/// state is built): the slot holds the disabled answers until then.
pub fn install_site_replication(app: &'static AppState) {
    let system = Arc::new(SiteReplicationSys::default());
    system.set_deps(SrDeps::of(app));
    *app.repl.site_replication_sys.write() = Some(system);
}

/// The concrete site replication system installed in the state (test beds set its fields); panics when none is installed.
pub fn site_replication_system(repl: &ReplState) -> &SiteReplicationSys {
    repl.site_replication_sys.hub_as_any().downcast_ref::<SiteReplicationSys>().expect("the site replication system is installed (install_site_replication)")
}
