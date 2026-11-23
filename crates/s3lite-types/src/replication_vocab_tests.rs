//! The replication metrics: transfer rates, moving averages, queue and worker statistics, and the per-bucket statistics
//! the admin API reports.
use anyhow::anyhow;
use crate::cmd::bucket_stats::{
    BucketReplicationStat, BucketReplicationStats, LARGE, ReplicationLatency, SMALL, TOTAL,
    new_bucket_replication_stats,
};
use crate::cmd::bucket_stats_gen::r_metric_name_marshal_msg;
use crate::cmd::endpoint_ellipses::EndpointsListExt;
use crate::cmd::httprange::HTTPRangeSpecMethods;
use crate::reloc::replication::{
    ActiveWorkerStat, BETA, DEFAULT_WINDOW_SIZE, InQueueMetric, MIN_LARGE_OBJ_SIZE, QStat,
    RunningStat, XferStats, calc_avg, exponential_moving_average, new_rate_measurement, new_sma,
    new_xfer_stats, target_reset_header,
};
use crate::reloc::reserved::{ACCESS_DIRECTIVE, RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3lite_kernel::domain::kernel::metaprefix::has_internal_prefix;
use s3lite_kernel::domain::kernel::objnames::{SYS_RESERVED_BUCKET, SYS_RESERVED_BUCKET_PATH};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_time::Timestamp;
use std::time::Duration;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(seconds, 0)
}

#[test]
fn the_first_window_sets_the_rate_and_the_later_ones_smooth_it() {
    let measurement = new_rate_measurement(at(1000));
    measurement.increment_bytes(1000);
    measurement.increment_bytes(500);
    measurement.update_exponential_moving_average(at(1010));
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 150.0, "1500 bytes in 10 seconds");

    measurement.increment_bytes(3000);
    measurement.update_exponential_moving_average(at(1020));
    let expected = exponential_moving_average(BETA, 150.0, 300.0);
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), expected);
    assert!((expected - (0.9 * 300.0 + 0.1 * 150.0)).abs() < 1e-9, "the new window weighs 1 - beta");
}

#[test]
fn a_window_without_a_start_or_ending_before_it_is_not_measured() {
    let unset = new_rate_measurement(Timestamp::default());
    unset.increment_bytes(100);
    unset.update_exponential_moving_average(at(50));
    assert_eq!(unset.get_exp_moving_avg_bytes_per_second(), 0.0, "a measurement that never started has no rate");

    let measurement = new_rate_measurement(at(100));
    measurement.increment_bytes(100);
    measurement.update_exponential_moving_average(at(90));
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 0.0, "time does not run backwards");
    measurement.update_exponential_moving_average(at(100));
    assert!(measurement.lock.lock().start_time == at(100), "the window starts over at the given end time");
}

#[test]
fn a_simple_moving_average_follows_the_last_samples() {
    let mut average = new_sma(3);
    assert_eq!(average.window, 3);
    for sample in [3.0, 6.0, 9.0] {
        average.add_sample(sample);
    }
    assert!(average.filled_buf);
    assert_eq!(average.simple_moving_avg(), 6.0, "the window is full after three samples");
    average.add_sample(12.0);
    assert_eq!(average.simple_moving_avg(), 9.0, "the oldest sample leaves the window");
    average.add_sample(15.0);
    assert_eq!(average.simple_moving_avg(), 12.0);
    assert_eq!(new_sma(0).window, DEFAULT_WINDOW_SIZE, "no window means the default one");
    assert_eq!(new_sma(-4).window, DEFAULT_WINDOW_SIZE);

}

#[test]
fn a_simple_moving_average_of_an_unfilled_window_divides_by_one_more_than_the_samples() {
    let mut partial = new_sma(4);
    partial.add_sample(10.0);
    partial.add_sample(20.0);
    assert_eq!(partial.simple_moving_avg(), 10.0, "an unfilled window divides by one more than the samples taken, as Go does");
    assert_eq!(partial.c_avg, 15.0, "the cumulative average is the mean of the samples");
}

#[test]
fn the_running_statistic_keeps_the_mean_and_the_maximum() {
    let stat = RunningStat::default();
    assert_eq!((stat.mean(), stat.max()), (0.0, 0.0));
    for value in [2.0, 8.0, 5.0] {
        stat.update(value);
    }
    assert_eq!((stat.mean(), stat.max()), (5.0, 8.0));
    let copy = stat.clone();
    stat.update(11.0);
    assert_eq!((copy.mean(), copy.max()), (5.0, 8.0), "a clone does not follow the original");
    let negative = RunningStat::default();
    negative.update(-3.0);
    assert_eq!(negative.max(), -3.0, "the first value is the maximum, whatever its sign");
}

#[test]
fn the_active_workers_are_averaged_over_the_samples() {
    let mut workers = ActiveWorkerStat::default();
    workers.update_from(4);
    workers.update_from(2);
    assert_eq!((workers.curr, workers.avg, workers.max), (2, 3.0, 4));
    let snapshot = workers.get();
    assert_eq!((snapshot.curr, snapshot.avg, snapshot.max), (2, 3.0, 4));
    assert_eq!(snapshot.hist.max(), 0.0, "the history stays with the original");
}

#[test]
fn queue_statistics_add_up_and_print_like_go() {
    let first = QStat { count: 2.0, bytes: 10.0 };
    let second = QStat { count: 1.0, bytes: 5.5 };
    let sum = first.add(second);
    assert_eq!((sum.count, sum.bytes), (3.0, 15.5));
    let metric = InQueueMetric { curr: first, avg: second, max: first };
    let merged = metric.merge(metric);
    assert_eq!((merged.curr.count, merged.avg.bytes, merged.max.bytes), (4.0, 11.0, 20.0));

    assert_eq!(serde_json::to_string(&sum).unwrap(), r#"{"count":3,"bytes":15.5}"#, "an integral float has no fraction");
    assert_eq!(serde_json::to_string(&QStat { count: 1e16, bytes: 0.25 }).unwrap(), r#"{"count":1e+16,"bytes":0.25}"#);
    let aliases: InQueueMetric = serde_json::from_str(r#"{"cq":{"count":1,"bytes":2},"aq":{"count":3,"bytes":4},"pq":{"count":5,"bytes":6}}"#).unwrap();
    assert_eq!((aliases.curr.bytes, aliases.avg.count, aliases.max.bytes), (2.0, 3.0, 6.0));
}

fn measured(rate: f64) -> XferStats {
    let measure = new_rate_measurement(at(0));
    measure.lock.lock().exp_moving_avg = rate;
    XferStats { measure: Some(measure), sma: Some(new_sma(2)), ..Default::default() }
}

#[test]
fn a_transfer_is_added_to_the_rate_the_average_and_the_peak() {
    let mut stats = new_xfer_stats();
    stats.add_size(1000, Duration::from_secs(1));
    assert_eq!((stats.n, stats.curr, stats.avg, stats.peak), (1, 0.0, 0.0, 0.0), "no window has been measured yet");

    let mut running = measured(80.0);
    running.add_size(1, Duration::ZERO);
    assert_eq!((running.curr, running.avg, running.peak, running.n), (80.0, 40.0, 80.0, 1), "the average of the first sample is halved, as Go does");
    running.measure.as_ref().unwrap().lock.lock().exp_moving_avg = 40.0;
    running.add_size(1, Duration::ZERO);
    assert_eq!((running.curr, running.avg, running.peak, running.n), (40.0, 60.0, 80.0, 2), "the peak stays");

    let mut fresh = XferStats::default();
    fresh.add_size(10, Duration::ZERO);
    assert!(fresh.measure.is_some() && fresh.sma.is_some(), "a transfer sets up what is missing");
    assert_eq!(fresh.n, 1);
}

#[test]
fn a_copy_of_the_transfer_statistics_takes_the_current_rate_as_a_peak() {
    let mut source = measured(70.0);
    source.peak = 50.0;
    source.avg = 20.0;
    source.n = 3;
    let copy = source.clone();
    assert_eq!((copy.curr, copy.peak, copy.avg, copy.n), (70.0, 70.0, 20.0, 3));
    assert!(copy.measure.is_some() && copy.sma.is_none(), "the copy shares the measurement and has no window");
    source.peak = 90.0;
    assert_eq!(source.duplicate().peak, 90.0);
    assert_eq!(source.curr(), 70.0);
    assert_eq!(XferStats::default().curr(), 0.0, "without a measurement there is no rate");
}

#[test]
fn transfer_statistics_of_two_nodes_are_weighted_by_their_transfers() {
    let mut first = measured(100.0);
    first.avg = 10.0;
    first.peak = 120.0;
    first.n = 1;
    let mut second = XferStats { curr: 400.0, avg: 40.0, peak: 500.0, n: 3, ..Default::default() };
    let merged = first.merge(&second);
    assert_eq!(merged.n, 4);
    assert_eq!(merged.avg, 32.5);
    assert_eq!(merged.curr, 25.0, "the rate of a node without a measurement is zero");
    assert_eq!(merged.peak, 500.0);

    second.peak = 1.0;
    first.peak = 1.0;
    assert_eq!(first.merge(&second).peak, 25.0, "the merged rate can be the peak");
    assert_eq!(XferStats::default().merge(&XferStats::default()).avg, 0.0);
    assert_eq!(calc_avg(1.0, 2.0, 0, 0), 0.0);
    assert_eq!(calc_avg(1.0, 3.0, 1, 1), 2.0);
}

#[test]
fn transfer_statistics_print_their_rates() {
    let mut stats = measured(1.5);
    stats.avg = 2.0;
    stats.peak = 3.0;
    assert_eq!(stats.string(), "curr=1.500000 avg=2.000000, peak=3.000000");
    assert_eq!(format!("{stats}"), stats.string());
}

#[test]
fn the_header_of_a_reset_names_the_target() {
    assert_eq!(target_reset_header("arn:s3lite:replication::id:bucket"), format!("{}replication-reset-arn:s3lite:replication::id:bucket", crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER));
}

// ---- reserved names ----

#[test]
fn the_reserved_prefixes_are_case_variants_of_each_other() {
    use crate::reloc::reserved::*;
    assert_eq!(RESERVED_METADATA_PREFIX.to_lowercase(), RESERVED_METADATA_PREFIX_LOWER);
    assert!(RESERVED_METADATA_PREFIX.ends_with('-') && RESERVED_METADATA_PREFIX_LOWER.starts_with("x-s3lite-internal-"));
    assert!(has_internal_prefix(RESERVED_METADATA_PREFIX) && has_internal_prefix(RESERVED_METADATA_PREFIX_LOWER));
    assert_eq!(SYS_RESERVED_BUCKET_PATH, format!("/{}", SYS_RESERVED_BUCKET));
    assert_eq!(ACCESS_DIRECTIVE, "ACCESS");
}

// ---- bucket statistics ----

#[test]
fn the_upload_latency_is_averaged_per_size_range() {
    let mut latency = ReplicationLatency::default();
    latency.update(10, Duration::from_millis(100));
    latency.update(10, Duration::from_millis(300));
    latency.update(5 << 20, Duration::from_millis(50));
    let by_range = latency.get_upload_latency();
    assert_eq!(by_range.len(), 6);
    assert_eq!(by_range["LESS_THAN_1_KiB"], 200);
    assert_eq!(by_range["LESS_THAN_10_MiB"], 50);
    assert_eq!(by_range["GREATER_THAN_1_GiB"], 0);

    let mut other = ReplicationLatency::default();
    other.update(10, Duration::from_millis(600));
    let merged = latency.merge(&other);
    assert_eq!(merged.get_upload_latency()["LESS_THAN_1_KiB"], 333, "three uploads of 1000 ms in all");
}

fn target_stat(replicated: i64) -> BucketReplicationStat {
    let mut stat = BucketReplicationStat { replicated_size: replicated, replica_size: 1, replicated_count: 2, band_width_limit_in_bytes_per_second: 7, ..Default::default() };
    stat.xfer_rate_lrg = Box::new(measured(30.0));
    stat.xfer_rate_sml = Box::new(measured(10.0));
    stat.fail_stats.addsize(5, Some(&anyhow::anyhow!("failed")));
    stat
}

#[test]
fn the_replication_statistics_of_a_bucket_are_copied_deeply() {
    let mut stats = new_bucket_replication_stats();
    assert!(stats.stats.is_empty());
    assert!(!stats.has_replication_usage());
    stats.replicated_size = 10;
    stats.pending_count = 2;
    stats.stats.insert("arn".into(), target_stat(100));
    let copy = stats.duplicate();
    stats.stats.get_mut("arn").unwrap().replicated_size = 0;
    assert_eq!((copy.replicated_size, copy.pending_count), (10, 2));
    let target = &copy.stats["arn"];
    assert_eq!((target.replicated_size, target.replica_size, target.replicated_count, target.band_width_limit_in_bytes_per_second), (100, 1, 2, 7));
    assert_eq!((target.xfer_rate_lrg.curr(), target.xfer_rate_sml.curr()), (30.0, 10.0));
    assert_eq!(target.fail_stats.since_uptime.count, 1, "the failure counters are copied");
}

#[test]
fn a_target_has_replication_usage_when_it_failed_replicated_or_received() {
    assert!(!BucketReplicationStat::default().has_replication_usage());
    let mut failed = BucketReplicationStat::default();
    failed.fail_stats.addsize(1, Some(&anyhow::anyhow!("failed")));
    assert!(failed.has_replication_usage());
    assert!(BucketReplicationStat { replicated_size: 1, ..Default::default() }.has_replication_usage());
    assert!(BucketReplicationStat { replica_size: 1, ..Default::default() }.has_replication_usage());

    let mut stats = BucketReplicationStats::default();
    stats.stats.insert("idle".into(), BucketReplicationStat::default());
    assert!(!stats.has_replication_usage());
    stats.stats.insert("busy".into(), BucketReplicationStat { replicated_size: 1, ..Default::default() });
    assert!(stats.has_replication_usage());
}

#[test]
fn large_and_small_transfers_are_measured_apart() {
    let mut stat = BucketReplicationStat { xfer_rate_lrg: Box::new(measured(0.0)), xfer_rate_sml: Box::new(measured(0.0)), ..Default::default() };
    stat.update_xfer_rate(MIN_LARGE_OBJ_SIZE, Duration::from_secs(1));
    assert_eq!((stat.xfer_rate_lrg.n, stat.xfer_rate_sml.n), (0, 1), "the limit itself is a small object");
    stat.update_xfer_rate(MIN_LARGE_OBJ_SIZE + 1, Duration::from_secs(1));
    assert_eq!((stat.xfer_rate_lrg.n, stat.xfer_rate_sml.n), (1, 1));
}

#[test]
fn the_name_of_a_replication_metric_is_encoded_as_a_string() {
    let bytes = r_metric_name_marshal_msg(&LARGE.to_string(), Vec::new()).unwrap();
    assert_eq!(bytes, s3lite_msgp::append_string(Vec::new(), "Large"));
    assert_eq!((SMALL, TOTAL), ("Small", "Total"));
}
