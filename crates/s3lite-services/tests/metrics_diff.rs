//! `getDiffStats` (drive IO counters between two samples): found by the live smoke, a debug server panicked in the metrics
//! task ("attempt to subtract with overflow") after a drive was wiped and its kernel counters restarted.
#![allow(non_snake_case)]
use s3lite_admin_types::metrics::DiskIOStats;
use s3lite_services::cmd::getDiffStats;

fn stats(n: u64) -> DiskIOStats {
    DiskIOStats { ReadIOs: n, WriteIOs: n, ReadSectors: n, WriteSectors: n, ReadTicks: n, WriteTicks: n, TotalTicks: n, ..Default::default() }
}

#[test]
fn growing_counters_give_the_difference() {
    let d = getDiffStats(&stats(10), &stats(25));
    assert_eq!((d.ReadIOs, d.WriteIOs, d.ReadSectors, d.WriteSectors, d.ReadTicks, d.WriteTicks, d.TotalTicks), (15, 15, 15, 15, 15, 15, 15));
}

#[test]
fn counters_that_restarted_are_no_activity_not_a_panic() {
    let d = getDiffStats(&stats(1_000), &stats(3));
    assert_eq!((d.ReadIOs, d.WriteIOs, d.ReadSectors, d.WriteSectors, d.ReadTicks, d.WriteTicks, d.TotalTicks), (0, 0, 0, 0, 0, 0, 0));
}
