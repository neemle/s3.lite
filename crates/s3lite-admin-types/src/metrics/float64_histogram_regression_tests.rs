use super::Float64Histogram;
use crate::RuntimeMetrics;

#[test]
fn histograms_merge_only_when_the_peer_uses_the_same_bucket_boundaries() {
    const METRIC: &str = "/sched/latencies:seconds";
    let peer = |buckets, counts| RuntimeMetrics {
        hist_metrics: [(METRIC.to_string(), Float64Histogram { buckets, counts })].into(),
        n: 1,
        ..Default::default()
    };
    let mut aggregate = RuntimeMetrics::default();
    aggregate.merge(&peer(vec![0.0, 0.001, 0.004], vec![4, 3]));
    aggregate.merge(&peer(vec![0.0, 0.002, 0.004], vec![1, 7]));
    assert_eq!(aggregate.hist_metrics[METRIC].buckets, [0.0, 0.001, 0.004]);
    assert_eq!(aggregate.hist_metrics[METRIC].counts, [4, 3]);

    aggregate.merge(&peer(vec![0.0, 0.001, 0.004], vec![2, 5]));
    assert_eq!(aggregate.hist_metrics[METRIC].counts, [6, 8]);
}
