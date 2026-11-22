use s3lite_service_core::cmd::BUCKET_REPLICATION_CONFIG;
use s3lite_service_core::cmd::BUCKET_TARGETS_FILE;
use s3lite_types::cmd::BucketOptions;
use crate::ERR_SR_NOT_ENABLED;
use crate::ERR_SR_REQUESTOR_NOT_FOUND;
use s3lite_types::cmd::RemoteTargetConnectionErr;
use anyhow::Result;
use s3lite_service_core::cmd::SiteClient;
use crate::SiteReplicationSys;
use crate::SrConfigError;
use s3lite_service_core::cmd::SrDeps;
use crate::SrState;
use anyhow::anyhow;
use crate::err_sr_backend_issue;
use crate::err_sr_config_missing_error;
use crate::err_sr_peer_resp;
use s3lite_service_core::cmd::xml_marshal;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3_client;
use s3lite_s3client::pkg::credentials;
use s3lite_s3client::pkg::replication;
use s3lite_s3client::pkg::set;
use s3lite_bucket_rules::internal::bucket::replication as sreplication;

/// What a remove request takes out of the site replication setup.
struct RemovalPlan {
    sites: Vec<admin_types::PeerInfo>,
    endpoints: Vec<String>,
    remaining_peers: HashMap<String, admin_types::PeerInfo>,
}

impl RemovalPlan {
    fn site_name(&self, deployment_id: &str) -> String {
        self.sites.iter().find(|site| site.deployment_id == deployment_id).map(|site| site.name.clone()).unwrap_or_default()
    }
}

/// What an unlink request from a peer takes out of the setup of this site.
struct UnlinkPlan {
    our_name: String,
    endpoints: Vec<String>,
    remaining_peers: HashMap<String, admin_types::PeerInfo>,
    unlink_self: bool,
}

impl SiteReplicationSys {
    /// RemovePeerCluster - removes one or more clusters from site replication configuration.
    pub async fn remove_peer_cluster(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<admin_types::ReplicateRemoveStatus> {
        // NOTE: Go returns (st, err) where both may be set; here a returned Err drops the status.
        if !self.is_enabled() {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        let info = self.get_cluster_info().await.map_err(err_sr_backend_issue)?;
        let plan = plan_removal(&info.sites, &rreq)?;
        let errs = self.unlink_sites(replication, object_api, &plan, &rreq).await;
        let failed_id = self.find_failed_peer(&plan, &rreq, &errs)?;

        // force local config to be cleared even if peers failed since the remote targets are deleted
        // by now from the replication config and user intended to forcibly clear all site replication
        if rreq.remove_all {
            return Ok(self.removal_status_of_all(&errs, &failed_id).await);
        }

        // Update cluster state
        let state = if plan.remaining_peers.len() > 1 {
            SrState { name: info.name.clone(), peers: plan.remaining_peers, service_account_access_key: info.service_account_access_key.clone(), ..Default::default() }
        } else {
            SrState::default()
        };
        self.save_to_disk(state).await?;

        let mut status = admin_types::ReplicateRemoveStatus { status: admin_types::REPLICATE_REMOVE_STATUS_SUCCESS.to_string(), ..Default::default() };
        if let Some(Err(error)) = errs.get(&failed_id) {
            status.status = admin_types::REPLICATE_REMOVE_STATUS_PARTIAL.to_string();
            status.err_detail = error.to_string();
        }
        Ok(status)
    }

    /// Clears the targets of this site and asks the other sites to unlink; the failures by deployment id.
    async fn unlink_sites(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, plan: &RemovalPlan, rreq: &admin_types::SRRemoveReq) -> HashMap<String, Result<()>> {
        let unlink_actions = plan.sites.iter().map(|site| async move {
            if site.deployment_id != self.deployment_id() {
                return self.unlink_peer(site, rreq).await;
            }
            let result = self.remove_remote_targets_for_endpoint(replication, object_api, &plan.endpoints, false).await;
            Some((self.deployment_id(), result))
        });
        futures::future::join_all(unlink_actions).await.into_iter().flatten().collect()
    }

    /// Asks a peer to remove the sites; the failure of that, `None` when it worked or the peer is already gone.
    async fn unlink_peer(&self, site: &admin_types::PeerInfo, rreq: &admin_types::SRRemoveReq) -> Option<(String, Result<()>)> {
        let site_client = match self.get_site_client(&site.deployment_id).await {
            Ok(client) => client,
            Err(err) => return Some((site.deployment_id.clone(), Err(err_sr_peer_resp(anyhow!("unable to create site client for {}: {}", site.name, err))))),
        };
        // set the requesting site's deploymentID for verification of peer request
        let mut request = rreq.clone();
        request.requesting_dep_id = self.deployment_id();
        match site_client.remove_peer(&request).await {
            Ok(_) => None,
            // ignore if peer is already removed.
            Err(err) if s3lite_errkit::has(&err, &SrConfigError::MissingConfig) => None,
            Err(err) => Some((site.deployment_id.clone(), Err(err_sr_peer_resp(anyhow!("unable to update peer {}: {}", site.name, err))))),
        }
    }

    /// The deployment id of a site whose removal failed, empty when none failed. Fails right away when a peer failed
    /// and the targets of this site were not cleared, unless all sites are removed.
    fn find_failed_peer(&self, plan: &RemovalPlan, rreq: &admin_types::SRRemoveReq, errs: &HashMap<String, Result<()>>) -> Result<String> {
        // true if all remote targets and replication config cleared successfully on local cluster
        let local_targets_cleared = errs.get(&self.deployment_id()).is_none_or(|result| result.is_ok());
        let mut failed_id = String::new();
        for (deployment_id, result) in errs.iter() {
            let Err(err) = result else { continue };
            if !rreq.remove_all && !local_targets_cleared {
                // TODO(port): Go also returns the partial status alongside this error
                return Err(err_sr_peer_resp(anyhow!("unable to update peer {}: {}", plan.site_name(deployment_id), err)));
            }
            failed_id = deployment_id.clone();
        }
        Ok(failed_id)
    }

    /// Removes the local state and reports how the removal of all sites went.
    async fn removal_status_of_all(&self, errs: &HashMap<String, Result<()>>, failed_id: &str) -> admin_types::ReplicateRemoveStatus {
        if let Err(err) = self.remove_from_disk().await {
            return admin_types::ReplicateRemoveStatus {
                status: admin_types::REPLICATE_REMOVE_STATUS_PARTIAL.to_string(),
                err_detail: format!("unable to remove cluster-replication state on local: {err}"),
                ..Default::default()
            };
        }
        if failed_id.is_empty() {
            return admin_types::ReplicateRemoveStatus { status: admin_types::REPLICATE_REMOVE_STATUS_SUCCESS.to_string(), ..Default::default() };
        }
        admin_types::ReplicateRemoveStatus {
            status: admin_types::REPLICATE_REMOVE_STATUS_PARTIAL.to_string(),
            err_detail: errs[failed_id].as_ref().err().map_or_default(std::string::ToString::to_string),
            ..Default::default()
        }
    }

    /// InternalRemoveReq - sends an unlink request to peer cluster to remove one or more sites
    /// from the site replication configuration.
    pub async fn internal_remove_req(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<()> {
        let (snapshot, ok) = self.state_snapshot();
        if !ok {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        // validate if requesting site is still part of site replication
        if !rreq.requesting_dep_id.is_empty() && !snapshot.peers.values().any(|peer| peer.deployment_id == rreq.requesting_dep_id) {
            return Err(ERR_SR_REQUESTOR_NOT_FOUND.clone().into());
        }

        let plan = self.plan_unlink(&snapshot, &rreq)?;
        self.remove_remote_targets_for_endpoint(replication, object_api, &plan.endpoints, plan.unlink_self).await?;
        let state = if plan.unlink_self {
            SrState::default()
        } else {
            SrState { name: snapshot.name.clone(), peers: plan.remaining_peers, service_account_access_key: snapshot.service_account_access_key.clone(), ..Default::default() }
        };
        self.save_to_disk(state)
            .await
            .map_err(|err| err_sr_backend_issue(anyhow!("unable to save cluster-replication state to drive on {}: {err}", plan.our_name)))
    }

    fn plan_unlink(&self, snapshot: &SrState, rreq: &admin_types::SRRemoveReq) -> Result<UnlinkPlan> {
        let mut our_name = String::new();
        let mut peer_map: HashMap<String, admin_types::PeerInfo> = HashMap::new();
        let mut remaining_peers: HashMap<String, admin_types::PeerInfo> = HashMap::new();
        let mut site_names = rreq.site_names.clone();

        for peer in snapshot.peers.values() {
            peer_map.insert(peer.name.clone(), peer.clone());
            if peer.deployment_id == self.deployment_id() {
                our_name = peer.name.clone();
            }
            remaining_peers.insert(peer.deployment_id.clone(), peer.clone());
            if rreq.remove_all {
                site_names.push(peer.name.clone());
            }
        }
        let mut endpoints: Vec<String> = Vec::new();
        let mut unlink_self = false;

        for site_name in site_names.iter() {
            let Some(peer) = peer_map.get(site_name) else { return Err(anyhow::Error::new(SrConfigError::MissingConfig)) };
            if peer.deployment_id == self.deployment_id() {
                unlink_self = true;
                continue;
            }
            remaining_peers.remove(&peer.deployment_id);
            endpoints.push(peer.endpoint.clone());
        }
        Ok(UnlinkPlan { our_name, endpoints, remaining_peers, unlink_self })
    }

    /// RemoveRemoteTargetsForEndpoint removes replication targets corresponding to endpoint
    pub async fn remove_remote_targets_for_endpoint(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, endpoints: &[String], unlink_self: bool) -> Result<()> {
        let doomed_targets = targets_to_remove(replication, endpoints, unlink_self);
        let buckets = object_api.list_buckets(&GLOBAL_CONTEXT, BucketOptions::default()).await.map_err(err_sr_backend_issue)?;

        for bucket_info in buckets.iter() {
            self.remove_replication_rules_to(&bucket_info.name, &doomed_targets).await?;
        }
        for (arn, target) in doomed_targets.iter() {
            self.remove_bucket_target(replication, arn, target).await?;
        }
        Ok(())
    }

    /// Drops the replication rules of a bucket that point to one of the targets; the whole configuration when none is left.
    async fn remove_replication_rules_to(&self, bucket: &str, doomed_targets: &HashMap<String, admin_types::BucketTarget>) -> Result<()> {
        let metadata_sys = &self.deps().buckets.bucket_metadata_sys;
        let mut config = match metadata_sys.get_replication_config(&GLOBAL_CONTEXT, bucket).await {
            Ok((config, _)) => (*config).clone(),
            Err(error) if s3lite_errkit::find::<_, BucketReplicationConfigNotFound>(&error).is_some_and(|missing| missing.bucket == bucket) => return Ok(()),
            Err(error) => return Err(error),
        };
        let kept_rules: Vec<sreplication::Rule> = config.rules.iter().filter(|rule| !doomed_targets.contains_key(&rule.destination.bucket)).cloned().collect();
        if kept_rules.is_empty() {
            metadata_sys.delete(&GLOBAL_CONTEXT, bucket, BUCKET_REPLICATION_CONFIG).await?;
            return Ok(());
        }
        config.rules = kept_rules;
        let config_data = xml_marshal(&config)?;
        metadata_sys.update(&GLOBAL_CONTEXT, bucket, BUCKET_REPLICATION_CONFIG, config_data).await?;
        Ok(())
    }

    async fn remove_bucket_target(&self, replication: &ReplState, arn: &str, target: &admin_types::BucketTarget) -> Result<()> {
        if let Err(error) = replication.bucket_target_sys.remove_target(&GLOBAL_CONTEXT, &target.source_bucket, arn).await {
            if s3lite_errkit::find::<_, BucketRemoteTargetNotFound>(&error).is_some_and(|missing| missing.bucket == target.source_bucket) {
                return Ok(());
            }
            return Err(error);
        }
        let targets = replication.bucket_target_sys.list_bucket_targets(&GLOBAL_CONTEXT, &target.source_bucket)?;
        let targets_json = serde_json::to_vec(&targets)?;
        self.deps().buckets.bucket_metadata_sys.update(&GLOBAL_CONTEXT, &target.source_bucket, BUCKET_TARGETS_FILE, targets_json).await?;
        Ok(())
    }
}

/// Checks the sites a remove request names and what stays after removing them.
fn plan_removal(sites: &[admin_types::PeerInfo], rreq: &admin_types::SRRemoveReq) -> Result<RemovalPlan> {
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
fn targets_to_remove(replication: &ReplState, endpoints: &[String], unlink_self: bool) -> HashMap<String, admin_types::BucketTarget> {
    let targets = replication.bucket_target_sys.list_targets(&GLOBAL_CONTEXT, "", admin_types::REPLICATION_SERVICE.as_ref());
    let points_to_endpoint = |target: &admin_types::BucketTarget| {
        endpoints.iter().any(|endpoint| {
            let endpoint_url = url::Url::parse(endpoint).unwrap();
            target.endpoint == url_host(&endpoint_url) && target.secure == (endpoint_url.scheme() == "https") && target.type_ == admin_types::REPLICATION_SERVICE
        })
    };
    // all remote targets from self are to be delinked
    targets.iter().filter(|target| unlink_self || points_to_endpoint(target)).map(|target| (target.arn.clone(), target.clone())).collect()
}

// Other helpers

pub fn get_site_client(deps: SrDeps, endpoint: &str, access_key: &str, secret_key: &str) -> Result<SiteClient> {
    let ep_url = url::Url::parse(endpoint)?;
    if deps.repl.bucket_target_sys.is_offline(&ep_url) {
        return Err(RemoteTargetConnectionErr {
            endpoint: ep_url.to_string(),
            err: Some(anyhow!("remote target is offline for endpoint {ep_url}").into()), ..Default::default()
        }
        .into());
    }
    SiteClient::dial(deps, ep_url.scheme(), &url_host(&ep_url), access_key, secret_key)
}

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
        &url_host(&ep),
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

#[derive(Clone, Debug, Default)]
pub struct SrBucketMetaInfo {
    pub sr_bucket_info: admin_types::SRBucketInfo,
    pub deployment_id: String,
}
impl std::ops::Deref for SrBucketMetaInfo {
    type Target = admin_types::SRBucketInfo;
    fn deref(&self) -> &Self::Target {
        &self.sr_bucket_info
    }
}

#[derive(Clone, Debug, Default)]
pub struct SrPolicy {
    pub sriam_policy: admin_types::SRIAMPolicy,
    pub deployment_id: String,
}
impl std::ops::Deref for SrPolicy {
    type Target = admin_types::SRIAMPolicy;
    fn deref(&self) -> &Self::Target {
        &self.sriam_policy
    }
}
