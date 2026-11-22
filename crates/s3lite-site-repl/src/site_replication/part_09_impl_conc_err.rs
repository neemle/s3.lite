use crate::SrConfigError::MissingConfig;
use anyhow::Result;
use crate::SiteReplicationSys;
use crate::SrState;
use anyhow::anyhow;
use s3lite_service_core::cmd::repl_log_if;
use std::collections::HashMap;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3_client;
use futures::future::BoxFuture;

pub type SelfActionFn<'a> = Box<dyn Fn() -> BoxFuture<'a, Result<()>> + Send + Sync + 'a>;
pub type PeerActionFn<'a> = Box<dyn Fn(String, admin_types::PeerInfo) -> BoxFuture<'a, Result<()>> + Send + Sync + 'a>;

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
        match error {
            Ok(()) => Ok(()),
            Err(error) => Err(anyhow!("{}->{}: {}: {}", self.name, dst_peer, annotation, error)),
        }
    }

    /// Logs a failure of an action on a peer, annotated with the name of this site, the peer and the action.
    pub fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) {
        if let Err(annotated) = self.annotate_peer_err(dst_peer, annotation, Err(failure)) {
            repl_log_if(&GLOBAL_CONTEXT, annotated, &[]);
        }
    }
}

impl SiteReplicationSys {
    pub fn site_name(&self) -> String {
        let _g = self.r_lock();
        self.state.read().name.clone()
    }

    pub fn annotate_err(&self, annotation: &str, error: Result<()>) -> Result<()> {
        match error {
            Ok(()) => Ok(()),
            Err(error) => Err(anyhow!("{}: {}: {}", self.site_name(), annotation, error)),
        }
    }

    pub fn annotate_peer_err(&self, dst_peer: &str, annotation: &str, error: Result<()>) -> Result<()> {
        match error {
            Ok(()) => Ok(()),
            Err(error) => Err(anyhow!("{}->{}: {}: {}", self.site_name(), dst_peer, annotation, error)),
        }
    }

    /// Logs a failure of an action on a peer, annotated with the name of this site, the peer and the action.
    pub fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) {
        if let Err(annotated) = self.annotate_peer_err(dst_peer, annotation, Err(failure)) {
            repl_log_if(&GLOBAL_CONTEXT, annotated, &[]);
        }
    }

    /// isEnabled returns true if site replication is enabled
    pub fn is_enabled(&self) -> bool {
        let _g = self.r_lock();
        *self.enabled.read()
    }
}

/// Logs the failure of a heal step as `<what> : <error>`.
pub fn log_heal_failure(result: Result<()>, what: &str) {
    if let Err(error) = result {
        repl_log_if(&GLOBAL_CONTEXT, anyhow!("{what} : {error}"), &[]);
    }
}

// Site replication failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SrConfigError {
    #[error("unable to find site replication configuration")]
    MissingConfig,
}
