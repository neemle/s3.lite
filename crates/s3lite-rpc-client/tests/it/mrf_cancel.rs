//! The reader of the replication MRF entries while its consumer does not read.
use crate::common::{env, FakeServer, Reply};
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_http::internal::rest;
use s3lite_rpc_client::cmd::PeerRESTClient;
use s3lite_rpc_client::env::internode_transport;
use s3lite_rpc_client::gob;
use std::sync::Arc;

fn entry(object: &str) -> Vec<u8> {
    let entry = admin_types::ReplicationMRF { bucket: "b".into(), object: object.into(), ..Default::default() };
    let mut buffer = Vec::new();
    gob::new_encoder(&mut buffer).encode_value(&entry).unwrap();
    buffer
}

fn client_of(address: &str) -> PeerRESTClient {
    let url = url::Url::parse(&format!("http://{address}/peer-test")).unwrap();
    PeerRESTClient {
        host: s3lite_kernel::domain::kernel::net::must_parse_host(address),
        rest_client: Arc::new(rest::new_client(&url, internode_transport(&**env()), None)),
        grid_host: "http://127.0.0.1:9".into(),
        grid_conn: Box::new(|| None),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_waiting_for_room_is_dropped_when_the_context_ends() {
    env();
    let answer = [entry("o1"), entry("o2")].concat();
    let server = FakeServer::start(move |_| Reply::ok(&answer)).await;
    let ctx = grid::Ctx::from(Ctx::background().to_token());
    let mut entries = client_of(&server.host()).get_replication_mrf(&ctx, "b").await.unwrap();
    // the channel holds one entry; nobody reads, so the second one waits for room
    while entries.is_empty() {
        tokio::task::yield_now().await;
    }

    ctx.cancel();
    while !entries.is_closed() {
        tokio::task::yield_now().await;
    }

    assert_eq!(entries.recv().await.unwrap().object, "o1");
    assert!(entries.recv().await.is_none(), "the second entry is not delivered after the end");
}
