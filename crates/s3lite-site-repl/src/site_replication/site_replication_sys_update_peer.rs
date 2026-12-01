use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    BUCKET_TARGETS_FILE, BucketOptions, ERR_SR_NOT_ENABLED, GLOBAL_CONTEXT, ReplState, SrState,
    admin_types, err_sr_invalid_request, repl_log_if, repl_log_once_if,
    site_url_host, utc_now,
};
use anyhow::anyhow;
use futures::TryFutureExt;
use s3lite_service_core::cmd::SrDeps;
use std::collections::HashMap;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{err_sr_backend_issue, err_sr_peer_resp};
use crate::site_replication::replicated_expiry::{apply_ilm_expiry_options, partial_edit_status};
use crate::site_replication::peer_change::PeerChange;

/// Stores the targets a bucket has now in its metadata. The bucket has an entry in the targets once a target was set or
/// removed, so the listing cannot fail for the callers (they all changed the targets before), and the targets are plain
/// data that is always serialized.
pub(super) async fn store_bucket_targets(deps: SrDeps, replication: &ReplState, bucket: &str) -> Result<()> {
    let targets_json = replication.bucket_target_sys.list_bucket_targets(&GLOBAL_CONTEXT, bucket).map(|targets| serde_json::to_vec(&targets).unwrap_or_default());
    futures::future::ready(targets_json).and_then(|targets_json| deps.bucket_metadata_sys().update(&GLOBAL_CONTEXT, bucket, BUCKET_TARGETS_FILE, targets_json)).await.map(drop)
}

impl SiteReplicationSys {
/// EditPeerCluster - edits replication configuration and updates peer endpoint.
    pub async fn edit_peer_cluster(&self, replication: &ReplState, peer: admin_types::PeerInfo, options: admin_types::SREditOptions) -> Result<admin_types::ReplicateEditStatus> {
        let sites = self.cluster_info();
        if !sites.enabled {
            return Err(ERR_SR_NOT_ENABLED.clone().into());
        }
        let found = self.check_edit_target(&sites.sites, &peer).await?;

        // if disable/enable ILM expiry replication, deployment id not needed.
        // check for below error only if other options being updated (e.g. endpoint, sync, bandwidth)
        if !options.disable_ilm_expiry_replication && !options.enable_ilm_expiry_replication && !found {
            return Err(err_sr_invalid_request(anyhow!("{} not found in existing replicated sites", peer.deployment_id)));
        }
        let mut success_msg = "Cluster replication configuration updated successfully with:".to_string();
        let mut state = self.clone_state();

        // in case of --disable-ilm-expiry-replication and --enable-ilm-expiry-replication
        // --deployment-id is not passed
        let change = if peer.deployment_id.is_empty() { PeerChange::default() } else { self.apply_peer_change(&mut state, &peer, &mut success_msg)? };

        // If ILM expiry replications enabled/disabled, set accordingly
        if let Err(status) = apply_ilm_expiry_options(&mut state, &options, &mut success_msg) {
            return Ok(status);
        }
        state.updated_at = Timestamp::now();

        let errs = self.send_peer_edit(&state, &peer, &change.updated).await;

        // we can now save the cluster replication configuration state.
        if let Err(err) = self.save_to_disk(state).await {
            return Ok(partial_edit_status(format!("unable to save cluster-replication state on local: {err}")));
        }
        if !peer.deployment_id.is_empty()
            && let Err(err) = self.update_target_endpoints(replication, &change.previous, &change.updated).await
        {
            return Ok(partial_edit_status(format!("unable to update peer targets on local: {err}")));
        }

        // set partial error message if remote site updates failed for few cases
        if !errs.is_empty() {
            success_msg = format!("{success_msg}\n- partially failed for few remote sites as they could be down/unreachable at the moment");
        }
        Ok(admin_types::ReplicateEditStatus { success: true, status: success_msg, ..Default::default() })
    }

/// Checks that the peer an edit request names exists and, when its endpoint changes, that the new endpoint belongs to
    /// it. Whether the peer was found.
    pub(super) async fn check_edit_target(&self, sites: &[admin_types::PeerInfo], peer: &admin_types::PeerInfo) -> Result<bool> {
        if self.deployment_id() == peer.deployment_id && !peer.sync_state.empty() && !peer.default_bandwidth.is_set {
            return Err(err_sr_invalid_request(anyhow!(
                "a peer cluster, rather than the local cluster (endpoint={}, deployment-id={}) needs to be specified while setting a 'sync' replication mode",
                peer.endpoint,
                peer.deployment_id
            )));
        }
        let Some(site) = sites.iter().find(|site| site.deployment_id == peer.deployment_id) else {
            return Ok(false);
        };
        if (!peer.sync_state.empty() || peer.default_bandwidth.is_set) && peer.endpoint.is_empty() {
            // peer.Endpoint may be "" if only sync state/bandwidth is being updated
            return Ok(true);
        }
        if peer.endpoint == site.endpoint && peer.sync_state.empty() && !peer.default_bandwidth.is_set {
            return Err(err_sr_invalid_request(anyhow!("Endpoint {} entered for deployment id {} already configured in site replication", site.endpoint, site.deployment_id)));
        }
        let site_client = self
            .get_site_client_with_endpoint(&site.deployment_id, &peer.endpoint)
            .await
            .map_err(|err| err_sr_peer_resp(anyhow!("unable to create site client for {}: {}", site.name, err)))?;
        // check if endpoint is reachable
        let info = site_client.info().await.map_err(|err| err_sr_invalid_request(anyhow!("Endpoint {} not reachable: {}", peer.endpoint, err)))?;
        if info.deployment_id != site.deployment_id {
            return Err(err_sr_invalid_request(anyhow!("Endpoint {} does not belong to deployment expected: {} (found {}) ", peer.endpoint, site.deployment_id, info.deployment_id)));
        }
        Ok(true)
    }

/// Applies the sync state, endpoint and bandwidth of the edit request to the peer it names, and adds what changed to
    /// the success message.
    pub(super) fn apply_peer_change(&self, state: &mut SrState, peer: &admin_types::PeerInfo, success_msg: &mut String) -> Result<PeerChange> {
        let previous = state.peers.get(&peer.deployment_id).cloned().unwrap_or_default();
        let mut updated = previous.clone();
        if !peer.sync_state.empty() {
            // update replication to peer to be sync/async
            updated.sync_state = peer.sync_state.clone();
            *success_msg = format!("{}\n- sync state {} for peer {}", success_msg, peer.sync_state, peer.name);
        }
        if !peer.endpoint.is_empty() {
            // `admin replicate update` requested an endpoint change
            updated.endpoint = peer.endpoint.clone();
            *success_msg = format!("{}\n- endpoint {} for peer {}", success_msg, peer.endpoint, peer.name);
        }

        if peer.default_bandwidth.is_set {
            if peer.deployment_id == self.deployment_id() {
                return Err(err_sr_invalid_request(anyhow!(
                    "invalid deployment id specified: expecting a peer deployment-id to be specified for restricting bandwidth from {}, found self {}",
                    peer.name,
                    self.deployment_id()
                )));
            }
            updated.default_bandwidth = peer.default_bandwidth.clone();
            updated.default_bandwidth.updated_at = utc_now();
            *success_msg = format!("{}\n- default bandwidth {:?} for peer {}", success_msg, peer.default_bandwidth.limit, peer.name);
        }
        state.peers.insert(peer.deployment_id.clone(), updated.clone());
        Ok(PeerChange { previous, updated })
    }

/// Sends the edit to all other sites and logs the failures; the failures by deployment id.
    pub(super) async fn send_peer_edit(&self, state: &SrState, peer: &admin_types::PeerInfo, updated: &admin_types::PeerInfo) -> HashMap<String, anyhow::Error> {
        let deps = self.deps();
        let edits = state.peers.iter().filter(|(_, site)| site.deployment_id != self.deployment_id()).map(|(deployment_id, site)| async move {
            // if individual deployment change like mode, endpoint, default bandwidth
            // send it to all sites. Else send the current node details to all sites
            // for ILM expiry flag update
            let sent = if peer.deployment_id.is_empty() { site } else { updated };
            let site_client = if *deployment_id == peer.deployment_id {
                state.get_site_client_with_endpoint(deps, deployment_id, &sent.endpoint)
            } else {
                state.get_site_client(deps, deployment_id)
            };
            let site_client = match site_client {
                Ok(client) => client,
                Err(err) => return Some((deployment_id.clone(), err_sr_peer_resp(anyhow!("unable to create site client for {}: {}", sent.name, err)))),
            };
            match site_client.edit_peer(sent).await {
                Ok(_) => None,
                Err(err) => Some((deployment_id.clone(), err_sr_peer_resp(anyhow!("unable to update peer {}: {}", sent.name, err)))),
            }
        });
        let errs: HashMap<String, anyhow::Error> = futures::future::join_all(edits).await.into_iter().flatten().collect();
        for (deployment_id, err) in errs.iter() {
            repl_log_once_if(&GLOBAL_CONTEXT, anyhow!("unable to update peer {}: {}", state.peers[deployment_id].name, err), "site-relication-edit", &[]);
        }
        errs
    }

pub async fn update_target_endpoints(&self, replication: &ReplState, prev_info: &admin_types::PeerInfo, peer: &admin_types::PeerInfo) -> Result<()> {
        let obj_api = self.object_layer()?;

        let buckets = obj_api.list_buckets(&GLOBAL_CONTEXT, BucketOptions::default()).await?;
        for bucket_info in buckets.iter() {
            self.update_bucket_target_endpoints(replication, &bucket_info.name, prev_info, peer).await;
        }
        Ok(())
    }

/// Points the replication targets of a bucket that lead to the previous endpoint of a peer to its new endpoint.
    pub(super) async fn update_bucket_target_endpoints(&self, replication: &ReplState, bucket: &str, prev_info: &admin_types::PeerInfo, peer: &admin_types::PeerInfo) {
        let endpoint = url::Url::parse(&peer.endpoint).unwrap();
        let prev_endpoint = url::Url::parse(&prev_info.endpoint).unwrap();
        let Ok(targets) = replication.bucket_target_sys.list_bucket_targets(&GLOBAL_CONTEXT, bucket) else { return };
        let stale_targets = targets.targets.iter().filter(|target| {
            target.target_bucket == bucket
                && target.endpoint == site_url_host(&prev_endpoint)
                && target.secure == (prev_endpoint.scheme() == "https")
                && target.type_ == admin_types::REPLICATION_SERVICE
        });
        for target in stale_targets {
            let mut bucket_target = target.clone();
            bucket_target.secure = endpoint.scheme() == "https";
            bucket_target.endpoint = site_url_host(&endpoint);
            if peer.default_bandwidth.is_set && target.bandwidth_limit == 0 {
                bucket_target.bandwidth_limit = peer.default_bandwidth.limit as i64;
            }
            if !peer.sync_state.empty() {
                bucket_target.replication_sync = peer.sync_state == admin_types::SYNC_ENABLED;
            }
            if let Err(err) = replication.bucket_target_sys.set_target(&GLOBAL_CONTEXT, bucket, &bucket_target, true).await {
                self.log_peer_failure(&peer.name, "Bucket target creation error", err);
                continue;
            }
            self.persist_bucket_targets(replication, bucket).await;
        }
    }

/// Stores the bucket targets in the bucket metadata, logging what fails.
    pub(super) async fn persist_bucket_targets(&self, replication: &ReplState, bucket: &str) {
        if let Err(err) = store_bucket_targets(self.deps(), replication, bucket).await {
            repl_log_if(&GLOBAL_CONTEXT, err, &[]);
        }
    }

/// PeerEditReq - internal API handler to respond to a peer cluster's request
    /// to edit endpoint.
    pub async fn peer_edit_req(&self, arg: admin_types::PeerInfo) -> Result<()> {
        let mut state = self.clone_state();
        let mut our_name = String::new();

        // Set ReplicateILMExpiry for all peers
        let current_time = Timestamp::now();
        let deployment_ids: Vec<String> = state.peers.keys().cloned().collect();
        for deployment_id in deployment_ids.iter() {
            let mut peer = state.peers[deployment_id].clone();
            if peer.replicate_ilm_expiry == arg.replicate_ilm_expiry {
                // its already set due to previous edit req
                break;
            }
            peer.replicate_ilm_expiry = arg.replicate_ilm_expiry;
            state.updated_at = current_time;
            state.peers.insert(deployment_id.clone(), peer);
        }

        for deployment_id in deployment_ids.iter() {
            let mut peer = state.peers[deployment_id].clone();
            if peer.deployment_id == arg.deployment_id {
                peer.endpoint = arg.endpoint.clone();
                state.peers.insert(arg.deployment_id.clone(), peer.clone());
            }
            if peer.deployment_id == self.deployment_id() {
                our_name = peer.name;
            }
        }
        if let Err(error) = self.save_to_disk(state).await {
            return Err(err_sr_backend_issue(anyhow!("unable to save cluster-replication state to drive on {our_name}: {error}")));
        }
        Ok(())
    }

/// PeerStateEditReq - internal API handler to respond to a peer cluster's request
    /// to edit state.
    pub async fn peer_state_edit_req(&self, arg: admin_types::SRStateEditReq) -> Result<()> {
        let mut state = self.clone_state();
        if arg.updated_at <= state.updated_at {
            return Ok(());
        }
        apply_peer_expiry_settings(&mut state.peers, &arg.peers);
        state.updated_at = arg.updated_at;
        let name = state.name.clone();
        self.save_to_disk(state)
            .await
            .map_err(|error| err_sr_backend_issue(anyhow!("unable to save cluster-replication state to drive on {name}: {error}")))
    }
}

fn apply_peer_expiry_settings(local: &mut HashMap<String, admin_types::PeerInfo>, incoming: &HashMap<String, admin_types::PeerInfo>) {
    for peer in incoming.values() {
        if let Some(current_peer) = local.get_mut(&peer.deployment_id) {
            current_peer.replicate_ilm_expiry = peer.replicate_ilm_expiry;
        }
    }
}

#[cfg(test)]
#[path = "site_replication_sys_update_peer_tests.rs"]
mod tests;
