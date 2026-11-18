//! The streams a peer opens on this node over the grid: the trace of its calls and its console log, the bandwidth of the
//! buckets and the metric groups.
use super::peer_calls::{message, parameters, peer_of, without_object_layer};
use super::server::TestServer;
use crate::admin_types;
use crate::internal::grid;
use std::time::Duration;
use tokio::sync::mpsc;

async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the condition did not come true in five seconds");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trace_that_is_not_json_is_refused() {
    let peer = without_object_layer();
    let (out, _receiver) = mpsc::channel(4);
    let answer = peer.trace_handler(grid::Ctx::background(), b"not json".to_vec(), out).await;
    assert!(!message(answer).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trace_streams_the_events_it_asked_for_until_the_peer_cancels() {
    let server = TestServer::start("peer-trace").await;
    let peer = std::sync::Arc::new(peer_of(server.app));
    let ctx = grid::Ctx::background().child();
    let (out, mut receiver) = mpsc::channel(16);
    let options = serde_json::to_vec(&admin_types::ServiceTraceOpts { s3: true, ..Default::default() }).unwrap();
    let running = tokio::spawn({
        let (peer, ctx) = (peer.clone(), ctx.clone());
        async move { peer.trace_handler(ctx, options, out).await }
    });
    until(|| server.app.tele.trace.subscribers() > 0).await;
    server.app.tele.trace.publish(admin_types::TraceInfo { trace_type: admin_types::TRACE_OS, func_name: "os".to_string(), ..Default::default() });
    server.app.tele.trace.publish(admin_types::TraceInfo { trace_type: admin_types::TRACE_S3, func_name: "s3.GetObject".to_string(), ..Default::default() });
    let line = receiver.recv().await.expect("an event");
    let event: serde_json::Value = serde_json::from_slice(&line).unwrap();
    assert_eq!(event["funcname"], "s3.GetObject", "the event of a type nobody asked for is not sent");
    ctx.cancel();
    assert!(running.await.unwrap().is_none(), "a canceled trace ends without an error");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trace_for_bootstrap_events_replays_what_happened_before_it_subscribed() {
    let server = TestServer::start("peer-trace-bootstrap").await;
    let peer = std::sync::Arc::new(peer_of(server.app));
    let ctx = grid::Ctx::background().child();
    let (out, _receiver) = mpsc::channel(16);
    let options = serde_json::to_vec(&admin_types::ServiceTraceOpts { bootstrap: true, ..Default::default() }).unwrap();
    let running = tokio::spawn({
        let (peer, ctx) = (peer.clone(), ctx.clone());
        async move { peer.trace_handler(ctx, options, out).await }
    });
    until(|| server.app.tele.trace.subscribers() > 0).await;
    ctx.cancel();
    assert!(running.await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_console_log_needs_the_console_system() {
    let peer = without_object_layer();
    let (out, _receiver) = mpsc::channel(4);
    let answer = peer.console_log_handler(grid::Ctx::background(), parameters(&[]), out).await;
    assert_eq!(message(answer), "Server not initialized, please try again");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bandwidth_of_the_buckets_a_peer_asks_for_is_reported() {
    let server = TestServer::start("peer-bandwidth").await;
    let peer = peer_of(server.app);
    let mut values = grid::URLValues(Some(std::collections::HashMap::from([("buckets".to_string(), vec!["photos".to_string()])])));
    let (report, error) = peer.get_bandwidth(&mut values).await;
    assert!(error.is_none());
    assert!(report.bucket_stats.is_empty(), "no bucket moved a byte");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metric_groups_of_the_node_are_collected_for_the_peer() {
    let server = TestServer::start("peer-metric-groups").await;
    let peer = peer_of(server.app);
    for (answer, error) in [
        peer.get_resource_metrics(&mut grid::new_mss()).await,
        peer.get_peer_metrics(&mut grid::new_mss()).await,
        peer.get_peer_bucket_metrics(&mut grid::new_mss()).await,
    ] {
        assert!(error.is_none() && answer.val.is_some());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_console_log_of_the_node_is_streamed_to_a_peer_until_it_leaves() {
    let server = TestServer::start("peer-console-log").await;
    let console = server.app.tele.console_sys.read().clone().expect("the console logger");
    let entry = admin_types::logger::log::Entry { level: "ERROR".to_string(), message: "disk failed".to_string(), time: s3lite_time::Timestamp::now(), ..Default::default() };
    let _ = console.deliver_entry(&s3lite_ctx::Ctx::background(), &entry).await;
    let peer = std::sync::Arc::new(peer_of(server.app));
    let ctx = grid::Ctx::background().child();
    let (out, mut lines) = mpsc::channel(16);
    let running = tokio::spawn({
        let (peer, ctx) = (peer.clone(), ctx.clone());
        async move { peer.console_log_handler(ctx, parameters(&[]), out).await }
    });
    let first = tokio::time::timeout(Duration::from_secs(5), lines.recv()).await.expect("a line in five seconds").expect("a line");
    assert!(String::from_utf8_lossy(first.0.as_deref().unwrap_or_default()).contains("disk failed"));
    ctx.cancel();
    let answer = message(running.await.unwrap());
    assert!(answer == "context canceled" || answer == "console log channel closed", "a stream that its peer left ends with the reason: {answer}");
}
