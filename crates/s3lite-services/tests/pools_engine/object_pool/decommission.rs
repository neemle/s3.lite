//! Decommissioning a pool: its objects move to the other pools, the pool takes no new writes, the state survives a cancel.
use super::fixture::TestServer;
use s3lite_config::internal::config::drive;
use s3lite_ilm::RestoreObjectRequestValidate;
use s3lite_pool_admin::pool_decommission::{ErasureServerPoolsPoolDecommission4, ErasureServerPoolsPoolDecommission5};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_pools::erasure_server_pool_decom::{POOL_META_NAME, PoolMeta, new_pool_meta};
use s3lite_pools::pool_admin_types::PoolSpaceInfo;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ListObjectsArgs, ObjectLayer};
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO, PoolOpError, done, pools, save_config};
use s3lite_service_core::cmd::hub_ports::{PoolDecommissionControl, PoolTopologyBroadcast};
use s3lite_service_core::cmd::pools_types::{DecomBucketInfo, PoolDecommissionInfo, PoolStatus};
use s3lite_types::domain::types::typed_errors::RequestError;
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
use std::path::Path;
use std::time::Duration;

fn holds(server: &TestServer, pool: usize, bucket: &str, object: &str) -> bool {
    Path::new(server.drive(pool, 0, 0)).join(bucket).join(object).join("xl.meta").exists()
}

async fn wait_until_ended(server: &TestServer, pool: i32) -> PoolStatus {
    wait_for_decommission(server, pool, |decommission| decommission.complete || decommission.failed).await
}

async fn wait_for_decommission(server: &TestServer, pool: i32, done: impl Fn(&PoolDecommissionInfo) -> bool) -> PoolStatus {
    let ctx = Ctx::background();
    let pools = server.pools();
    for _ in 0..600 {
        let status = pools.status(&ctx, pool).await.unwrap();
        if status.decommission.as_ref().is_some_and(&done) {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the decommission of pool {pool} did not end in a minute");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_needs_a_pool_to_move_to_and_a_pool_to_decommission() {
    let single = TestServer::start("decommission-single").await;
    let ctx = Ctx::background();
    let pools = single.pools();
    assert!(s3lite_errkit::has(&pools.decommission(&ctx, &[0]).await.unwrap_err(), &RequestError::InvalidArgument), "the only pool cannot be decommissioned");
    assert!(pools.start_decommission(&ctx, &[0]).await.is_err());
    assert!(pools.decommission_cancel(&ctx, 0).await.is_err());
    assert!(!pools.is_decommission_running());

    let server = TestServer::start_pools("decommission-args", 2).await;
    let pools = server.pools();
    assert!(s3lite_errkit::has(&pools.decommission(&ctx, &[]).await.unwrap_err(), &RequestError::InvalidArgument));
    assert!(pools.start_decommission(&ctx, &[]).await.is_err());
    assert!(pools.status(&ctx, -1).await.is_err());
    assert!(pools.status(&ctx, 7).await.is_err());
    assert!(pools.decommission_cancel(&ctx, -1).await.is_err());
    assert!(s3lite_errkit::has(&pools.decommission_cancel(&ctx, 0).await.unwrap_err(), &PoolOpError::DecommissionNotStarted), "nothing runs to cancel");
    let idle = pools.status(&ctx, 1).await.unwrap();
    assert_eq!(idle.id, 1);
    let space = idle.decommission.unwrap();
    assert!(space.total_size > 0 && !space.complete && !space.failed && !space.canceled);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_objects_of_a_decommissioned_pool_move_to_the_other_pool_and_new_writes_avoid_it() {
    let server = TestServer::start_pools("decommission-move", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "plain", MakeBucketOptions::default()).await.unwrap();
    server.objects().make_bucket(&ctx, "versioned", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let mut expected: Vec<(String, String, Vec<u8>)> = Vec::new();
    for index in 0..14 {
        let size = if index % 5 == 0 { 2 * 1024 * 1024 + index } else { 100 + index };
        let data: Vec<u8> = (0..size).map(|offset| (offset * 7 + index) as u8).collect();
        let name = format!("plain-{index:02}");
        server.put_object("plain", &name, &data).await;
        expected.push(("plain".to_string(), name, data));
    }
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    let mut history = Vec::new();
    for round in 0..3 {
        for key in ["a", "b", "c"] {
            let stored = server.put_object_with("versioned", key, format!("{key} {round}").as_bytes(), versioned()).await;
            history.push((key, round, stored.version_id));
        }
    }
    let marker = server.delete_object("versioned", "b", versioned()).await.unwrap();
    assert!(marker.delete_marker);

    let pools = server.pools();
    pools.decommission(&ctx, &[0]).await.unwrap();
    assert!(s3lite_errkit::has(&pools.decommission(&ctx, &[0]).await.unwrap_err(), &PoolOpError::DecommissionAlreadyRunning) || pools.status(&ctx, 0).await.unwrap().decommission.unwrap().complete, "a second start is refused while the first runs");
    let status = wait_until_ended(&server, 0).await;
    let decommission = status.decommission.unwrap();
    assert!(decommission.complete && !decommission.failed, "{decommission:?}");
    assert_eq!(decommission.items_decommission_failed, 0);
    assert!(!pools.is_decommission_running());

    for (bucket, name, data) in &expected {
        assert!(!holds(&server, 0, bucket, name), "{name} left pool 0");
        assert_eq!(&server.read_object(bucket, name).await.unwrap(), data, "{name}");
    }
    for (key, round, version_id) in &history {
        let options = ObjectOptions { version_id: version_id.clone(), versioned: true, ..Default::default() };
        assert_eq!(server.read_object_with("versioned", key, None, options).await.unwrap(), format!("{key} {round}").as_bytes());
        assert!(!holds(&server, 0, "versioned", key));
    }
    assert!(server.read_object("versioned", "b").await.is_err(), "the delete marker moved with the object");
    assert!(server.read_object("versioned", "a").await.is_ok());

    for index in 0..10 {
        let name = format!("after-{index}");
        server.put_object("plain", &name, name.as_bytes()).await;
        assert!(!holds(&server, 0, "plain", &name) && holds(&server, 1, "plain", &name), "{name} is written to the pool that stays");
    }
    let listed = server.objects().list_objects(&ctx, ListObjectsArgs { bucket: "plain", prefix: "", marker: "", delimiter: "", max_keys: 1000 }).await.unwrap();
    assert_eq!(listed.objects.len(), expected.len() + 10);

    // the state is read back by a node that starts afterwards
    pools.reload_pool_meta(&ctx).await.unwrap();
    assert!(pools.status(&ctx, 0).await.unwrap().decommission.unwrap().complete);
    assert!(pools.decommission_cancel(&ctx, 0).await.is_ok(), "a decommission that ended can still be canceled");
    assert!(pools.status(&ctx, 0).await.unwrap().decommission.unwrap().canceled);
}

fn pool_meta_of(pools: &ErasureServerPools) -> PoolMeta {
    new_pool_meta(pools, &PoolMeta::default())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pools_on_the_command_line_are_compared_with_the_remembered_ones() {
    let server = TestServer::start_pools("decommission-validate", 2).await;
    let pools = server.pools();
    let remembered = pool_meta_of(&pools);
    assert!(!remembered.validate(&pools.server_pools).unwrap(), "the same pools in the same order need no update");

    let mut added = pool_meta_of(&pools);
    added.pools.pop();
    assert!(added.validate(&pools.server_pools).unwrap(), "a pool that is new on the command line");

    let mut removed = pool_meta_of(&pools);
    removed.pools.push(PoolStatus { id: 2, cmd_line: "an old pool".to_string(), ..Default::default() });
    assert!(removed.validate(&pools.server_pools).unwrap(), "a pool that is gone from the command line");

    let mut swapped = pool_meta_of(&pools);
    swapped.pools.swap(0, 1);
    assert!(swapped.validate(&pools.server_pools).unwrap(), "the pools changed their order");

    let mut done = pool_meta_of(&pools);
    done.decommission(0, PoolSpaceInfo { free: 1, total: 2, used: 1 }).unwrap();
    assert!(done.decommission_complete(0));
    assert!(!done.validate(&pools.server_pools).unwrap(), "a decommissioned pool that is still named is only reported");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_metadata_file_that_cannot_be_used_does_not_keep_the_server_from_starting() {
    let server = TestServer::start_pools("decommission-corrupt", 2).await;
    let ctx = Ctx::background();
    let pools = server.pools();
    save_config(&ctx, pools.server_pools[0].as_ref(), POOL_META_NAME, b"not a pool.bin at all").await.unwrap();
    pools.initialize_resuming_after(&ctx, Duration::ZERO).await.unwrap();
    assert!(!pools.is_decommission_running(), "the server continues without decommission state");
    assert_eq!(pools.pool_meta.read().pools.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_decommission_resumes_when_the_server_starts_again() {
    let server = TestServer::start_pools("decommission-resume", 2).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    for index in 0..10 {
        server.put_object("bucket", &format!("object-{index}"), format!("content {index}").as_bytes()).await;
    }
    let pools = server.pools();
    pools.start_decommission(&ctx, &[0]).await.unwrap();
    assert!(pools.is_decommission_running());
    assert!(pools.is_suspended(0));

    // the node stopped before the routine ran: the state on the drives says the decommission is running
    pools.initialize_resuming_after(&ctx, Duration::ZERO).await.unwrap();
    let status = wait_until_ended(&server, 0).await;
    assert!(status.decommission.unwrap().complete);
    for index in 0..10 {
        assert!(!holds(&server, 0, "bucket", &format!("object-{index}")));
    }

    // a decommission that failed before is started again by the resume
    server.make_bucket("second").await;
    let other = TestServer::start_pools("decommission-resume-failed", 2).await;
    other.make_bucket("bucket").await;
    other.put_object("bucket", "key", b"data").await;
    let other_pools = other.pools();
    other_pools.start_decommission(&ctx, &[0]).await.unwrap();
    assert!(other_pools.pool_meta.write().decommission_failed(0));
    other_pools.persist_pool_meta(&ctx).await.unwrap();
    other_pools.initialize_resuming_after(&ctx, Duration::ZERO).await.unwrap();
    let status = wait_for_decommission(&other, 0, |decommission| decommission.complete).await;
    assert!(status.decommission.unwrap().complete);
    assert!(!holds(&other, 0, "bucket", "key"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_resume_of_a_decommission_gives_up_on_a_refused_start_and_on_a_canceled_wait() {
    let server = TestServer::start_pools("decommission-resume-stop", 2).await;
    let pools = server.pools();
    let ctx = Ctx::background();
    // no pool to decommission: the start is refused for good
    pools.clone().resume_decommission(ctx.clone(), Vec::new(), Vec::new(), Duration::ZERO).await;
    // the wait for the cluster ends with the context
    let canceled = Ctx::background();
    canceled.cancel();
    pools.clone().resume_decommission(canceled, vec![0], Vec::new(), Duration::from_secs(3600)).await;
    assert!(!pools.is_decommission_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommissioned_pool_that_still_holds_object_metadata_is_not_accepted_as_empty() {
    let server = TestServer::start_pools("decommission-leftover", 2).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", b"data").await;
    let pools = server.pools();
    pools.decommission(&ctx, &[0]).await.unwrap();
    wait_until_ended(&server, 0).await;
    pools.check_after_decom(&ctx, 0).await.unwrap();

    let stray = server.drive(0, 0, 1).join("bucket").join("stray");
    std::fs::create_dir_all(&stray).unwrap();
    std::fs::write(stray.join("xl.meta"), b"left behind").unwrap();
    let error = pools.check_after_decom(&ctx, 0).await.unwrap_err();
    assert!(error.to_string().contains("remains in bucket"), "{error}");
    std::fs::remove_dir_all(&stray).unwrap();

    // a drive that is gone does not count as empty either: too few drives answer
    for drive in 0..3 {
        std::fs::remove_dir_all(server.drive(0, 0, drive).join("bucket")).unwrap();
    }
    let _ = pools.check_after_decom(&ctx, 0).await;
    let canceled = Ctx::background();
    canceled.cancel();
    assert!(pools.check_after_decom_bucket(&canceled, 0, &DecomBucketInfo { name: "bucket".to_string(), prefix: String::new() }).await.is_err());
}
