use crate::prelude::{Error, Result, default_vec};
use s3lite_ilm::{IlmSlots, PeerRESTClientRoot};
use crate::{
    DailyAllTierStats, GLOBAL_CONTEXT, MetricV2, NotificationPeerErr, ServiceFreeze,
    ServiceUnFreeze, SpeedTestOpts, SpeedTestResult, admin_types, close_when_done,
    forward_channel, netperf, peers_log_once_if, self_speed_test,
};
use std::sync::{Arc, Mutex};
use std::collections::HashMap;
use anyhow::anyhow;
use crate::pkg::sync::errgroup;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use crate::internal::bucket::bandwidth;
use std::time::Duration;
use s3lite_rpc_client::cmd::PeerRESTClient;
use crate::notification::NotificationSys;
use crate::notification::peer_notification::{local_drive_speed_test, local_replication_mrf, log_peer_errors, node_url, open_peer_stream, peer_drive_speed_test, peer_log_ctx, speed_test_failure, with_n_peers};

impl NotificationSys {
// GetBandwidthReports - gets the bandwidth report from all nodes including self.
    pub async fn get_bandwidth_reports(&self, ctx: &Ctx, buckets: &[String]) -> bandwidth::BucketBandwidthReport {
        let peer_buckets = buckets.to_vec();
        let (mut reports, errs) = self.collect_from_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let buckets = peer_buckets.clone();
            Box::pin(async move { Ok(Some(client.monitor_bandwidth(&ctx, buckets).await?)) })
        }).await;
        log_peer_errors(ctx, &errs);
        reports.push(Some(self.deps.replication.bucket_monitor.get_report(&bandwidth::select_buckets(buckets.to_vec()))));

        let mut consolidated_report = bandwidth::BucketBandwidthReport {
            bucket_stats: HashMap::new(),
            ..Default::default()
        };
        for report in reports.iter().flatten() {
            for (bucket, details) in report.bucket_stats.iter() {
                let consolidated = consolidated_report.bucket_stats.entry(bucket.clone()).or_insert_with(|| bandwidth::Details {
                    limit_in_bytes_per_second: details.limit_in_bytes_per_second,
                    ..Default::default()
                });
                consolidated.current_bandwidth_in_bytes_per_second += details.current_bandwidth_in_bytes_per_second;
            }
        }
        consolidated_report
    }

/// Logs why a peer's call failed; `index` is the slot of the peer.
    pub(crate) fn log_peer_failure(&self, ctx: &Ctx, index: usize, error: &Error) {
        let peer = &self.peer_clients[index];
        peers_log_once_if(&peer_log_ctx(ctx, "peerAddress", &peer.host.string()), Some(error), &peer.host.string(), &[]);
    }

/// Forwards the streams of the peers whose call succeeded (`errs` has one slot per peer) to `sender`; the peers that
    /// failed are logged. The forwarders run until their peer ends its stream.
    pub(crate) fn forward_peer_streams<Item: Send + 'static>(&self, ctx: &Ctx, mut peer_channels: Vec<Option<mpsc::Receiver<Item>>>, errs: &[Option<Error>], sender: &mpsc::Sender<Item>) -> tokio::task::JoinSet<()> {
        let mut forwarders = tokio::task::JoinSet::new();
        for (index, error) in errs.iter().enumerate() {
            if let Some(error) = error {
                self.log_peer_failure(ctx, index, error);
                continue;
            }
            // no channel: the peer was skipped by a node filter
            let Some(peer_channel) = peer_channels[index].take() else {
                continue;
            };
            forwarders.spawn(forward_channel(ctx.clone(), peer_channel, sender.clone()));
        }
        forwarders
    }

/// Merges the streams of the peers whose call succeeded (`errs` has one slot per peer) into one stream.
    pub fn collect_peer_metrics(&self, ctx: &Ctx, peer_channels: Vec<Option<mpsc::Receiver<MetricV2>>>, errs: &[Option<Error>]) -> mpsc::Receiver<MetricV2> {
        let (sender, receiver) = mpsc::channel::<MetricV2>(1);
        let forwarders = self.forward_peer_streams(ctx, peer_channels, errs, &sender);
        close_when_done(forwarders, sender);
        receiver
    }

/// Streams the metrics that `call` opens on every peer.
    pub(crate) async fn stream_peer_metrics<Call>(&self, ctx: &Ctx, call: Call) -> Option<mpsc::Receiver<MetricV2>>
    where
        Call: Fn(Arc<PeerRESTClient>, Ctx) -> futures::future::BoxFuture<'static, Result<mpsc::Receiver<MetricV2>>> + Send + Sync + 'static,
    {
        // TODO(port): `if sys == nil { return nil }` -- &self cannot be nil
        let group = errgroup::with_n_errs(self.peer_clients.len());
        let peer_channels: Arc<Mutex<Vec<Option<mpsc::Receiver<MetricV2>>>>> = Arc::new(Mutex::new(default_vec(self.peer_clients.len())));
        let call = Arc::new(call);
        for (index, client) in self.peer_clients.iter().enumerate() {
            group.spawn(open_peer_stream(client.clone(), call.clone(), ctx.clone(), peer_channels.clone(), index), index);
        }
        let errs = group.wait().await;
        let peer_channels = std::mem::take(&mut *peer_channels.lock().unwrap());
        Some(self.collect_peer_metrics(ctx, peer_channels, &errs))
    }

// GetBucketMetrics - gets the cluster level bucket metrics from all nodes excluding self.
    pub async fn get_bucket_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        self.stream_peer_metrics(ctx, |client, ctx| Box::pin(async move { client.get_peer_bucket_metrics(&ctx).await })).await
    }

// GetClusterMetrics - gets the cluster metrics from all nodes excluding self.
    pub async fn get_cluster_metrics(&self, ctx: &Ctx) -> Option<mpsc::Receiver<MetricV2>> {
        self.stream_peer_metrics(ctx, |client, ctx| Box::pin(async move { client.get_peer_metrics(&ctx).await })).await
    }

// ServiceFreeze freezes all S3 API calls when 'freeze' is true,
    // 'freeze' is 'false' would resume all S3 API calls again.
    // NOTE: once a tenant is frozen either two things needs to
    // happen before resuming normal operations.
    //   - Server needs to be restarted through the admin API
    //   - 'freeze' should be set to 'false' for this call
    //     to resume normal operations.
    pub async fn service_freeze(&self, _ctx: &Ctx, freeze: bool) -> Vec<NotificationPeerErr> {
        let service_sig = if freeze { ServiceFreeze } else { ServiceUnFreeze };
        let nerrs = self.call_peers(&GLOBAL_CONTEXT, with_n_peers(self.peer_clients.len()), move |client, _| Box::pin(async move { client.signal_service(service_sig, "", false, None).await })).await;
        if freeze {
            self.deps.process_life.freeze_services();
        } else {
            self.deps.process_life.unfreeze_services();
        }
        nerrs
    }

/// The scheme the nodes of the cluster speak.
    pub(super) fn node_scheme(&self) -> &'static str {
        if self.deps.runtime.node.is_tls() { "https" } else { "http" }
    }

// Netperf - perform mesh style network throughput test
    pub async fn netperf(&self, ctx: &Ctx, duration: Duration) -> Vec<admin_types::NetperfNodeResult> {
        if self.all_peer_clients.is_empty() {
            // For single node erasure setup.
            return Vec::new();
        }
        let (scheme, deps, peer_ctx) = (self.node_scheme(), self.deps, ctx.clone());
        let peers = self.gather_from_peers(move |client| {
            let ctx = peer_ctx.clone();
            Box::pin(async move {
                let mut result = client.netperf(&ctx, duration).await.unwrap_or_else(|error| admin_types::NetperfNodeResult { error: error.to_string(), ..Default::default() });
                result.endpoint = node_url(scheme, client.host.string());
                result
            })
        });
        let local = async {
            let mut result = netperf(deps.process, ctx, duration).await;
            result.endpoint = node_url(scheme, deps.runtime.node.local_node_name());
            result
        };
        let (mut results, local) = tokio::join!(peers, local);
        results.push(local);
        results
    }

// SpeedTest run GET/PUT tests at input concurrency for requested object size,
    // optionally you can extend the tests longer with time.Duration.
    pub async fn speed_test(&self, ctx: &Ctx, sopts: SpeedTestOpts) -> Vec<SpeedTestResult> {
        let (scheme, deps, peer_ctx, peer_options) = (self.node_scheme(), self.deps, ctx.clone(), sopts.clone());
        let peers = self.gather_from_peers(move |client| {
            let (ctx, options) = (peer_ctx.clone(), peer_options.clone());
            Box::pin(async move {
                let mut result = client.speed_test(&ctx, options).await.unwrap_or_else(speed_test_failure);
                result.endpoint = node_url(scheme, client.host.string());
                result
            })
        });
        let local = async {
            let mut result = self_speed_test(deps.process, ctx, sopts).await.unwrap_or_else(speed_test_failure);
            result.endpoint = node_url(scheme, deps.runtime.node.local_node_name());
            result
        };
        let (mut results, local) = tokio::join!(peers, local);
        results.push(local);
        results
    }

// DriveSpeedTest - Drive performance information
    pub async fn drive_speed_test(&self, ctx: &Ctx, options: admin_types::DriveSpeedTestOpts) -> mpsc::Receiver<admin_types::DriveSpeedTestResult> {
        let (sender, receiver) = mpsc::channel::<admin_types::DriveSpeedTestResult>(1);
        let mut tests = tokio::task::JoinSet::new();
        for client in self.peer_clients.iter() {
            tests.spawn(peer_drive_speed_test(client.clone(), ctx.clone(), options.clone(), sender.clone()));
        }
        tests.spawn(local_drive_speed_test(self.deps.process, ctx.clone(), options, sender.clone()));
        close_when_done(tests, sender);
        receiver
    }

// ReloadSiteReplicationConfig - tells all peer s3.lite nodes to reload the
    // site-replication configuration.
    pub async fn reload_site_replication_config(&self, ctx: &Ctx) -> Vec<Option<Error>> {
        let peer_ctx = ctx.clone();
        let mut errs = self.gather_from_peers(move |client| {
            let ctx = peer_ctx.clone();
            Box::pin(async move { client.reload_site_replication_config(&ctx).await.err() })
        }).await;
        // this node
        errs.push(None);
        errs
    }
}

impl NotificationSys {
// GetLastDayTierStats fetches per-tier stats of the last 24hrs from all peers
    pub async fn get_last_day_tier_stats(&self, ctx: &Ctx) -> DailyAllTierStats {
        let peer_ctx = ctx.clone();
        let replies = self.gather_from_peers(move |client| {
            let ctx = peer_ctx.clone();
            Box::pin(async move { Some(client.get_last_day_tier_stats(&ctx).await) })
        }).await;
        let mut merged = self.deps.lifecycle_services.transition_state_now().unwrap().get_daily_all_tier_stats();
        // A peer whose query never ended with a reply (its task was lost) has none to merge.
        for (index, reply) in replies.into_iter().enumerate().filter_map(|(index, reply)| reply.map(|reply| (index, reply))) {
            match reply {
                Ok(stats) => merged.merge(&stats),
                Err(error) => peers_log_once_if(ctx, Some(&anyhow!("failed to fetch last day tier stats: {error}")), &self.peer_clients[index].host.string(), &[]),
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
            group.spawn(async move {
                let channel = client.get_replication_mrf(&call_ctx, &peer_bucket).await?;
                peer_channels.lock().unwrap()[index] = Some(channel);
                Ok(())
            }, index);
        }
        let errs = group.wait().await;
        let peer_channels = std::mem::take(&mut *peer_channels.lock().unwrap());

        let (sender, receiver) = mpsc::channel::<admin_types::ReplicationMRF>(4000);
        let mut forwarders = self.forward_peer_streams(ctx, peer_channels, &errs, &sender);
        forwarders.spawn(local_replication_mrf(&self.deps.replication, self.deps.runtime, ctx.clone(), bucket.to_string(), node.to_string(), sender.clone()));
        close_when_done(forwarders, sender);
        receiver
    }
}
