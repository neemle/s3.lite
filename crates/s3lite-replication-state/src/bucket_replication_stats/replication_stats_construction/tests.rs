use super::*;

// A target that transferred (its large or small objects peaked) has a total; one that did not has only the two kinds.
#[test]
fn the_rates_of_a_target_have_a_total_only_when_it_transferred() {
    let mut idle_peak = 0.0;
    let idle = target_transfer_stats(&BucketReplicationStat::default(), &mut idle_peak);
    assert!(idle.contains_key(LARGE) && idle.contains_key(SMALL) && !idle.contains_key(TOTAL));

    let mut busy = BucketReplicationStat::default();
    busy.xfer_rate_lrg.avg = 4.0;
    busy.xfer_rate_lrg.peak = 6.0;
    let mut total_peak = 0.0;
    let rates = target_transfer_stats(&busy, &mut total_peak);
    assert_eq!(rates[TOTAL].peak, 6.0);
    assert_eq!(rates[TOTAL].avg, 4.0);
    assert_eq!(total_peak, 6.0);
}

#[test]
fn two_transfer_classes_contribute_to_the_mean_without_losing_a_prior_peak() {
    let mut target = BucketReplicationStat::default();
    target.xfer_rate_lrg.avg = 12.0;
    target.xfer_rate_lrg.peak = 15.0;
    target.xfer_rate_sml.avg = 4.0;
    target.xfer_rate_sml.peak = 7.0;
    let mut total_peak = 20.0;

    let rates = target_transfer_stats(&target, &mut total_peak);
    assert_eq!((rates[LARGE].avg, rates[LARGE].peak), (12.0, 15.0));
    assert_eq!((rates[SMALL].avg, rates[SMALL].peak), (4.0, 7.0));
    assert_eq!((rates[TOTAL].avg, rates[TOTAL].curr, rates[TOTAL].peak), (8.0, 0.0, 20.0));
    assert_eq!(total_peak, 20.0);
}

#[test]
fn node_totals_add_replica_counters_and_all_queue_windows() {
    use crate::bucket_replication_stats::replication_totals::ReplicationTotals;
    use s3lite_types::reloc::replication::{InQueueMetric, QStat};

    let queue = |current, average, peak| ReplQNodeStats {
        q_stats: InQueueMetric {
            curr: QStat { count: current, bytes: current * 64.0 },
            avg: QStat { count: average, bytes: average * 64.0 },
            max: QStat { count: peak, bytes: peak * 64.0 },
        },
        ..Default::default()
    };
    let node = |size, count, nodes| BucketStats {
        replication_stats: BucketReplicationStats { replica_size: size, replica_count: count, ..Default::default() },
        queue_stats: ReplicationQueueStats { nodes, ..Default::default() },
        ..Default::default()
    };
    let mut totals = ReplicationTotals::default();
    totals.add_node(&BucketStats::default());
    totals.add_node(&node(320, 5, vec![queue(2.0, 3.0, 4.0), queue(1.0, 1.0, 2.0)]));
    totals.add_node(&node(128, 2, vec![queue(0.0, 2.0, 3.0)]));

    assert_eq!((totals.replica_size, totals.replica_count), (448, 7));
    assert_eq!((totals.queued.curr.count, totals.queued.curr.bytes), (3.0, 192.0));
    assert_eq!((totals.queued.avg.count, totals.queued.avg.bytes), (6.0, 384.0));
    assert_eq!((totals.queued.max.count, totals.queued.max.bytes), (9.0, 576.0));
    assert_eq!((totals.replicated_size, totals.replicated_count), (0, 0));
    assert!(totals.stats.is_empty());
}

#[test]
fn mrf_snapshot_copies_the_independent_counter_values() {
    use std::sync::atomic::Ordering::SeqCst;

    let counters = ReplicationMRFCounters::default();
    let empty = counters.snapshot();
    assert_eq!((empty.last_failed_count, empty.total_dropped_count, empty.total_dropped_bytes), (0, 0, 0));
    counters.last_failed_count.store(7, SeqCst);
    counters.total_dropped_count.store(3, SeqCst);
    counters.total_dropped_bytes.store(384, SeqCst);

    let first = counters.snapshot();
    counters.last_failed_count.store(1, SeqCst);
    counters.total_dropped_bytes.fetch_add(64, SeqCst);
    let next = counters.snapshot();
    assert_eq!((first.last_failed_count, first.total_dropped_count, first.total_dropped_bytes), (7, 3, 384));
    assert_eq!((next.last_failed_count, next.total_dropped_count, next.total_dropped_bytes), (1, 3, 448));
}

#[test]
fn sampling_without_a_pool_records_zero_active_workers_and_keeps_the_peak() {
    use crate::bucket_replication_metrics::ActiveWorkerStatUpdate;

    let state = ReplState::new();
    let mut workers = ActiveWorkerStat::default();
    workers.update_from(6);
    workers.update(&state);
    assert_eq!((workers.curr, workers.avg, workers.max), (0, 3.0, 6));
}
