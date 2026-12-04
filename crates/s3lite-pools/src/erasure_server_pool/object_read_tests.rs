//! The read of a name by a node of several pools and the making of a bucket it can refuse: the system document the
//! node answers itself, the read that holds no lock or waits for one it never gets, the marker that answers a read as
//! an absent name or a refused version, the condition a read judges before it streams, the bucket whose name lock is
//! held, the bucket whose metadata the drives refuse, and the scan of a node whose drives cannot list their buckets.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ReadRequest;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

const BODY: &[u8] = b"the bytes the name holds";

fn request() -> ReadRequest {
    ReadRequest { rs: None, headers: http::HeaderMap::new() }
}

async fn write(pools: &ErasureServerPools, options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

async fn read(pools: &ErasureServerPools, options: ObjectOptions) -> Result<(ObjectInfo, Vec<u8>)> {
    let mut reader = pools.get_object_n_info(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), request(), options).await?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    Ok((reader.obj_info.clone(), bytes))
}

fn impatient(pools: &ErasureServerPools) {
    pools.deps.operation_timeout.timeout.store(std::time::Duration::from_millis(100).as_nanos() as i64, std::sync::atomic::Ordering::SeqCst);
}

fn condition(refuses: bool) -> CheckPreconditionFn {
    Arc::new(move |_: ObjectInfo| -> BoxFuture<'static, bool> { Box::pin(async move { refuses }) })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_document_veeam_reads_is_streamed_by_the_node_itself() {
    let (pools, _) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;

    let mut reader = pools.get_object_n_info(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, crate::SYSTEM_XML_OBJECT), request(), Default::default()).await.expect("the node answers its system document");
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();

    assert!(!bytes.is_empty() && reader.obj_info.size == bytes.len() as i64, "the document is streamed in full");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_whose_caller_holds_the_lock_streams_the_name_without_taking_it() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, Default::default()).await;
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let streamed = read(&pools, ObjectOptions { no_lock: true, ..Default::default() }).await;
    let waiting = read(&pools, Default::default()).await;
    held.unlock_exclusive(holder);

    assert_eq!(streamed.expect("the caller holds the lock, the read does not wait for it").1, BODY);
    let waiting = waiting.expect_err("a read that takes its own lock waits for the writer");
    assert!(!s3lite_ctx::is_canceled(&waiting), "the read timed out, the request did not end: {waiting:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_a_marker_hides_is_read_as_absent_and_its_marker_as_a_refused_version() {
    let (pools, _) = writable_pools(2, 4);
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    write(&pools, versioned.clone()).await;
    let marker = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, versioned).await.expect("a delete of a versioned name leaves a marker");
    assert!(marker.delete_marker);

    let latest = read(&pools, Default::default()).await.expect_err("the marker is the latest version");
    assert!(is_err_object_not_found(&latest), "{latest:#}");
    let addressed = read(&pools, ObjectOptions { version_id: marker.version_id.clone(), ..Default::default() }).await.expect_err("a marker streams no bytes");
    assert!(is_err_method_not_allowed(&addressed), "{addressed:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_version_asked_for_as_a_marker_is_an_absent_version_not_an_absent_name() {
    let (pools, _) = writable_pools(2, 4);
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    write(&pools, versioned.clone()).await;
    let marker = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, versioned).await.expect("a delete of a versioned name leaves a marker");
    assert!(marker.delete_marker);

    // The pool that holds the marker answers a lookup of its version id with the marker and "not found" (the caller
    // asked for the marker itself), and the pools together have no such version to hand back.
    let asked = ObjectOptions { version_id: marker.version_id.clone(), delete_marker: true, ..Default::default() };
    let (info, pool, error) = pools.get_latest_object_info_with_idx(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, asked).await;

    assert_eq!(pool, -1, "no pool holds an object the lookup could return");
    assert!(info.version_id.is_empty(), "no object info is returned for the marker: {}", info.version_id);
    let error = error.expect("the version is absent");
    assert!(is_err_version_not_found(&error) && !is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_is_judged_on_the_latest_version_before_a_byte_is_streamed() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, Default::default()).await;

    let refused = read(&pools, ObjectOptions { check_precond_fn: Some(condition(true)), ..Default::default() }).await.expect_err("the condition refuses the read");
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{refused:#}");

    let accepted = read(&pools, ObjectOptions { check_precond_fn: Some(condition(false)), ..Default::default() }).await.expect("the condition accepts the read");
    assert_eq!(accepted.1, BODY);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_name_lock_is_held_for_longer_than_the_make_waits_is_not_made() {
    let (pools, _) = writable_pools(2, 4);
    let held = pools.new_ns_lock(pools.sys().tmp(), &["videos.lck"]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let error = pools.make_bucket(&Ctx::background(), "videos", MakeBucketOptions::default()).await.expect_err("the name lock cannot be had");
    held.unlock_exclusive(holder);

    assert!(!s3lite_ctx::is_canceled(&error), "{error:#}");
    let buckets: Vec<String> = pools.list_buckets(&Ctx::background(), BucketOptions::default()).await.unwrap().into_iter().map(|bucket| bucket.name).collect();
    assert_eq!(buckets, [WRITABLE_BUCKET], "no pool made the bucket");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_metadata_the_drives_refuse_to_take_is_refused_with_their_failure() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| drive.file_write_failure = Some(StorageError::DiskFull));

    let error = pools.make_bucket(&Ctx::background(), "videos", MakeBucketOptions::default()).await.expect_err("the drives cannot hold the metadata of the bucket");

    assert!(s3lite_errkit::find::<_, BucketExists>(&error).is_none(), "the pools took the bucket; only its metadata failed: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forced_make_of_a_bucket_whose_metadata_the_drives_cannot_read_is_refused_with_their_failure() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_failure = Some(("buckets/videos/.metadata.bin".to_string(), StorageError::FileCorrupt)));

    let error = pools.make_bucket(&Ctx::background(), "videos", MakeBucketOptions { force_create: true, ..Default::default() }).await.expect_err("the metadata the drives hold cannot be told from none");

    assert!(s3lite_errkit::find::<_, BucketExists>(&error).is_none(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_read_of_a_name_in_a_bucket_that_cannot_be_one_is_refused_before_any_pool_is_asked() {
    let (pools, _) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;

    let error = pools.get_object_n_info(&Ctx::background(), ObjectRef::new("Not_A_Bucket", WRITABLE_OBJECT), request(), ObjectOptions::default()).await.err().expect("no bucket has this name");

    assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_scan_of_a_node_whose_drives_cannot_list_their_buckets_fails_with_that_failure() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| drive.volume_listing_failure = Some(StorageError::FaultyDisk));
    let (updates, _received) = tokio::sync::mpsc::channel(8);

    let error = pools.scan_all_sets(&Ctx::background(), &updates, 1, Default::default()).await.expect_err("the node cannot list the buckets to scan");

    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "the drives that cannot list leave no quorum to answer: {error:#}");
}
