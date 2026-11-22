use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_api_vocabulary::DailyAllTierStats;
use std::sync::Mutex;
use s3lite_service_core::cmd::NotificationSys;
use anyhow::anyhow;
use s3lite_service_core::cmd::close_when_done;
use s3lite_service_core::prelude::default_vec;
use s3lite_service_core::cmd::peers_log_once_if;
use tokio::sync::mpsc;
use s3lite_admin_types as admin_types;
use s3lite_kernel::pkg::sync::errgroup;
use s3lite_ctx::Ctx;

impl NotificationSys {

    // GetLastDayTierStats fetches per-tier stats of the last 24hrs from all peers
    pub async fn get_last_day_tier_stats(&self, ctx: &Ctx) -> DailyAllTierStats {
        let peer_ctx = ctx.clone();
        let replies = self.gather_from_peers(move |client| {
            let ctx = peer_ctx.clone();
            Box::pin(async move { Some(client.get_last_day_tier_stats(&ctx).await) })
        }).await;
        let mut merged = self.app.ilm.transition_state.read().as_ref().unwrap().get_daily_all_tier_stats();
        for (index, reply) in replies.into_iter().enumerate() {
            match reply {
                None => {}
                Some(Ok(stats)) => merged.merge(&stats),
                Some(Err(error)) => peers_log_once_if(ctx, Some(&anyhow!("failed to fetch last day tier stats: {error}")), &self.peer_clients[index].host.string(), &[]),
            }
        }
        merged
    }

    // GetReplicationMRF - Get replication MRF from all peers.
    pub async fn get_replication_mrf(&self, ctx: &Ctx, bucket: &str, node: &str) -> mpsc::Receiver<admin_types::ReplicationMRF> {
        let group = errgroup::with_n_errs(self.peer_clients.len());
        let peer_channels: Arc<Mutex<Vec<Option<mpsc::Receiver<admin_types::ReplicationMRF>>>>> = Arc::new(Mutex::new(default_vec(self.peer_clients.len())));
        for (index, client) in self.peer_clients.iter().enumerate() {
            if client.host.string() != node && node != "all" {
                continue;
            }
            let (client, call_ctx, peer_bucket, peer_channels) = (client.clone(), ctx.clone(), bucket.to_string(), peer_channels.clone());
            group.go(async move {
                let channel = client.get_replication_mrf(&call_ctx, &peer_bucket).await?;
                peer_channels.lock().unwrap()[index] = Some(channel);
                Ok(())
            }, index);
        }
        let errs = group.wait().await;
        let peer_channels = std::mem::take(&mut *peer_channels.lock().unwrap());

        let (sender, receiver) = mpsc::channel::<admin_types::ReplicationMRF>(4000);
        let mut forwarders = self.forward_peer_streams(ctx, peer_channels, &errs, &sender);
        forwarders.spawn(local_replication_mrf(self.app, ctx.clone(), bucket.to_string(), node.to_string(), sender.clone()));
        close_when_done(forwarders, sender);
        receiver
    }
}

/// Sends the replication MRF of this node, when the node filter asks for it.
async fn local_replication_mrf(app: &'static AppState, ctx: Ctx, bucket: String, node: String, sender: mpsc::Sender<admin_types::ReplicationMRF>) {
    if node != "all" && node != app.rt.local_node_name.read().as_str() {
        return;
    }
    let Ok(mut mrf) = app.repl.replication_pool.get_value().await.unwrap().get_mrf(&ctx, &bucket).await else {
        return;
    };
    while let Some(entry) = mrf.recv().await {
        tokio::select! {
            _ = ctx.cancelled() => {
                return;
            }
            _ = sender.send(entry) => {}
        }
    }
}
