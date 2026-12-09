use super::{ReplicationMRFCounters, ReplicationStats};
use crate::internal::bucket::replication;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering::SeqCst;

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

mod count_completed_tests;
