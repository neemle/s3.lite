//! The restore capability of the cluster as the lifecycle workers ask for it: the peers come from the notification system, the gate
//! (`RestoreCapabilityGate`, in `s3lite-rpc-client`) decides.
#![warn(unused_must_use)]
use crate::cmd::{IlmState, NotifyState, RestoreCapabilityPeer, RestorePeerClient};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::cmd::PeerRESTClient;
use std::sync::Arc;

pub fn notification_restore_peers(notify: &NotifyState) -> Vec<Arc<dyn RestoreCapabilityPeer>> {
    let Some(sys) = notify.notification_sys.as_ref() else { return Vec::new() };
    restore_peers_from_clients(sys.peer_clients())
}

fn restore_peers_from_clients(clients: &[Arc<PeerRESTClient>]) -> Vec<Arc<dyn RestoreCapabilityPeer>> {
    clients.iter().map(|client| Arc::new(RestorePeerClient { peer_rest_client: client.clone() }) as Arc<dyn RestoreCapabilityPeer>).collect()
}

// nativeRestoreAvailable returns an error that wraps
// errNativeRestoreUnavailable, and says why, unless every other server of
// the cluster supports native restore.
pub async fn native_restore_available(ilm: &IlmState, notify: &NotifyState, ctx: &Ctx) -> Result<()> {
    ilm.restore_capability.check(notification_restore_peers(notify), ctx).await
}

#[cfg(test)]
#[path = "cmd_restore_capability_tests.rs"]
mod cmd_restore_capability_tests;

