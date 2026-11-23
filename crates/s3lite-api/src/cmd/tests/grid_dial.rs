//! How a node opens the connections of its grid: the dialer reaches a listener over TCP, the connection reads and writes
//! what the peer sends, the gate holds connecting until the server is up, and the client config trusts the root CAs.
use crate::cmd::grid::{grid_block_connect, grid_context_dialer, grid_tls_config};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::AppState;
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
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dialer_connects_to_a_listener_and_the_connection_carries_bytes_both_ways() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let echo = tokio::spawn(async move {
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut buffer = [0u8; 5];
        peer.read_exact(&mut buffer).await.unwrap();
        peer.write_all(&buffer).await.unwrap();
        peer.flush().await.unwrap();
    });
    let dialer = grid_context_dialer(fresh().host_ports());
    let mut connection = dialer.dial_context(Ctx::background(), "tcp".to_string(), address).await.expect("a connection");
    connection.write_all(b"hello").await.unwrap();
    connection.flush().await.unwrap();
    let mut answer = [0u8; 5];
    connection.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"hello");
    connection.shutdown().await.unwrap();
    echo.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dialer_fails_for_an_address_nobody_listens_on() {
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = free.local_addr().unwrap().to_string();
    drop(free);
    let dialer = grid_context_dialer(fresh().host_ports());
    assert!(dialer.dial_context(Ctx::background(), "tcp".to_string(), address).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn connecting_waits_for_the_start_of_the_grid() {
    let start = tokio_util::sync::CancellationToken::new();
    let mut gate = grid_block_connect(&start);
    assert!(!*gate.borrow(), "closed while the grid has not started");
    start.cancel();
    gate.changed().await.unwrap();
    assert!(*gate.borrow(), "open once the grid started");
    let started = tokio_util::sync::CancellationToken::new();
    started.cancel();
    assert!(*grid_block_connect(&started).borrow(), "a grid that started already is open at once");
}

#[test]
fn the_client_config_of_the_grid_exists_with_and_without_root_cas() {
    let app = fresh();
    assert!(grid_tls_config(app.host_ports()).is_some());
    *app.cells.rt.root_c_as.write() = Some(std::sync::Arc::new(vec![vec![1, 2, 3]]));
    assert!(grid_tls_config(app.host_ports()).is_some(), "a certificate that cannot be read is skipped");
}
