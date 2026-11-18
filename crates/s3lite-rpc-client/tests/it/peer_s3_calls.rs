//! The peer S3 client as the cluster layer holds it (`new_peer_s3_client`, the `PeerS3Client` trait): every call with an
//! answer and with an error, the pools it remembers, and how it finds the grid connection of its peer.
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, setup_test_grid, Manager, RemoteErr};
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_client::RpcClientHost;
use s3lite_types::cmd::{BucketInfo, BucketOptions, Node, StorageError, VolInfo};
use std::sync::Arc;

struct GridHost(Option<Arc<Manager>>);

impl RpcClientHost for GridHost {
    fn grid(&self) -> Option<Arc<Manager>> {
        self.0.clone()
    }
}

fn node(grid_host: &str) -> Node {
    Node { url: s3lite_urlkit::URL { host: "peer-1:9000".into(), ..Default::default() }, grid_host: grid_host.into(), ..Default::default() }
}

fn typed(error: &anyhow::Error, want: &StorageError) -> bool {
    s3lite_errkit::find::<_, StorageError>(error) == Some(want)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cluster_layer_calls_a_peer_through_the_trait_and_gets_typed_errors() {
    let grid = setup_test_grid(2).await.unwrap();
    let client = new_peer_s3_client(node(&grid.hosts[1]), Arc::new(GridHost(Some(grid.managers[0].clone()))));
    grid.managers[0].connection(&grid.hosts[1]).unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    let remote = &grid.managers[1];
    let failing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let verdict = {
        let failing = failing.clone();
        move || failing.load(std::sync::atomic::Ordering::SeqCst).then(|| RemoteErr(StorageError::VolumeNotFound.to_string()))
    };

    let buckets = grid::new_array_of(BucketInfo::default);
    LIST_BUCKETS_RPC
        .register_handler(
            remote,
            Arc::new({
                let (verdict, buckets) = (verdict.clone(), buckets.clone());
                move |options: &mut BucketOptions| (buckets.new_with(vec![BucketInfo { name: format!("deleted={}", options.deleted), ..Default::default() }]), verdict())
            }),
            &[],
        )
        .unwrap();
    HEAL_BUCKET_RPC
        .register_handler(remote, Arc::new({ let verdict = verdict.clone(); move |_: &mut grid::MSS| (ADMIN_TYPES_HEAL_RESULT_ITEM.new_json_with(Box::new(admin_types::HealResultItem { bucket: "healed".into(), ..Default::default() })), verdict()) }), &[])
        .unwrap();
    HEAD_BUCKET_RPC
        .register_handler(remote, Arc::new({ let verdict = verdict.clone(); move |_: &mut grid::MSS| (VolInfo { name: "head".into(), ..Default::default() }, verdict()) }), &[])
        .unwrap();
    MAKE_BUCKET_RPC.register_handler(remote, Arc::new({ let verdict = verdict.clone(); move |_: &mut grid::MSS| (grid::new_no_payload(), verdict()) }), &[]).unwrap();
    DELETE_BUCKET_RPC.register_handler(remote, Arc::new({ let verdict = verdict.clone(); move |_: &mut grid::MSS| (grid::new_no_payload(), verdict()) }), &[]).unwrap();

    let ctx = Ctx::background();
    let heal = admin_types::HealOpts { dry_run: true, ..Default::default() };
    assert_eq!(client.list_buckets(&ctx, BucketOptions { deleted: true, ..Default::default() }).await.unwrap()[0].name, "deleted=true");
    assert_eq!(client.heal_bucket(&ctx, "b", heal.clone()).await.unwrap().bucket, "healed");
    assert_eq!(client.get_bucket_info(&ctx, "b", BucketOptions::default()).await.unwrap().name, "head");
    client.make_bucket(&ctx, "b", MakeBucketOptions::default()).await.unwrap();
    client.delete_bucket(&ctx, "b", DeleteBucketOptions::default()).await.unwrap();

    failing.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(typed(&client.list_buckets(&ctx, BucketOptions::default()).await.unwrap_err(), &StorageError::VolumeNotFound));
    assert!(typed(&client.heal_bucket(&ctx, "b", heal).await.unwrap_err(), &StorageError::VolumeNotFound));
    assert!(typed(&client.get_bucket_info(&ctx, "b", BucketOptions::default()).await.unwrap_err(), &StorageError::VolumeNotFound));
    assert!(typed(&client.make_bucket(&ctx, "b", MakeBucketOptions::default()).await.unwrap_err(), &StorageError::VolumeNotFound));
    assert!(typed(&client.delete_bucket(&ctx, "b", DeleteBucketOptions::default()).await.unwrap_err(), &StorageError::VolumeNotFound));

    assert_eq!(client.get_host(), "peer-1:9000");
    assert!(client.get_pools().is_empty());
    client.set_pools(vec![2, 0]);
    assert_eq!(client.get_pools(), vec![2, 0]);
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peer_whose_grid_connection_cannot_be_found_is_answered_leniently() {
    let grid = setup_test_grid(2).await.unwrap();
    let ctx = Ctx::background();
    // no grid yet, no grid host in the peer, a grid host that the grid does not know: every case is "not connected"
    let cases: Vec<Arc<dyn PeerS3Client>> = vec![
        new_peer_s3_client(node("http://127.0.0.1:9"), Arc::new(GridHost(None))),
        new_peer_s3_client(node(""), Arc::new(GridHost(Some(grid.managers[0].clone())))),
        new_peer_s3_client(node("http://nobody:1"), Arc::new(GridHost(Some(grid.managers[0].clone())))),
    ];
    for client in cases {
        assert!(client.list_buckets(&ctx, BucketOptions::default()).await.is_err());
        assert_eq!(client.heal_bucket(&ctx, "b", admin_types::HealOpts::default()).await.unwrap().bucket, "");
        assert_eq!(client.get_bucket_info(&ctx, "b", BucketOptions::default()).await.unwrap().name, "");
        client.make_bucket(&ctx, "b", MakeBucketOptions::default()).await.unwrap();
        client.delete_bucket(&ctx, "b", DeleteBucketOptions::default()).await.unwrap();
    }
    grid.cleanup();
}
