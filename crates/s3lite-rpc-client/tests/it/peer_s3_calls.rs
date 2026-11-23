//! The peer S3 client as the cluster layer holds it (`new_peer_s3_client`, the `PeerS3Client` trait): every call with an
//! answer and with an error, the pools it remembers, and how it finds the grid connection of its peer.
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, setup_test_grid, Manager, RemoteErr};
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};
use anyhow::anyhow;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_client::cmd::peer_rest_client::{
    ADMIN_TYPES_HEAL_RESULT_ITEM, DELETE_BUCKET_RPC, HEAD_BUCKET_RPC, HEAL_BUCKET_RPC,
    LIST_BUCKETS_RPC, MAKE_BUCKET_RPC,
};
use s3lite_rpc_client::cmd::peer_s3_client::new_peer_s3_client;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_rpc_client::RpcClientHost;
use s3lite_types::cmd::{BucketInfo, BucketOptions, Node, StorageError, VolInfo};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// The verdict of the far node: `None` while `failing` is off, the "volume not found" error once it is on.
fn failing_verdict(failing: &Arc<AtomicBool>) -> impl Fn() -> Option<RemoteErr> + Clone + Send + Sync + 'static {
    let failing = failing.clone();
    move || failing.load(Ordering::SeqCst).then(|| RemoteErr(StorageError::VolumeNotFound.to_string()))
}

/// Registers the list and the heal handlers on the far node; both end with the `verdict`.
fn register_list_and_heal_handlers(remote: &Manager, verdict: &(impl Fn() -> Option<RemoteErr> + Clone + Send + Sync + 'static)) {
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
}

/// Registers the head, make and delete handlers on the far node; all end with the `verdict`.
fn register_head_make_delete_handlers(remote: &Manager, verdict: &(impl Fn() -> Option<RemoteErr> + Clone + Send + Sync + 'static)) {
    HEAD_BUCKET_RPC
        .register_handler(remote, Arc::new({ let verdict = verdict.clone(); move |_: &mut grid::MSS| (VolInfo { name: "head".into(), ..Default::default() }, verdict()) }), &[])
        .unwrap();
    MAKE_BUCKET_RPC.register_handler(remote, Arc::new({ let verdict = verdict.clone(); move |_: &mut grid::MSS| (grid::new_no_payload(), verdict()) }), &[]).unwrap();
    DELETE_BUCKET_RPC.register_handler(remote, Arc::new({ let verdict = verdict.clone(); move |_: &mut grid::MSS| (grid::new_no_payload(), verdict()) }), &[]).unwrap();
}

/// Every call of the bucket interface gets the answer of the far node.
async fn assert_bucket_calls_answer(client: &dyn PeerS3Client, ctx: &Ctx, heal: &admin_types::HealOpts) {
    assert_eq!(client.list_buckets(ctx, BucketOptions { deleted: true, ..Default::default() }).await.unwrap()[0].name, "deleted=true");
    assert_eq!(client.heal_bucket(ctx, "b", heal.clone()).await.unwrap().bucket, "healed");
    assert_eq!(client.get_bucket_info(ctx, "b", BucketOptions::default()).await.unwrap().name, "head");
    client.make_bucket(ctx, "b", MakeBucketOptions::default()).await.unwrap();
    client.delete_bucket(ctx, "b", DeleteBucketOptions::default()).await.unwrap();
}

/// A result that must be the typed "volume not found" error.
fn assert_volume_not_found<T: std::fmt::Debug>(result: anyhow::Result<T>) {
    assert!(typed(&result.unwrap_err(), &StorageError::VolumeNotFound));
}

/// Every call of the bucket interface turns the error of the far node into the typed error.
async fn assert_bucket_calls_fail(client: &dyn PeerS3Client, ctx: &Ctx, heal: admin_types::HealOpts) {
    assert_volume_not_found(client.list_buckets(ctx, BucketOptions::default()).await);
    assert_volume_not_found(client.heal_bucket(ctx, "b", heal).await);
    assert_volume_not_found(client.get_bucket_info(ctx, "b", BucketOptions::default()).await);
    assert_volume_not_found(client.make_bucket(ctx, "b", MakeBucketOptions::default()).await);
    assert_volume_not_found(client.delete_bucket(ctx, "b", DeleteBucketOptions::default()).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cluster_layer_calls_a_peer_through_the_trait_and_gets_typed_errors() {
    let grid = setup_test_grid(2).await.unwrap();
    let client = new_peer_s3_client(node(&grid.hosts[1]), Arc::new(GridHost(Some(grid.managers[0].clone()))));
    grid.managers[0].connection(&grid.hosts[1]).unwrap().wait_for_connect(Ctx::background()).await.unwrap();
    let failing = Arc::new(AtomicBool::new(false));
    let verdict = failing_verdict(&failing);

    register_list_and_heal_handlers(&grid.managers[1], &verdict);
    register_head_make_delete_handlers(&grid.managers[1], &verdict);

    let ctx = Ctx::background();
    let heal = admin_types::HealOpts { dry_run: true, ..Default::default() };
    assert_bucket_calls_answer(&*client, &ctx, &heal).await;

    failing.store(true, Ordering::SeqCst);
    assert_bucket_calls_fail(&*client, &ctx, heal).await;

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
