use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client;
use crate::internal::auth;
use crate::cmd::site_replication_types::constants::ERR_SR_PEER_NOT_FOUND;
use crate::cmd::site_replication_types::sr_deps::SrDeps;
use crate::cmd::site_replication_types::sr_site::get_site_client;
use crate::cmd::site_replication_types::sr_state_v1::SrStateV1;
use crate::cmd::site_replication_types::self_action_fn::SelfActionFn;
use crate::cmd::site_replication_types::peer_action_fn::PeerActionFn;

pub type SrState = SrStateV1;

impl SrState {
    pub fn get_site_client(&self, deps: SrDeps, deployment_id: &str) -> Result<SiteClient> {
        let creds = self.get_peer_creds(deps.iam)?;

        let Some(peer) = self.peers.get(deployment_id) else { return Err(ERR_SR_PEER_NOT_FOUND.clone().into()) };

        get_site_client(deps, &peer.endpoint, &creds.access_key, &creds.secret_key)
    }

    pub fn get_site_client_with_endpoint(&self, deps: SrDeps, deployment_id: &str, endpoint: &str) -> Result<SiteClient> {
        let creds = self.get_peer_creds(deps.iam)?;

        if !self.peers.contains_key(deployment_id) {
            return Err(ERR_SR_PEER_NOT_FOUND.clone().into());
        }
        get_site_client(deps, endpoint, &creds.access_key, &creds.secret_key)
    }

    pub fn get_peer_creds(&self, iam: &IamState) -> Result<auth::Credentials> {
        let (identity, ok) = iam.iam_sys.identity_record(&self.service_account_access_key)?;
        if !ok {
            return Err(anyhow!("site replication service account not found"));
        }
        Ok(identity.credentials)
    }
}

impl SrState {
    pub fn to_error_from_err_map(&self, err_map: &HashMap<String, Result<()>>, action_name: &str) -> Result<()> {
        if err_map.is_empty() {
            return Ok(());
        }

        // Get ordered list of keys of errMap
        let mut keys: Vec<String> = err_map.keys().cloned().collect();
        keys.sort();

        let mut success = 0;
        let mut msgs: Vec<String> = Vec::new();
        for deployment_id in keys.iter() {
            let name = self.peers.get(deployment_id).map_or_default(|peer| peer.name.clone());
            match &err_map[deployment_id] {
                Ok(()) => {
                    msgs.push(format!("'{action_name}' on site {name} ({deployment_id}): succeeded"));
                    success += 1;
                }
                Err(error) => {
                    msgs.push(format!("'{action_name}' on site {name} ({deployment_id}): failed({error})"));
                }
            }
        }
        if success == keys.len() {
            return Ok(());
        }
        Err(anyhow!("Site replication error(s): \n{}", msgs.join("\n")))
    }

    /// concDo calls actions concurrently. selfActionFn is run for the current
    /// cluster and peerActionFn is run for each peer replication cluster. The state
    /// must be a snapshot or remain protected by the caller throughout the call.
    pub async fn conc_do(&self, replication: &ReplState, self_action_fn: Option<SelfActionFn<'_>>, peer_action_fn: PeerActionFn<'_>, action_name: &str) -> Result<()> {
        let deployment_ids: Vec<String> = self.peers.keys().cloned().collect();
        let self_id = replication.site_replication_sys.deployment_id();
        let actions = deployment_ids.iter().map(|deployment_id| self.run_action(deployment_id, &self_id, &self_action_fn, &peer_action_fn));
        let results: Vec<Result<()>> = futures::future::join_all(actions).await;
        let mut err_map: HashMap<String, Result<()>> = HashMap::with_capacity(self.peers.len());
        for (deployment_id, result) in deployment_ids.into_iter().zip(results) {
            if let Err(error) = &result {
                self.mark_peer_offline_when_unreachable(replication, &deployment_id, error);
            }
            err_map.insert(deployment_id, result);
        }
        self.to_error_from_err_map(&err_map, action_name)
    }

    /// Runs the action of this site when `deployment_id` is `self_id`, else the action of the peer.
    async fn run_action(&self, deployment_id: &str, self_id: &str, self_action_fn: &Option<SelfActionFn<'_>>, peer_action_fn: &PeerActionFn<'_>) -> Result<()> {
        if deployment_id != self_id {
            return peer_action_fn(deployment_id.to_string(), self.peers[deployment_id].clone()).await;
        }
        match self_action_fn {
            Some(action) => action().await,
            None => Ok(()),
        }
    }

    /// Marks the bucket target of a peer offline when the error says the peer cannot be reached.
    fn mark_peer_offline_when_unreachable(&self, replication: &ReplState, deployment_id: &str, error: &anyhow::Error) {
        if !s3_client::is_network_or_host_down(error, true) {
            return;
        }
        let Ok(endpoint) = url::Url::parse(&self.peers[deployment_id].endpoint) else {
            return;
        };
        if !replication.bucket_target_sys.is_offline(&endpoint) {
            replication.bucket_target_sys.mark_offline(&endpoint);
        }
    }

    pub fn annotate_err(&self, annotation: &str, error: Result<()>) -> Result<()> {
        match error {
            Ok(()) => Ok(()),
            Err(error) => Err(anyhow!("{}: {}: {}", self.name, annotation, error)),
        }
    }

    pub fn annotate_peer_err(&self, dst_peer: &str, annotation: &str, error: Result<()>) -> Result<()> {
        error.map_err(|error| self.annotated(dst_peer, annotation, &error))
    }

    // The failure of an action on a peer, with the name of this site, the peer and the action.
    fn annotated(&self, dst_peer: &str, annotation: &str, error: &anyhow::Error) -> anyhow::Error {
        anyhow!("{}->{}: {}: {}", self.name, dst_peer, annotation, error)
    }

    /// Logs a failure of an action on a peer, annotated with the name of this site, the peer and the action.
    pub fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) {
        repl_log_if(&GLOBAL_CONTEXT, self.annotated(dst_peer, annotation, &failure), &[]);
    }
}

#[cfg(test)]
#[path = "sr_state_tests.rs"]
mod sr_state_tests;
