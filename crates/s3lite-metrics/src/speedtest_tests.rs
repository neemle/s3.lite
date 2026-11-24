//! The bookkeeping of the object speed test that no run of a healthy node reaches: the results that come back in the wrong order and
//! the reads that get slower than the writes.
use super::*;
use std::sync::Arc;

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

#[tokio::test]
async fn a_run_of_a_client_that_is_gone_ends_before_it_measures() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (sender, mut receiver) = mpsc::channel(1);
    let ctx = CancellationToken::new();
    ctx.cancel();
    ObjectSpeedTest::new(app, ctx, SpeedTestOpts::default(), sender).run().await;
    assert!(receiver.recv().await.is_none(), "nothing was measured or sent");
}

#[tokio::test]
async fn a_result_nobody_takes_is_not_sent_when_the_client_leaves() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.notify.notification_sys.write() = Some(Arc::new(s3lite_service_core::cmd::NoPeers));
    let (sender, _receiver) = mpsc::channel(1);
    let ctx = CancellationToken::new();
    let run = ObjectSpeedTest::new(app, ctx.clone(), SpeedTestOpts { duration: std::time::Duration::from_secs(1), object_size: 1, ..Default::default() }, sender);
    run.sender.try_send(admin_types::SpeedTestResult::default()).expect("the room of the channel");
    ctx.cancel();
    assert!(!run.report().await, "the channel is full and the client is gone");
}
