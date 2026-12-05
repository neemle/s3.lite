//! A mux server that was closed takes no more release messages: the client may still acknowledge what it read.
use super::MuxServer;
use crate::internal::grid::{Connection, Flags, DEBUG_SHUTDOWN};
use crate::transport_tests::support::server_side;
use parking_lot::Mutex as PMutex;
use s3lite_ctx::Ctx;
use std::sync::atomic::AtomicI64;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub(super) fn mux_with(parent: Arc<Connection>, out_block: Option<mpsc::Sender<()>>) -> MuxServer {
    let ctx = Ctx::background().child();
    MuxServer {
        id: 5,
        last_ping: AtomicI64::new(0),
        send_seq: PMutex::new(0),
        recv_seq: PMutex::new(0),
        resp: None,
        base_flags: Flags(0),
        cancel: ctx.clone(),
        ctx,
        parent,
        send_mu: tokio::sync::Mutex::new(()),
        out_block: PMutex::new(out_block),
        client_ping_interval: Duration::from_secs(1),
    }
}

#[tokio::test]
async fn a_release_for_a_mux_that_is_closed_is_counted_and_has_nothing_to_release() {
    let (manager, connection) = server_side();
    let (block_tx, mut block_rx) = mpsc::channel::<()>(1);
    let server = mux_with(connection, Some(block_tx));

    // while the mux is open the release lets one more message go
    server.unblock_send(0);
    assert!(block_rx.try_recv().is_ok());

    server.close();
    assert!(server.ctx.is_cancelled());
    assert!(server.out_block.lock().is_none());
    // the client's next acknowledgement is in sequence, and there is no one left to release
    server.unblock_send(1);
    assert_eq!(*server.recv_seq.lock(), 2);
    assert!(block_rx.try_recv().is_err());
    // a second close changes nothing
    server.close();
    // a release out of sequence still ends the mux with a disconnect message of its own
    server.unblock_send(9);
    assert_eq!(*server.recv_seq.lock(), 2);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
