//! Single calls and streams at the edges: answers that come too late, duplicated stream openings, empty messages and
//! mux clients that were closed before they were used.
use crate::support::{RawPeer, ServerUnderTest};
use s3lite_grid::internal::grid::{
    ERR_DISCONNECTED, FLAG_EOF, Manager, Message, OP_REQUEST, OP_RESPONSE, Receiver, Sender,
    setup_test_grid,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_TEST, HANDLER_TEST2, RemoteErr, Requester, StreamHandler, StreamHandlerFn,
};
use super::support::{connection, grid, manager, stream};
use base64::Engine as _;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

fn register_slow(manager: &Manager, delay: Duration) {
    manager
        .register_single_handler(
            HANDLER_TEST,
            Arc::new(move |payload: Vec<u8>| {
                std::thread::sleep(delay);
                if payload == b"fail" {
                    (None, Some(RemoteErr("failed late".to_string())))
                } else {
                    (Some(payload), None)
                }
            }),
            &[],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_that_is_ready_after_the_deadline_of_the_request_is_dropped() {
    let sut = ServerUnderTest::start().await;
    register_slow(&sut.manager, Duration::from_millis(300));
    let mut peer = RawPeer::connect(&sut).await;
    for (mux_id, payload) in [(1, &b"late"[..]), (2, &b"fail"[..])] {
        peer.send(Message { op: OP_REQUEST, mux_id, handler: HANDLER_TEST, flags: FLAG_EOF, deadline_ms: 50, payload: Some(payload.to_vec()), ..Default::default() }).await;
    }
    // nothing comes back for either of them
    let answered = tokio::time::timeout(Duration::from_millis(900), peer.next(|message| message.op == OP_RESPONSE)).await;
    assert!(answered.is_err(), "an answer after the deadline must not be sent");
    // a request with a long deadline is answered
    peer.send(Message { op: OP_REQUEST, mux_id: 3, handler: HANDLER_TEST, flags: FLAG_EOF, deadline_ms: 5000, payload: Some(b"in time".to_vec()), ..Default::default() }).await;
    assert_eq!(peer.next(|message| message.op == OP_RESPONSE).await.payload.as_deref(), Some(&b"in time"[..]));
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn empty_messages_are_ignored_and_a_stream_opened_twice_is_one_stream() {
    let sut = ServerUnderTest::start().await;
    sut.manager.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &[]).unwrap();
    let opened = Arc::new(parking_lot::Mutex::new(0));
    let counter = opened.clone();
    let handle: StreamHandlerFn = Arc::new(move |ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        *counter.lock() += 1;
        Box::pin(async move {
            ctx.cancelled().await;
            None
        })
    });
    sut.manager.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle, subroute: String::new(), out_capacity: 1 }).unwrap();
    let mut peer = RawPeer::connect(&sut).await;
    sut.connection().send(&Ctx::background(), vec![]).await;
    peer.connect_mux(1, HANDLER_TEST2, b"x").await;
    peer.connect_mux(1, HANDLER_TEST2, b"x").await;
    peer.request(2, HANDLER_TEST, b"after the empty message").await;
    assert_eq!(peer.next(|message| message.op == OP_RESPONSE).await.payload.as_deref(), Some(&b"after the empty message"[..]));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(*opened.lock(), 1);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mux_client_that_was_closed_before_its_call_reports_the_disconnect() {
    let grid = setup_test_grid(2).await.unwrap();
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    let handle: StreamHandlerFn = Arc::new(|_ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> { Box::pin(async { None }) });
    grid.managers[0].register_streaming_handler(HANDLER_TEST2, StreamHandler { handle, subroute: String::new(), out_capacity: 1 }).unwrap();

    let single = connection.new_mux_client(Ctx::background()).unwrap();
    single.close();
    assert_eq!(single.roundtrip(HANDLER_TEST, vec![1]).await.unwrap_err().to_string(), ERR_DISCONNECTED.to_string());
    let stream = connection.new_mux_client(Ctx::background()).unwrap();
    stream.close();
    assert_eq!(stream.request_stream(HANDLER_TEST2, b"x", 1).await.err().unwrap().to_string(), ERR_DISCONNECTED.to_string());
    // closing again, with and without somebody waiting on the lock, is harmless
    stream.close();
    grid.cleanup();
}
