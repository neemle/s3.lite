use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use crate::support::read_frame::{options, peer_name};

// A manager that serves the grid route on loopback and expects one peer that dials it.
pub struct ServerUnderTest {
    pub manager: Arc<Manager>,
    pub address: String,
    pub peer: String,
    pub(super) server: HttpTestServer,
}

impl ServerUnderTest {
pub async fn start() -> ServerUnderTest {
        Self::start_with(|_| {}).await
    }

pub async fn start_with(tweak: impl FnOnce(&mut ManagerOptions)) -> ServerUnderTest {
        Self::start_with_peer(false, tweak).await
    }

// `peer_is_dialed`: the peer is one this node dials itself (so it may not dial this node).
    pub async fn start_with_peer(peer_is_dialed: bool, tweak: impl FnOnce(&mut ManagerOptions)) -> ServerUnderTest {
        let (hosts, mut listeners) = get_hosts(1);
        let local = hosts[0].clone();
        let peer = peer_name(&local, peer_is_dialed);
        let mut manager_options = options(&local, vec![local.clone(), peer.clone()]);
        tweak(&mut manager_options);
        let manager = new_manager(Ctx::background(), manager_options).unwrap();
        let router = MuxRouter::new();
        router.handle(ROUTE_PATH, manager.handler(Arc::new(dummy_request_validate)));
        let server = start_http_server(listeners.remove(0), &router);
        ServerUnderTest { manager, address: local.trim_start_matches("http://").to_string(), peer, server }
    }

pub fn connection(&self) -> Arc<Connection> {
        self.manager.connection(&self.peer).unwrap()
    }

pub fn stop(self) {
        self.manager.debug_msg(DEBUG_SHUTDOWN, &[]);
        self.server.close();
    }
}
