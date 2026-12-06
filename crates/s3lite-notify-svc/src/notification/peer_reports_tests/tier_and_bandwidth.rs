use super::{RpcReply, cluster_inventory::report_system, grid};
use crate::{DailyAllTierStats, LastDayTierStats, NotificationHandle, internal::bucket::bandwidth};
use s3lite_ilm::{IlmSlots, new_transition_state};
use s3lite_time::Timestamp;

const ARN: &str = "arn:s3lite:replication::archive:photos";

#[tokio::test]
async fn bandwidth_reports_keep_the_selected_buckets_local_limit() {
    let empty_wire_report =
        grid::RoundTripper::marshal_msg(&bandwidth::BucketBandwidthReport::default(), Vec::new()).unwrap();
    let (sys, ctx, task) = report_system(vec![RpcReply {
        handler: grid::HANDLER_GET_BANDWIDTH,
        fields: &[],
        payload: empty_wire_report,
    }])
    .await;
    let monitor = bandwidth::new_monitor(ctx.to_token(), 2);
    for bucket in ["photos", "videos"] {
        monitor.init(&bandwidth::BucketOptions {
            name: bucket.into(),
            replication_arn: ARN.into(),
        });
        monitor.set_bandwidth_limit(bucket, ARN, 4096);
    }
    sys.deps.process.repl.bucket_monitor.svc_set(Some(monitor));
    let hub: &dyn NotificationHandle = &sys;
    let report = hub.get_bandwidth_reports(&ctx, &["photos".into()]).await;
    assert_eq!(report.bucket_stats.len(), 1);
    let (bucket, bandwidth) = report.bucket_stats.iter().next().unwrap();
    assert_eq!(bucket.name, "photos");
    assert_eq!(bucket.replication_arn, ARN);
    assert_eq!(bandwidth.limit_in_bytes_per_second, 4096);
    ctx.cancel();
    task.await.unwrap();
}

fn tier_sample(updated_at: Timestamp, objects: i64, bytes: u64) -> LastDayTierStats {
    let mut stats = LastDayTierStats {
        updated_at,
        ..Default::default()
    };
    stats.bins[3].num_objects = objects;
    stats.bins[3].total_size = bytes;
    stats
}

#[tokio::test]
async fn tier_reporting_merges_responding_peers_even_if_another_peer_is_offline() {
    let updated_at = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let remote = DailyAllTierStats([("Archive".into(), tier_sample(updated_at, 2, 4096))].into());
    let (sys, ctx, task) = report_system(vec![RpcReply {
        handler: grid::HANDLER_GET_LAST_DAY_TIER_STATS,
        fields: &[],
        payload: remote.marshal_msg(Vec::new()).unwrap(),
    }])
    .await;
    let app = sys.deps.process;
    let transition = new_transition_state(ctx.clone(), app);
    transition
        .last_day_stats
        .lock()
        .insert("Archive".into(), tier_sample(updated_at, 3, 8192));
    app.ilm.set_transition_state(transition);
    let hub: &dyn NotificationHandle = &sys;
    let reported = hub.get_last_day_tier_stats(&ctx).await;
    assert_eq!(reported["Archive"].updated_at, updated_at);
    assert_eq!(reported["Archive"].bins[3].num_objects, 5);
    assert_eq!(reported["Archive"].bins[3].total_size, 12288);
    ctx.cancel();
    task.await.unwrap();
}
