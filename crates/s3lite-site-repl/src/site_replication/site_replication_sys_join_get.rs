use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    GLOBAL_CONTEXT, IamError, NewServiceAccountOpts, ReplState, SITE_REPLICATOR_SVC_ACC,
    SrState, admin_types, get_site_client,
};
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::auth;
use crate::s3_client::pkg::set;
use s3lite_time::Timestamp;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{check_existing_sites_are_named, err_eq, err_sr_backend_issue, err_sr_peer_resp, err_sr_service_account};
use crate::site_replication::cors_replication::get_s3_client;
use crate::site_replication::constants::{ERR_SR_DUPLICATE_SITES, ERR_SR_SELF_NOT_FOUND};
use crate::site_replication::peer_site_info::PeerSiteInfo;
use crate::site_replication::peer_join_plan::PeerJoinPlan;

impl SiteReplicationSys {
/// getSiteStatuses gathers more info on the sites being added
    pub async fn get_site_statuses(&self, replication: &ReplState, sites: &[admin_types::PeerSite]) -> (Vec<PeerSiteInfo>, Result<()>) {
        let deps = self.deps();
        let mut psi: Vec<PeerSiteInfo> = Vec::with_capacity(sites.len());
        for site in sites {
            let site_client = match get_site_client(deps, &site.endpoint, &site.access_key, &site.secret_key) {
                Ok(client) => client,
                Err(error) => return (psi, Err(err_sr_peer_resp(anyhow!("unable to create site client for {}: {}", site.name, error)))),
            };

            let info = match site_client.info().await {
                Ok(i) => i,
                Err(error) => return (psi, Err(err_sr_peer_resp(anyhow!("unable to fetch server info for {}: {}", site.name, error)))),
            };

            let s3_client = match get_s3_client(replication, site) {
                Ok(client) => client,
                Err(error) => return (psi, Err(err_sr_peer_resp(anyhow!("unable to create s3 client for {}: {}", site.name, error)))),
            };

            let buckets = match s3_client.list_buckets(&GLOBAL_CONTEXT).await {
                Ok(buckets) => buckets,
                Err(error) => return (psi, Err(err_sr_peer_resp(anyhow!("unable to list buckets for {}: {}", site.name, error)))),
            };

            psi.push(PeerSiteInfo {
                peer_site: site.clone(),
                deployment_id: info.deployment_id.clone(),
                empty: buckets.is_empty(),
                self_site: info.deployment_id == self.deployment_id(),
            });
        }
        (psi, Ok(()))
    }

/// AddPeerClusters - add cluster sites for replication configuration.
    pub async fn add_peer_clusters(&self, replication: &ReplState, psites: Vec<admin_types::PeerSite>, options: admin_types::SRAddOptions) -> Result<admin_types::ReplicateAddStatus> {
        let (sites, site_error) = self.get_site_statuses(replication, &psites).await;
        site_error?;
        let current_info = self.get_cluster_info().await.map_err(err_sr_backend_issue)?;
        let plan = self.plan_join(sites, &current_info.sites)?;
        // validate that all clusters are using the same IDP settings.
        self.validate_idp_settings(&plan.sites).await?;
        plan.check_data_placement()?;

        // Create a common service account for all clusters, with root permissions.
        let (svc_cred, secret_key) = self.ensure_replicator_credentials(&plan).await?;
        let mut join_req = self.build_join_request(&plan, &svc_cred, &secret_key, &options);
        if let Some(partial) = self.join_peers(&plan, &mut join_req).await? {
            return Ok(partial);
        }
        if let Err(partial) = self.save_joined_state(replication, &plan, &join_req, &svc_cred).await {
            return Ok(partial);
        }
        let mut result = admin_types::ReplicateAddStatus { success: true, status: admin_types::REPLICATE_ADD_STATUS_SUCCESS.to_string(), ..Default::default() };
        if let Err(err) = self.sync_to_all_peers(replication, options).await {
            result.initial_sync_error_message = err.to_string();
        }
        Ok(result)
    }

/// Checks the sites an add request names against the existing setup.
    pub(super) fn plan_join(&self, sites: Vec<PeerSiteInfo>, current_sites: &[admin_types::PeerInfo]) -> Result<PeerJoinPlan> {
        let mut current_deployment_ids = set::new_string_set();
        for peer in current_sites {
            current_deployment_ids.add_entry(peer.deployment_id.clone());
        }
        let mut deployment_ids = set::new_string_set();
        let mut local_has_buckets = false;
        let mut non_local_peer_with_buckets = String::new();
        let mut self_index = None;
        for (index, site) in sites.iter().enumerate() {
            // deploymentIDs must be unique
            if deployment_ids.includes(&site.deployment_id) {
                return Err(ERR_SR_DUPLICATE_SITES.clone().into());
            }
            deployment_ids.add_entry(site.deployment_id.clone());

            if site.self_site {
                self_index = Some(index);
                local_has_buckets = !site.empty;
            } else if !site.empty && !current_deployment_ids.includes(&site.deployment_id) {
                non_local_peer_with_buckets = site.name.clone();
            }
        }
        let Some(self_index) = self_index else {
            return Err(err_sr_backend_issue(anyhow!("global deployment ID {} mismatch, expected one of {:?}", self.deployment_id(), deployment_ids)));
        };
        check_existing_sites_are_named(&current_deployment_ids, &deployment_ids, current_sites)?;
        Ok(PeerJoinPlan { sites, self_index, local_has_buckets, non_local_peer_with_buckets, current_deployment_ids })
    }

/// The service account the sites replicate with and its secret key, created on this site when it is missing.
    pub(super) async fn ensure_replicator_credentials(&self, plan: &PeerJoinPlan) -> Result<(auth::Credentials, String)> {
        let iam_sys = &self.deps().iam_sys();
        match iam_sys.get_service_account_identity(&GLOBAL_CONTEXT, SITE_REPLICATOR_SVC_ACC).await {
            Err(err) if err_eq(&err, &IamError::NoSuchServiceAccount) => {
                let (_, secret_key) = auth::generate_credentials().map_err(|err| err_sr_service_account(anyhow!("unable to create local service account: {err}")))?;
                let options = NewServiceAccountOpts {
                    access_key: SITE_REPLICATOR_SVC_ACC.to_string(),
                    secret_key: secret_key.clone(),
                    allow_site_replicator_account: true,
                    ..Default::default()
                };
                let (credentials, _) = iam_sys
                    .new_service_account(&GLOBAL_CONTEXT, &plan.local_site().access_key, Vec::new(), options)
                    .await
                    .map_err(|err| err_sr_service_account(anyhow!("unable to create local service account: {err}")))?;
                Ok((credentials, secret_key))
            }
            Ok((identity, _)) => {
                let secret_key = identity.credentials.secret_key.clone();
                Ok((identity.credentials, secret_key))
            }
            Err(err) => Err(err_sr_backend_issue(err)),
        }
    }

pub(super) fn build_join_request(&self, plan: &PeerJoinPlan, svc_cred: &auth::Credentials, secret_key: &str, options: &admin_types::SRAddOptions) -> admin_types::SRPeerJoinReq {
        // if peers already exist and for one of them ReplicateILMExpiry set true, that means earlier replication of ILM
        // expiry was set for the site replication. All new sites added to the setup should get this enabled as well
        let ilm_expiry_already_replicated = self.clone_state().peers.values().any(|peer| peer.replicate_ilm_expiry);
        let mut join_req = admin_types::SRPeerJoinReq {
            svc_acct_access_key: svc_cred.access_key.clone(),
            svc_acct_secret_key: secret_key.to_string(),
            peers: HashMap::new(),
            updated_at: Timestamp::now(),
            ..Default::default()
        };
        for site in &plan.sites {
            join_req.peers.insert(
                site.deployment_id.clone(),
                admin_types::PeerInfo {
                    endpoint: site.endpoint.clone(),
                    name: site.name.clone(),
                    deployment_id: site.deployment_id.clone(),
                    replicate_ilm_expiry: ilm_expiry_already_replicated || options.replicate_ilm_expiry,
                    ..Default::default()
                },
            );
        }
        join_req
    }

/// Asks every other site to join. The status to answer with when only some of them did, `None` when all joined; an
    /// error when none did.
    pub(super) async fn join_peers(&self, plan: &PeerJoinPlan, join_req: &mut admin_types::SRPeerJoinReq) -> Result<Option<admin_types::ReplicateAddStatus>> {
        let mut added_count = 0;
        let mut peer_add_err: Option<anyhow::Error> = None;
        for site in plan.sites.iter().filter(|site| !site.self_site) {
            match self.join_site(plan, site, join_req).await {
                Ok(()) => added_count += 1,
                Err(error) => {
                    peer_add_err = Some(error);
                    break;
                }
            }
        }
        let Some(peer_add_err) = peer_add_err else {
            return Ok(None);
        };
        if added_count == 0 {
            return Err(peer_add_err);
        }
        // In this case, it means at least one cluster was added successfully, we need to send a response to the client with
        // some details - FIXME: the disks on this cluster would need to be cleaned to recover.
        Ok(Some(admin_types::ReplicateAddStatus {
            status: admin_types::REPLICATE_ADD_STATUS_PARTIAL.to_string(),
            err_detail: peer_add_err.to_string(),
            ..Default::default()
        }))
    }

/// Asks one site to join.
    pub(super) async fn join_site(&self, plan: &PeerJoinPlan, site: &PeerSiteInfo, join_req: &mut admin_types::SRPeerJoinReq) -> Result<()> {
        let site_client = if plan.current_deployment_ids.includes(&site.deployment_id) {
            self.get_site_client(&site.deployment_id).await
        } else {
            get_site_client(self.deps(), &site.endpoint, &site.access_key, &site.secret_key)
        };
        let site_client = site_client.map_err(|err| err_sr_peer_resp(anyhow!("unable to create site client for {}: {}", site.name, err)))?;
        join_req.svc_acct_parent = site.access_key.clone();
        site_client.join(join_req).await.map(|_| ()).map_err(|err| err_sr_peer_resp(anyhow!("unable to link with peer {}: {}", site.name, err)))
    }

/// Saves the cluster replication configuration state, the status to answer with when that fails.
    pub(super) async fn save_joined_state(&self, replication: &ReplState, plan: &PeerJoinPlan, join_req: &admin_types::SRPeerJoinReq, svc_cred: &auth::Credentials) -> std::result::Result<(), admin_types::ReplicateAddStatus> {
        let state = SrState {
            name: plan.local_site().name.clone(),
            peers: join_req.peers.clone(),
            service_account_access_key: svc_cred.access_key.clone(),
            updated_at: join_req.updated_at,
        };
        if let Err(err) = self.save_to_disk(state).await {
            return Err(admin_types::ReplicateAddStatus {
                status: admin_types::REPLICATE_ADD_STATUS_PARTIAL.to_string(),
                err_detail: format!("unable to save cluster-replication state on local: {err}"),
                ..Default::default()
            });
        }
        if !replication.site_replicator_cred.is_valid() {
            replication.site_replicator_cred.set(&svc_cred.secret_key);
        }
        Ok(())
    }

/// PeerJoinReq - internal API handler to respond to a peer cluster's request to join.
    pub async fn peer_join_req(&self, replication: &ReplState, arg: admin_types::SRPeerJoinReq) -> Result<()> {
        let Some(our_name) = arg.peers.iter().find(|(deployment_id, _)| **deployment_id == self.deployment_id()).map(|(_, peer)| peer.name.clone()).filter(|name| !name.is_empty()) else {
            return Err(ERR_SR_SELF_NOT_FOUND.clone().into());
        };
        let service_account = self
            .ensure_joining_service_account(&arg)
            .await
            .map_err(|error| err_sr_service_account(anyhow!("unable to create service account on {our_name}: {error}")))?;

        let previous_peers = self.clone_state().peers;
        let mut peers: HashMap<String, admin_types::PeerInfo> = HashMap::with_capacity(arg.peers.len());
        for (deployment_id, peer) in arg.peers.iter() {
            let mut peer = peer.clone();
            // retain existing ReplicateILMExpiry of peer if its already set and incoming arg has it false. it could be default false
            if previous_peers.get(deployment_id).is_some_and(|existing_peer| existing_peer.replicate_ilm_expiry) {
                peer.replicate_ilm_expiry = true;
            }
            peers.insert(deployment_id.clone(), peer);
        }
        let state = SrState { name: our_name.clone(), peers, service_account_access_key: arg.svc_acct_access_key.clone(), updated_at: arg.updated_at };
        if let Err(error) = self.save_to_disk(state).await {
            return Err(err_sr_backend_issue(anyhow!("unable to save cluster-replication state to drive on {our_name}: {error}")));
        }
        if !replication.site_replicator_cred.is_valid() {
            replication.site_replicator_cred.set(&service_account.secret_key);
        }

        Ok(())
    }
}
