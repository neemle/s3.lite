use s3lite_grid::internal::grid::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use crate::ping_connect::{peer_manager, should_connect};

// A manager that is the server side for a peer that dials it, behind a real HTTP server.
pub(super) struct PeerFixture {
    pub(super) address: String,
    pub(super) peer: String,
    pub(super) manager: Arc<Manager>,
    pub(super) server: HttpTestServer,
    pub(super) _ready: tokio::sync::watch::Sender<bool>,
}

impl PeerFixture {
pub(super) fn start() -> Self {
        let (hosts, mut listeners) = get_hosts(1);
        let server_host = hosts[0].clone();
        // a peer name for which the server side must not initiate (the peer dials us)
        let peer = (0..1000).map(|i| format!("http://peer-{i}:9000")).find(|item| !should_connect(&server_host, item)).unwrap();
        let (ready, receiver) = tokio::sync::watch::channel(true);
        let manager = peer_manager(&server_host, &peer, receiver);
        let router = MuxRouter::new();
        router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        let server = start_http_server(listeners.remove(0), &router);
        let address = server_host.trim_start_matches("http://").to_string();
        Self { address, peer, manager, server, _ready: ready }
    }

pub(super) fn shutdown(self) {
        self.manager.debug_msg(DEBUG_SHUTDOWN, &[]);
        self.server.close();
    }
}
