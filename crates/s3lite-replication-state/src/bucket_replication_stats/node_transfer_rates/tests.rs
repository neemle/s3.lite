use super::*;

fn rate(avg: f64, curr: f64, peak: f64) -> XferStats {
    XferStats { avg, curr, peak, ..Default::default() }
}

// The rates of the targets of a node are averaged over the targets that transferred anything; none of them transferred: no rates.
#[test]
fn the_rates_of_a_node_are_the_mean_over_the_targets_that_transferred() {
    assert!(NodeTransferRates::default().into_stats().is_empty());

    let mut node = NodeTransferRates::default();
    node.add(&HashMap::new());
    assert_eq!(node.count, 0, "a target that did not transfer is not counted");
    node.add(&HashMap::from([(LARGE.to_string(), rate(2.0, 4.0, 8.0)), (TOTAL.to_string(), rate(9.0, 9.0, 9.0))]));
    node.add(&HashMap::from([(SMALL.to_string(), rate(1.0, 2.0, 3.0))]));
    assert_eq!(node.count, 2);

    // (the current rate of a rate is measured, not copied: the averages and the peaks are what is added)
    let stats = node.into_stats();
    assert_eq!((stats[LARGE].avg, stats[LARGE].peak), (1.0, 8.0));
    assert_eq!((stats[SMALL].avg, stats[SMALL].peak), (0.5, 3.0));
    assert_eq!((stats[TOTAL].avg, stats[TOTAL].peak), (1.5, 9.0));
}
