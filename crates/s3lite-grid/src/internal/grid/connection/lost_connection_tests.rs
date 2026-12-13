//! A connection that goes away while its loops, or the adoption of the next one, are in the middle of something: the loops
//! end, and nothing they held or started is left behind.
use super::grid_log::encode_frame;
use super::{ws, wsutil, ConnHandle, Connection};
use crate::internal::grid::msg::{Message, OP_PING};
use crate::internal::grid::{DebugArg, Manager, NetConn, DEBUG_BLOCK_INBOUND_MESSAGES};
use crate::transport_tests::support::server_side;
use futures::poll;
use s3lite_ctx::Ctx;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A wire that delivers `incoming` and then stays silent; its writes are taken, or fail when `broken`.
struct Wire {
    incoming: std::io::Cursor<Vec<u8>>,
    broken: bool,
}

impl AsyncRead for Wire {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.incoming.position() == self.incoming.get_ref().len() as u64 {
            return Poll::Pending;
        }
        Pin::new(&mut self.incoming).poll_read(cx, buf)
    }
}

impl AsyncWrite for Wire {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        if self.broken {
            return Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// A wire on which the peer has sent one ping.
async fn pinged_wire(broken: bool) -> NetConn {
    let mut incoming = Vec::new();
    let ping = encode_frame(&Message { op: OP_PING, ..Default::default() });
    wsutil::write_message(&mut incoming, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, ping).await.unwrap();
    Box::new(Wire { incoming: std::io::Cursor::new(incoming), broken })
}

async fn run_loops(connection: &Arc<Connection>, wire: &mut NetConn) {
    let reconnect = connection.reconnect_mu.lock().await;
    connection.handle_messages(Ctx::background(), wire, ConnHandle::new(), reconnect).await;
}

/// The next incarnation of a remote that was adopted before.
async fn adopt_next(connection: &Arc<Connection>) {
    drop(connection.adopt_remote([2u8; 16]).await);
}

fn server_side_adopted_before() -> (Arc<Manager>, Arc<Connection>) {
    let (manager, connection) = server_side();
    *connection.remote_id.lock() = Some(uuid::Uuid::from_bytes([1u8; 16]));
    (manager, connection)
}

// The pong of the reader waits behind a full outbound queue; the writer then loses the wire.
#[tokio::test(start_paused = true)]
async fn the_loops_of_a_lost_connection_end_while_the_reader_waits_for_room_to_answer() {
    let (_manager, connection) = server_side();
    let ctx = Ctx::background();
    for _ in 0..connection.out_queue_tx.max_capacity() + 1000 {
        connection.send_sync(&ctx, vec![0]);
    }
    let mut wire = pinged_wire(true).await;
    tokio::time::timeout(Duration::from_secs(60), run_loops(&connection, &mut wire))
        .await
        .expect("both loops ended, so the remote can be dialled again");
}

#[tokio::test(start_paused = true)]
async fn loops_that_are_dropped_do_not_hold_up_the_next_adoption() {
    let (_manager, connection) = server_side_adopted_before();
    let mut wire = pinged_wire(false).await;
    let mut loops = Box::pin(run_loops(&connection, &mut wire));
    assert!(poll!(loops.as_mut()).is_pending(), "the loops run");
    drop(loops);
    tokio::time::timeout(Duration::from_secs(60), adopt_next(&connection)).await.expect("the dropped loops are not waited for");
}

#[tokio::test(start_paused = true)]
async fn an_adoption_that_is_dropped_stops_draining_the_queue() {
    let (_manager, connection) = server_side_adopted_before();
    connection.handle_msg_wg.add_entry(1);
    let mut adoption = Box::pin(adopt_next(&connection));
    assert!(poll!(adoption.as_mut()).is_pending(), "the adoption waits for the previous loops");
    drop(adoption);

    let ctx = Ctx::background();
    let full = connection.out_queue_tx.max_capacity();
    for _ in 0..full {
        connection.send_sync(&ctx, vec![0]);
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(full - connection.out_queue_tx.capacity(), full, "the queued frames are all still there");
}

// The debug hook holds the reader back and is never lifted.
#[tokio::test(start_paused = true)]
async fn a_held_back_reader_ends_when_the_next_connection_is_adopted() {
    let (_manager, connection) = server_side_adopted_before();
    let (_release, hold) = tokio::sync::watch::channel(false);
    connection.debug_msg(DEBUG_BLOCK_INBOUND_MESSAGES, &[DebugArg::Chan(hold)]);
    let mut wire = pinged_wire(false).await;
    let next = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        adopt_next(&connection).await;
    };
    tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(run_loops(&connection, &mut wire), next) })
        .await
        .expect("the old loops ended and the next connection was adopted");
}

// Held back by the debug hook, a message is given up as soon as either the loops or the connection end.
#[tokio::test(start_paused = true)]
async fn a_held_back_message_is_given_up_when_the_loops_or_the_connection_end() {
    let (_manager, connection) = server_side();
    let (_release, hold) = tokio::sync::watch::channel(false);
    connection.debug_msg(DEBUG_BLOCK_INBOUND_MESSAGES, &[DebugArg::Chan(hold)]);
    let ping = encode_frame(&Message { op: OP_PING, ..Default::default() });

    let cancelled = Ctx::background().child();
    cancelled.cancel();
    assert!(!connection.handle_inbound(&cancelled, &ConnHandle::new(), &ping).await, "the loops are cancelled");

    let closed = ConnHandle::new();
    closed.close();
    assert!(!connection.handle_inbound(&Ctx::background(), &closed, &ping).await, "the connection is closed");
}
