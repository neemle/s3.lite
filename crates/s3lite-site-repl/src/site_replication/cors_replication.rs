use crate::internal::bucket::cors;
use crate::prelude::Result;
use base64::Engine;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    BucketMetadata, GLOBAL_CONTEXT, ObjectLayer, RemoteTargetConnectionErr, ReplState,
    RequestError, lock_bucket_metadata, repl_log_if, site_url_host, time_is_zero,
};
use s3lite_service_core::cmd::SrDeps;
use anyhow::anyhow;
use std::collections::HashMap;
use std::sync::Arc;
use crate::{admin_types, s3_client};
use crate::s3_client::pkg::{credentials, replication, set};
use crate::admin_types::gomap::GoMap;
use s3lite_time::Timestamp;
use crate::site_replication::err_sr::{err_sr_config_missing_error, new_cors_replication_state};
use crate::site_replication::replicated_expiry::bucket_stat_needs_report;
use crate::site_replication::constants::CORS_REPLICATION_LIVE;
use crate::site_replication::cors_replication_state::CorsReplicationState;
use crate::site_replication::cors_update::CorsUpdate;
use crate::site_replication::sr_config_error::SrConfigError;
use crate::site_replication::removal_plan::RemovalPlan;
use crate::site_replication::sr_bucket_meta_info::SrBucketMetaInfo;
use crate::site_replication::sr_status_info::SrStatusInfo;

pub fn compare_cors_replication_states(left: &CorsReplicationState, right: &CorsReplicationState) -> i32 {
    if left.updated_at < right.updated_at {
        -1
    } else if left.updated_at > right.updated_at {
        1
    } else if left.kind < right.kind {
        -1
    } else if left.kind > right.kind {
        1
    } else if left.kind == CORS_REPLICATION_LIVE {
        match left.payload.cmp(&right.payload) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    } else {
        0
    }
}

pub fn equal_cors_replication_states(left: &CorsReplicationState, right: &CorsReplicationState) -> bool {
    compare_cors_replication_states(left, right) == 0
}

pub fn decode_cors_replication_payload(encoded: Option<&str>) -> Result<Option<Vec<u8>>> {
    let Some(encoded) = encoded else { return Ok(None) };
    let payload = match base64::engine::general_purpose::STANDARD.decode(encoded) {
        Ok(payload) => payload,
        Err(error) => return Err(anyhow!("invalid CORS replication payload: {error}")),
    };
    if payload.is_empty() || base64::engine::general_purpose::STANDARD.encode(&payload) != encoded {
        return Err(anyhow!("invalid CORS replication payload: {}", RequestError::InvalidArgument));
    }
    Ok(Some(payload))
}

pub fn validate_cors_replication_payload(payload: Option<&[u8]>) -> Result<()> {
    let Some(payload) = payload else { return Ok(()) };
    let Ok(config) = cors::parse_bucket_cors_config(payload) else {
        return Err(anyhow!("invalid CORS replication payload: {}", RequestError::InvalidArgument));
    };
    if let Err(error) = config.ensure_valid() {
        return Err(anyhow!("invalid CORS replication payload: {}: {}", RequestError::InvalidArgument, error));
    }
    Ok(())
}

pub fn cors_replication_state_from_info(info: &admin_types::SRBucketInfo) -> Result<CorsReplicationState> {
    let payload = decode_cors_replication_payload(info.cors_config.as_deref())?;
    validate_cors_replication_payload(payload.as_deref())?;
    if info.cors_config.is_some() && time_is_zero(&info.cors_config_updated_at) {
        return Err(anyhow!("live CORS replication payload has no source timestamp: {}", RequestError::InvalidArgument));
    }
    Ok(new_cors_replication_state(payload.as_deref().unwrap_or(&[]), info.cors_config_updated_at))
}

pub fn are_cors_replication_states_equal(sites: &[SrBucketMetaInfo]) -> bool {
    if sites.is_empty() {
        return true;
    }
    let Ok(reference) = cors_replication_state_from_info(&sites[0].sr_bucket_info) else { return false };
    for site in sites[1..].iter() {
        match cors_replication_state_from_info(&site.sr_bucket_info) {
            Ok(state) => {
                if !equal_cors_replication_states(&reference, &state) {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
    true
}

pub fn new_bucket_cors_replication_event(bucket: &str, metadata: &BucketMetadata) -> (admin_types::SRBucketMeta, bool) {
    if time_is_zero(&metadata.cors_config_updated_at) {
        return (admin_types::SRBucketMeta::default(), false);
    }
    (
        admin_types::SRBucketMeta {
            type_: admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG.to_string(),
            bucket: bucket.to_string(),
            cors: new_cors_replication_state(&metadata.cors_config_xml, metadata.cors_config_updated_at).encoded_payload(),
            updated_at: metadata.cors_config_updated_at,
            ..Default::default()
        },
        true,
    )
}

pub async fn update_local_bucket_cors_metadata(deps: SrDeps, object_api: &Arc<dyn ObjectLayer>, bucket: &str, config_data: Option<Vec<u8>>) -> Result<Timestamp> {
    apply_bucket_cors_metadata(deps, object_api, CorsUpdate { bucket, config_data, source_updated_at: Timestamp::default(), local: true }).await
}

/// localCORSUpdatedAt returns the timestamp a locally originated CORS update
/// must carry: now, advanced strictly past both bucket creation and the current
/// CORS timestamp. A CORS event stamped before bucket creation is discarded as
/// belonging to an older incarnation of the bucket, so a local write must never
/// land at or below that floor.
pub fn local_cors_updated_at(metadata: &BucketMetadata, now: Timestamp) -> Timestamp {
    let mut updated_at = now;
    let mut floor = metadata.created;
    let current = metadata.cors_config_updated_at;
    if current > floor {
        floor = current;
    }
    if !(updated_at > floor) {
        updated_at = floor + chrono::Duration::nanoseconds(1);
    }
    updated_at
}

pub async fn apply_bucket_cors_metadata(deps: SrDeps, object_api: &Arc<dyn ObjectLayer>, update: CorsUpdate<'_>) -> Result<Timestamp> {
    if update.bucket.is_empty() || update.config_data.as_ref().is_some_and(|data| data.is_empty()) {
        return Err(sentinel!(RequestError::InvalidArgument));
    }
    validate_cors_replication_payload(update.config_data.as_deref())?;

    let (_lock_ctx, unlock) = lock_bucket_metadata(deps.app, &GLOBAL_CONTEXT, object_api, update.bucket).await?;
    let merged = update.merge(deps, object_api).await;
    unlock();
    let (updated_at, saved) = merged?;
    if saved {
        deps.notification_sys().load_bucket_metadata(&GLOBAL_CONTEXT, update.bucket).await;
    }
    Ok(updated_at)
}

/// Logs the failure of a heal step as `<what> : <error>`.
pub fn log_heal_failure(result: Result<()>, what: &str) {
    if let Err(error) = result {
        repl_log_if(&GLOBAL_CONTEXT, anyhow!("{what} : {error}"), &[]);
    }
}

/// Checks the sites a remove request names and what stays after removing them.
pub(super) fn plan_removal(sites: &[admin_types::PeerInfo], rreq: &admin_types::SRRemoveReq) -> Result<RemovalPlan> {
    let mut remaining_peers: HashMap<String, admin_types::PeerInfo> = HashMap::new();
    let mut peer_by_name: HashMap<String, admin_types::PeerInfo> = HashMap::new();
    let mut site_names = rreq.site_names.clone();
    for site in sites.iter() {
        remaining_peers.insert(site.deployment_id.clone(), site.clone());
        peer_by_name.insert(site.name.clone(), site.clone());
        if rreq.remove_all {
            site_names.push(site.name.clone());
        }
    }
    let mut endpoints: Vec<String> = Vec::new();
    for site_name in site_names.iter() {
        let Some(peer) = peer_by_name.get(site_name) else {
            return Err(err_sr_config_missing_error(anyhow::Error::new(SrConfigError::MissingConfig)));
        };
        endpoints.push(peer.endpoint.clone());
        remaining_peers.remove(&peer.deployment_id);
    }
    Ok(RemovalPlan { sites: sites.to_vec(), endpoints, remaining_peers })
}

/// The replication targets, by ARN, that point to one of the endpoints (all of them when this site is unlinked).
pub(super) fn targets_to_remove(replication: &ReplState, endpoints: &[String], unlink_self: bool) -> HashMap<String, admin_types::BucketTarget> {
    let targets = replication.bucket_target_sys.list_targets(&GLOBAL_CONTEXT, "", admin_types::REPLICATION_SERVICE.as_ref());
    let points_to_endpoint = |target: &admin_types::BucketTarget| {
        endpoints.iter().any(|endpoint| {
            let endpoint_url = url::Url::parse(endpoint).unwrap();
            target.endpoint == site_url_host(&endpoint_url) && target.secure == (endpoint_url.scheme() == "https") && target.type_ == admin_types::REPLICATION_SERVICE
        })
    };
    // all remote targets from self are to be delinked
    targets.iter().filter(|target| unlink_self || points_to_endpoint(target)).map(|target| (target.arn.clone(), target.clone())).collect()
}

// Other helpers

pub fn get_s3_client(replication: &ReplState, pc: &admin_types::PeerSite) -> Result<s3_client::Client> {
    let ep = url::Url::parse(&pc.endpoint)?;
    if replication.bucket_target_sys.is_offline(&ep) {
        return Err(RemoteTargetConnectionErr {
            endpoint: ep.to_string(),
            err: Some(anyhow!("remote target is offline for endpoint {ep}").into()), ..Default::default()
        }
        .into());
    }

    s3_client::new(
        &site_url_host(&ep),
        s3_client::Options {
            creds: credentials::new_static_v4(&pc.access_key, &pc.secret_key, ""),
            secure: ep.scheme() == "https",
            transport: (), // TODO(compile): admin_types Options.Transport is Arc<reqwest::Client>; the global is a dyn net_http::RoundTripper
            ..Default::default()
        },
    )
}

pub fn get_priority_helper(replication_config: &replication::Config) -> i32 {
    let mut max_prio = 0;
    for rule in replication_config.rules.iter() {
        if rule.priority > max_prio {
            max_prio = rule.priority;
        }
    }

    // leave some gaps in priority numbers for flexibility
    max_prio + 10
}

/// returns a slice with site names participating in site replciation but unspecified while adding
/// a new site.
pub fn get_missing_site_names(old_deps: &set::StringSet, new_deps: &set::StringSet, curr_sites: &[admin_types::PeerInfo]) -> Vec<String> {
    let diff = old_deps.difference(new_deps);
    let mut diff_slc: Vec<String> = Vec::new();
    for site in curr_sites.iter() {
        if diff.includes(&site.deployment_id) {
            diff_slc.push(site.name.clone());
        }
    }
    diff_slc
}

/// Copies the per site stats of the entities with a mismatch (all of them for the requested entity kind) into `target`.
fn collect_stats<Stat, Summary>(
    target: &mut GoMap<String, HashMap<String, Summary>>,
    source: &HashMap<String, HashMap<String, Stat>>,
    num_sites: usize,
    wanted: impl Fn(&Stat) -> bool,
    summary_of: impl Fn(&Stat) -> Summary,
) {
    *target = GoMap::make();
    for (name, per_site) in source.iter() {
        for (deployment_id, stat) in per_site.iter().filter(|(_, stat)| wanted(stat)) {
            target.entry(name.clone()).or_insert_with(|| HashMap::with_capacity(num_sites)).insert(deployment_id.clone(), summary_of(stat));
        }
    }
}

pub(super) fn collect_status_stats(info: &mut admin_types::SRStatusInfo, sinfo: &SrStatusInfo, options: &admin_types::SRStatusOptions) {
    let num_sites = info.sites.len();
    collect_stats(&mut info.bucket_stats, &sinfo.bucket_stats, num_sites, |state| bucket_stat_needs_report(state) || options.entity == admin_types::SR_BUCKET_ENTITY, |state| state.sr_bucket_stats_summary.clone());
    collect_stats(&mut info.user_stats, &sinfo.user_stats, num_sites, |state| state.policy_mismatch || state.user_info_mismatch || options.entity == admin_types::SR_USER_ENTITY, |state| state.sr_user_stats_summary.clone());
    collect_stats(&mut info.group_stats, &sinfo.group_stats, num_sites, |state| state.policy_mismatch || state.group_desc_mismatch || options.entity == admin_types::SR_GROUP_ENTITY, |state| state.sr_group_stats_summary.clone());
    collect_stats(&mut info.policy_stats, &sinfo.policy_stats, num_sites, |state| state.policy_mismatch || options.entity == admin_types::SR_POLICY_ENTITY, |state| state.sr_policy_stats_summary.clone());
    collect_stats(&mut info.ilm_expiry_stats, &sinfo.ilm_expiry_rules_stats, num_sites, |state| state.ilm_expiry_rule_mismatch || options.entity == admin_types::SRILM_EXPIRY_RULE_ENTITY, |state| state.srilm_expiry_stats_summary.clone());
}
