use crate::it_tests::common::*;
use crate::cmd::*;
use s3lite_admin_types as admin_types;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::{RemoteErr, TestGrid};
use s3lite_http::internal::rest;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use crate::it_tests::peer_calls::info_outcomes::{binary_release, build_gob_answers, check_drive_speed_test, check_netperf_and_profiles, check_replication_mrf, check_simple_calls, check_verify_binary, gctx, gob_reply, pair, peer_with, profile_data, release_url};

async fn check_successful_calls(server: &FakeServer, client: &PeerRESTClient, ctx: &grid::Ctx, release: &BinaryRelease<'_>) {
    check_drive_speed_test(server, client, ctx).await;
    check_netperf_and_profiles(client, ctx, &profile_data()).await;
    check_replication_mrf(client, ctx).await;
    check_simple_calls(client, ctx).await;
    check_verify_binary(server, client, ctx, release).await;
}

// a drive speed test that reports its own error
async fn check_reported_speed_error(client: &PeerRESTClient, ctx: &grid::Ctx) {
    assert_eq!(client.drive_speed_test(ctx, admin_types::DriveSpeedTestOpts::default()).await.unwrap_err().to_string(), "drive too slow");
}

// a body that is no gob
async fn check_broken_bodies(client: &PeerRESTClient, ctx: &grid::Ctx) {
    assert!(client.drive_speed_test(ctx, admin_types::DriveSpeedTestOpts::default()).await.is_err());
    assert!(client.netperf(ctx, Duration::from_secs(1)).await.is_err());
    assert!(client.download_profile_data(ctx).await.is_err());
    let mut broken = client.get_replication_mrf(ctx, "b").await.unwrap();
    assert!(broken.recv().await.is_none());
}

// a peer that answers 500
async fn check_status_errors(client: &PeerRESTClient, ctx: &grid::Ctx, release: &BinaryRelease<'_>) {
    check_status_errors_of_plain_calls(client, ctx).await;
    check_status_errors_of_body_calls(client, ctx, release).await;
}

async fn check_status_errors_of_plain_calls(client: &PeerRESTClient, ctx: &grid::Ctx) {
    assert!(client.start_profiling(ctx, "cpu").await.is_err());
    assert!(client.commit_binary(ctx).await.is_err());
    assert!(client.drive_speed_test(ctx, admin_types::DriveSpeedTestOpts::default()).await.is_err());
    assert!(client.netperf(ctx, Duration::from_secs(1)).await.is_err());
    assert!(client.download_profile_data(ctx).await.is_err());
}

async fn check_status_errors_of_body_calls(client: &PeerRESTClient, ctx: &grid::Ctx, release: &BinaryRelease<'_>) {
    assert!(client.dev_null(ctx, rest::RequestBody::Buffer(bytes::Bytes::new())).await.is_err());
    assert!(client.get_replication_mrf(ctx, "b").await.is_err());
    assert!(client.verify_binary(ctx, release, rest::RequestBody::Buffer(bytes::Bytes::new())).await.is_err());
}

async fn check_failing_calls(client: &PeerRESTClient, ctx: &grid::Ctx, mode: &Mutex<&'static str>, release: &BinaryRelease<'_>) {
    *mode.lock().unwrap() = "slow";
    check_reported_speed_error(client, ctx).await;
    *mode.lock().unwrap() = "broken";
    check_broken_bodies(client, ctx).await;
    *mode.lock().unwrap() = "garbled";
    assert!(client.drive_speed_test(ctx, admin_types::DriveSpeedTestOpts::default()).await.is_err());
    *mode.lock().unwrap() = "error";
    check_status_errors(client, ctx, release).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rest_calls_of_a_peer_decode_gob_answers_and_report_failures() {
    let answers = build_gob_answers(&profile_data());
    let mode = Arc::new(Mutex::new("ok"));
    let state = mode.clone();
    let server = FakeServer::start(move |seen| {
        let method = seen.path.rsplit('/').next().unwrap().to_string();
        let mode = *state.lock().unwrap();
        gob_reply(&answers, mode, &method)
    })
    .await;
    let client = peer_with(None, &server.host());
    let ctx = gctx();
    let url = release_url();
    let release = binary_release(&url);

    check_successful_calls(&server, &client, &ctx, &release).await;
    check_failing_calls(&client, &ctx, &mode, &release).await;
    // the receiver of the MRF entries goes away: the reader task ends
    *mode.lock().unwrap() = "ok";
    let tasks = tokio::runtime::Handle::current().metrics();
    drop(client.get_replication_mrf(&ctx, "b").await.unwrap());
    // the reader finds the receiver gone at its first entry and ends: the tasks of the runtime stay as they are for a while
    let quiet = async {
        let (mut last, mut stable) = (tasks.num_alive_tasks(), 0);
        while stable < 10 {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let now = tasks.num_alive_tasks();
            stable = if now == last { stable + 1 } else { 0 };
            last = now;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), quiet).await.expect("the reader of the dropped receiver ends");
    // the context ends while the reader waits for room (two entries, the channel holds one, nobody reads): the reader ends, closes the channel
    let ended = gctx().child();
    let mut entries = client.get_replication_mrf(&ended, "b").await.unwrap();
    ended.cancel();
    while tokio::time::timeout(Duration::from_secs(30), entries.recv()).await.expect("the channel is closed when the context ends").is_some() {}
    assert_eq!(client.string(), client.host.string());
    client.close().unwrap();
}

async fn trace_frame(ctx: grid::Ctx, out: mpsc::Sender<Vec<u8>>) -> Option<RemoteErr> {
    let _ = out.send(b"trace frame".to_vec()).await;
    ctx.cancelled().await;
    None
}

async fn log_line(ctx: grid::Ctx, out: mpsc::Sender<grid::Bytes>) -> Option<RemoteErr> {
    let _ = out.send(grid::new_bytes_with(b"log line".to_vec())).await;
    ctx.cancelled().await;
    None
}

fn register_trace_frames(grid: &TestGrid) {
    let handle: grid::StreamHandlerFn = Arc::new(|ctx: grid::Ctx, _payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>| Box::pin(trace_frame(ctx, out)));
    for manager in &grid.managers {
        manager.register_streaming_handler(grid::HANDLER_TRACE, grid::StreamHandler { handle: handle.clone(), subroute: String::new(), out_capacity: 4 }).unwrap();
    }
}

fn register_log_lines(manager: &grid::Manager) {
    CONSOLE_LOG_RPC
        .register(manager, Arc::new(|ctx: grid::Ctx, _parameters: grid::MSS, out: mpsc::Sender<grid::Bytes>| Box::pin(log_line(ctx, out))), &[])
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn trace_and_console_log_streams_forward_frames_until_the_context_ends() {
    let (grid, client) = pair().await;
    let client = Arc::new(client);
    register_trace_frames(&grid);
    register_log_lines(&grid.managers[0]);
    register_log_lines(&grid.managers[1]);

    let context = gctx().child();
    let (trace_tx, mut trace_rx) = mpsc::channel(8);
    client.trace(context.clone(), trace_tx, admin_types::ServiceTraceOpts::default());
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), trace_rx.recv()).await.unwrap().unwrap(), b"trace frame");
    let (log_tx, mut log_rx) = mpsc::channel(8);
    client.console_log(context.clone(), admin_types::LOG_MASK_ALL, log_tx);
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), log_rx.recv()).await.unwrap().unwrap(), b"log line");
    context.cancel();
    grid.cleanup();
}

async fn flood_trace(out: mpsc::Sender<Vec<u8>>) -> Option<RemoteErr> {
    for _ in 0..6 {
        let _ = out.send(b"x".to_vec()).await;
    }
    None
}

async fn flood_console_log(out: mpsc::Sender<grid::Bytes>) -> Option<RemoteErr> {
    for _ in 0..6 {
        let _ = out.send(grid::new_bytes_with(b"y".to_vec())).await;
    }
    None
}

fn register_flooding_handlers(grid: &TestGrid) {
    let handle: grid::StreamHandlerFn = Arc::new(|_ctx: grid::Ctx, _payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>| Box::pin(flood_trace(out)));
    for manager in &grid.managers {
        manager.register_streaming_handler(grid::HANDLER_TRACE, grid::StreamHandler { handle: handle.clone(), subroute: String::new(), out_capacity: 8 }).unwrap();
        CONSOLE_LOG_RPC
            .register(manager, Arc::new(|_ctx: grid::Ctx, _parameters: grid::MSS, out: mpsc::Sender<grid::Bytes>| Box::pin(flood_console_log(out))), &[])
            .unwrap();
    }
}

// a receiver with room for one frame that nobody reads, and one that is closed: the frames are dropped
async fn stream_into_blocked_receivers(client: &Arc<PeerRESTClient>) {
    let context = gctx().child();
    let (full_tx, full_rx) = mpsc::channel(1);
    client.trace(context.clone(), full_tx.clone(), admin_types::ServiceTraceOpts::default());
    client.console_log(context.clone(), admin_types::LOG_MASK_ALL, full_tx);
    let (closed_tx, closed_rx) = mpsc::channel(1);
    drop(closed_rx);
    client.trace(context.clone(), closed_tx.clone(), admin_types::ServiceTraceOpts::default());
    client.console_log(context.clone(), admin_types::LOG_MASK_ALL, closed_tx);
    tokio::time::sleep(Duration::from_millis(500)).await;
    context.cancel();
    drop(full_rx);
}

// a peer with no grid connection: the stream calls end at once and the retrying wrapper stops with its context
async fn stream_from_missing_peer() {
    let offline = Arc::new(peer_with(None, "127.0.0.1:9"));
    let ended = gctx().child();
    ended.cancel();
    let (tx, _rx) = mpsc::channel(1);
    offline.trace(ended.clone(), tx.clone(), admin_types::ServiceTraceOpts::default());
    offline.console_log(ended, admin_types::LOG_MASK_ALL, tx);
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_or_closed_receiver_does_not_hold_the_streams_back_and_streams_to_a_missing_peer_end() {
    let (grid, client) = pair().await;
    let client = Arc::new(client);
    register_flooding_handlers(&grid);
    stream_into_blocked_receivers(&client).await;
    stream_from_missing_peer().await;
    grid.cleanup();
}
