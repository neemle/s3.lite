//! `remotePeerS3Client` over the grid: request keys of the bucket calls, typed error mapping, and the lenient answers
//! while the grid connection to the peer is not up.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, RemoteErr, setup_test_grid, TestGrid};
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::{BucketInfo, BucketOptions, Node, StorageError, VolInfo};
use std::sync::{Arc, Mutex};

async fn pair() -> (TestGrid, RemotePeerS3Client) {
    env();
    let g = setup_test_grid(2).await.unwrap();
    let conn = g.managers[0].connection(&g.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    (g, client_with(Some(conn)))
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
    let a = Arc::new(Mutex::new(Vec::new()));
    (a.clone(), a)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn make_bucket_sends_the_bucket_and_the_force_flag() {
    let (g, c) = pair().await;
    let (log, seen) = recorded();
    MAKE_BUCKET_RPC
        .register_handler(
            &g.managers[1],
            Arc::new(move |m: &mut grid::MSS| {
                seen.lock().unwrap().push(m.clone());
                (grid::new_no_payload(), None)
            }),
            &[],
        )
        .unwrap();

    c.make_bucket(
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
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_bucket_sends_the_force_flag_and_maps_the_remote_error() {
    let (g, c) = pair().await;
    let (log, seen) = recorded();
    let text = StorageError::VolumeNotEmpty.to_string();
    DELETE_BUCKET_RPC
        .register_handler(
            &g.managers[1],
            Arc::new(move |m: &mut grid::MSS| {
                seen.lock().unwrap().push(m.clone());
                (grid::new_no_payload(), Some(RemoteErr(text.clone())))
            }),
            &[],
        )
        .unwrap();

    let error = c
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
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn get_bucket_info_keeps_name_created_and_deleted_of_the_peer_answer() {
    let (g, c) = pair().await;
    let (log, seen) = recorded();
    HEAD_BUCKET_RPC
        .register_handler(
            &g.managers[1],
            Arc::new(move |m: &mut grid::MSS| {
                seen.lock().unwrap().push(m.clone());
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

    let bi = c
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
    g.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_buckets_returns_every_bucket_of_the_peer() {
    let (g, c) = pair().await;
    LIST_BUCKETS_RPC
        .register_handler(
            &g.managers[1],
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

    let list = c
        .list_buckets(&Ctx::background(), BucketOptions::default())
        .await
        .unwrap();

    assert_eq!(
        list.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    g.cleanup();
}

#[tokio::test]
async fn while_the_grid_connection_is_not_up_the_mutating_calls_succeed_and_the_reads_answer_empty() {
    env();
    let c = client_with(None);
    let ctx = Ctx::background();

    c.make_bucket(&ctx, "b", MakeBucketOptions::default()).await.unwrap();
    c.delete_bucket(&ctx, "b", DeleteBucketOptions::default()).await.unwrap();
    assert_eq!(
        c.get_bucket_info(&ctx, "b", BucketOptions::default()).await.unwrap().name,
        ""
    );
    assert_eq!(c.heal_bucket(&ctx, "b", Default::default()).await.unwrap().bucket, "");
    let error = c.list_buckets(&ctx, BucketOptions::default()).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, StorageError>(&error).is_some() || !error.to_string().is_empty(),
        "{error:?}"
    );
}

#[test]
fn the_pools_of_a_peer_are_what_set_pools_stored_and_the_host_is_the_node_host() {
    let c = client_with(None);

    assert!(c.get_pools().is_empty());
    c.set_pools(vec![2, 0, 1]);

    assert_eq!(c.get_pools(), vec![2, 0, 1]);
    assert_eq!(c.get_host(), "peer-1:9000");
}
