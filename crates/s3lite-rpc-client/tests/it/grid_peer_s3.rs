//! `remotePeerS3Client` over the grid: request keys of the bucket calls, typed error mapping, and the lenient answers
//! while the grid connection to the peer is not up.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, RemoteErr, SetupTestGrid, TestGrid};
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::{BucketInfo, BucketOptions, Node, StorageError, VolInfo};
use std::sync::{Arc, Mutex};

async fn pair() -> (TestGrid, remotePeerS3Client) {
    env();
    let g = SetupTestGrid(2).await.unwrap();
    let conn = g.Managers[0].Connection(&g.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();
    (g, client_with(Some(conn)))
}

fn client_with(conn: Option<Arc<grid::Connection>>) -> remotePeerS3Client {
    remotePeerS3Client {
        node: Node {
            URL: s3lite_gostd::vendor::net_url::URL {
                Host: "peer-1:9000".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        pools: parking_lot::Mutex::new(Vec::new()),
        gridConn: Box::new(move || conn.clone()),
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
    makeBucketRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |m: &mut grid::MSS| {
                seen.lock().unwrap().push(m.clone());
                (grid::NewNoPayload(), None)
            }),
            &[],
        )
        .unwrap();

    c.MakeBucket(
        &Ctx::background(),
        "photos",
        MakeBucketOptions {
            ForceCreate: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let got = log.lock().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].Get(peerS3Bucket), "photos");
    assert_eq!(got[0].Get(peerS3BucketForceCreate), "true");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_bucket_sends_the_force_flag_and_maps_the_remote_error() {
    let (g, c) = pair().await;
    let (log, seen) = recorded();
    let text = StorageError::VolumeNotEmpty.to_string();
    deleteBucketRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |m: &mut grid::MSS| {
                seen.lock().unwrap().push(m.clone());
                (grid::NewNoPayload(), Some(RemoteErr(text.clone())))
            }),
            &[],
        )
        .unwrap();

    let err = c
        .DeleteBucket(
            &Ctx::background(),
            "photos",
            DeleteBucketOptions {
                Force: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();

    assert_eq!(
        s3lite_errkit::find::<_, StorageError>(&err),
        Some(&StorageError::VolumeNotEmpty),
        "{err:?}"
    );
    assert_eq!(log.lock().unwrap()[0].Get(peerS3BucketForceDelete), "true");
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn get_bucket_info_keeps_name_created_and_deleted_of_the_peer_answer() {
    let (g, c) = pair().await;
    let (log, seen) = recorded();
    headBucketRPC
        .Register(
            &g.Managers[1],
            Arc::new(move |m: &mut grid::MSS| {
                seen.lock().unwrap().push(m.clone());
                (
                    VolInfo {
                        Name: "photos".into(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[],
        )
        .unwrap();

    let bi = c
        .GetBucketInfo(
            &Ctx::background(),
            "photos",
            BucketOptions {
                Deleted: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(bi.Name, "photos");
    let got = log.lock().unwrap();
    assert_eq!(
        (got[0].Get(peerS3Bucket), got[0].Get(peerS3BucketDeleted)),
        ("photos".to_string(), "true".to_string())
    );
    g.Cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_buckets_returns_every_bucket_of_the_peer() {
    let (g, c) = pair().await;
    listBucketsRPC
        .Register(
            &g.Managers[1],
            Arc::new(|_: &mut BucketOptions| {
                let names = ["a", "b", "c"];
                (
                    aoBucketInfo.NewWith(
                        names
                            .iter()
                            .map(|n| BucketInfo {
                                Name: n.to_string(),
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
        .ListBuckets(&Ctx::background(), BucketOptions::default())
        .await
        .unwrap();

    assert_eq!(
        list.iter().map(|b| b.Name.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    g.Cleanup();
}

#[tokio::test]
async fn while_the_grid_connection_is_not_up_the_mutating_calls_succeed_and_the_reads_answer_empty() {
    env();
    let c = client_with(None);
    let ctx = Ctx::background();

    c.MakeBucket(&ctx, "b", MakeBucketOptions::default()).await.unwrap();
    c.DeleteBucket(&ctx, "b", DeleteBucketOptions::default()).await.unwrap();
    assert_eq!(
        c.GetBucketInfo(&ctx, "b", BucketOptions::default()).await.unwrap().Name,
        ""
    );
    assert_eq!(c.HealBucket(&ctx, "b", Default::default()).await.unwrap().Bucket, "");
    let err = c.ListBuckets(&ctx, BucketOptions::default()).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, StorageError>(&err).is_some() || !err.to_string().is_empty(),
        "{err:?}"
    );
}

#[test]
fn the_pools_of_a_peer_are_what_set_pools_stored_and_the_host_is_the_node_host() {
    let c = client_with(None);

    assert!(c.GetPools().is_empty());
    c.SetPools(vec![2, 0, 1]);

    assert_eq!(c.GetPools(), vec![2, 0, 1]);
    assert_eq!(c.GetHost(), "peer-1:9000");
}
