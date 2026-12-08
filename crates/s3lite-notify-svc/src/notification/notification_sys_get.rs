use s3lite_ilm::PeerRESTClientRoot;
use std::sync::{Arc, Mutex};
use crate::{
    BucketStats, BucketStatsMap, CollectMetricsOpts, GLOBAL_CONTEXT, MetricV2, PeerError,
    PeerLocks, RealtimeMetrics, ReplicationQueueStats, SRMetricsSummary, admin_types,
    current_replication_stats, get_host_name, internal_log_if, peers_log_once_if, utc_now,
};
use crate::prelude::{Error, default_vec};
use std::collections::HashMap;
use crate::pkg::sync::errgroup;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use s3lite_rpc_client::cmd::PeerRESTClient;
use crate::notification::NotificationSys;
use crate::notification::peer_notification::{log_peer_errors, peer_log_ctx, with_n_peers};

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
            addr: get_host_name(self.deps.runtime, host),
            locks: self.deps.infrastructure.lock_server.dup_lock_map(),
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
        current_replication_stats(&self.deps.replication).delete(bucket_name);
        self.deps.bucket_systems.bucket_metadata_sys.remove_entries(&[bucket_name.to_string()]);
        self.deps.replication.bucket_target_sys.delete(bucket_name);
        self.deps.notifications.event_notifier.remove_notification(bucket_name);
        self.deps.telemetry.bucket_conn_stats.delete(bucket_name);
        self.deps.telemetry.bucket_http_stats.delete(bucket_name);
        self.deps.infrastructure.metacache().delete_bucket_cache(bucket_name).await;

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

        let replication_stats_list = current_replication_stats(&self.deps.replication).get_all();
        let mut bucket_stats_map = BucketStatsMap {
            stats: HashMap::with_capacity(replication_stats_list.len()),
            timestamp: utc_now(),
        };
        for (bucket, bucket_replication_stats) in replication_stats_list.iter() {
            bucket_stats_map.stats.insert(bucket.clone(), BucketStats {
                replication_stats: bucket_replication_stats.clone(),
                proxy_stats: current_replication_stats(&self.deps.replication).get_proxy_stats(bucket),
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
        if let Some(state) = self.deps.replication.replication_stats.clone() {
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
        site_stats.push(current_replication_stats(&self.deps.replication).get_sr_metrics_for_node());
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
        let Some(_obj_api) = self.deps.infrastructure.object_layer() else {
            internal_log_if(ctx, Some(&anyhow::Error::new(PeerError::ServerNotInitialized)), &[]);
            return;
        };

        let errs = self.call_peers(ctx, with_n_peers(self.peer_clients.len()), |client, ctx| Box::pin(async move { client.stop_rebalance(&ctx).await })).await;
        log_peer_errors(ctx, &errs);

        if let Some(pools) = self.deps.infrastructure.pools.clone() {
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

impl NotificationSys {
// GetNetInfo - Network information
    pub async fn get_net_info(&self, ctx: &Ctx) -> Vec<admin_types::NetInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_net_info(&ctx).await })).await
    }

// GetPartitions - Disk partition information
    pub async fn get_partitions(&self, ctx: &Ctx) -> Vec<admin_types::Partitions> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_partitions(&ctx).await })).await
    }

// GetOSInfo - Get operating system's information
    pub async fn get_os_info(&self, ctx: &Ctx) -> Vec<admin_types::OSInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_os_info(&ctx).await })).await
    }

// getMetrics - Get metrics from all peers.
    pub async fn get_metrics(&self, ctx: &Ctx, metric_type: admin_types::MetricType, options: CollectMetricsOpts) -> Vec<RealtimeMetrics> {
        let reply: Arc<Mutex<Vec<RealtimeMetrics>>> = Arc::new(Mutex::new(default_vec(self.peer_clients.len())));

        let group = errgroup::with_n_errs(self.peer_clients.len());
        for (index, client) in self.peer_clients.iter().enumerate() {
            let host = client.host.string();
            if !options.hosts.is_empty()
                && !options.hosts.contains(&host) {
                    continue;
                }

            let (client, ctx2, reply2, opts2) = (client.clone(), ctx.clone(), reply.clone(), options.clone());
            group.spawn(async move {
                let info = client.get_metrics(&ctx2, metric_type, opts2).await?;
                reply2.lock().unwrap()[index] = info;
                Ok(())
            }, index);
        }

        for (index, error) in group.wait().await.iter().enumerate() {
            if let Some(error) = error {
                reply.lock().unwrap()[index].realtime_metrics.errors = vec![format!("{}: {} (rpc)", self.peer_clients[index].string(), error)];
            }
        }
        
        std::mem::take(&mut *reply.lock().unwrap())
    }

// GetResourceMetrics - gets the resource metrics from all nodes excluding self.
    pub async fn get_resource_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        self.stream_peer_metrics(ctx, |client, ctx| Box::pin(async move { client.get_resource_metrics(&ctx).await })).await
    }

// GetSysConfig - Get information about system config
    // (only the config that are of concern to s3.lite)
    pub async fn get_sys_config(&self, ctx: &Ctx) -> Vec<admin_types::SysConfig> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_sys_config(&ctx).await })).await
    }

// GetSysServices - Get information about system services
    // (only the services that are of concern to s3.lite)
    pub async fn get_sys_services(&self, ctx: &Ctx) -> Vec<admin_types::SysServices> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_se_linux_info(&ctx).await })).await
    }

pub(crate) fn add_node_err(&self, node_info: &mut dyn admin_types::NodeInfo, peer_client: &Arc<PeerRESTClient>, err: &Error) {
        let address = peer_client.host.string();
        let ctx = peer_log_ctx(&GLOBAL_CONTEXT, "remotePeer", &address);
        peers_log_once_if(&ctx, Some(err), &("add-node-err-".to_string() + &address), &[]);
        node_info.set_addr(&address);
        node_info.set_error(&err.to_string());
    }

// GetSysErrors - Memory information
    pub async fn get_sys_errors(&self, ctx: &Ctx) -> Vec<admin_types::SysErrors> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_sys_errors(&ctx).await })).await
    }

// GetMemInfo - Memory information
    pub async fn get_mem_info(&self, ctx: &Ctx) -> Vec<admin_types::MemInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_mem_info(&ctx).await })).await
    }

// GetProcInfo - Process information
    pub async fn get_proc_info(&self, ctx: &Ctx) -> Vec<admin_types::ProcInfo> {
        self.query_nodes(ctx, |client, ctx| Box::pin(async move { client.get_proc_info(&ctx).await })).await
    }
}
