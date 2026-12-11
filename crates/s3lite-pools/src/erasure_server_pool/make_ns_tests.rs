//! The making of a bucket over the pools of a node whose drives are all in memory: the volume every pool takes and
//! the write it holds afterwards, the name that is not a bucket name, the bucket that already exists, the pool that
//! refuses the bucket and the undo that takes it back from the pools that accepted it, the system buckets below the
//! system directory, the object lock and the versioning a caller asks for, the creation time a caller brings, and the
//! metadata a forced recreate keeps or refuses.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_types::cmd::StorageError;

const NEW_BUCKET: &str = "videos";
const NEW_OBJECT: &str = "clips/opening.mp4";
const BODY: &[u8] = b"the bytes a client wrote into the new bucket";
/// The creation time a caller brings when it makes a bucket that another node already made.
const MADE_AT: i64 = 1_600_000_000;

/// The buckets a node lists, by name.
async fn listed(pools: &ErasureServerPools) -> Vec<String> {
    pools.list_buckets(&Ctx::background(), BucketOptions::default()).await.unwrap().into_iter().map(|bucket| bucket.name).collect()
}

/// The metadata of a bucket as the object layer reads it back from the drives of the node.
async fn metadata_of(pools: &Arc<ErasureServerPools>, bucket: &str) -> BucketMetadata {
    let api: Arc<dyn ObjectLayer> = pools.arc();
    load_bucket_metadata_parse(pools.deps.app, &Ctx::background(), &api, bucket, true).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_bucket_is_taken_by_every_pool_and_holds_a_write() {
    let (pools, _) = writable_pools(2, 4);
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions::default()).await.unwrap();
    let names = listed(&pools).await;
    assert!(names.iter().any(|name| name == NEW_BUCKET), "the new bucket is listed beside the one the node started with: {names:?}");
    let metadata = metadata_of(&pools, NEW_BUCKET).await;
    assert_eq!(metadata.name, NEW_BUCKET, "the metadata of the new bucket is on the drives");
    assert!(!metadata.created.is_zero(), "a bucket made without a creation time is stamped with the time of the call");
    let mut body = body_of(BODY);
    let written = (&*pools).put_object(&Ctx::background(), ObjectRef::new(NEW_BUCKET, NEW_OBJECT), &mut body, ObjectOptions::default()).await.unwrap();
    assert_eq!(written.size, BODY.len() as i64, "the bucket every pool took holds a write");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_is_not_a_bucket_name_is_refused_before_a_pool_is_asked() {
    let (pools, _) = writable_pools(2, 4);
    let error = pools.make_bucket(&Ctx::background(), "Bad Bucket", MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&error).is_some(), "the name is the problem: {error:#}");
    assert_eq!(listed(&pools).await, vec![WRITABLE_BUCKET.to_string()], "no pool was asked for a volume of the refused name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_name_a_volume_reserves_for_its_server_is_refused_before_a_pool_is_asked() {
    let (pools, _) = writable_pools(2, 4);
    let reserved = s3lite_kernel::domain::kernel::vendor::active().name().to_string();
    let error = pools.make_bucket(&Ctx::background(), &reserved, MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&error).is_some(), "{error:#}");
    assert_eq!(listed(&pools).await, vec![WRITABLE_BUCKET.to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_already_exists_is_refused_and_keeps_its_volumes() {
    let (pools, _) = writable_pools(2, 4);
    let error = pools.make_bucket(&Ctx::background(), WRITABLE_BUCKET, MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketExists>(&error).is_some(), "the bucket is already there: {error:#}");
    assert_eq!(listed(&pools).await, vec![WRITABLE_BUCKET.to_string()], "the undo of a failed make must not take a bucket that was never made here");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_only_one_pool_takes_is_taken_back_from_that_pool() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.volume_creation_failure = Some(StorageError::DiskFull);
        }
    });
    let error = pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "the second pool cannot bring its drives to the write quorum: {error:#}");
    assert_eq!(listed(&pools).await, vec![WRITABLE_BUCKET.to_string()], "the pool that took the volume gave it back, so no pool holds the refused bucket");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_bucket_below_the_system_directory_is_made_without_the_bucket_name_lock() {
    let (pools, _) = writable_pools(2, 4);
    let sys_buckets = path_join(&[pools.sys().meta(), BUCKET_META_PREFIX]);
    let made_at = s3lite_time::Timestamp::from_secs_nanos(MADE_AT, 0);
    pools.make_bucket(&Ctx::background(), &sys_buckets, MakeBucketOptions { created_at: made_at, ..Default::default() }).await.unwrap();
    let metadata = metadata_of(&pools, &sys_buckets).await;
    assert_eq!(metadata.name, sys_buckets, "the metadata of the system bucket is on the drives");
    assert_eq!(metadata.created, made_at, "a system bucket is stamped with the creation time the caller brings");
    let error = pools.make_bucket(&Ctx::background(), &sys_buckets, MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketExists>(&error).is_some(), "the decommission prep of a node that already has it is told so, and the bucket stays where it is: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_bucket_a_drive_will_not_take_the_metadata_for_is_refused() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.file_write_failure = Some(StorageError::DiskFull);
    });
    let sys_config = path_join(&[pools.sys().meta(), BUCKET_META_PREFIX]);
    let error = pools.make_bucket(&Ctx::background(), &sys_config, MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketExists>(&error).is_none(), "the volume was taken, only its metadata failed: {error:#}");
    let again = pools.make_bucket(&Ctx::background(), &sys_config, MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketExists>(&again).is_some(), "the volume the refused attempt left is what the next attempt finds: {again:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_made_with_the_object_lock_asked_carries_the_enabled_lock_and_versioning() {
    let (pools, _) = writable_pools(1, 4);
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { lock_enabled: true, ..Default::default() }).await.unwrap();
    let metadata = metadata_of(&pools, NEW_BUCKET).await;
    assert_eq!(metadata.object_lock_config_xml, ENABLED_BUCKET_OBJECT_LOCK_CONFIG.to_vec(), "the lock the caller asked for is the enabled lock document");
    assert_eq!(metadata.object_lock_config_updated_at, metadata.created, "a lock set as the bucket is made is dated with the bucket");
    assert!(!metadata.versioning_config_xml.is_empty(), "a locked bucket is never without versioning");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_made_with_versioning_asked_carries_versioning_and_no_lock() {
    let (pools, _) = writable_pools(1, 4);
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let metadata = metadata_of(&pools, NEW_BUCKET).await;
    assert!(!metadata.versioning_config_xml.is_empty(), "the versioning the caller asked for is on the metadata");
    assert!(metadata.object_lock_config_xml.is_empty(), "versioning alone asks for no object lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_creation_time_a_caller_brings_is_the_creation_time_of_the_bucket() {
    let (pools, _) = writable_pools(1, 4);
    let made_at = s3lite_time::Timestamp::from_secs_nanos(MADE_AT, 0);
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { created_at: made_at, ..Default::default() }).await.unwrap();
    let metadata = metadata_of(&pools, NEW_BUCKET).await;
    assert_eq!(metadata.created, made_at, "a bucket copied from another node keeps the time it was made there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forced_recreate_keeps_the_metadata_that_is_already_on_the_drives() {
    let (pools, _) = writable_pools(1, 4);
    let made_at = s3lite_time::Timestamp::from_secs_nanos(MADE_AT, 0);
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { created_at: made_at, ..Default::default() }).await.unwrap();
    let error = pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketExists>(&error).is_some(), "the second create of the same bucket is refused unless it is forced: {error:#}");
    let later = s3lite_time::Timestamp::from_secs_nanos(MADE_AT + 100, 0);
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { force_create: true, created_at: later, ..Default::default() }).await.unwrap();
    let metadata = metadata_of(&pools, NEW_BUCKET).await;
    assert_eq!(metadata.created, made_at, "a forced recreate keeps the metadata the drives already hold");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forced_recreate_of_a_bucket_without_metadata_on_the_drives_writes_one() {
    let (pools, _) = writable_pools(1, 4);
    let made_at = s3lite_time::Timestamp::from_secs_nanos(MADE_AT, 0);
    pools.make_bucket(&Ctx::background(), WRITABLE_BUCKET, MakeBucketOptions { force_create: true, created_at: made_at, ..Default::default() }).await.unwrap();
    let metadata = metadata_of(&pools, WRITABLE_BUCKET).await;
    assert_eq!(metadata.created, made_at, "the volume that was there without metadata is given one with the time the caller brings");
}

/// The lock of a bucket name, exactly as a make-bucket call takes it.
fn bucket_name_lock(pools: &Arc<ErasureServerPools>, bucket: &str) -> Arc<dyn RWLocker> {
    let name = format!("{bucket}.lck");
    pools.new_ns_lock(pools.sys().tmp(), &[&name])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_holds_the_bucket_name_lock_makes_the_bucket_without_waiting_for_it() {
    let (pools, _) = writable_pools(1, 4);
    let lock = bucket_name_lock(&pools, NEW_BUCKET);
    let held = lock.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.unwrap();
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { no_lock: true, ..Default::default() }).await.unwrap();
    lock.unlock_exclusive(held);
    let names = listed(&pools).await;
    assert!(names.iter().any(|name| name == NEW_BUCKET), "a caller that already holds the name lock is not made to wait for it: {names:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forced_recreate_with_the_lock_asked_keeps_the_lock_document_the_bucket_already_has() {
    let (pools, _) = writable_pools(1, 4);
    let made_at = s3lite_time::Timestamp::from_secs_nanos(MADE_AT, 0);
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { lock_enabled: true, created_at: made_at, ..Default::default() }).await.unwrap();
    // The lock of the bucket was changed after the bucket was made: its document is dated later than the bucket.
    let lock_dated_at = s3lite_time::Timestamp::from_secs_nanos(MADE_AT + 500, 0);
    let mut metadata = metadata_of(&pools, NEW_BUCKET).await;
    metadata.object_lock_config_updated_at = lock_dated_at;
    let api: Arc<dyn ObjectLayer> = pools.arc();
    metadata.save(pools.deps.host, &Ctx::background(), &api).await.unwrap();
    pools.make_bucket(&Ctx::background(), NEW_BUCKET, MakeBucketOptions { force_create: true, lock_enabled: true, ..Default::default() }).await.unwrap();
    let kept = metadata_of(&pools, NEW_BUCKET).await;
    assert_eq!(kept.created, made_at, "a forced recreate keeps the time the bucket was made");
    assert_eq!(kept.object_lock_config_updated_at, lock_dated_at, "the lock document a forced recreate finds is not dated again");
    assert_eq!(kept.object_lock_config_xml, ENABLED_BUCKET_OBJECT_LOCK_CONFIG.to_vec(), "the lock document the bucket already had is the one it keeps");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_canceled_as_the_bucket_metadata_lock_is_taken_leaves_the_bucket_without_metadata() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().child();
    let canceled = ctx.clone();
    pools.deps.app.buckets.lock_bucket_metadata_acquire_hook
        .store(Some(Arc::new(Box::new(move |_: &str| canceled.cancel()))));
    let error = pools.make_bucket(&ctx, NEW_BUCKET, MakeBucketOptions::default()).await.unwrap_err();
    pools.deps.app.buckets.lock_bucket_metadata_acquire_hook.store(None);
    assert!(s3lite_errkit::find::<_, BucketExists>(&error).is_none(), "the pools took the bucket; only the metadata of it failed: {error:#}");
    let metadata = metadata_of(&pools, NEW_BUCKET).await;
    assert!(metadata.created.is_zero(), "the caller that was gone wrote no metadata for the bucket its call had made");
}
