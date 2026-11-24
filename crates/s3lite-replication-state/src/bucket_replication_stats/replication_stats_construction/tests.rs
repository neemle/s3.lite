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
