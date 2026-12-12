//! What the caller of an outgoing stream is told when the connection under it goes: a stream that was cut short must never
//! end like one that the server finished.
use super::{err_disconnected, ConnHandle, Connection};
use crate::internal::grid::muxclient::{MuxClient, Response};
use crate::internal::grid::stream::Stream;
use crate::internal::grid::{NetConn, HANDLER_TEST, STATE_CONNECTED};
use crate::transport_tests::support::server_side;
use futures::poll;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// The loops of a connection over `wire`, as the side that accepted it runs them.
async fn run_loops(connection: &Arc<Connection>, wire: &mut NetConn) {
    let reconnect = connection.reconnect_mu.lock().await;
    connection.handle_messages(Ctx::background(), wire, ConnHandle::new(), reconnect).await;
}

/// A stream this side asked for.
async fn open_stream(connection: &Arc<Connection>) -> (Arc<MuxClient>, Stream) {
    let client = connection.new_mux_client(Ctx::background()).unwrap();
    let stream = client.request_stream(HANDLER_TEST, b"go", 4).await.unwrap();
    (client, stream)
}

// The peer dials again while the loops of its previous connection still run (a half-open connection).
#[tokio::test(start_paused = true)]
async fn a_stream_cut_by_a_new_connection_of_the_peer_ends_as_disconnected() {
    let (_manager, connection) = server_side();
    *connection.remote_id.lock() = Some(uuid::Uuid::from_bytes([1u8; 16]));
    let (ours, _silent_peer) = tokio::io::duplex(1 << 16);
    let mut wire: NetConn = Box::new(ours);
    let redial = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (client, mut stream) = open_stream(&connection).await;
        // the first part of the answer arrives, the rest never does
        client.response(client.recv_seq.load(Ordering::SeqCst), Response { msg: Some(vec![1]), err: None });
        tokio::task::yield_now().await;
        drop(connection.adopt_remote([2u8; 16]).await);
        stream.results(|_| Ok(())).await
    };
    let (_, result) = tokio::join!(run_loops(&connection, &mut wire), redial);
    let error = result.expect_err("a stream that was cut short does not end as success");
    assert_eq!(error.to_string(), err_disconnected().to_string());
}

#[tokio::test(start_paused = true)]
async fn loops_that_are_dropped_end_the_connection_and_its_calls() {
    let (_manager, connection) = server_side();
    let (ours, _silent_peer) = tokio::io::duplex(1 << 16);
    let mut wire: NetConn = Box::new(ours);
    let (client, _stream) = open_stream(&connection).await;
    let holders = Arc::strong_count(&connection);
    let mut loops = Box::pin(run_loops(&connection, &mut wire));
    assert!(poll!(loops.as_mut()).is_pending(), "the loops run");
    assert_eq!(connection.state(), STATE_CONNECTED);
    drop(loops);
    assert_ne!(connection.state(), STATE_CONNECTED, "no new call goes to a connection without loops");
    assert!(client.ctx.is_cancelled(), "the open call is told");
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(Arc::strong_count(&connection), holders, "the monitor task is gone");
}

// The connection that replaces the dropped loops is up before their monitor task has looked at the state.
#[tokio::test(start_paused = true)]
async fn the_monitor_of_dropped_loops_does_not_outlive_them_when_a_new_connection_is_up() {
    let (_manager, connection) = server_side();
    let (ours, _silent_peer) = tokio::io::duplex(1 << 16);
    let mut wire: NetConn = Box::new(ours);
    let holders = Arc::strong_count(&connection);
    let mut loops = Box::pin(run_loops(&connection, &mut wire));
    assert!(poll!(loops.as_mut()).is_pending(), "the loops run");
    tokio::time::sleep(Duration::from_millis(1)).await;
    drop(loops);
    connection.update_state(STATE_CONNECTED);
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(Arc::strong_count(&connection), holders, "the monitor task is gone");
}
