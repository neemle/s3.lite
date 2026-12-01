use std::sync::Arc;
use std::time::Duration;

use s3lite_admin_types::{LOG_MASK_ERROR, LOG_MASK_WARNING, LogMask, ServiceTraceOpts};
use s3lite_grid::internal::grid;
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_rpc_proto::cmd::PEER_REST_LOG_MASK;
use tokio::sync::mpsc;

use super::peer_grid_tests::peer_client;
use super::{GridPeer, WAIT, grid_stream};
use crate::DefaultRpcClientHost;
use crate::cmd::{new_peer_rest_client, pause_before_retry};

#[tokio::test]
async fn trace_stream_serializes_filters_and_keeps_queued_traces_when_the_subscriber_is_slow() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_TRACE, "", 2);
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    let opts = ServiceTraceOpts {
        s3: true,
        only_errors: true,
        threshold: Duration::from_millis(25),
        ..Default::default()
    };
    let first = br#"{"path":"catalog/first","status":503}"#.to_vec();
    let second = br#"{"path":"catalog/second","status":500}"#.to_vec();
    let (tx, mut rx) = mpsc::channel(1);
    let ((), request) = grid_stream(
        &mut peer.wire,
        client.do_trace(&ctx, &tx, opts.clone()),
        grid::HANDLER_TRACE,
        None,
        vec![first.clone(), second],
        None,
    )
    .await;
    let sent: ServiceTraceOpts = serde_json::from_slice(&request).unwrap();
    assert_eq!(sent, opts);
    assert_eq!(rx.try_recv().unwrap(), first);
    assert!(matches!(rx.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn console_subscription_sends_the_mask_and_ends_when_canceled() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_CONSOLE_LOG, "", 100);
    let client = Arc::new(peer_client(&peer));
    let subscription = peer.ctx.child();
    let ctx = grid::Ctx::from(subscription.to_token());
    let kind = LogMask(LOG_MASK_ERROR.0 | LOG_MASK_WARNING.0);
    let payload = br#"{"level":"ERROR","message":"write failed"}"#.to_vec();
    let response = grid::new_bytes_with(payload.clone()).marshal_msg(Vec::new()).unwrap();
    let (tx, mut rx) = mpsc::channel(1);
    client.console_log(ctx, kind, tx);
    let (first, request) = grid_stream(
        &mut peer.wire,
        rx.recv(),
        grid::HANDLER_CONSOLE_LOG,
        None,
        vec![response],
        None,
    )
    .await;
    assert_eq!(first, Some(payload));
    let mut keys = grid::new_mss();
    assert!(keys.unmarshal_msg(&request).unwrap().is_empty());
    assert_eq!(keys.get_value(PEER_REST_LOG_MASK), kind.0.to_string());
    subscription.cancel();
    assert!(
        tokio::time::timeout(WAIT + Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn console_stream_keeps_its_first_message_when_the_subscriber_buffer_is_full() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_CONSOLE_LOG, "", 100);
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    let (tx, mut rx) = mpsc::channel(1);
    let first = br#"{"level":"ERROR","message":"write failed"}"#.to_vec();
    let next = br#"{"level":"ERROR","message":"write timed out"}"#.to_vec();
    let frames = [first.clone(), next]
        .into_iter()
        .map(|message| grid::new_bytes_with(message).marshal_msg(Vec::new()).unwrap())
        .collect();
    let ((), _) = grid_stream(
        &mut peer.wire,
        client.do_console_log(&ctx, LOG_MASK_ERROR, &tx),
        grid::HANDLER_CONSOLE_LOG,
        None,
        frames,
        None,
    )
    .await;
    assert_eq!(rx.try_recv().unwrap(), first);
    assert!(matches!(rx.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn trace_subscription_forwards_the_first_entry_then_honors_cancellation() {
    let mut peer = GridPeer::connect().await;
    peer.register_stream(grid::HANDLER_TRACE, "", 1);
    let client = Arc::new(peer_client(&peer));
    let subscription = peer.ctx.child();
    let ctx = grid::Ctx::from(subscription.to_token());
    let first = br#"{"path":"catalog/first","status":503}"#.to_vec();
    let (tx, mut rx) = mpsc::channel(1);
    let opts = ServiceTraceOpts {
        s3: true,
        ..Default::default()
    };
    client.trace(ctx, tx, opts.clone());
    let (actual, request) = grid_stream(
        &mut peer.wire,
        rx.recv(),
        grid::HANDLER_TRACE,
        None,
        vec![first.clone()],
        None,
    )
    .await;
    assert_eq!(actual, Some(first));
    assert_eq!(serde_json::from_slice::<ServiceTraceOpts>(&request).unwrap(), opts);
    subscription.cancel();
    assert!(
        tokio::time::timeout(WAIT + Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn trace_and_console_open_fail_cleanly_before_grid_start_or_handler_registration() {
    let address = must_parse_host("node-a.example.test:9000");
    let cold = new_peer_rest_client(&address, "", Arc::new(DefaultRpcClientHost));
    let ctx = grid::Ctx::default();
    let (tx, mut rx) = mpsc::channel(1);
    cold.do_trace(&ctx, &tx, ServiceTraceOpts::default()).await;
    cold.do_console_log(&ctx, LOG_MASK_ERROR, &tx).await;
    assert!(matches!(rx.try_recv(), Err(mpsc::error::TryRecvError::Empty)));

    let peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    client.do_trace(&ctx, &tx, ServiceTraceOpts::default()).await;
    assert!(matches!(rx.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
}

#[tokio::test(start_paused = true)]
async fn retry_backoff_delays_an_active_subscription_and_skips_a_canceled_one() {
    let ctx = s3lite_ctx::Ctx::background().child();
    let grid_ctx = grid::Ctx::from(ctx.to_token());
    let started = tokio::time::Instant::now();
    assert!(pause_before_retry(&grid_ctx).await);
    assert_eq!(started.elapsed(), Duration::from_secs(5));
    ctx.cancel();
    let canceled = tokio::time::Instant::now();
    assert!(!pause_before_retry(&grid_ctx).await);
    assert_eq!(canceled.elapsed(), Duration::ZERO);
}
