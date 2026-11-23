use s3lite_grid::internal::grid::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use crate::single_stream::{blocking_single_handler, signalling_stream_handler};

// Two managers with the blocking single handler and the signalling stream handler, and a connected client side.
pub(super) struct DisconnectFixture {
    pub(super) local: Arc<Manager>,
    pub(super) remote: Arc<Manager>,
    pub(super) conn: Arc<Connection>,
    pub(super) got_rx: mpsc::UnboundedReceiver<&'static str>,
    pub(super) _got_tx: mpsc::UnboundedSender<&'static str>,
}

impl DisconnectFixture {
pub(super) async fn start(grid: &TestGrid) -> Self {
        let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
        let (got_tx, got_rx) = mpsc::unbounded_channel::<&'static str>();
        let blocker = blocking_single_handler(got_tx.clone());
        let stream_h = signalling_stream_handler(got_tx.clone());
        for message in [&local, &remote] {
            message.register_single_handler(HANDLER_TEST, blocker.clone(), &[]).unwrap();
            message.register_streaming_handler(HANDLER_TEST2, StreamHandler { handle: stream_h.clone(), subroute: String::new(), out_capacity: 1 }).unwrap();
        }
        let conn = local.connection(&grid.hosts[1]).unwrap();
        conn.wait_for_connect(Ctx::background()).await.unwrap();
        Self { local, remote, conn, got_rx, _got_tx: got_tx }
    }

// a call in flight when the websocket dies must fail with the disconnect error, not hang
    pub(super) async fn assert_call_fails_on_disconnect(&mut self) {
        let c2 = self.conn.clone();
        let call = tokio::spawn(async move { c2.request(Ctx::background(), HANDLER_TEST, b"Hello Grid World!").await });
        assert_eq!(self.got_rx.recv().await.unwrap(), "single");
        self.remote.debug_msg(DEBUG_KILL_INBOUND, &[]);
        self.local.debug_msg(DEBUG_KILL_INBOUND, &[]);
        let res = tokio::time::timeout(Duration::from_secs(10), call).await.expect("call did not return after disconnect").unwrap();
        assert!(res.is_err(), "request must fail when the connection is lost");
    }

// must reconnect by itself, and work again
    pub(super) async fn wait_reconnected(&self, grid: &TestGrid) {
        self.conn.wait_for_connect(Ctx::background()).await.unwrap();
        grid.managers[1].connection(&grid.hosts[0]).unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    }

pub(super) async fn assert_stream_canceled_on_kill(&mut self) {
        let mut stream = self.conn.new_stream(Ctx::background(), HANDLER_TEST2, b"x").await.unwrap();
        assert_eq!(self.got_rx.recv().await.unwrap(), "stream-start");
        self.remote.debug_msg(DEBUG_KILL_OUTBOUND, &[]);
        self.local.debug_msg(DEBUG_KILL_OUTBOUND, &[]);
        self.conn.wait_for_connect(Ctx::background()).await.unwrap();
        // the server side of the stream gets its context canceled, the client sees an error or end of stream
        assert_eq!(tokio::time::timeout(Duration::from_secs(10), self.got_rx.recv()).await.unwrap().unwrap(), "stream-canceled");
        tokio::time::timeout(Duration::from_secs(10), async { while stream.responses.recv().await.is_some() {} }).await.unwrap();
    }
}
