use crate::common::*;
use s3lite_admin_types as admin_types;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::RemoteErr;
use s3lite_rpc_client::cmd::*;
use s3lite_types::cmd::{BucketStats, BucketStatsMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;
use crate::peer_calls::info_outcomes::{gctx, pair, peer_with};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bucket_statistics_that_the_peer_fails_are_errors() {
    let (grid, client) = pair().await;
    GET_BUCKET_STATS_RPC.register_handler(&grid.managers[1], Arc::new(|_: &mut grid::MSS| (BucketStats::default(), Some(RemoteErr("no stats".into())))), &[]).unwrap();
    GET_ALL_BUCKET_STATS_RPC.register_handler(&grid.managers[1], Arc::new(|_: &mut grid::MSS| (BucketStatsMap::default(), Some(RemoteErr("no stats".into())))), &[]).unwrap();
    let ctx = gctx();

    assert_eq!(grid::is_remote_err(&client.get_bucket_stats(&ctx, "photos").await.err().unwrap()), Some(RemoteErr("no stats".into())));
    assert_eq!(grid::is_remote_err(&client.get_all_bucket_stats(&ctx).await.err().unwrap()), Some(RemoteErr("no stats".into())));
    grid.cleanup();
}

// A peer is online while its REST side answers or its grid connection is up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_whose_rest_side_is_down_is_online_as_long_as_the_grid_connection_is_up() {
    let (grid, _) = pair().await;
    let connection = grid.managers[0].connection(&grid.hosts[1]).unwrap();
    // a client of the REST side that probes its peer, with the grid connection of another node
    let mut client = new_peer_rest_client(&s3lite_kernel::domain::kernel::net::must_parse_host(&dead_addr().to_string()), "", rpc_host());
    client.grid_conn = Box::new(move || Some(connection.clone()));
    assert!(client.is_online(), "a new REST client starts online");

    client.commit_binary(&gctx()).await.unwrap_err();
    assert!(!client.rest_client.is_online(), "a refused connection takes the REST side offline");
    assert!(client.is_online(), "the grid connection is up");

    grid.cleanup();
    eventually("the grid connection to be gone", 20, || !client.is_online()).await;
}

// Streams that cannot be opened (the context of the caller is over): the trace ends at once and the sender is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trace_whose_stream_cannot_be_opened_ends() {
    let (grid, client) = pair().await;
    let client = Arc::new(client);
    let ended = gctx().child();
    ended.cancel();
    let (trace_tx, mut trace_rx) = mpsc::channel(1);

    client.trace(ended, trace_tx, admin_types::ServiceTraceOpts::default());

    assert_eq!(tokio::time::timeout(Duration::from_secs(5), trace_rx.recv()).await.unwrap(), None);
    grid.cleanup();
}

// The restore capability of a peer as the gate asks for it: the identity of the connection and the answer of the peer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_peer_names_its_server_and_its_connection_and_asks_the_peer() {
    use s3lite_rpc_client::{NATIVE_RESTORE_CAPABILITY, PEER_REST_RESTORE_CAPABILITY, RestoreCapabilityPeer, RestorePeerClient};
    let (grid, client) = pair().await;
    let connected = Arc::new(client);
    let peer = RestorePeerClient { peer_rest_client: connected.clone() };
    RESTORE_CAPABILITY_RPC
        .register_handler(
            &grid.managers[1],
            Arc::new(|_: &mut grid::MSS| {
                let mut answer = grid::new_mss();
                answer.set(PEER_REST_RESTORE_CAPABILITY, NATIVE_RESTORE_CAPABILITY);
                (answer, None)
            }),
            &[],
        )
        .unwrap();

    assert_eq!(peer.restore_server(), connected.host.string());
    let (key, up) = peer.restore_connection();
    assert!(up && key.contains('/'), "{key}");
    assert_eq!(peer.restore_capability(&Ctx::background()).await.unwrap(), NATIVE_RESTORE_CAPABILITY);

    // a connection that never came up, and no connection at all
    let never = manager_for("http://127.0.0.1:2");
    let unconnected = RestorePeerClient { peer_rest_client: Arc::new(peer_with(never.connection("http://127.0.0.1:2"), "127.0.0.1:9")) };
    assert_eq!(unconnected.restore_connection(), (String::new(), false));
    let offline = RestorePeerClient { peer_rest_client: Arc::new(peer_with(None, "127.0.0.1:9")) };
    assert_eq!(offline.restore_connection(), (String::new(), false));
    assert!(offline.restore_capability(&Ctx::background()).await.unwrap_err().to_string().contains("offline"));
    grid.cleanup();
}
