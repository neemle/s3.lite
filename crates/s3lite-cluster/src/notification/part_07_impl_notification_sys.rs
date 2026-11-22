use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use std::time::Duration;
use anyhow::Error;
use std::collections::HashMap;
use s3lite_api_vocabulary::MetricV2;
use std::sync::Mutex;
use s3lite_service_core::cmd::NotificationPeerErr;
use s3lite_service_core::cmd::NotificationSys;
use s3lite_rpc_client::cmd::PeerRESTClient;
use anyhow::Result;
use s3lite_service_core::cmd::ServiceSignal::ServiceFreeze;
use s3lite_service_core::cmd::ServiceSignal::ServiceUnFreeze;
use s3lite_metrics::SpeedTestOpts;
use s3lite_metrics::SpeedTestResult;
use s3lite_service_core::cmd::close_when_done;
use s3lite_service_core::prelude::default_vec;
use s3lite_metrics::drive_speed_test;
use s3lite_service_core::cmd::forward_channel;
use s3lite_service_core::cmd::log_peer_errors;
use s3lite_site_repl::netperf;
use s3lite_service_core::cmd::peer_log_ctx;
use s3lite_service_core::cmd::peers_log_once_if;
use s3lite_metrics::self_speed_test;
use s3lite_service_core::cmd::with_n_peers;
use tokio::sync::mpsc;
use s3lite_kernel::internal::bucket::bandwidth;
use s3lite_admin_types as admin_types;
use s3lite_kernel::pkg::sync::errgroup;
use s3lite_ctx::Ctx;
use s3lite_urlkit as url;

/// The URL of a node: the scheme the cluster speaks and the host.
fn node_url(scheme: &str, host: String) -> String {
    url::URL { scheme: scheme.to_string(), host, ..Default::default() }.string()
}

/// The result of a speed test that could not run: it carries why.
fn speed_test_failure(error: Error) -> SpeedTestResult {
    SpeedTestResult { error: error.to_string(), ..Default::default() }
}

/// Opens the stream that `call` opens on one peer, and keeps its channel at the index of the peer.
async fn open_peer_stream<Call>(client: Arc<PeerRESTClient>, call: Arc<Call>, ctx: Ctx, peer_channels: Arc<Mutex<Vec<Option<mpsc::Receiver<MetricV2>>>>>, index: usize) -> Result<()>
where
    Call: Fn(Arc<PeerRESTClient>, Ctx) -> futures::future::BoxFuture<'static, Result<mpsc::Receiver<MetricV2>>>,
{
    let channel = call(client, ctx).await?;
    peer_channels.lock().unwrap()[index] = Some(channel);
    Ok(())
}

impl NotificationSys {
    // GetBandwidthReports - gets the bandwidth report from all nodes including self.
    pub async fn get_bandwidth_reports(&self, ctx: &Ctx, buckets: &[String]) -> bandwidth::BucketBandwidthReport {
        let peer_buckets = buckets.to_vec();
        let (mut reports, errs) = self.collect_from_peers(ctx, with_n_peers(self.peer_clients.len()).with_retries(1), move |client, ctx| {
            let buckets = peer_buckets.clone();
            Box::pin(async move { Ok(Some(client.monitor_bandwidth(&ctx, buckets).await?)) })
        }).await;
        log_peer_errors(ctx, &errs);
        reports.push(Some(self.app.repl.bucket_monitor.get_report(&bandwidth::select_buckets(buckets.to_vec()))));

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
    pub fn log_peer_failure(&self, ctx: &Ctx, index: usize, error: &Error) {
        let peer = &self.peer_clients[index];
        peers_log_once_if(&peer_log_ctx(ctx, "peerAddress", &peer.host.string()), Some(error), &peer.host.string(), &[]);
    }

    /// Forwards the streams of the peers whose call succeeded (`errs` has one slot per peer) to `sender`; the peers that
    /// failed are logged. The forwarders run until their peer ends its stream.
    pub fn forward_peer_streams<Item: Send + 'static>(&self, ctx: &Ctx, mut peer_channels: Vec<Option<mpsc::Receiver<Item>>>, errs: &[Option<Error>], sender: &mpsc::Sender<Item>) -> tokio::task::JoinSet<()> {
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
    pub async fn stream_peer_metrics<Call>(&self, ctx: &Ctx, call: Call) -> Option<mpsc::Receiver<MetricV2>>
    where
        Call: Fn(Arc<PeerRESTClient>, Ctx) -> futures::future::BoxFuture<'static, Result<mpsc::Receiver<MetricV2>>> + Send + Sync + 'static,
    {
        // TODO(port): `if sys == nil { return nil }` -- &self cannot be nil
        let group = errgroup::with_n_errs(self.peer_clients.len());
        let peer_channels: Arc<Mutex<Vec<Option<mpsc::Receiver<MetricV2>>>>> = Arc::new(Mutex::new(default_vec(self.peer_clients.len())));
        let call = Arc::new(call);
        for (index, client) in self.peer_clients.iter().enumerate() {
            group.go(open_peer_stream(client.clone(), call.clone(), ctx.clone(), peer_channels.clone(), index), index);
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
            self.app.life.freeze_services();
        } else {
            self.app.life.unfreeze_services();
        }
        nerrs
    }

    /// The scheme the nodes of the cluster speak.
    fn node_scheme(&self) -> &'static str {
        if self.app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst) { "https" } else { "http" }
    }

    // Netperf - perform mesh style network throughput test
    pub async fn netperf(&self, ctx: &Ctx, duration: Duration) -> Vec<admin_types::NetperfNodeResult> {
        if self.all_peer_clients.is_empty() {
            // For single node erasure setup.
            return Vec::new();
        }
        let (scheme, app, peer_ctx) = (self.node_scheme(), self.app, ctx.clone());
        let peers = self.gather_from_peers(move |client| {
            let ctx = peer_ctx.clone();
            Box::pin(async move {
                let mut result = client.netperf(&ctx, duration).await.unwrap_or_else(|error| admin_types::NetperfNodeResult { error: error.to_string(), ..Default::default() });
                result.endpoint = node_url(scheme, client.host.string());
                result
            })
        });
        let local = async {
            let mut result = netperf(app, ctx, duration).await;
            result.endpoint = node_url(scheme, app.rt.local_node_name.read().clone());
            result
        };
        let (mut results, local) = tokio::join!(peers, local);
        results.push(local);
        results
    }

    // SpeedTest run GET/PUT tests at input concurrency for requested object size,
    // optionally you can extend the tests longer with time.Duration.
    pub async fn speed_test(&self, ctx: &Ctx, sopts: SpeedTestOpts) -> Vec<SpeedTestResult> {
        let (scheme, app, peer_ctx, peer_options) = (self.node_scheme(), self.app, ctx.clone(), sopts.clone());
        let peers = self.gather_from_peers(move |client| {
            let (ctx, options) = (peer_ctx.clone(), peer_options.clone());
            Box::pin(async move {
                let mut result = client.speed_test(&ctx, options).await.unwrap_or_else(speed_test_failure);
                result.endpoint = node_url(scheme, client.host.string());
                result
            })
        });
        let local = async {
            let mut result = self_speed_test(app, ctx, sopts).await.unwrap_or_else(speed_test_failure);
            result.endpoint = node_url(scheme, app.rt.local_node_name.read().clone());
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
        tests.spawn(local_drive_speed_test(self.app, ctx.clone(), options, sender.clone()));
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

/// Runs the drive speed test on a peer and sends its result; a peer that fails reports the error as the result.
async fn peer_drive_speed_test(client: Arc<PeerRESTClient>, ctx: Ctx, options: admin_types::DriveSpeedTestOpts, sender: mpsc::Sender<admin_types::DriveSpeedTestResult>) {
    let (response, error) = match client.drive_speed_test(&ctx, options).await {
        Ok(response) => (response, None),
        Err(error) => (admin_types::DriveSpeedTestResult { error: error.to_string(), ..Default::default() }, Some(error)),
    };
    tokio::select! {
        _ = ctx.cancelled() => {}
        _ = sender.send(response) => {}
    }
    peers_log_once_if(&peer_log_ctx(&GLOBAL_CONTEXT, "remotePeer", &client.host.string()), error.as_ref(), &client.host.string(), &[]);
}

/// Runs the drive speed test on this node and sends its result.
async fn local_drive_speed_test(app: &'static AppState, ctx: Ctx, options: admin_types::DriveSpeedTestOpts, sender: mpsc::Sender<admin_types::DriveSpeedTestResult>) {
    tokio::select! {
        _ = ctx.cancelled() => {}
        // TODO(port): driveSpeedTest takes a CancellationToken in its port
        result = async { drive_speed_test(app, &s3lite_ctx::Ctx::from(ctx.to_token()), options).await } => { let _ = sender.send(result).await; }
    }
}
