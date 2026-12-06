use super::{ReplicationMRFCounters, ReplicationStats};
use crate::internal::bucket::replication;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering::SeqCst;

mod unused_objects;
mod usage_peers;
use unused_objects::UnusedObjects;
use usage_peers::UsagePeers;

const BUCKET: &str = "source";
const ARN: &str = "arn:s3lite:replication:us-east-1:destination-id:destination";

fn stats() -> Arc<ReplicationStats> {
    let app = Box::leak(Box::new(AppState::new()));
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let ticker = || tokio::sync::Mutex::new(tokio::time::interval(Duration::from_secs(2)));
    Arc::new(ReplicationStats {
        app,
        host: app.host_ports(),
        workers: Default::default(),
        sr_stats: Arc::new(new_sr_stats()),
        q_cache: new_queue_cache(),
        p_cache: new_proxy_stats_cache(),
        mrf_stats: ReplicationMRFCounters::default(),
        cache: (),
        most_recent_stats: (),
        rw_mutex: Default::default(),
        most_recent_stats_mu: Default::default(),
        wlock: Default::default(),
        moving_avg_ticker: ticker(),
        w_timer: ticker(),
        q_timer: ticker(),
    })
}

fn transfer(size: i64, duration: Duration) -> ReplicatedTargetInfo {
    ReplicatedTargetInfo {
        arn: ARN.into(),
        endpoint: "remote.example:9000".into(),
        size,
        duration,
        op_type: replication::OBJECT_REPLICATION_TYPE,
        ..Default::default()
    }
}

#[tokio::test]
async fn updates_count_completed_objects_and_failures_independently() {
    let stats = stats();
    let updates: &dyn ReplicationStatsUpdates = stats.as_ref();
    let reports: &dyn ReplicationStatsReports = stats.as_ref();
    assert!(reports.get_value(BUCKET).stats.is_empty());
    let completed = transfer(128, Duration::from_millis(250));
    updates.update(BUCKET, &completed, replication::PENDING.clone(), Default::default()).await;
    assert_eq!(reports.get_value(BUCKET).stats[ARN].replicated_count, 0);
    updates.update(BUCKET, &completed, replication::COMPLETED.clone(), replication::PENDING.clone()).await;
    let instant = transfer(64, Duration::ZERO);
    updates.update(BUCKET, &instant, replication::COMPLETED.clone(), replication::PENDING.clone()).await;
    let failed = transfer(512, Duration::ZERO);
    updates.update(BUCKET, &failed, replication::FAILED.clone(), replication::PENDING.clone()).await;
    updates.update_replica_stat(BUCKET, 256);
    updates.update_moving_avg();

    let value = reports.get_value(BUCKET);
    let target = &value.stats[ARN];
    assert_eq!((target.replicated_count, target.replicated_size), (2, 192));
    assert_eq!((target.fail_stats.since_uptime.count, target.fail_stats.since_uptime.bytes), (1, 512));
    assert_eq!((value.replica_count, value.replica_size), (1, 256));
    assert!(stats.sr_stats.status_by_deployment.read().is_empty());
    assert_eq!(stats.sr_stats.replica_size.load(SeqCst), 256);
    assert_eq!(stats.sr_stats.replica_count.load(SeqCst), 1);

    updates.delete(BUCKET);
    assert!(reports.get_all().is_empty());
}

#[tokio::test]
async fn queue_and_proxy_reports_use_the_bucket_and_node_totals() {
    let stats = stats();
    let node: &dyn ReplicationNodeQueueStats = stats.as_ref();
    assert!(node.get_node_queue_stats(BUCKET).tgt_xfer_stats.is_empty());
    stats.update_replica_stat(BUCKET, 16);
    let completed = transfer(128, Duration::from_millis(250));
    stats.update(BUCKET, &completed, replication::COMPLETED.clone(), replication::PENDING.clone()).await;
    stats.inc_q(BUCKET, 160, false, replication::OBJECT_REPLICATION_TYPE);
    stats.inc_q(BUCKET, 64, false, replication::OBJECT_REPLICATION_TYPE);
    stats.dec_q(BUCKET, 64, false, replication::OBJECT_REPLICATION_TYPE);
    node.inc_proxy(BUCKET, HEAD_OBJECT_API, false);
    node.inc_proxy(BUCKET, GET_OBJECT_API, true);
    assert_eq!(node.get_proxy_stats(BUCKET).head_total, 1);
    assert_eq!(node.get_proxy_stats(BUCKET).get_failed_total, 1);
    assert_eq!(stats.get_all()[BUCKET].q_stat.curr.bytes, 160.0);

    stats.workers.lock().update_from(3);
    stats.app.repl.replication_stats.svc_set(Some(stats.clone()));
    let summary = node.get_node_queue_stats_summary();
    assert_eq!(summary.active_workers.curr, 3);
    assert_eq!(summary.q_stats.curr.count, 1.0);
    let bucket = node.get_node_queue_stats(BUCKET);
    assert_eq!(bucket.active_workers.curr, 3);
    assert_eq!(bucket.q_stats.curr.bytes, 160.0);
    assert!(bucket.tgt_xfer_stats[ARN].contains_key(SMALL));
}

fn peer_bucket_stats(size: i64) -> BucketStats {
    BucketStats {
        replication_stats: BucketReplicationStats {
            stats: HashMap::from([(ARN.into(), BucketReplicationStat {
                replicated_size: size,
                replicated_count: 1,
                xfer_rate_lrg: Box::new(new_xfer_stats()),
                xfer_rate_sml: Box::new(new_xfer_stats()),
                ..Default::default()
            })]),
            ..Default::default()
        },
        queue_stats: ReplicationQueueStats { nodes: vec![ReplQNodeStats::default()], ..Default::default() },
        proxy_stats: ProxyMetric { head_total: 1, ..Default::default() },
        ..Default::default()
    }
}

#[tokio::test]
async fn cluster_reports_merge_target_totals_and_keep_the_latest_nonempty_report() {
    let stats = stats();
    let merged = stats.calculate_bucket_replication_stats(BUCKET, vec![peer_bucket_stats(90), peer_bucket_stats(15)]);
    assert_eq!(merged.replication_stats.stats[ARN].replicated_size, 105);
    assert_eq!(merged.replication_stats.replicated_count, 2);
    assert_eq!(merged.proxy_stats.head_total, 2);
    assert_eq!(merged.queue_stats.nodes.len(), 2);

    let reports: &dyn ReplicationStatsReports = stats.as_ref();
    assert!(reports.get_latest_replication_stats(BUCKET).await.replication_stats.stats.is_empty());
    let all = reports.get_all_latest(&HashMap::from([(BUCKET.into(), BucketUsageInfo::default())])).await.unwrap();
    assert!(all[BUCKET].replication_stats.stats.is_empty());
    assert_eq!(stats.most_recent_stats_mu.lock().stats[BUCKET].proxy_stats.head_total, 2);

    stats.app.notify.notification_sys.svc_set(Some(Arc::new(UsagePeers(vec![
        BucketStatsMap { stats: HashMap::from([(BUCKET.into(), peer_bucket_stats(30))]), ..Default::default() },
        BucketStatsMap::default(),
    ]))));
    let all = reports.get_all_latest(&HashMap::from([(BUCKET.into(), BucketUsageInfo::default())])).await.unwrap();
    assert_eq!(all[BUCKET].replication_stats.replicated_size, 30);
    assert_eq!(all[BUCKET].queue_stats.nodes.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_metrics_collectors_sample_and_exit_when_their_context_ends() {
    let stats = stats();
    let ctx = Ctx::background();
    stats.workers.lock().update_from(6);
    stats.inc_q(BUCKET, 192, false, replication::OBJECT_REPLICATION_TYPE);

    tokio::join!(stats.collect_worker_metrics(&ctx), stats.collect_queue_metrics(&ctx), async {
        tokio::time::sleep(Duration::from_millis(1)).await;
        ctx.cancel();
    });

    let workers = stats.active_workers();
    assert_eq!((workers.curr, workers.max, workers.avg), (0, 6, 3.0));
    assert_eq!(stats.q_cache.get_bucket_stats(BUCKET).max.bytes, 192.0);
    assert_eq!(stats.q_cache.get_site_stats().max.count, 1.0);
}

#[tokio::test]
async fn site_reports_include_the_replica_count_and_proxy_activity() {
    let stats = stats();
    let ctx = Ctx::background();
    let registry = new_bucket_target_sys(ctx.clone(), stats.app);
    stats.app.repl.bucket_target_sys.svc_set(Some(registry.clone()));
    stats.update_replica_stat(BUCKET, 128);
    stats.inc_proxy(BUCKET, GET_OBJECT_API, false);

    let reports: &dyn ReplicationStatsReports = stats.as_ref();
    let site = reports.get_sr_metrics_for_node();
    assert_eq!((site.replica_count, site.replica_size), (1, 128));
    assert_eq!(site.proxied.get_total, 1);
    assert!(Arc::ptr_eq(&registry, &stats.app.repl.targets()));
    ctx.cancel();
}

struct Workers(usize);
s3lite_service_core::impl_hub_any!(Workers);

impl ReplicationWorkers for Workers {
    fn resize_worker_priority(&self, _: &str, _: usize, _: usize) {
        panic!("statistics do not resize the pool")
    }

    fn active_workers(&self) -> usize {
        self.0
    }
}

#[async_trait::async_trait]
impl ReplicationBacklog for Workers {
    async fn get_mrf(&self, _: &Ctx, _: &str) -> tokio::sync::mpsc::Receiver<admin_types::ReplicationMRF> {
        panic!("the worker sampler does not read failed objects")
    }
}

#[async_trait::async_trait]
impl ReplicationResync for Workers {
    async fn start_resync(&self, _: &Ctx, _: Arc<dyn ObjectLayer>, _: ResyncOpts) -> Result<()> {
        panic!("the worker sampler does not start resync")
    }
    async fn cancel_resync_id(&self, _: &str) {
        panic!("the worker sampler does not cancel resync")
    }
    fn init_resync(&self, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        panic!("the worker sampler does not initialize resync")
    }
    async fn delete_resync_metadata(&self, _: &Ctx, _: &str) {
        panic!("the worker sampler does not delete resync metadata")
    }
}

#[tokio::test(start_paused = true)]
async fn replication_stats_start_both_periodic_collectors() {
    let app = Box::leak(Box::new(AppState::new()));
    app.repl.replication_pool.set(Some(Arc::new(Workers(4))));
    let ctx = Ctx::background();
    let stats = super::new_replication_stats(app, &ctx, Arc::new(UnusedObjects));
    stats.inc_q(BUCKET, 160, false, replication::OBJECT_REPLICATION_TYPE);

    tokio::time::timeout(Duration::from_secs(1), async {
        while stats.active_workers().curr != 4 || stats.q_cache.get_bucket_stats(BUCKET).max.bytes != 160.0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }).await.expect("both scheduled collectors publish their first samples");

    assert_eq!(stats.active_workers().max, 4);
    assert_eq!(stats.q_cache.get_site_stats().max.count, 1.0);
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(1), async {
        while Arc::strong_count(&stats) != 1 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }).await.expect("both collectors release their state on shutdown");
}

struct SiteIdentity;

#[async_trait::async_trait]
impl SiteReplicationState for SiteIdentity {
    fn is_enabled(&self) -> bool {
        true
    }
    fn site_name(&self) -> String {
        "remote-site".into()
    }
    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        panic!("site statistics only ask for the endpoint identity")
    }
    async fn get_peer_for_upload(&self, _: &str) -> (SrPeerInfo, bool) {
        panic!("site statistics do not resolve uploads")
    }
    fn get_depl_id_for_endpoint(&self, endpoint: &str) -> Result<String> {
        assert_eq!(endpoint, "http://remote.example:9000");
        Ok("remote-id".into())
    }
}

#[tokio::test]
async fn a_known_site_endpoint_accumulates_completed_transfers_under_its_deployment_id() {
    let stats = stats();
    let target = transfer(96, Duration::ZERO);
    let change = ReplStat::of_change(&target, replication::COMPLETED.clone(), replication::PENDING.clone());

    stats.update_site_stat(&SiteIdentity, &change);

    let sites = stats.sr_stats.status_by_deployment.read();
    let remote = &sites["remote-id"];
    assert_eq!((remote.replicated_count, remote.replicated_size), (1, 96));
    assert_eq!(remote.endpoint, "remote.example:9000");
}

#[test]
fn a_replication_slot_mismatch_identifies_the_expected_type() {
    let wrong = Arc::new(NoPeers) as Arc<dyn HubAny>;
    let panic = s3lite_testkit::catch_panic(|| concrete_of_slot::<BucketTargetSys>(wrong))
        .err().expect("the wrong service must be rejected");
    assert!(panic.contains(std::any::type_name::<BucketTargetSys>()));
}

#[test]
fn process_shutdown_stops_the_transfer_average_collector() {
    const ISOLATED: &str = "S3LITE_REPLICATION_STATE_EWMA_ISOLATED";
    if std::env::var_os(ISOLATED).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!("bucket_replication_stats::replication_stats_tests::",
                    "process_shutdown_stops_the_transfer_average_collector"),
            ])
            .env(ISOLATED, "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        return;
    }

    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(async {
        let stats = stats();
        let updates: &dyn ReplicationStatsUpdates = stats.as_ref();
        tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(updates.track_ewma(), async {
                tokio::time::sleep(Duration::from_millis(1)).await;
                s3lite_kernel::domain::kernel::global_context::cancel_global_context();
            });
        }).await.expect("process shutdown stops the collector");
    });
}
