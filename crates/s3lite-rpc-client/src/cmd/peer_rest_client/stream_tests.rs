use super::grid_tests::peer;
use super::{CONSOLE_LOG_RPC, pause_before_retry};
use crate::admin_types::{LogMask, ServiceTraceOpts};
use crate::internal::grid;
use crate::rpc_test_support::{GridPair, PEER};
use s3lite_rpc_proto::cmd::PEER_REST_LOG_MASK;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

fn register_trace(pair: &GridPair) {
    for manager in [&pair.client, &pair.peer] {
        manager.register_streaming_handler(grid::HANDLER_TRACE, grid::StreamHandler {
            handle: Arc::new(|_, request, out| Box::pin(async move {
                let options: ServiceTraceOpts = serde_json::from_slice(&request).unwrap();
                assert_eq!(serde_json::to_value(options).unwrap(), serde_json::to_value(ServiceTraceOpts::default()).unwrap());
                out.send(b"trace frame".to_vec()).await.unwrap();
                out.send(b"second trace".to_vec()).await.unwrap();
                None
            })), out_capacity: 1, subroute: String::new(),
        }).unwrap();
    }
}

fn register_console(pair: &GridPair) {
    for manager in [&pair.client, &pair.peer] {
        CONSOLE_LOG_RPC.register(manager, Arc::new(|_, request, out| Box::pin(async move {
            assert_eq!(request.get_value(PEER_REST_LOG_MASK), "1");
            out.send(grid::new_bytes_with(b"console frame".to_vec())).await.unwrap();
            out.send(grid::new_bytes_with(b"second log".to_vec())).await.unwrap();
            None
        })), &[]).unwrap();
    }
}

#[tokio::test]
async fn trace_and_console_frames_are_forwarded_and_a_full_subscriber_does_not_block() {
    let pair = GridPair::connected().await;
    register_trace(&pair);
    register_console(&pair);
    let client = peer(&pair, PEER);
    let ctx = pair.ctx.with_timeout(Duration::from_secs(3));
    let (send, mut receive) = mpsc::channel(1);
    client.do_trace(&ctx, &send, ServiceTraceOpts::default()).await;
    assert_eq!(receive.try_recv().unwrap(), b"trace frame");
    assert!(receive.try_recv().is_err());
    client.do_console_log(&ctx, LogMask(1), &send).await;
    assert_eq!(receive.try_recv().unwrap(), b"console frame");
    assert!(receive.try_recv().is_err());
    drop(receive);
    client.do_trace(&ctx, &send, ServiceTraceOpts::default()).await;
}

#[tokio::test]
async fn missing_stream_handlers_and_disconnected_peers_do_not_enqueue_frames() {
    let pair = GridPair::connected().await;
    let (send, mut receive) = mpsc::channel(1);
    for remote in [PEER, "http://unknown-peer.example:9000"] {
        let client = peer(&pair, remote);
        client.do_trace(&pair.ctx, &send, ServiceTraceOpts::default()).await;
        client.do_console_log(&pair.ctx, LogMask(1), &send).await;
    }
    assert!(receive.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn an_active_stream_can_retry_after_the_normal_delay() {
    let start = tokio::time::Instant::now();
    assert!(pause_before_retry(&grid::Ctx::background()).await);
    assert_eq!(start.elapsed(), Duration::from_secs(5));
}

#[tokio::test]
async fn starting_a_trace_or_console_stream_spawns_the_forwarder() {
    let pair = GridPair::connected().await;
    register_trace(&pair);
    register_console(&pair);
    let client = Arc::new(peer(&pair, PEER));
    let ctx = pair.ctx.with_timeout(Duration::from_secs(3));
    let (trace, mut trace_frames) = mpsc::channel(4);
    let (console, mut log_frames) = mpsc::channel(4);
    client.trace(ctx.clone(), trace, ServiceTraceOpts::default());
    client.console_log(ctx.clone(), LogMask(1), console);
    assert_eq!(trace_frames.recv().await.unwrap(), b"trace frame");
    assert_eq!(log_frames.recv().await.unwrap(), b"console frame");
    ctx.cancel();
    while trace_frames.recv().await.is_some() {}
    while log_frames.recv().await.is_some() {}
}
