use crate::{AppState, ObjectLayer, StorageInfo, admin_types, get_offline_disks};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use std::time::Duration;
use s3lite_rpc_client::cmd::PeerRESTClient;
use crate::notification::NotificationSys;
use crate::notification::notification_deps::NotificationDeps;
use crate::notification::peer_notification::offline_server_properties;

impl NotificationSys {
// StorageInfo returns disk information across all peers
    pub async fn storage_info(&self, ctx: &Ctx, obj_layer: &dyn ObjectLayer, metrics: bool) -> StorageInfo {
        let (deps, peer_ctx) = (self.deps, ctx.clone());
        let mut replies = self.gather_from_peers(move |client| {
            let ctx = peer_ctx.clone();
            Box::pin(async move {
                match client.local_storage_info(&ctx, metrics).await {
                    Ok(info) => info,
                    Err(_) => StorageInfo { disks: get_offline_disks(&client.host.string(), &deps.runtime.node.endpoints()), ..Default::default() },
                }
            })
        }).await;

        // Add local to this server.
        replies.push(obj_layer.local_storage_info(ctx, metrics).await);

        StorageInfo {
            backend: obj_layer.backend_info(),
            disks: replies.iter().flat_map(|reply| reply.disks.iter().cloned()).collect(),
            ..Default::default()
        }
    }

// ServerInfo - calls ServerInfo RPC call on all peers.
    pub async fn server_info(&self, ctx: &Ctx, metrics: bool) -> Vec<admin_types::ServerProperties> {
        let (deps, peer_ctx) = (self.deps, ctx.clone());
        self.gather_from_peers(move |client| {
            let ctx = peer_ctx.with_timeout(Duration::from_secs(10));
            Box::pin(async move {
                let info = match client.server_info(&ctx, metrics).await {
                    Ok(info) => info,
                    Err(_) => offline_server_properties(&deps.runtime.node.endpoints(), client.host.string()),
                };
                ctx.cancel();
                info
            })
        }).await
    }

// restClientFromHash will return a deterministic peerRESTClient based on s.
    // Will return nil if client is local.
    pub(crate) fn rest_client_from_hash(&self, text: &str) -> Option<Arc<PeerRESTClient>> {
        if self.peer_clients.is_empty() {
            return None;
        }
        let index = xxhash_rust::xxh64::xxh64(text.as_bytes(), 0) % (self.all_peer_clients.len() as u64);
        self.all_peer_clients[index as usize].clone()
    }

// GetPeerOnlineCount gets the count of online and offline nodes.
    pub(crate) fn get_peer_online_count(&self) -> (i32, i32) {
        let online_flags: Vec<bool> = std::thread::scope(|scope| {
            let probes: Vec<_> = self.peer_clients.iter().map(|client| scope.spawn(move || s3lite_rt::block_on(client.rest_client.health_check_fn()))).collect();
            probes.into_iter().map(|probe| probe.join().unwrap_or(false)).collect()
        });
        let online_peers = online_flags.iter().filter(|online| **online).count() as i32;
        // Self is always online.
        (1 + online_peers, online_flags.len() as i32 - online_peers)
    }
}

impl NotificationSys {
/// The notification system over the clients of the peers (`remote`: the peers of this node, `all`: every node of the
    /// cluster in the order of the endpoints, none for this node).
    pub fn new(remote: Vec<Arc<PeerRESTClient>>, all: Vec<Option<Arc<PeerRESTClient>>>, app: &'static AppState) -> NotificationSys {
        NotificationSys { peer_clients: remote, all_peer_clients: all, deps: NotificationDeps::of(app) }
    }
}
