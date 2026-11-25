use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use crate::transport_tests::support::read_frame::{options, should_connect};

// A manager that serves a peer that dials it, and the connection it keeps for that peer. No listener runs and no dial is
// ever started, so the connection stays unconnected and a test can drive its methods with doubles of the wire.
pub fn server_side() -> (Arc<Manager>, Arc<Connection>) {
    let local = "http://local-node:9000".to_string();
    let peer = (0..10_000).map(|n| format!("http://peer-{n}:9000")).find(|candidate| !should_connect(&local, candidate)).unwrap();
    let manager = new_manager(Ctx::background(), options(&local, vec![local.clone(), peer.clone()])).unwrap();
    let connection = manager.connection(&peer).unwrap();
    (manager, connection)
}
