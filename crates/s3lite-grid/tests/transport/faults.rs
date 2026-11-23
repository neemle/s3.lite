//! Faults of the peer and of the network: silent peers, slow peers, peers that vanish, floods and a debug hook that
//! holds back what the manager receives.
use crate::support::{FakeServer, RawPeer, ServerUnderTest, TIMEOUT};
use s3lite_grid::internal::grid::{
    DEBUG_BLOCK_INBOUND_MESSAGES, DEBUG_KILL_INBOUND, DEBUG_KILL_OUTBOUND,
    DEBUG_SET_CLIENT_PING_DURATION, DEBUG_SET_CONN_PING_DURATION, DEBUG_SHUTDOWN, DebugArg,
    DebugMsg, FLAG_EOF, Manager, Message, OP_CONNECT_MUX, OP_PING, OP_RESPONSE, Receiver,
    STATE_CONNECTED, Sender,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_TEST, HANDLER_TEST2, RemoteErr, Requester, StreamHandler, StreamHandlerFn,
};
use super::support::{connection, manager};
use base64::Engine as _;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

fn register_echo(manager: &Manager) {
    manager.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &[]).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_stops_answering_pings_is_dropped_and_dialled_again() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    let first = server.accept_connected().await;
    let connection = manager.connection(&server.host).unwrap();
    tokio::time::timeout(TIMEOUT, connection.wait_for_connect(Ctx::background())).await.expect("connected").unwrap();
    // the interval is read when a connection starts: set it, then let this connection go
    connection.debug_msg(DEBUG_SET_CONN_PING_DURATION, &[DebugArg::Duration(Duration::from_secs(1))]);
    drop(first);
    let mut second = server.accept_connected().await;
    // it pings, nobody answers: after two intervals the connection is closed from this side and dialled again
    second.next(|message| message.op == OP_PING && message.mux_id == 0).await;
    let started = tokio::time::Instant::now();
    let _third = tokio::time::timeout(Duration::from_secs(12), server.listener.accept()).await.expect("dialled again").unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_of_a_client_that_never_pings_is_cancelled_by_the_server() {
    let (canceled_tx, mut canceled) = mpsc::unbounded_channel();
    let sut = ServerUnderTest::start().await;
    let handle: StreamHandlerFn = Arc::new(move |ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        let canceled = canceled_tx.clone();
        Box::pin(async move {
            ctx.cancelled().await;
            let _ = canceled.send(());
            None
        })
    });
    sut.manager.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle, subroute: String::new(), out_capacity: 1 }).unwrap();
    let mut peer = RawPeer::connect(&sut).await;
    sut.connection().debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[DebugArg::Duration(Duration::from_millis(100))]);
    peer.send(Message { op: OP_CONNECT_MUX, mux_id: 1, handler: HANDLER_TEST2, flags: FLAG_EOF, payload: Some(vec![]), ..Default::default() }).await;
    // no pings: after four intervals (the clock of the check has a resolution of a second) the server gives up on the client
    tokio::time::timeout(Duration::from_secs(8), canceled.recv()).await.expect("the stream was cancelled").unwrap();
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn held_back_messages_are_handled_when_the_hold_is_lifted_and_connections_can_be_killed() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    let (release, hold) = tokio::sync::watch::channel(false);
    sut.connection().debug_msg(DEBUG_BLOCK_INBOUND_MESSAGES, &[DebugArg::Chan(hold)]);
    // the manager reads the next message and then waits for the hold; the answer comes after it is lifted
    peer.request(1, HANDLER_TEST, b"waiting").await;
    peer.request(2, HANDLER_TEST, b"waiting too").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    release.send(true).unwrap();
    assert_eq!(peer.next(|message| message.op == OP_RESPONSE && message.mux_id == 1).await.payload.as_deref(), Some(&b"waiting"[..]));
    // a hold whose owner is gone is no hold
    let (gone, hold) = tokio::sync::watch::channel(false);
    sut.connection().debug_msg(DEBUG_BLOCK_INBOUND_MESSAGES, &[DebugArg::Chan(hold)]);
    drop(gone);
    peer.request(3, HANDLER_TEST, b"after the hold").await;
    assert_eq!(peer.next(|message| message.op == OP_RESPONSE && message.mux_id == 3).await.payload.as_deref(), Some(&b"after the hold"[..]));
    // arguments that do not fit the message are ignored
    sut.connection().debug_msg(DEBUG_BLOCK_INBOUND_MESSAGES, &[]);
    sut.connection().debug_msg(DEBUG_SET_CLIENT_PING_DURATION, &[]);
    sut.connection().debug_msg(DebugMsg(99), &[]);
    // the connection the peer dialled is closed on request
    sut.connection().debug_msg(DEBUG_KILL_INBOUND, &[]);
    assert!(peer.closed_by_server().await);
    sut.connection().debug_msg(DEBUG_KILL_OUTBOUND, &[]);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flood_of_requests_with_big_and_small_answers_is_all_answered() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    let big = vec![9u8; 900_000];
    let rounds = 60u64;
    for round in 0..rounds {
        peer.request(round * 2 + 1, HANDLER_TEST, b"small").await;
        if round % 6 == 0 {
            peer.request(round * 2 + 2, HANDLER_TEST, &big).await;
        } else {
            peer.request(round * 2 + 2, HANDLER_TEST, b"medium medium").await;
        }
    }
    let mut seen = 0;
    while seen < rounds * 2 {
        peer.next(|message| message.op == OP_RESPONSE).await;
        seen += 1;
    }
    assert!(sut.connection().stats().outgoing_messages >= (rounds * 2) as i64);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_that_does_not_read_costs_the_connection_after_the_write_timeout() {
    let sut = ServerUnderTest::start().await;
    register_echo(&sut.manager);
    let mut peer = RawPeer::connect(&sut).await;
    let big = vec![1u8; 4_000_000];
    // the answers fill the socket buffers of a peer that never reads
    for round in 0..20u64 {
        peer.request(round + 1, HANDLER_TEST, &big).await;
    }
    eventually_within(Duration::from_secs(15), "the connection gives up on the peer", || sut.connection().state() != STATE_CONNECTED).await;
    let _ = peer.stream.shutdown().await;
    sut.stop();
}

async fn eventually_within(limit: Duration, what: &str, mut condition: impl FnMut() -> bool) {
    let start = tokio::time::Instant::now();
    while !condition() {
        assert!(start.elapsed() < limit, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
