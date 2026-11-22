use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use std::time::Duration;
use s3lite_types::cmd::EndpointServerPools;
use s3lite_service_core::cmd::NotificationSys;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_types::cmd::StorageInfo;
use s3lite_metrics_types::get_offline_disks;
use s3lite_rpc_client::cmd::new_peer_rest_clients;
use s3lite_service_core::cmd::rpc_host_of;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;

impl NotificationSys {
    // StorageInfo returns disk information across all peers
    pub async fn storage_info(&self, ctx: &Ctx, obj_layer: &dyn ObjectLayer, metrics: bool) -> StorageInfo {
        let (app, peer_ctx) = (self.app, ctx.clone());
        let mut replies = self.gather_from_peers(move |client| {
            let ctx = peer_ctx.clone();
            Box::pin(async move {
                match client.local_storage_info(&ctx, metrics).await {
                    Ok(info) => info,
                    Err(_) => StorageInfo { disks: get_offline_disks(&client.host.string(), &app.rt.endpoints.read()), ..Default::default() },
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
        let (app, peer_ctx) = (self.app, ctx.clone());
        self.gather_from_peers(move |client| {
            let ctx = peer_ctx.with_timeout(Duration::from_secs(10));
            Box::pin(async move {
                let info = match client.server_info(&ctx, metrics).await {
                    Ok(info) => info,
                    Err(_) => offline_server_properties(app, client.host.string()),
                };
                ctx.cancel();
                info
            })
        }).await
    }

    // restClientFromHash will return a deterministic peerRESTClient based on s.
    // Will return nil if client is local.
    pub fn rest_client_from_hash(&self, text: &str) -> Option<Arc<PeerRESTClient>> {
        if self.peer_clients.is_empty() {
            return None;
        }
        let index = xxhash_rust::xxh64::xxh64(text.as_bytes(), 0) % (self.all_peer_clients.len() as u64);
        self.all_peer_clients[index as usize].clone()
    }

    // GetPeerOnlineCount gets the count of online and offline nodes.
    pub fn get_peer_online_count(&self) -> (i32, i32) {
        let online_flags: Vec<bool> = std::thread::scope(|scope| {
            let probes: Vec<_> = self.peer_clients.iter().map(|client| scope.spawn(move || s3lite_rt::block_on(client.rest_client.health_check_fn()))).collect();
            probes.into_iter().map(|probe| probe.join().unwrap_or(false)).collect()
        });
        let online_peers = online_flags.iter().filter(|online| **online).count() as i32;
        // Self is always online.
        (1 + online_peers, online_flags.len() as i32 - online_peers)
    }
}

/// What a peer that does not answer reports about itself: it is offline, and so are its drives.
fn offline_server_properties(app: &AppState, endpoint: String) -> admin_types::ServerProperties {
    admin_types::ServerProperties {
        disks: get_offline_disks(&endpoint, &app.rt.endpoints.read()),
        endpoint,
        state: admin_types::ITEM_OFFLINE.to_string(),
        ..Default::default()
    }
}

impl NotificationSys {
    /// The notification system over the clients of the peers (`remote`: the peers of this node, `all`: every node of the
    /// cluster in the order of the endpoints, none for this node).
    pub fn new(remote: Vec<Arc<PeerRESTClient>>, all: Vec<Option<Arc<PeerRESTClient>>>, app: &'static AppState) -> NotificationSys {
        NotificationSys { peer_clients: remote, all_peer_clients: all, app }
    }
}

// NewNotificationSys - creates new notification system object.
pub fn new_notification_sys(endpoints: EndpointServerPools, app: &'static AppState) -> NotificationSys {
    let (remote, all) = new_peer_rest_clients(&endpoints, rpc_host_of(app));
    NotificationSys::new(remote, all, app)
}
