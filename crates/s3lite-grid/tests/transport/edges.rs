//! Edges of the connection API: early refusals, mux clients that are closed or never used, queued messages that cannot
//! be written, restarts with open calls, a jammed out queue and cut frames.
use anyhow::anyhow;
use crate::support::{
    FakeServer, RawPeer, ServerUnderTest, TIMEOUT, client_frame, eventually, eventually_within,
    options,
};
use s3lite_grid::internal::grid::{
    DEBUG_SHUTDOWN, ERR_DISCONNECTED, FLAG_EOF, HandlerID, Manager, Message, MuxProtoError,
    OP_ACK_MUX, OP_PONG, OP_REQUEST, OP_RESPONSE, Op, PongMsg, Receiver, STATE_CONNECTED, Sender,
    new_manager, setup_test_grid,
};
use s3lite_grid::internal::grid::handlers::{
    HANDLER_STAT_VOL, HANDLER_TEST, HANDLER_TEST2, RemoteErr, Requester, StreamHandler,
    StreamHandlerFn, Streamer,
};
use super::support::{connection, grid, manager};
use base64::Engine as _;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

fn hold_stream(manager: &Manager) {
    let handle: StreamHandlerFn = Arc::new(|ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> {
        Box::pin(async move {
            ctx.cancelled().await;
            None
        })
    });
    manager.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle, subroute: String::new(), out_capacity: 1 }).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calls_that_cannot_start_say_why() {
    let grid = setup_test_grid(2).await.unwrap();
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    hold_stream(&grid.managers[0]);
    let unknown = MuxProtoError::UnknownHandler.to_string();
    assert_eq!(connection.request(Ctx::background(), HandlerID(250), b"x").await.unwrap_err().to_string(), unknown);
    assert_eq!(connection.new_stream(Ctx::background(), HandlerID(250), b"x").await.err().unwrap().to_string(), unknown);
    assert_eq!(connection.new_stream(Ctx::background(), HANDLER_STAT_VOL, b"x").await.err().unwrap().to_string(), unknown, "nobody registered it");
    // a context that has expired already
    let expired = Ctx::background().with_timeout(Duration::ZERO);
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert!(connection.new_stream(expired, HANDLER_TEST2, b"x").await.err().unwrap().to_string().contains("deadline"));
    // a connection that is down
    grid.managers[0].debug_msg(DEBUG_SHUTDOWN, &[]);
    grid.managers[1].debug_msg(DEBUG_SHUTDOWN, &[]);
    for _ in 0..200 {
        if connection.state() != STATE_CONNECTED {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let down = ERR_DISCONNECTED.to_string();
    assert_eq!(connection.request(Ctx::background(), HANDLER_TEST, b"x").await.unwrap_err().to_string(), down);
    assert_eq!(connection.new_stream(Ctx::background(), HANDLER_TEST2, b"x").await.err().unwrap().to_string(), down);
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_is_closed_while_it_waits_reports_the_disconnect_and_a_stray_response_closes_a_client_without_a_call() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    let mut fake = server.accept_connected().await;
    let connection = manager.connection(&server.host).unwrap();
    tokio::time::timeout(TIMEOUT, connection.wait_for_connect(Ctx::background())).await.expect("connected").unwrap();

    // closed while the request is out
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let waiting = {
        let client = client.clone();
        tokio::spawn(async move { client.roundtrip(HANDLER_TEST, vec![1]).await })
    };
    fake.next(|message| message.op == OP_REQUEST).await;
    client.close();
    assert_eq!(waiting.await.unwrap().unwrap_err().to_string(), ERR_DISCONNECTED.to_string());

    // a response for a client that has no call: it is closed
    let idle = connection.new_mux_client(Ctx::background()).unwrap();
    let id = idle.mux_id.load(std::sync::atomic::Ordering::SeqCst);
    fake.send(Message { op: OP_RESPONSE, mux_id: id, seq: 0, flags: FLAG_EOF, payload: Some(b"stray".to_vec()), ..Default::default() }).await;
    eventually("the idle client is closed", || idle.is_closed()).await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hosts_whose_names_hash_alike_both_in_either_order_still_pick_one_side_to_dial() {
    // "ab" + "abab" and "abab" + "ab" are the same text
    let manager = |local: &str, other: &str| new_manager(Ctx::background(), options(local, vec![local.to_string(), other.to_string()])).unwrap();
    let (first, second) = (manager("ab", "abab"), manager("abab", "ab"));
    let dials = |manager: &Arc<Manager>, remote: &str| manager.connection(remote).unwrap().should_connect();
    assert_ne!(dials(&first, "abab"), dials(&second, "ab"));
    first.debug_msg(DEBUG_SHUTDOWN, &[]);
    second.debug_msg(DEBUG_SHUTDOWN, &[]);
}

struct Unwritable;

impl Sender for Unwritable {
    fn marshal_msg(&self, _bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("cannot be written"))
    }
    fn msgsize(&self) -> usize {
        64
    }
    fn op(&self) -> Op {
        OP_PONG
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_whose_payload_cannot_be_written_is_not_queued_and_a_small_buffer_is_replaced() {
    let sut = ServerUnderTest::start().await;
    let connection = sut.connection();
    let error = connection.queue_msg(Message::default(), Some(&Unwritable)).await.unwrap_err();
    assert_eq!(error.to_string(), "cannot be written");
    // a payload buffer that is too small for what the sender will write is exchanged for a bigger one
    let mut peer = RawPeer::connect(&sut).await;
    let message = Message { mux_id: 9, payload: Some(vec![0u8; 1]), ..Default::default() };
    connection.queue_msg(message, Some(&PongMsg::default())).await.unwrap();
    peer.next(|message| message.op == OP_PONG && message.mux_id == 9).await;
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_that_connects_again_closes_the_open_calls_of_the_old_connection() {
    let sut = ServerUnderTest::start().await;
    hold_stream(&sut.manager);
    let mut first = RawPeer::connect(&sut).await;
    first.connect_mux(1, HANDLER_TEST2, b"x").await;
    first.next(|message| message.op == OP_ACK_MUX).await;
    let open = sut.connection().new_mux_client(Ctx::background()).unwrap();
    let second = RawPeer::connect(&sut).await;
    assert!(second.response.accepted);
    eventually("the open mux client is closed", || open.is_closed()).await;
    eventually("the stream of the old connection is gone", || sut.connection().in_stream.size() == 0).await;
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dialled_server_that_comes_back_closes_the_calls_that_were_open_while_it_was_away() {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    let first = server.accept_connected().await;
    let connection = manager.connection(&server.host).unwrap();
    tokio::time::timeout(TIMEOUT, connection.wait_for_connect(Ctx::background())).await.expect("connected").unwrap();
    drop(first);
    eventually("the connection notices", || connection.state() != STATE_CONNECTED).await;
    let open = connection.new_mux_client(Ctx::background()).unwrap();
    let _second = server.accept_connected().await;
    eventually("the client that was open is closed", || open.is_closed()).await;
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cut_frames_end_the_connection_and_a_counter_that_panics_costs_one_connection() {
    let sut = ServerUnderTest::start().await;
    sut.manager.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &[]).unwrap();
    // a text frame that is cut short while it is thrown away
    let mut peer = RawPeer::connect(&sut).await;
    let frame = client_frame(0x81, &[7u8; 100]);
    peer.send_raw(&frame[..30]).await;
    let _ = peer.stream.shutdown().await;
    drop(peer);
    // a binary frame that is cut short while it is read
    let mut peer = RawPeer::connect(&sut).await;
    let frame = client_frame(0x82, &[7u8; 100]);
    peer.send_raw(&frame[..30]).await;
    let _ = peer.stream.shutdown().await;
    drop(peer);
    eventually("the connection is down", || sut.connection().state() != STATE_CONNECTED).await;
    let mut again = RawPeer::connect(&sut).await;
    again.request(1, HANDLER_TEST, b"fine").await;
    assert_eq!(again.next(|message| message.op == OP_RESPONSE).await.payload.as_deref(), Some(&b"fine"[..]));
    sut.stop();

    // the counter of the incoming bytes panics
    let sut = ServerUnderTest::start_with(|options| options.incoming = Some(Arc::new(|_bytes: i64| panic!("counter failed")))).await;
    let mut peer = RawPeer::connect(&sut).await;
    peer.request(1, HANDLER_TEST, b"x").await;
    assert!(peer.closed_by_server().await);
    sut.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_that_stops_reading_costs_its_connection_after_the_write_timeout_and_a_full_queue_is_drained() {
    let sut = ServerUnderTest::start().await;
    sut.manager.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &[]).unwrap();
    let mut peer = RawPeer::connect(&sut).await;
    let connection = sut.connection();
    // the answers of big requests fill the socket buffers of a peer that reads nothing: the writer is stuck
    let big = vec![5u8; 2_000_000];
    for id in 1..=12u64 {
        peer.request(id, HANDLER_TEST, &big).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    // more messages than the queue holds: the surplus waits for room (or for the end of the connection)
    let ctx = Ctx::background();
    for _ in 0..70_000 {
        connection.send_sync(&ctx, vec![0xc1]);
    }
    // the write gives up after its timeout and the connection is reset
    eventually_within("the stuck connection is given up", 15, || connection.state() != STATE_CONNECTED).await;
    sut.stop();
}
