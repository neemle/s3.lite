use s3lite_types::cmd::BucketStats;
use s3lite_types::cmd::BucketStatsMap;
use s3lite_service_core::cmd::ErasureServerPools;
use std::collections::HashMap;
use s3lite_service_core::cmd::NotificationSys;
use s3lite_types::domain::types::PeerError;
use s3lite_api_vocabulary::PeerLocks;
use s3lite_types::cmd::ReplicationQueueStats;
use s3lite_service_core::cmd::SRMetricsSummary;
use s3lite_service_core::cmd::current_replication_stats;
use s3lite_service_core::cmd::get_host_name;
use s3lite_service_core::cmd::internal_log_if;
use s3lite_service_core::cmd::log_peer_errors;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_service_core::cmd::with_n_peers;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;

impl NotificationSys {
    // GetLocks - makes GetLocks RPC call on all peers.
    pub async fn get_locks(&self, ctx: &Ctx, host: &str) -> Vec<Option<PeerLocks>> {
        let (mut locks_resp, errs) = self.collect_from_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), |client, ctx| {
            Box::pin(async move {
                let locks = client.get_locks(&ctx).await?;
                Ok(Some(PeerLocks { addr: client.host.string(), locks }))
            })
        }).await;
        log_peer_errors(ctx, &errs);
        locks_resp.push(Some(PeerLocks {
            addr: get_host_name(&self.app.rt, host),
            locks: self.app.infra.lock_server.dup_lock_map(),
        }));
        locks_resp
    }

    // LoadBucketMetadata - calls LoadBucketMetadata call on all peers
    pub async fn load_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str) {
        let bucket_name = bucket_name.to_string();
        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), move |client, ctx| {
            let bucket_name = bucket_name.clone();
            Box::pin(async move { client.load_bucket_metadata(&ctx, &bucket_name).await })
        }).await;
        log_peer_errors(ctx, &errs);
    }

    // DeleteBucketMetadata - calls DeleteBucketMetadata call on all peers
    pub async fn delete_bucket_metadata(&self, ctx: &Ctx, bucket_name: &str) {
        current_replication_stats(&self.app.repl).delete(bucket_name);
        self.app.buckets.bucket_metadata_sys.remove_entries(&[bucket_name.to_string()]);
        self.app.repl.bucket_target_sys.delete(bucket_name);
        self.app.notify.event_notifier.remove_notification(bucket_name);
        self.app.tele.bucket_conn_stats.delete(bucket_name);
        self.app.tele.bucket_http_stats.delete(bucket_name);
        self.app.infra.metacache().delete_bucket_cache(bucket_name).await;

        let bucket_name = bucket_name.to_string();
        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), move |client, ctx| {
            let bucket_name = bucket_name.clone();
            Box::pin(async move { client.delete_bucket_metadata(&ctx, &bucket_name).await })
        }).await;
        log_peer_errors(ctx, &errs);
    }

    // GetClusterAllBucketStats - returns bucket stats for all buckets from all remote peers.
    pub async fn get_cluster_all_bucket_stats(&self, ctx: &Ctx) -> Vec<BucketStatsMap> {
        let (mut replication_stats, errs) = self
            .collect_from_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), |client, ctx| Box::pin(async move { client.get_all_bucket_stats(&ctx).await }))
            .await;
        log_peer_errors(ctx, &errs);

        let replication_stats_list = current_replication_stats(&self.app.repl).get_all();
        let mut bucket_stats_map = BucketStatsMap {
            stats: HashMap::with_capacity(replication_stats_list.len()),
            timestamp: utc_now(),
        };
        for (bucket, bucket_replication_stats) in replication_stats_list.iter() {
            bucket_stats_map.stats.insert(bucket.clone(), BucketStats {
                replication_stats: bucket_replication_stats.clone(),
                proxy_stats: current_replication_stats(&self.app.repl).get_proxy_stats(bucket),
                ..Default::default()
            });
        }

        replication_stats.push(bucket_stats_map);
        replication_stats
    }

    // GetClusterBucketStats - calls GetClusterBucketStats call on all peers for a cluster statistics view.
    pub async fn get_cluster_bucket_stats(&self, ctx: &Ctx, bucket_name: &str) -> Vec<BucketStats> {
        let peer_bucket_name = bucket_name.to_string();
        let (mut bucket_stats, errs) = self.collect_from_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let bucket_name = peer_bucket_name.clone();
            Box::pin(async move { client.get_bucket_stats(&ctx, &bucket_name).await })
        }).await;
        log_peer_errors(ctx, &errs);
        if let Some(state) = self.app.repl.replication_stats.load_full() {
            bucket_stats.push(BucketStats {
                replication_stats: state.get_value(bucket_name),
                queue_stats: ReplicationQueueStats { nodes: vec![state.get_node_queue_stats(bucket_name)], ..Default::default() },
                proxy_stats: state.get_proxy_stats(bucket_name),
                ..Default::default()
            });
        }
        bucket_stats
    }

    // GetClusterSiteMetrics - calls GetClusterSiteMetrics call on all peers for a cluster statistics view.
    pub async fn get_cluster_site_metrics(&self, ctx: &Ctx) -> Vec<SRMetricsSummary> {
        let (mut site_stats, errs) = self
            .collect_from_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), |client, ctx| Box::pin(async move { client.get_sr_metrics(&ctx).await }))
            .await;
        log_peer_errors(ctx, &errs);
        site_stats.push(current_replication_stats(&self.app.repl).get_sr_metrics_for_node());
        site_stats
    }

    // ReloadPoolMeta reloads on disk updates on pool metadata
    pub async fn reload_pool_meta(&self, ctx: &Ctx) {
        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), |client, ctx| Box::pin(async move { client.reload_pool_meta(&ctx).await })).await;
        log_peer_errors(ctx, &errs);
    }

    // DeleteUploadID notifies all the s3.lite nodes to remove the
    // given uploadID from cache
    pub async fn delete_upload_id(&self, ctx: &Ctx, upload_id: &str) {
        let upload_id = upload_id.to_string();
        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), move |client, ctx| {
            let upload_id = upload_id.clone();
            Box::pin(async move { client.delete_upload_id(&ctx, &upload_id).await })
        }).await;
        log_peer_errors(ctx, &errs);
    }

    // StopRebalance notifies all s3.lite nodes to signal any ongoing rebalance
    // goroutine to stop.
    pub async fn stop_rebalance(&self, ctx: &Ctx) {
        let Some(obj_api) = self.app.infra.object_layer() else {
            internal_log_if(ctx, Some(&anyhow::Error::new(PeerError::ServerNotInitialized)), &[]);
            return;
        };

        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), |client, ctx| Box::pin(async move { client.stop_rebalance(&ctx).await })).await;
        log_peer_errors(ctx, &errs);

        // TODO(port): objAPI.(*erasureServerPools) type assertion; needs ObjectLayer::as_any
        if let Some(pools) = obj_api.as_any().downcast_ref::<ErasureServerPools>() {
            let _ = pools.stop_rebalance(); // Go ignores the returned error
        }
    }

    // LoadRebalanceMeta notifies all peers to load rebalance.bin from object layer.
    // Note: Only peers participating in rebalance operation, namely the first node
    // in each pool will load rebalance.bin.
    pub async fn load_rebalance_meta(&self, ctx: &Ctx, start_rebalance: bool) {
        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), move |client, ctx| Box::pin(async move { client.load_rebalance_meta(&ctx, start_rebalance).await })).await;
        log_peer_errors(ctx, &errs);
    }

    // LoadTransitionTierConfig notifies remote peers to load their remote tier
    // configs from config store.
    pub async fn load_transition_tier_config(&self, ctx: &Ctx) {
        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), |client, ctx| Box::pin(async move { client.load_transition_tier_config(&ctx).await })).await;
        log_peer_errors(ctx, &errs);
    }

    // GetCPUs - Get all CPU information.
    pub async fn get_cp_us(&self, ctx: &Ctx) -> Vec<admin_types::CPUs> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_cp_us(&ctx).await })).await
    }
}
