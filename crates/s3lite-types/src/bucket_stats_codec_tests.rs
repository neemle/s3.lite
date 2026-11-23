//! The msgp codecs of the replication statistics the nodes exchange: a populated sample of every shape, and the
//! readers of what Go writes for a pointer that is absent (nil) or a field this version does not know.
use anyhow::anyhow;
use crate::cmd::bucket_stats::{
    BucketReplicationStat, BucketReplicationStats, BucketStats, BucketStatsMap, LARGE, RMetricName,
    ReplQNodeStats, ReplicationLatency, ReplicationQueueStats, SMALL,
};
use crate::cmd::bucket_stats_gen::r_metric_name_marshal_msg;
use crate::reloc::replication::{ActiveWorkerStat, InQueueMetric, QStat, ReplicationMRFStats, XferStats};
#[cfg(test)]
use crate::cmd::bucket_stats_gen::r_metric_name_unmarshal_msg;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::codec_check_tests::codec;
use crate::domain::types::LastMinuteHistogram;
use s3lite_msgp as msgp;
use std::collections::HashMap;
use std::time::Duration;

fn xfer(rate: f64) -> XferStats {
    XferStats { curr: rate, avg: rate / 2.0, peak: rate * 2.0, n: 3, ..Default::default() }
}

fn target_stat() -> BucketReplicationStat {
    let mut latency = ReplicationLatency::default();
    latency.update(10, Duration::from_millis(5));
    let mut stat = BucketReplicationStat {
        replicated_size: 100,
        replica_size: 50,
        failed: Default::default(),
        replicated_count: 7,
        latency,
        band_width_limit_in_bytes_per_second: 1000,
        current_bandwidth_in_bytes_per_second: 12.5,
        xfer_rate_lrg: Box::new(xfer(8.0)),
        xfer_rate_sml: Box::new(xfer(4.0)),
        pending_size: 1,
        failed_size: 2,
        pending_count: 3,
        failed_count: 4,
        ..Default::default()
    };
    stat.fail_stats.addsize(9, Some(&anyhow::anyhow!("failed")));
    stat
}

fn node() -> ReplQNodeStats {
    ReplQNodeStats {
        node_name: "node".into(),
        uptime: 5,
        active_workers: ActiveWorkerStat { curr: 1, avg: 2.0, max: 3, ..Default::default() },
        xfer_stats: HashMap::from([(LARGE.to_string(), xfer(2.0))]),
        tgt_xfer_stats: HashMap::from([("arn".to_string(), HashMap::from([(SMALL.to_string(), xfer(1.0))]))]),
        q_stats: InQueueMetric { curr: QStat { count: 1.0, bytes: 2.0 }, ..Default::default() },
        mrf_stats: ReplicationMRFStats { last_failed_count: 1, total_dropped_count: 2, total_dropped_bytes: 3 },
    }
}

codec!(bucket_replication_stat_populated, BucketReplicationStat, target_stat());
codec!(bucket_replication_stats_populated, BucketReplicationStats, BucketReplicationStats {
    stats: HashMap::from([("arn".to_string(), target_stat())]),
    replicated_size: 1,
    replica_size: 2,
    replicated_count: 3,
    replica_count: 4,
    q_stat: InQueueMetric { max: QStat { count: 5.0, bytes: 6.0 }, ..Default::default() },
    pending_size: 5,
    failed_size: 6,
    pending_count: 7,
    failed_count: 8,
    ..Default::default()
});
codec!(replication_queue_stats_populated, ReplicationQueueStats, ReplicationQueueStats { nodes: vec![node(), node()], uptime: 8 });
codec!(bucket_stats_populated, BucketStats, BucketStats {
    uptime: 9,
    replication_stats: BucketReplicationStats { stats: HashMap::from([("arn".to_string(), target_stat())]), ..Default::default() },
    queue_stats: ReplicationQueueStats { nodes: vec![node()], uptime: 3 },
    proxy_stats: Default::default(),
});
codec!(bucket_stats_map_populated, BucketStatsMap, BucketStatsMap {
    stats: HashMap::from([("bucket".to_string(), BucketStats { uptime: 1, ..Default::default() })]),
    timestamp: s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 1),
});

fn nil(mut bytes: Vec<u8>, key: &str) -> Vec<u8> {
    bytes = msgp::append_string(bytes, key);
    msgp::append_nil(bytes)
}

#[test]
fn a_target_statistic_reads_a_latency_with_a_field_it_does_not_know_but_not_a_nil_transfer_rate() {
    let histogram = LastMinuteHistogram::default().encode_msg(Vec::new());
    let latency = |histogram: &[u8]| {
        let mut bytes = msgp::append_map_header(Vec::new(), 2);
        bytes = msgp::append_string(bytes, "Latency");
        bytes = msgp::append_map_header(bytes, 2);
        bytes = msgp::append_string(bytes, "UploadHistogram");
        bytes.extend(histogram);
        bytes = msgp::append_string(bytes, "FromTheFuture");
        bytes = msgp::append_uint64(bytes, 1);
        bytes
    };
    let mut known = latency(&histogram);
    known = msgp::append_string(known, "Unknown");
    known = msgp::append_bool(known, true);
    let mut stat = target_stat();
    assert!(stat.unmarshal_msg(&known).unwrap().is_empty());

    let mut nil_rate = latency(&histogram);
    nil_rate = nil(nil_rate, "lt");
    let error = BucketReplicationStat::default().unmarshal_msg(&nil_rate).unwrap_err();
    assert!(format!("{error:#}").contains("XferRateLrg"), "{error:#}");
}

#[test]
fn a_statistic_of_a_target_that_is_nil_is_left_out() {
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_string(bytes, "Stats");
    bytes = msgp::append_map_header(bytes, 2);
    bytes = nil(bytes, "gone");
    bytes = msgp::append_string(bytes, "kept");
    bytes = target_stat().marshal_msg(bytes).unwrap();

    let mut stats = BucketReplicationStats::default();
    assert!(stats.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(stats.stats.keys().collect::<Vec<_>>(), ["kept"]);
    assert_eq!(stats.stats["kept"].replicated_size, 100);
}

#[test]
fn a_node_statistic_with_a_field_of_the_wrong_type_is_refused() {
    let mut bytes = msgp::append_map_header(Vec::new(), 1);
    bytes = msgp::append_string(bytes, "Uptime");
    bytes = msgp::append_string(bytes, "not a number");
    assert!(ReplQNodeStats::default().unmarshal_msg(&bytes).is_err());
    assert!(ReplicationQueueStats::default().unmarshal_msg(&bytes).is_err());
}

#[test]
fn the_name_of_a_replication_metric_is_read_back_from_a_msgp_string() {
    let bytes = r_metric_name_marshal_msg(&LARGE.to_string(), Vec::new()).unwrap();
    let mut name = RMetricName::new();
    assert!(r_metric_name_unmarshal_msg(&mut name, &bytes).unwrap().is_empty());
    assert_eq!(name, LARGE);
    let error = r_metric_name_unmarshal_msg(&mut name, &msgp::append_uint64(Vec::new(), 1)).unwrap_err();
    assert!(format!("{error:#}").contains("RMetricName"), "{error:#}");
}
