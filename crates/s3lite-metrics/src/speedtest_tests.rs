//! The bookkeeping of the object speed test that no run of a healthy node reaches: the results that come back in the wrong order and
//! the reads that get slower than the writes.
use super::*;
use std::sync::Arc;

#[path = "speedtest_tests/peer_replies.rs"]
mod peer_replies;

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

#[tokio::test]
async fn a_fixed_concurrency_speed_test_reports_once_when_no_peers_participate() {
    let app = Box::leak(Box::new(AppState::new()));
    app.notify.notification_sys.svc_set(Some(Arc::new(s3lite_service_core::cmd::NoPeers)));
    let options = SpeedTestOpts {
        concurrency_start: 4,
        duration: std::time::Duration::from_secs(2),
        object_size: 1024,
        ..Default::default()
    };
    let mut reports = object_speed_test(app, &Ctx::background(), options);
    let report = reports.recv().await.unwrap();
    assert_eq!((report.concurrent, report.size, report.servers), (4, 1024, 1));
    assert_eq!(report.get_stats.throughput_per_sec, 0);
    assert_eq!(report.put_stats.objects_per_sec, 0);
    assert!(report.get_stats.servers.is_empty());
    assert!(reports.recv().await.is_none());
}

#[test]
fn a_speed_test_reports_rates_per_node_and_per_object() {
    let (mut run, _receiver) = test_run();
    run.options.duration = std::time::Duration::from_secs(2);
    run.options.object_size = 1024;
    run.app.notify.notification_sys.svc_set(Some(Arc::new(s3lite_service_core::cmd::NoPeers)));
    let node = SpeedTestResult {
        endpoint: "rack-node:9000".into(),
        uploads: 8192,
        downloads: 4096,
        ..Default::default()
    };
    run.keep_higher_puts(&[node], 8192, 4096);

    let report = run.current_result();
    assert_eq!((report.put_stats.throughput_per_sec, report.put_stats.objects_per_sec), (4096, 4));
    assert_eq!((report.get_stats.throughput_per_sec, report.get_stats.objects_per_sec), (2048, 2));
    let server = &report.get_stats.servers[0];
    assert_eq!(
        (server.endpoint.as_str(), server.throughput_per_sec, server.objects_per_sec),
        ("rack-node:9000", 2048, 2),
    );
    assert!(server.err.is_empty());
}

#[test]
fn the_initial_speed_test_diagnoses_a_missing_transfer_and_later_preserves_peer_errors() {
    let (mut run, _receiver) = test_run();
    let mut node = SpeedTestResult { uploads: 1024, ..Default::default() };
    assert!(run.node_error(&node).contains("no results for downloads upon first attempt"));
    (node.uploads, node.downloads) = (0, 1024);
    assert!(run.node_error(&node).contains("no results for uploads upon first attempt"));

    run.concurrency += 2;
    node.error = "peer deadline expired".into();
    assert_eq!(run.node_error(&node), "peer deadline expired");
}
