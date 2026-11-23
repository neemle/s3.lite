//! How a node starts its grids: the dialer resolves names, and a node that is not among the hosts of its grid does not start one.
use crate::cmd::grid::{grid_context_dialer, init_global_grid, init_global_lock_grid};
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::AppState;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_ctx::Ctx;
use tokio::net::TcpListener;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dialer_resolves_the_name_of_a_host_before_it_connects() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = tokio::spawn(async move { listener.accept().await.is_ok() });
    let dialer = grid_context_dialer(fresh().host_ports());
    dialer.dial_context(Ctx::background(), "tcp".to_string(), format!("localhost:{port}")).await.expect("a connection by name");
    assert!(accepted.await.unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_is_not_among_the_hosts_of_its_grid_does_not_start_one() {
    let app = fresh();
    let none = EndpointServerPools::default();
    let refused = init_global_grid(app, &Ctx::background(), &none).await.err().expect("a grid without the local node");
    assert!(refused.to_string().contains("local host"), "{refused}");
    let refused = init_global_lock_grid(app, &Ctx::background(), &none).await.err().expect("a lock grid without the local node");
    assert!(refused.to_string().contains("local host"), "{refused}");
    assert!(app.infra.grid.load_full().is_none() && app.infra.lock_grid.load_full().is_none());
}
