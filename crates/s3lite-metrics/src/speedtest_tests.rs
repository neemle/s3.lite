//! The bookkeeping of the object speed test that no run of a healthy node reaches: the results that come back in the wrong order and
//! the reads that get slower than the writes.
use super::*;

fn test_run() -> (ObjectSpeedTest, mpsc::Receiver<admin_types::SpeedTestResult>) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (sender, receiver) = mpsc::channel(1);
    (ObjectSpeedTest::new(app, CancellationToken::new(), SpeedTestOpts { concurrency_start: 4, ..Default::default() }, sender), receiver)
}

#[test]
fn the_results_are_ordered_by_the_endpoint_of_their_node() {
    let (first, second) = (SpeedTestResult { endpoint: "a:9000".to_string(), ..Default::default() }, SpeedTestResult { endpoint: "b:9000".to_string(), ..Default::default() });
    assert_eq!(by_endpoint(&first, &second), std::cmp::Ordering::Less);
    assert_eq!(by_endpoint(&second, &first), std::cmp::Ordering::Greater);
}

#[test]
fn the_results_with_the_highest_writes_are_kept() {
    let (mut run, _receiver) = test_run();
    let results = [SpeedTestResult { uploads: 5, downloads: 3, ..Default::default() }];
    run.keep_higher_puts(&results, 5, 3);
    assert_eq!((run.throughput_highest_put, run.throughput_highest_get, run.throughput_highest_results.len()), (5, 3, 1));
    run.keep_higher_puts(&[], 4, 9);
    assert_eq!((run.throughput_highest_put, run.throughput_highest_get, run.throughput_highest_results.len()), (5, 3, 1), "lower writes change nothing");
}
