//! `remotePeerS3Client` over the grid: request keys of the bucket calls, typed error mapping, and the lenient answers
//! while the grid connection to the peer is not up.
use crate::common::{env, rpc_host};
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, RemoteErr, setup_test_grid, TestGrid};
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::peer_rest_client::{
    AO_BUCKET_INFO, DELETE_BUCKET_RPC, HEAD_BUCKET_RPC, LIST_BUCKETS_RPC, MAKE_BUCKET_RPC,
};
use s3lite_rpc_client::cmd::peer_s3_client::RemotePeerS3Client;
use s3lite_rpc_proto::cmd::peer_s3_common::{
    PEER_S3_BUCKET, PEER_S3_BUCKET_DELETED, PEER_S3_BUCKET_FORCE_CREATE,
    PEER_S3_BUCKET_FORCE_DELETE,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_types::cmd::{BucketInfo, BucketOptions, Node, StorageError, VolInfo};
use std::sync::{Arc, Mutex};

async fn pair() -> (TestGrid, RemotePeerS3Client) {
    env();
    let test_setup_test_grid = setup_test_grid(2).await.unwrap();
    let conn = test_setup_test_grid.managers[0].connection(&test_setup_test_grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    (test_setup_test_grid, client_with(Some(conn)))
}

fn client_with(conn: Option<Arc<grid::Connection>>) -> RemotePeerS3Client {
    RemotePeerS3Client {
        node: Node {
            url: s3lite_urlkit::URL {
                host: "peer-1:9000".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        pools: parking_lot::Mutex::new(Vec::new()),
        grid_conn: Box::new(move || conn.clone()),
        host: rpc_host(),
    }
}

fn recorded() -> (Arc<Mutex<Vec<grid::MSS>>>, Arc<Mutex<Vec<grid::MSS>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    (calls.clone(), calls)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn make_bucket_sends_the_bucket_and_the_force_flag() {
    let (peer_grid, remote_peer_s3_client) = pair().await;
    let (log, seen) = recorded();
    MAKE_BUCKET_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |mss: &mut grid::MSS| {
                seen.lock().unwrap().push(mss.clone());
                (grid::new_no_payload(), None)
            }),
            &[],
        )
        .unwrap();

    remote_peer_s3_client.make_bucket(
        &Ctx::background(),
        "photos",
        MakeBucketOptions {
            force_create: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let got = log.lock().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].get_value(PEER_S3_BUCKET), "photos");
    assert_eq!(got[0].get_value(PEER_S3_BUCKET_FORCE_CREATE), "true");
    peer_grid.cleanup();
}

/// The far node records the request and answers the delete call with the remote error "volume not empty".
fn register_delete_bucket_failing(peer_grid: &TestGrid, seen: Arc<Mutex<Vec<grid::MSS>>>) {
    let text = StorageError::VolumeNotEmpty.to_string();
    DELETE_BUCKET_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |mss: &mut grid::MSS| {
                seen.lock().unwrap().push(mss.clone());
                (grid::new_no_payload(), Some(RemoteErr(text.clone())))
            }),
            &[],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_bucket_sends_the_force_flag_and_maps_the_remote_error() {
    let (peer_grid, remote_peer_s3_client) = pair().await;
    let (log, seen) = recorded();
    register_delete_bucket_failing(&peer_grid, seen);

    let error = remote_peer_s3_client
        .delete_bucket(
            &Ctx::background(),
            "photos",
            DeleteBucketOptions {
                force: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();

    assert_eq!(
        s3lite_errkit::find::<_, StorageError>(&error),
        Some(&StorageError::VolumeNotEmpty),
        "{error:?}"
    );
    assert_eq!(log.lock().unwrap()[0].get_value(PEER_S3_BUCKET_FORCE_DELETE), "true");
    peer_grid.cleanup();
}

/// The far node records the request and answers the head call with the volume `photos`.
fn register_head_bucket_recording(peer_grid: &TestGrid, seen: Arc<Mutex<Vec<grid::MSS>>>) {
    HEAD_BUCKET_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(move |mss: &mut grid::MSS| {
                seen.lock().unwrap().push(mss.clone());
                (
                    VolInfo {
                        name: "photos".into(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn get_bucket_info_keeps_name_created_and_deleted_of_the_peer_answer() {
    let (peer_grid, remote_peer_s3_client) = pair().await;
    let (log, seen) = recorded();
    register_head_bucket_recording(&peer_grid, seen);

    let bi = remote_peer_s3_client
        .get_bucket_info(
            &Ctx::background(),
            "photos",
            BucketOptions {
                deleted: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(bi.name, "photos");
    let got = log.lock().unwrap();
    assert_eq!(
        (got[0].get_value(PEER_S3_BUCKET), got[0].get_value(PEER_S3_BUCKET_DELETED)),
        ("photos".to_string(), "true".to_string())
    );
    peer_grid.cleanup();
}

/// The far node answers every bucket list request with the buckets `a`, `b` and `c`.
fn register_three_buckets(peer_grid: &TestGrid) {
    LIST_BUCKETS_RPC
        .register_handler(
            &peer_grid.managers[1],
            Arc::new(|_: &mut BucketOptions| {
                let names = ["a", "b", "c"];
                (
                    AO_BUCKET_INFO.new_with(
                        names
                            .iter()
                            .map(|n| BucketInfo {
                                name: n.to_string(),
                                ..Default::default()
                            })
                            .collect(),
                    ),
                    None,
                )
            }),
            &[],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_buckets_returns_every_bucket_of_the_peer() {
    let (peer_grid, remote_peer_s3_client) = pair().await;
    register_three_buckets(&peer_grid);

    let bucket = remote_peer_s3_client
        .list_buckets(&Ctx::background(), BucketOptions::default())
        .await
        .unwrap();

    assert_eq!(
        bucket.iter().map(|test_list| test_list.name.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    peer_grid.cleanup();
}

#[tokio::test]
async fn while_the_grid_connection_is_not_up_the_mutating_calls_succeed_and_the_reads_answer_empty() {
    env();
    let remote_peer_s3_client = client_with(None);
    let ctx = Ctx::background();

    remote_peer_s3_client.make_bucket(&ctx, "b", MakeBucketOptions::default()).await.unwrap();
    remote_peer_s3_client.delete_bucket(&ctx, "b", DeleteBucketOptions::default()).await.unwrap();
    assert_eq!(
        remote_peer_s3_client.get_bucket_info(&ctx, "b", BucketOptions::default()).await.unwrap().name,
        ""
    );
    assert_eq!(remote_peer_s3_client.heal_bucket(&ctx, "b", Default::default()).await.unwrap().bucket, "");
    let error = remote_peer_s3_client.list_buckets(&ctx, BucketOptions::default()).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, StorageError>(&error).is_some() || !error.to_string().is_empty(),
        "{error:?}"
    );
}

#[test]
fn the_pools_of_a_peer_are_what_set_pools_stored_and_the_host_is_the_node_host() {
    let remote_peer_s3_client = client_with(None);

    assert!(remote_peer_s3_client.get_pools().is_empty());
    remote_peer_s3_client.set_pools(vec![2, 0, 1]);

    assert_eq!(remote_peer_s3_client.get_pools(), vec![2, 0, 1]);
    assert_eq!(remote_peer_s3_client.get_host(), "peer-1:9000");
}
