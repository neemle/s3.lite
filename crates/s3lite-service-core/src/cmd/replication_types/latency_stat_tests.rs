use super::*;

#[test]
fn a_faster_replication_sample_does_not_replace_the_peak() {
    let mut latency = LatencyStat::default();
    let slow = Duration::from_millis(30);
    latency.update(slow);
    assert_eq!(
        (latency.n, latency.curr, latency.avg, latency.peak),
        (1, slow, slow, slow)
    );

    latency.update(Duration::from_millis(10));
    assert_eq!(latency.n, 2);
    assert_eq!(latency.peak, slow);
    assert_eq!(latency.curr, Duration::from_millis(20));
    assert_eq!(latency.avg, Duration::from_millis(25));
}
