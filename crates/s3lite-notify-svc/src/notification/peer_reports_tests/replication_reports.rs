use super::{RpcReply, control_plane::connected_system, grid};
use crate::{
    AppState, BucketReplicationStats, BucketStats, BucketStatsMap, BucketUsageInfo, NotificationHandle, ReplProxyAPI,
    ReplQNodeStats, ReplicatedTargetInfo, ReplicationNodeQueueStats, ReplicationStatsReports, ReplicationStatsUpdates,
    SRMetricsSummary, admin_types, internal::bucket::replication::StatusType,
};
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc};

pub(super) struct BucketReplication {
    pub(super) buckets: RwLock<HashMap<String, BucketReplicationStats>>,
}

s3lite_service_core::impl_hub_any!(BucketReplication);

#[async_trait::async_trait]
impl ReplicationStatsReports for BucketReplication {
    fn get_all(&self) -> HashMap<String, BucketReplicationStats> {
        self.buckets.read().clone()
    }

    fn get_value(&self, bucket: &str) -> BucketReplicationStats {
        self.buckets.read().get(bucket).cloned().unwrap_or_default()
    }

    async fn get_all_latest(&self, _: &HashMap<String, BucketUsageInfo>) -> Option<HashMap<String, BucketStats>> {
        panic!("the peer reads this node's sample")
    }

    async fn get_latest_replication_stats(&self, _: &str) -> BucketStats {
        panic!("the peer reads this node's sample")
    }

    fn get_sr_metrics_for_node(&self) -> SRMetricsSummary {
        SRMetricsSummary {
            replica_size: 2048,
            replica_count: 2,
            ..Default::default()
        }
    }
}

impl ReplicationNodeQueueStats for BucketReplication {
    fn get_node_queue_stats(&self, bucket: &str) -> ReplQNodeStats {
        assert_eq!(bucket, "photos");
        let mut stats = ReplQNodeStats::default();
        stats.q_stats.curr.count = 3.0;
        stats
    }

    fn get_node_queue_stats_summary(&self) -> ReplQNodeStats {
        panic!("the peer requests the queue of one bucket")
    }

    fn get_proxy_stats(&self, bucket: &str) -> admin_types::ProxyMetric {
        assert_eq!(bucket, "photos");
        admin_types::ProxyMetric {
            get_total: 7,
            ..Default::default()
        }
    }

    fn inc_proxy(&self, _: &str, _: ReplProxyAPI, _: bool) {
        panic!("reporting does not update proxy counters")
    }
}

#[async_trait::async_trait]
impl ReplicationStatsUpdates for BucketReplication {
    async fn update(&self, _: &str, _: &ReplicatedTargetInfo, _: StatusType, _: StatusType) {
        panic!("reporting does not update replication counters")
    }

    fn update_replica_stat(&self, _: &str, _: i64) {
        panic!("reporting does not update replication counters")
    }

    fn delete(&self, bucket: &str) {
        self.buckets.write().remove(bucket);
    }

    async fn track_ewma(&self) {
        panic!("reporting does not start background jobs")
    }

    fn update_moving_avg(&self) {
        panic!("reporting does not update replication counters")
    }
}

pub(super) fn install_local_stats(app: &AppState) -> Arc<BucketReplication> {
    let replication = Arc::new(BucketReplication {
        buckets: RwLock::new(HashMap::from([("photos".into(), replication_summary(1024))])),
    });
    app.repl.replication_stats.svc_set(Some(replication.clone()));
    replication
}

fn replication_summary(size: i64) -> BucketReplicationStats {
    BucketReplicationStats {
        replicated_size: size,
        ..Default::default()
    }
}

fn remote_bucket_report() -> BucketStats {
    BucketStats {
        replication_stats: replication_summary(512),
        ..Default::default()
    }
}

fn bucket_report_replies() -> Vec<RpcReply> {
    let remote = BucketStatsMap {
        stats: HashMap::from([("photos".into(), remote_bucket_report())]),
        timestamp: crate::utc_now(),
    };
    vec![
        RpcReply {
            handler: grid::HANDLER_GET_ALL_BUCKET_STATS,
            fields: &[],
            payload: remote.marshal_msg(Vec::new()).unwrap(),
        },
        RpcReply {
            handler: grid::HANDLER_GET_BUCKET_STATS,
            fields: &[("bucket", "photos")],
            payload: remote_bucket_report().marshal_msg(Vec::new()).unwrap(),
        },
    ]
}

#[tokio::test]
async fn cluster_bucket_reports_append_local_stats_and_keep_peer_stats_separate() {
    let (sys, ctx, task) = connected_system(bucket_report_replies()).await;
    install_local_stats(sys.deps.process);
    let hub: &dyn NotificationHandle = &sys;
    let reports = hub.get_cluster_all_bucket_stats(&ctx).await;
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].stats["photos"].replication_stats.replicated_size, 512);
    assert_eq!(reports[1].stats["photos"].replication_stats.replicated_size, 1024);
    assert_eq!(reports[1].stats["photos"].proxy_stats.get_total, 7);
    let photos = hub.get_cluster_bucket_stats(&ctx, "photos").await;
    assert_eq!(photos.len(), 2);
    assert_eq!(photos[0].replication_stats.replicated_size, 512);
    assert_eq!(photos[1].replication_stats.replicated_size, 1024);
    assert_eq!(photos[1].queue_stats.nodes[0].q_stats.curr.count, 3.0);
    ctx.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn site_replication_reports_include_the_peer_and_local_received_bytes() {
    let remote = SRMetricsSummary {
        replica_size: 4096,
        replica_count: 4,
        ..Default::default()
    };
    let (sys, ctx, task) = connected_system(vec![RpcReply {
        handler: grid::HANDLER_GET_SR_METRICS,
        fields: &[],
        payload: remote.marshal_msg(Vec::new()).unwrap(),
    }])
    .await;
    install_local_stats(sys.deps.process);
    let hub: &dyn NotificationHandle = &sys;
    let reports = hub.get_cluster_site_metrics(&ctx).await;
    assert_eq!(reports.len(), 2);
    assert_eq!((reports[0].replica_size, reports[0].replica_count), (4096, 4));
    assert_eq!((reports[1].replica_size, reports[1].replica_count), (2048, 2));
    ctx.cancel();
    task.await.unwrap();
}
