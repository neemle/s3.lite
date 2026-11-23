//! The drive I/O arithmetic of the v3 cache: what a drive did between two samples of its kernel counters.

use super::*;
use crate::cmd::AppState;
use std::time::Duration;
use std::collections::HashMap;
use std::time::SystemTime;
use s3lite_admin_types as admin_types;
use crate::cmd::get_diff_stats;
use crate::cmd::get_drive_io_stat_metrics;
use crate::cmd::new_cluster_storage_info_cache;
use crate::cmd::new_data_usage_info_cache;
use crate::cmd::new_drive_metrics_cache;
use crate::cmd::new_e_set_health_result_cache;
fn stats(base: u64) -> admin_types::DiskIOStats {
    admin_types::DiskIOStats {
        read_i_os: base,
        write_i_os: base,
        read_sectors: base,
        write_sectors: base,
        read_ticks: base,
        write_ticks: base,
        total_ticks: base,
        ..Default::default()
    }
}

fn counters(drive: &str, stats: admin_types::DiskIOStats) -> HashMap<String, admin_types::DiskIOStats> {
    HashMap::from([(drive.to_string(), stats)])
}

#[test]
fn growing_counters_give_the_difference() {
    let diff = get_diff_stats(&stats(10), &stats(25));
    assert_eq!((diff.read_i_os, diff.write_i_os, diff.read_sectors, diff.write_sectors, diff.read_ticks, diff.write_ticks, diff.total_ticks), (15, 15, 15, 15, 15, 15, 15));
}

#[test]
fn counters_that_restarted_are_no_activity_not_a_panic() {
    // Found by the live smoke: a drive was wiped, its kernel counters restarted and a debug build panicked in the metrics task.
    let diff = get_diff_stats(&stats(1_000), &stats(3));
    assert_eq!((diff.read_i_os, diff.write_i_os, diff.read_sectors, diff.write_sectors, diff.read_ticks, diff.write_ticks, diff.total_ticks), (0, 0, 0, 0, 0, 0, 0));
}

#[test]
fn the_activity_of_a_drive_is_given_per_second_with_the_average_wait_of_a_request() {
    let activity = admin_types::DiskIOStats { read_i_os: 100, read_sectors: 2_048, read_ticks: 500, write_i_os: 50, write_sectors: 1_024, write_ticks: 400, total_ticks: 5_000, ..Default::default() };
    let metrics = get_drive_io_stat_metrics(&activity, Duration::from_secs(10));
    assert_eq!(metrics.reads_per_sec, 10.0);
    assert_eq!(metrics.reads_kb_per_sec, 2_048.0 * 512.0 / 1024.0 / 10.0);
    assert_eq!(metrics.reads_await, 5.0);
    assert_eq!(metrics.writes_per_sec, 5.0);
    assert_eq!(metrics.writes_kb_per_sec, 1_024.0 * 512.0 / 1024.0 / 10.0);
    assert_eq!(metrics.writes_await, 8.0);
    assert_eq!(metrics.perc_util, 50.0);
}

#[test]
fn a_drive_that_served_no_request_waited_for_none() {
    let metrics = get_drive_io_stat_metrics(&admin_types::DiskIOStats { read_ticks: 9, write_ticks: 9, ..Default::default() }, Duration::from_secs(10));
    assert_eq!((metrics.reads_await, metrics.writes_await), (0.0, 0.0));
    assert_eq!((metrics.reads_per_sec, metrics.writes_per_sec, metrics.perc_util), (0.0, 0.0, 0.0));
}

#[test]
fn the_first_samples_of_a_drive_have_nothing_to_compare_with() {
    let mut previous = PreviousDriveStats::default();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    assert!(previous.io_metrics_since(counters("/d1", stats(10)), start).is_empty());
    assert_eq!(previous.taken_at, Some(start));
}

#[test]
fn samples_less_than_a_second_apart_are_not_compared_and_the_later_ones_are() {
    let mut previous = PreviousDriveStats::default();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    previous.io_metrics_since(counters("/d1", stats(10)), start);
    assert!(previous.io_metrics_since(counters("/d1", stats(20)), start + Duration::from_millis(500)).is_empty());
    let mut both = counters("/d1", stats(120));
    both.insert("/d2".to_string(), stats(7));
    let metrics = previous.io_metrics_since(both, start + Duration::from_millis(10_500));
    assert_eq!(metrics.len(), 1, "a drive that has no earlier sample is left out");
    assert_eq!(metrics["/d1"].reads_per_sec, 10.0, "100 reads in the 10 seconds since the second sample");
}

#[test]
fn a_clock_that_went_backwards_compares_nothing() {
    let mut previous = PreviousDriveStats::default();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    previous.io_metrics_since(counters("/d1", stats(10)), start);
    assert!(previous.io_metrics_since(counters("/d1", stats(20)), start - Duration::from_secs(5)).is_empty());
}

fn bare() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn a_node_without_object_layer_has_empty_usage_health_and_drives() {
    let app = bare();
    assert!(new_data_usage_info_cache(&app.infra).get_value().unwrap().last_update.is_zero());
    assert!(new_e_set_health_result_cache(&app.infra).get_value().unwrap().es_health.is_empty());
    assert_eq!(new_drive_metrics_cache(app).get_value().unwrap().total_drives, 0);
    assert_eq!(new_cluster_storage_info_cache(&app.infra).get_value().unwrap().total_drives, 0);
}
