//! The delete of a bucket of a node of pools: the names it refuses, the objects that keep a bucket from being deleted, the
//! locks it takes and gives up, the marker site replication keeps of a deleted bucket, and what the info of a bucket
//! answers with and without its metadata.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::Ordering;
use std::time::Duration;

async fn write(pools: &ErasureServerPools) {
    let mut body = body_of(WRITABLE_BYTES);
    let api: &ErasureServerPools = pools;
    api.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap();
}

async fn delete_bucket(pools: &ErasureServerPools, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
    pools.delete_bucket(&Ctx::background(), bucket, options).await
}

async fn exists(pools: &ErasureServerPools, bucket: &str) -> bool {
    pools.get_bucket_info(&Ctx::background(), bucket, BucketOptions::default()).await.is_ok()
}

fn short(timeout: &DynamicTimeout) {
    timeout.timeout.store(Duration::from_millis(100).as_nanos() as i64, Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bucket_that_holds_the_metadata_of_the_system_and_a_name_that_is_no_bucket_are_not_deleted() {
    let (pools, _) = writable_pools(2, 4);
    let meta = pools.sys().meta().to_string();

    for name in [meta.as_str(), "Not_A_Bucket", "x", "bad..name"] {
        let error = delete_bucket(&pools, name, Default::default()).await.expect_err("this is no bucket of a client");
        assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&error).is_some(), "{name}: {error:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_holds_an_object_is_refused_unless_the_delete_is_forced() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;

    let error = delete_bucket(&pools, WRITABLE_BUCKET, Default::default()).await.expect_err("the bucket is not empty");
    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_some(), "{error:#}");
    assert!(exists(&pools, WRITABLE_BUCKET).await, "a refused delete keeps the bucket");

    delete_bucket(&pools, WRITABLE_BUCKET, DeleteBucketOptions { force: true, ..Default::default() }).await.expect("a forced delete does not look for objects");
    assert!(!exists(&pools, WRITABLE_BUCKET).await, "the bucket is gone with its object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_bucket_is_deleted_and_its_marker_is_kept_for_the_sites_that_have_not_synchronized() {
    let (pools, _) = writable_pools(2, 4);

    delete_bucket(&pools, WRITABLE_BUCKET, DeleteBucketOptions { sr_delete_op: MARK_DELETE, ..Default::default() }).await.expect("an empty bucket is deleted");

    assert!(!exists(&pools, WRITABLE_BUCKET).await);
    let marker = path_join(&[pools.sys().meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, WRITABLE_BUCKET]);
    assert!(exists(&pools, &marker).await, "the deleted bucket is remembered until the sites have synchronized");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forced_delete_of_a_bucket_no_drive_holds_is_a_delete_that_is_done_and_keeps_the_marker_for_the_sites() {
    let (pools, _) = writable_pools(2, 4);

    delete_bucket(&pools, "never-made", DeleteBucketOptions { force: true, sr_delete_op: MARK_DELETE, ..Default::default() }).await.expect("the peers answer a bucket that is not there as a bucket that is deleted");

    let marker = path_join(&[pools.sys().meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, "never-made"]);
    assert!(exists(&pools, &marker).await, "a site that has not synchronized is told that the bucket is deleted all the same");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_whose_bucket_name_lock_is_held_for_longer_than_it_waits_deletes_nothing() {
    let (pools, _) = writable_pools(2, 4);
    let name = format!("{WRITABLE_BUCKET}.lck");
    let held = pools.new_ns_lock(pools.sys().tmp(), &[&name]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    short(&pools.deps.operation_timeout);

    let error = delete_bucket(&pools, WRITABLE_BUCKET, Default::default()).await.expect_err("the lock cannot be had");

    assert!(!s3lite_ctx::is_canceled(&error), "{error:#}");
    held.unlock_exclusive(holder);
    assert!(exists(&pools, WRITABLE_BUCKET).await, "the bucket was not touched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_whose_metadata_lock_is_held_for_longer_than_it_waits_leaves_the_bucket_and_its_metadata() {
    let (pools, _) = writable_pools(2, 4);
    let held = pools.new_ns_lock(pools.sys().meta(), &[&path_join(&[BUCKET_META_PREFIX, WRITABLE_BUCKET, "metadata.lock"])]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the lock yet");
    short(&pools.deps.app.infra.operation_timeout);

    let error = delete_bucket(&pools, WRITABLE_BUCKET, DeleteBucketOptions { no_lock: true, ..Default::default() }).await.expect_err("the metadata lock cannot be had");

    assert!(!s3lite_ctx::is_canceled(&error), "{error:#}");
    held.unlock_exclusive(holder);
    assert!(exists(&pools, WRITABLE_BUCKET).await, "the bucket was not touched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_that_is_gone_before_the_walk_answers_deletes_nothing() {
    let (pools, _) = writable_pools(2, 4);
    let ended = Ctx::background().child();
    ended.cancel();

    let error = pools.delete_bucket_locked(&ended, WRITABLE_BUCKET, Default::default()).await.expect_err("the request is gone");

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(exists(&pools, WRITABLE_BUCKET).await, "the bucket was not deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_whose_drives_refuse_to_list_refuses_the_delete_with_their_failure_and_keeps_the_bucket() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive: &mut TestDrive| {
        drive.walk_failures.lock().push_back(StorageError::DiskFull);
    });

    let error = delete_bucket(&pools, WRITABLE_BUCKET, Default::default()).await.expect_err("the bucket cannot be proven empty");

    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_none(), "{error:#}");
    assert!(exists(&pools, WRITABLE_BUCKET).await, "the bucket was not deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_info_of_a_bucket_takes_its_creation_from_the_metadata_unless_the_drives_alone_are_asked() {
    let (pools, _) = writable_pools(2, 4);
    let ctx = Ctx::background();
    pools.make_bucket(&ctx, "bare-bucket", MakeBucketOptions::default()).await.expect("a bucket made on the drives");
    let (metadata, known) = pools.deps.buckets.bucket_metadata_sys.get_value("bare-bucket");
    known.expect("the metadata of a made bucket is recorded");

    let physical = pools.get_bucket_info(&ctx, "bare-bucket", BucketOptions { no_metadata: true, ..Default::default() }).await.expect("the drives know the bucket");
    let plain = pools.get_bucket_info(&ctx, "bare-bucket", BucketOptions::default()).await.expect("the drives know the bucket");

    assert_eq!(physical.name, "bare-bucket");
    assert_ne!(physical.created, metadata.created, "the drives answer with the time they made the volume");
    assert_eq!(plain.created, metadata.created, "the record of the bucket answers its creation");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_forced_delete_of_a_bucket_nobody_made_is_a_delete_that_has_nothing_to_remove() {
    let (pools, _) = writable_pools(2, 4);

    delete_bucket(&pools, "nobody-made-this", DeleteBucketOptions { force: true, ..Default::default() }).await.expect("the drives hold nothing of the bucket, so there is nothing to refuse");

    assert!(exists(&pools, WRITABLE_BUCKET).await, "the buckets of the node are untouched");
    assert!(!exists(&pools, "nobody-made-this").await);
}
