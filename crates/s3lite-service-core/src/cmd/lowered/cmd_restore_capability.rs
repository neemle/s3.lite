//! Items lowered out of `cmd/restore_capability` so that the crates form a DAG (services split, phase A).

use crate::cmd::NotifyState;
use std::sync::Arc;
use s3lite_rpc_client::cmd::PeerRESTClient;
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;

// restoreCapabilityPeer is another server of the cluster.
#[async_trait]
pub trait RestoreCapabilityPeer: Send + Sync {
    // restoreServer names the server, for messages; empty when unknown.
    fn restore_server(&self) -> String;
    // restoreConnection identifies the current connection to the server; it
    // changes when the server reconnects, as a restarted one does. ok is
    // false when the server is not connected.
    fn restore_connection(&self) -> (String, bool);
    async fn restore_capability(&self, ctx: &Ctx) -> Result<String>;
}

pub struct RestorePeerClient {
    pub peer_rest_client: Arc<PeerRESTClient>,
}

pub fn notification_restore_peers(notify: &NotifyState) -> Vec<Arc<dyn RestoreCapabilityPeer>> {
    let Some(sys) = notify.notification_sys.as_ref() else { return Vec::new() };
    sys.peer_clients.iter().map(|client| Arc::new(RestorePeerClient { peer_rest_client: client.clone() }) as Arc<dyn RestoreCapabilityPeer>).collect()
}
