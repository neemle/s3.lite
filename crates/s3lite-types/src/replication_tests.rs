//! The timed replication counters: the last minute, the last hour and the time since the server started.
use anyhow::anyhow;
use crate::reloc::replication::{RTimedMetrics, ReplicationLastHour, ReplicationLastMinute};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_s3client::ErrorResponse;

fn denied() -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { code: "AccessDenied".into(), ..Default::default() })
}

#[test]
fn a_replicated_size_is_counted_in_every_window() {
    let mut metrics = RTimedMetrics::default();
    metrics.addsize(100, None);
    metrics.addsize(50, None);
    let stats = metrics.to_metric();
    assert_eq!((stats.totals.count, stats.totals.bytes), (2.0, 150));
    assert_eq!((stats.last_minute.count, stats.last_minute.bytes), (2.0, 150));
    assert_eq!((stats.last_hour.count, stats.last_hour.bytes), (2.0, 150));
    assert!(stats.err_counts.is_empty());
}

#[test]
fn only_an_access_denied_failure_is_counted_as_an_error() {
    let mut metrics = RTimedMetrics::default();
    metrics.addsize(1, Some(&denied()));
    metrics.addsize(1, Some(&denied().context("while replicating")));
    metrics.addsize(1, Some(&anyhow::anyhow!("other")));
    metrics.addsize(1, Some(&anyhow::Error::new(ErrorResponse { code: "SlowDown".into(), ..Default::default() })));
    assert_eq!(metrics.to_metric().err_counts["AccessDenied"], 2);
    assert_eq!(metrics.err_counts.len(), 1);
    assert_eq!(metrics.since_uptime.count, 4, "a failed copy is counted as well");
}

#[test]
fn the_metrics_of_two_nodes_are_added() {
    let mut first = RTimedMetrics::default();
    first.addsize(10, Some(&denied()));
    let mut second = RTimedMetrics::default();
    second.addsize(20, Some(&denied()));
    second.addsize(5, None);

    let merged = first.merge(&second);
    assert_eq!((merged.since_uptime.count, merged.since_uptime.bytes), (3, 35));
    assert_eq!(merged.err_counts["AccessDenied"], 2);
    let stats = merged.to_metric();
    assert_eq!((stats.last_minute.bytes, stats.last_hour.bytes), (35, 35));
}

#[test]
fn the_hour_forgets_the_minutes_that_passed() {
    let mut hour = ReplicationLastHour::default();
    hour.totals[10].n = 1;
    hour.totals[11].n = 2;
    hour.last_min = 11;

    hour.forward_to(5);
    assert_eq!(hour.last_min, 11, "time never goes back");
    hour.forward_to(13);
    assert_eq!((hour.totals[10].n, hour.totals[11].n, hour.totals[12].n, hour.last_min), (1, 2, 0, 13));
    hour.forward_to(13 + 60);
    assert!(hour.totals.iter().all(|slot| slot.n == 0));
}

#[test]
fn the_hours_of_two_nodes_are_added_minute_by_minute() {
    let mut first = ReplicationLastHour::default();
    first.totals[3].n = 1;
    first.totals[3].size = 10;
    first.last_min = 3;
    let mut second = ReplicationLastHour::default();
    second.totals[7].n = 2;
    second.last_min = 7;

    for merged in [first.merge(&second), second.merge(&first)] {
        assert_eq!((merged.last_min, merged.totals[3].size, merged.totals[7].n), (7, 10, 2));
    }
}

#[test]
fn the_minute_counts_the_size_one_second_ago() {
    let mut minute = ReplicationLastMinute::default();
    minute.addsize(7);
    minute.addsize(8);
    let total = minute.get_total();
    assert_eq!((total.n, total.size), (2, 15));
    let doubled = minute.merge(&minute.clone());
    assert_eq!(doubled.get_total().size, 30);
}
