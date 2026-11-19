//! `getDiffStats` (drive IO counters between two samples): found by the live smoke, a debug server panicked in the metrics
//! task ("attempt to subtract with overflow") after a drive was wiped and its kernel counters restarted.
use s3lite_admin_types::metrics::DiskIOStats;
use s3lite_services::cmd::get_diff_stats;

fn stats(n: u64) -> DiskIOStats {
    DiskIOStats { read_i_os: n, write_i_os: n, read_sectors: n, write_sectors: n, read_ticks: n, write_ticks: n, total_ticks: n, ..Default::default() }
}

#[test]
fn growing_counters_give_the_difference() {
    let diff_stats = get_diff_stats(&stats(10), &stats(25));
    assert_eq!((diff_stats.read_i_os, diff_stats.write_i_os, diff_stats.read_sectors, diff_stats.write_sectors, diff_stats.read_ticks, diff_stats.write_ticks, diff_stats.total_ticks), (15, 15, 15, 15, 15, 15, 15));
}

#[test]
fn counters_that_restarted_are_no_activity_not_a_panic() {
    let diff_stats = get_diff_stats(&stats(1_000), &stats(3));
    assert_eq!((diff_stats.read_i_os, diff_stats.write_i_os, diff_stats.read_sectors, diff_stats.write_sectors, diff_stats.read_ticks, diff_stats.write_ticks, diff_stats.total_ticks), (0, 0, 0, 0, 0, 0, 0));
}
