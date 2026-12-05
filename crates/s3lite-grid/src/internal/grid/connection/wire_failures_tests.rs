//! What one connection does when its wire fails or stays silent: a send that is never taken, a connect message that cannot be
//! written, a write loop whose socket breaks (or whose writer panics), the queue of a connection that is being reset, the
//! answer to the acknowledgement of a mux that is gone, the first ping, and a sub-route stream asked for with a spent deadline.
//! The connection is the real one of a manager that is never dialled (the peer would dial it); the wire is a test double.
use super::constants::{STATE_CONNECTION_ERROR, STATE_UNCONNECTED};
use super::grid_log::{drain_out_queue, drop_one_queued, encode_frame};
use super::outgoing::Outgoing;
use super::{peer_went_away, unix_nano_now, ConnHandle, ConnWriterRef};
use crate::internal::grid::*;
use crate::transport_tests::support::server_side;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::AsyncWrite;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn ping_frame() -> Vec<u8> {
    encode_frame(&Message { op: OP_PING, ..Default::default() })
}

/// A socket whose writes fail with `kind`.
struct BrokenWriter(std::io::ErrorKind);

impl AsyncWrite for BrokenWriter {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Err(std::io::Error::new(self.0, "the socket broke")))
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// A writer whose implementation panics.
struct PanickingWriter;

impl AsyncWrite for PanickingWriter {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buf: &[u8]) -> Poll<std::io::Result<usize>> {
        panic!("the writer is broken");
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// A wire whose other end is gone: every write fails.
fn dead_wire() -> NetConn {
    let (ours, theirs) = tokio::io::duplex(64);
    drop(theirs);
    Box::new(ours)
}

#[tokio::test(start_paused = true)]
async fn a_send_that_the_peer_never_takes_ends_with_an_io_timeout() {
    let (manager, connection) = server_side();
    // one byte of room and nobody reads: the first frame cannot be written
    let (stuck, _other_end) = tokio::io::duplex(1);
    let mut wire: NetConn = Box::new(stuck);
    let error = connection.send_msg(&mut wire, Message { op: OP_CONNECT, ..Default::default() }, None).await.unwrap_err();
    assert_eq!(error.to_string(), "i/o timeout");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_connect_message_that_cannot_be_written_fails_the_exchange() {
    let (manager, connection) = server_side();
    let mut wire = dead_wire();
    let error = connection.connect_exchange(&mut wire).await.unwrap_err();
    assert!(peer_went_away(&error) || error.chain().any(|cause| cause.downcast_ref::<std::io::Error>().is_some()), "{error:#}");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn an_accepted_peer_whose_answer_cannot_be_written_is_not_adopted() {
    let (manager, connection) = server_side();
    let mut wire = dead_wire();
    let request = ConnectReq { id: [7u8; 16], host: "http://peer".to_string(), ..Default::default() };
    let error = connection.handle_incoming(Ctx::background(), &mut wire, request).await.unwrap_err();
    assert!(error.chain().any(|cause| cause.downcast_ref::<std::io::Error>().is_some()), "{error:#}");
    assert_eq!(connection.state(), STATE_UNCONNECTED, "a peer that could not be answered stays unconnected");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_socket_that_breaks_ends_the_write_loop_and_marks_the_connection() {
    for kind in [std::io::ErrorKind::InvalidData, std::io::ErrorKind::ConnectionReset] {
        let (manager, connection) = server_side();
        connection.update_state(STATE_CONNECTED);
        let ctx = Ctx::background().child();
        connection.send(&ctx, ping_frame()).await;
        let closer = ConnHandle::new();
        let writer: ConnWriterRef<'_> = Arc::new(tokio::sync::Mutex::new(BrokenWriter(kind)));
        connection.write_stream(ctx.clone(), writer, closer.clone()).await;
        assert!(ctx.is_cancelled(), "the connection context ends with the write loop ({kind:?})");
        assert_eq!(connection.state(), STATE_CONNECTION_ERROR, "{kind:?}");
        assert!(closer.close_ch.is_cancelled());
        manager.debug_msg(DEBUG_SHUTDOWN, &[]);
    }
}

#[tokio::test]
async fn a_writer_that_panics_does_not_take_the_node_down_and_the_connection_is_marked() {
    let (manager, connection) = server_side();
    connection.update_state(STATE_CONNECTED);
    let ctx = Ctx::background().child();
    connection.send(&ctx, ping_frame()).await;
    let closer = ConnHandle::new();
    let writer: ConnWriterRef<'_> = Arc::new(tokio::sync::Mutex::new(PanickingWriter));
    connection.write_stream(ctx.clone(), writer, closer.clone()).await;
    assert!(ctx.is_cancelled());
    assert_eq!(connection.state(), STATE_CONNECTION_ERROR);
    assert!(closer.close_ch.is_cancelled());
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(start_paused = true)]
async fn a_full_queue_of_a_connection_that_is_reset_is_emptied_until_the_drain_is_stopped() {
    let (manager, connection) = server_side();
    // fill the queue to its last 100 places
    let room = connection.out_queue_tx.capacity();
    for _ in 0..room - 100 {
        connection.out_queue_tx.try_send(vec![1u8, 2, 3]).unwrap();
    }
    assert_eq!(connection.out_queue_tx.capacity(), 100);
    // while the write loop holds the receiver the drain waits
    let held = connection.out_queue_rx.lock().await;
    let stop = CancellationToken::new();
    let drain = tokio::spawn(drain_out_queue(connection.clone(), stop.clone()));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(connection.out_queue_tx.capacity(), 100, "nothing is dropped while the receiver is held");
    drop(held);
    // once the receiver is free the queued messages are dropped, until there is room again
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(connection.out_queue_tx.capacity() > 100);
    stop.cancel();
    drain.await.unwrap();
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn the_wait_for_a_queued_message_to_drop_ends_when_the_drain_is_stopped() {
    let (sender, mut receiver) = mpsc::channel::<Vec<u8>>(4);
    let stop = CancellationToken::new();
    sender.send(vec![9u8; 8]).await.unwrap();
    drop_one_queued(&mut receiver, &stop).await;
    assert!(receiver.try_recv().is_err(), "the queued message is gone from the queue");
    // nothing is queued: the wait ends only when the drain is stopped
    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), drop_one_queued(&mut receiver, &stop)).await.expect("the wait ended with the stop");
}

#[tokio::test]
async fn waiting_for_a_connection_that_never_comes_ends_with_the_cancellation_of_the_caller() {
    let (manager, connection) = server_side();
    let ctx = Ctx::background().child();
    let waiting = tokio::spawn({
        let (connection, ctx) = (connection.clone(), ctx.clone());
        async move { connection.wait_for_connect(ctx).await }
    });
    tokio::task::yield_now().await;
    ctx.cancel();
    let error = waiting.await.unwrap().unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "{error}");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn the_acknowledgement_of_a_mux_that_is_gone_is_answered_with_a_disconnect_unless_it_ends_the_mux() {
    let (manager, connection) = server_side();
    let ctx = Ctx::background();
    // the peer's last acknowledgement (end of the mux): nothing to tell it
    connection.handle_ack_mux(&ctx, Message { op: OP_ACK_MUX, mux_id: 41, flags: FLAG_EOF, ..Default::default() }).await;
    assert!(connection.out_queue_rx.lock().await.try_recv().is_err());
    // an acknowledgement for a mux this side does not know: the peer is told to drop it
    connection.handle_ack_mux(&ctx, Message { op: OP_ACK_MUX, mux_id: 42, ..Default::default() }).await;
    let queued = connection.out_queue_rx.lock().await.try_recv().expect("a disconnect is queued");
    let mut told = Message::default();
    told.parse(&queued).unwrap();
    assert_eq!((told.op, told.mux_id), (OP_DISCONNECT_CLIENT_MUX, 42));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// The wire decides whether such a message reaches a client that is gone: the end of a stream that the caller dropped races with
// the caller's own deletion of the mux, so the real exchanges only meet one of the two cases on a given run.
#[tokio::test]
async fn a_message_of_the_server_for_a_mux_that_is_gone_is_answered_with_a_disconnect_unless_it_ends_the_mux() {
    let (manager, connection) = server_side();
    let ctx = Ctx::background();
    // the last message of the server (end of the mux): the peer has nothing left to drop
    connection.handle_mux_server_msg(&ctx, Message { op: OP_MUX_SERVER_MSG, mux_id: 51, flags: FLAG_EOF, payload: Some(vec![1]), ..Default::default() }).await;
    assert!(connection.out_queue_rx.lock().await.try_recv().is_err());
    // a message of the server for a mux this side does not know: the peer is told to drop it
    connection.handle_mux_server_msg(&ctx, Message { op: OP_MUX_SERVER_MSG, mux_id: 52, payload: Some(vec![2]), ..Default::default() }).await;
    let queued = connection.out_queue_rx.lock().await.try_recv().expect("a disconnect is queued");
    let mut told = Message::default();
    told.parse(&queued).unwrap();
    assert_eq!((told.op, told.mux_id), (OP_DISCONNECT_CLIENT_MUX, 52));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// The read loop runs while the connection is connected. A connection that went down before the loop looked again (the state
// changes under the loop from the other loops, and the real exchanges meet it at a different place on each run) ends it at
// once: the wire here is open and silent, so a loop that tried to read would wait for ever. The reader is the half of a
// borrowed `NetConn` that `handle_messages` hands over, so this is the instance of the generic loop that the real
// connections run (a branch of a generic function counts as covered by the instance that covers most of them).
#[tokio::test]
async fn the_read_loop_of_a_connection_that_is_not_connected_ends_without_reading() {
    let (manager, connection) = server_side();
    assert_eq!(connection.state(), STATE_UNCONNECTED);
    let (ours, _theirs) = tokio::io::duplex(64);
    let mut wire: NetConn = Box::new(ours);
    let (reader, writer) = tokio::io::split(&mut wire);
    let writer: ConnWriterRef<'_> = Arc::new(tokio::sync::Mutex::new(writer));
    tokio::time::timeout(Duration::from_secs(5), connection.read_stream_loop(Ctx::background(), reader, writer, ConnHandle::new()))
        .await
        .expect("the loop ended at once");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// The write loop checks the state once more after it took a message from the queue: a connection that went down meanwhile (the
// other loops change the state, so the real exchanges meet this at a different place on each run) writes nothing and ends.
#[tokio::test]
async fn the_write_loop_of_a_connection_that_went_down_writes_nothing_and_ends() {
    let (manager, connection) = server_side();
    assert_eq!(connection.state(), STATE_UNCONNECTED);
    let ctx = Ctx::background().child();
    connection.send(&ctx, ping_frame()).await;
    let written = Arc::new(tokio::sync::Mutex::new(Vec::<u8>::new()));
    let writer: ConnWriterRef<'_> = written.clone();
    tokio::time::timeout(Duration::from_secs(5), connection.write_stream_loop(ctx.clone(), writer, ConnHandle::new()))
        .await
        .expect("the loop ended at once");
    assert!(written.lock().await.is_empty(), "nothing reached the wire");
    assert!(!ctx.is_cancelled(), "only the loop ended");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn the_first_ping_tick_of_a_connection_without_a_pong_sends_a_ping() {
    let (manager, connection) = server_side();
    assert_eq!(connection.last_pong.load(Ordering::SeqCst), 0);
    let mut frame = Message { op: OP_PING, payload: Some(vec![0; 16]), ..Default::default() };
    let outgoing = connection.on_ping_tick(&Ctx::background(), Duration::from_secs(10), &mut frame);
    assert!(matches!(outgoing, Outgoing::Send(bytes) if !bytes.is_empty()));
    // a pong that is older than two intervals ends the connection
    connection.last_pong.store(unix_nano_now() - Duration::from_secs(30).as_nanos() as i64, Ordering::SeqCst);
    assert!(matches!(connection.on_ping_tick(&Ctx::background(), Duration::from_secs(10), &mut frame), Outgoing::Stop));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_subroute_stream_asked_for_with_a_spent_deadline_is_refused() {
    let (manager, connection) = server_side();
    let handle: StreamHandlerFn = Arc::new(|_ctx: Ctx, _payload: Vec<u8>, _out: mpsc::Sender<Vec<u8>>| -> BoxFuture<'static, Option<RemoteErr>> { Box::pin(async { None }) });
    manager.register_streaming_handler(HANDLER_TEST, StreamHandler { handle, subroute: "volume".to_string(), out_capacity: 1 }).unwrap();
    connection.update_state(STATE_CONNECTED);
    let subroute = connection.subroute("volume").expect("a subroute");
    let spent = Ctx::background().with_timeout(Duration::ZERO);
    let error = subroute.new_stream(spent, HANDLER_TEST, b"go").await.err().expect("a spent deadline is refused");
    assert_eq!(error.to_string(), "context deadline exceeded");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test]
async fn a_lost_connection_cancels_the_calls_in_both_directions() {
    let (manager, connection) = server_side();
    connection.update_state(STATE_CONNECTED);
    // a call this side made, and a stream the peer opened here
    let call = connection.new_mux_client(Ctx::background()).unwrap();
    let ctx = Ctx::background().child();
    let served = Arc::new(MuxServer {
        id: 5,
        last_ping: std::sync::atomic::AtomicI64::new(0),
        send_seq: parking_lot::Mutex::new(0),
        recv_seq: parking_lot::Mutex::new(0),
        resp: None,
        base_flags: Flags(0),
        cancel: ctx.clone(),
        ctx,
        parent: connection.clone(),
        send_mu: tokio::sync::Mutex::new(()),
        out_block: parking_lot::Mutex::new(None),
        client_ping_interval: Duration::from_secs(15),
    });
    connection.in_stream.insert(served.id, served.clone());
    assert_eq!((connection.outgoing.size(), connection.in_stream.size()), (1, 1));

    connection.disconnected();

    assert!(call.ctx.is_cancelled(), "the caller is told that the remote is disconnected");
    assert_eq!(call.ctx.cause_err().expect("a cause").to_string(), super::err_disconnected().to_string());
    assert!(served.ctx.is_cancelled(), "the handler of the peer's stream is cancelled");
    assert_eq!((connection.outgoing.size(), connection.in_stream.size()), (0, 0));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
