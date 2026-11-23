//! The queue of partial writes (the MRF state) and the routines that heal what it lists and keep it across a restart.
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_config::internal::config::drive;
use s3lite_erasure::env::EngineHost;
use s3lite_heal::heal_ports::HealSlots;
use s3lite_heal::mrf::MrfQueue;
use s3lite_ilm::ExpiryOp;
use s3lite_metacache::host::MetacacheHost;
use s3lite_pool_admin::init_auto_heal;
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_service_core::cmd::{ObjectIO, condition, heal, pools};
use s3lite_service_core::cmd::heal_types::PartialOperation;
use s3lite_types::cmd::endpoint;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const BUCKET: &str = "mrf";

fn drive_paths(server: &TestServer) -> Vec<PathBuf> {
    let pools = server.app.cells.rt.endpoints.read();
    pools.iter().flat_map(|pool| pool.endpoints.iter().map(|endpoint| PathBuf::from(&endpoint.url.path))).collect()
}

fn pools_of(objects: &Arc<dyn ObjectLayer>) -> &ErasureServerPools {
    objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools")
}

/// The list the drives keep, relative to a drive.
fn list_file(server: &TestServer) -> PathBuf {
    PathBuf::from(server.objects().sys_dirs().meta()).join(BUCKET_META_PREFIX).join(".heal").join("mrf").join("list.bin")
}

async fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

fn operation(object: &str, age_in_seconds: u64) -> PartialOperation {
    PartialOperation { bucket: BUCKET.to_string(), object: object.to_string(), queued: Timestamp::now() - Duration::from_secs(age_in_seconds), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_routine_heals_the_object_of_a_queued_operation_and_waits_for_a_fresh_one() {
    let server = TestServer::start("mrf-object").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "dir/obj", &[7u8; 300_000]).await;
    server.put_object(BUCKET, "dir/second", &[8u8; 300_000]).await;
    let drives = drive_paths(&server);
    let (lost, lost_second) = (drives[0].join(BUCKET).join("dir/obj"), drives[1].join(BUCKET).join("dir/second"));
    std::fs::remove_dir_all(&lost).unwrap();
    std::fs::remove_dir_all(&lost_second).unwrap();
    let ctx = Ctx::background().child();
    init_auto_heal(&ctx, server.objects()).await;

    // a write that failed just now is retried after the network had a second to reconnect
    let started = std::time::Instant::now();
    server.app.heal.add_partial_op(operation("dir/second", 0));
    // the temporary objects of the system volume are not healed, and the routine goes on with the next operation
    let meta = server.objects().sys_dirs().meta().to_string();
    server.app.heal.add_partial_op(PartialOperation { bucket: meta, object: "tmp/leftover".to_string(), queued: Timestamp::now() - Duration::from_secs(10), ..Default::default() });
    server.app.heal.add_partial_op(operation("dir/obj", 10));

    eventually("the object of the old operation is back on its drive", || lost.join("xl.meta").exists()).await;
    eventually("the object of the fresh operation is back on its drive", || lost_second.join("xl.meta").exists()).await;
    assert!(started.elapsed() >= Duration::from_secs(1), "the operation of a second ago waited");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_operation_without_an_object_heals_the_bucket() {
    let server = TestServer::start("mrf-bucket").await;
    server.make_bucket(BUCKET).await;
    let drives = drive_paths(&server);
    let lost = drives[2].join(BUCKET);
    std::fs::remove_dir_all(&lost).unwrap();
    let ctx = Ctx::background().child();
    init_auto_heal(&ctx, server.objects()).await;

    server.app.heal.add_partial_op(operation("", 10));

    eventually("the bucket is made again on its drive", || lost.is_dir()).await;
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_operation_with_versions_heals_each_of_them() {
    let server = TestServer::start("mrf-versions").await;
    server.make_bucket_with(BUCKET, MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await;
    let options = ObjectOptions { versioned: true, ..Default::default() };
    let first = server.put_object_with(BUCKET, "doc", &[1u8; 200_000], options.clone()).await;
    let second = server.put_object_with(BUCKET, "doc", &[2u8; 200_000], options).await;
    let drives = drive_paths(&server);
    let lost = drives[3].join(BUCKET).join("doc");
    std::fs::remove_dir_all(&lost).unwrap();
    let ctx = Ctx::background().child();
    init_auto_heal(&ctx, server.objects()).await;

    let mut versions = Vec::new();
    for version in [&first, &second] {
        versions.extend_from_slice(uuid::Uuid::parse_str(&version.version_id).expect("a version ID").as_bytes());
    }
    server.app.heal.add_partial_op(PartialOperation { versions, bitrot_scan: true, ..operation("doc", 10) });

    eventually("the versions are back on their drive", || lost.join("xl.meta").exists()).await;
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_queue_is_saved_on_a_drive_at_shutdown_and_closed_for_new_operations() {
    let server = TestServer::start("mrf-shutdown").await;
    let objects = server.objects();
    let pools = pools_of(&objects);
    // a queue of its own: the routine of the server would take the operations as they come
    let heal = HealState::new();
    heal.add_partial_op(operation("a", 10));
    heal.add_partial_op(PartialOperation { versions: vec![9u8; 32], bitrot_scan: true, ..operation("b", 20) });
    heal.add_partial_op(operation("", 30));

    heal.mrf_state().shutdown(&pools.deps.drives, pools.sys()).await;

    // later operations are dropped
    heal.add_partial_op(operation("late", 0));
    assert!(heal.mrf_state().op_ch_rx.lock().await.try_recv().is_err(), "the queue is closed and emptied");
    let saved: Vec<Vec<u8>> = drive_paths(&server).iter().filter_map(|drive| std::fs::read(drive.join(list_file(&server))).ok()).collect();
    assert_eq!(saved.len(), 1, "the first drive that takes the list is the only one");
    let list = &saved[0];
    assert_eq!(&list[..4], &[1, 0, 1, 0], "the format and the version of the list");
    let mut rest = &list[4..];
    let mut operations = Vec::new();
    while !rest.is_empty() {
        let mut operation = PartialOperation::default();
        rest = operation.unmarshal_msg(rest).expect("an operation of the list");
        operations.push(operation);
    }
    assert_eq!(operations.iter().map(|operation| operation.object.as_str()).collect::<Vec<_>>(), ["a", "b", ""]);
    assert_eq!(operations[1].versions, vec![9u8; 32]);
    assert!(operations[1].bitrot_scan && !operations[0].bitrot_scan);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_operations_a_drive_kept_at_shutdown_are_healed_after_the_start_and_the_list_goes() {
    let server = TestServer::start("mrf-restart").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "kept", &[5u8; 300_000]).await;
    let drives = drive_paths(&server);
    let lost = drives[0].join(BUCKET).join("kept");
    std::fs::remove_dir_all(&lost).unwrap();
    // the list a server that stopped left on a drive, with an entry that cannot be read at its end
    let mut list = vec![1u8, 0, 1, 0];
    list = operation("kept", 60).marshal_msg(list).unwrap();
    list.extend_from_slice(&[0xc1, 0xc1]);
    let path = drives[1].join(list_file(&server));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &list).unwrap();
    let ctx = Ctx::background().child();

    init_auto_heal(&ctx, server.objects()).await;

    eventually("the object of the saved operation is healed", || lost.join("xl.meta").exists()).await;
    eventually("the list is removed once its operations are queued", || !path.exists()).await;
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_list_that_cannot_be_read_is_left_alone_and_the_next_drive_is_tried() {
    let server = TestServer::start("mrf-bad-list").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "kept", &[5u8; 300_000]).await;
    let drives = drive_paths(&server);
    let lost = drives[0].join(BUCKET).join("kept");
    std::fs::remove_dir_all(&lost).unwrap();
    let mut good = vec![1u8, 0, 1, 0];
    good = operation("kept", 60).marshal_msg(good).unwrap();
    // an unknown format, an unknown version and a list that has no header, then a good one on the last drive
    let lists: [&[u8]; 4] = [&[9, 0, 1, 0], &[1, 0, 9, 0], &[1, 0], &good];
    let paths: Vec<PathBuf> = (0..4).map(|drive| drives[drive].join(list_file(&server))).collect();
    for (path, list) in paths.iter().zip(lists) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, list).unwrap();
    }
    let ctx = Ctx::background().child();

    init_auto_heal(&ctx, server.objects()).await;

    eventually("the list of the last drive is used and removed", || !paths[3].exists()).await;
    eventually("its operation is healed", || lost.join("xl.meta").exists()).await;
    assert!(paths[..3].iter().all(|path| path.exists()), "what cannot be read is not deleted");
    ctx.cancel();
}
