//! The copy of one name to another over the pools of a node whose drives are all in memory: the lock
//! of the destination the copy takes for itself and gives back, the plan it makes when the caller
//! brings none, the in-place update of the version it addresses, the new version that only references
//! the content the name already has, the rewrite that carries the bytes again, and the copies of one
//! name that two pools hold.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_types::cmd::BucketNameInvalid;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;

const BODY: &[u8] = b"the bytes the source object holds";
const COPY_NAME: &str = "archive/copy.jpg";
/// One version id of the node: the object layer reads and writes versions by a uuid.
const V_ONE: &str = "11111111-1111-4111-8111-111111111111";

/// The write of one object through the pools layer, as a client of an unversioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

/// The same write into one named pool, as the pools layer writes when a pool receives a copy.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

/// The metadata of the written name as the S3 layer reads it before a copy.
async fn source_info(pools: &ErasureServerPools, options: ObjectOptions) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap()
}

/// The source of a copy as the S3 layer hands it to the object layer: the metadata of the source
/// version, `metadata_only` when source and destination name the same object, and the reader over the
/// content a copy that cannot update in place has to write again.
fn copy_source(info: ObjectInfo, same_name: bool) -> ObjectInfo {
    let mut info = info;
    info.metadata_only = same_name;
    info.put_obj_reader = Some(Arc::new(body_of(BODY)));
    info
}

/// The same source without a reader: what the object layer is handed when the caller never opened the
/// source content.
fn copy_source_without_reader(info: ObjectInfo, same_name: bool) -> ObjectInfo {
    let mut info = copy_source(info, same_name);
    info.put_obj_reader = None;
    info
}

/// A copy of one name of the bucket to another, with the options of the source and of the destination.
fn copy_of<'a>(src: &'a str, dst: &'a str, info: ObjectInfo, src_opts: ObjectOptions, dst_opts: ObjectOptions) -> CopySpec<'a> {
    CopySpec { src_bucket: WRITABLE_BUCKET, src_object: src, dst_bucket: WRITABLE_BUCKET, dst_object: dst, src_info: info, src_opts, dst_opts }
}

async fn copy(pools: &ErasureServerPools, spec: CopySpec<'_>) -> Result<ObjectInfo> {
    pools.copy_object(&Ctx::background(), spec).await
}

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// The options that address one version of a versioned bucket.
fn at_version(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

/// The content of one name of the bucket as a reader answers it.
async fn read_back(pools: &ErasureServerPools, object: &str) -> Vec<u8> {
    let ctx = Ctx::background();
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = pools.get_object_n_info(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), request, ObjectOptions::default()).await.unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    bytes
}

/// Whether the drives of one pool of a `writable_pools(n, 4)` node still hold one name.
fn pool_holds(drives: &[Arc<TestDrive>], pool: usize, object: &str) -> bool {
    drives[pool * 4..pool * 4 + 4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, object))
}

/// The lock of the destination name, as another writer would hold it.
fn name_lock(pools: &ErasureServerPools) -> Arc<dyn s3lite_ports::ports::locking::RWLocker> {
    pools.new_object_ns_lock(WRITABLE_BUCKET, WRITABLE_OBJECT)
}

/// A lock budget short enough that a test waiting for a held name fails instead of idling.
fn short_budget() -> Arc<s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout> {
    new_dynamic_timeout(Duration::from_millis(150), Duration::from_millis(20))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_onto_itself_updates_the_name_in_place_and_gives_the_lock_back() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), Default::default())).await.expect("a copy onto the same name");

    assert_eq!((copied.name.as_str(), copied.size), (WRITABLE_OBJECT, BODY.len() as i64), "the copy answers with the name and the size it read");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "an in-place copy of the same name leaves the content where it is");
    assert!(drives.iter().all(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "one pool keeps the one copy it already had");

    let lock = name_lock(&pools);
    match lock.get_lock(&Ctx::background(), &short_budget()).await {
        Ok(held) => lock.unlock_exclusive(held),
        Err(err) => panic!("the copy of the name left the destination locked: {err:#}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_caller_holds_the_lock_of_the_name_is_not_made_to_wait_for_it() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let lock = name_lock(&pools);
    let held = lock.get_lock(&Ctx::background(), &short_budget()).await.expect("the caller takes the lock of the name first");

    let dst_opts = ObjectOptions { no_lock: true, ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), dst_opts)).await;
    lock.unlock_exclusive(held);

    assert!(copied.is_ok(), "a caller that says it holds the lock is not asked to take it again: {:#}", copied.unwrap_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_cannot_take_the_lock_of_the_destination_is_refused_before_it_writes() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let ctx = Ctx::background();
    ctx.cancel();
    let refused = pools.copy_object(&ctx, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source(info, false), Default::default(), Default::default())).await;

    let err = refused.expect_err("a caller that is gone cannot lock the destination name");
    assert!(s3lite_ctx::is_canceled(&err), "the lock of the name is what the copy waits for: {err:#}");
    assert!(pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, COPY_NAME, Default::default()).await.is_err(), "the destination was never written");
    assert!(drives.iter().all(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the source name is left as it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_to_another_name_writes_the_content_of_the_source_again_under_the_new_name() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source(info, false), Default::default(), Default::default())).await.expect("a copy to another name");

    assert_eq!((copied.name.as_str(), copied.size), (COPY_NAME, BODY.len() as i64), "the destination is a written object of its own");
    assert_eq!(read_back(&pools, COPY_NAME).await, BODY, "the bytes of the source are the bytes of the destination");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_has_to_write_the_content_but_carries_no_reader_is_refused() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let refused = copy(&pools, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source_without_reader(info, false), Default::default(), Default::default())).await;

    let err = refused.expect_err("a copy of the content needs the content");
    assert!(s3lite_errkit::has(&err, &RequestError::InvalidArgument), "the object layer says the request is bad rather than writing an empty object: {err:#}");
    assert!(pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, COPY_NAME, Default::default()).await.is_err(), "nothing was written for the destination");
    assert!(drives.iter().all(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)), "the source keeps its content");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_brings_its_own_plan_is_not_planned_again_and_rewrites_the_content() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = source_info(&pools, Default::default()).await;

    let plan = CopyObjectPlan { pool_idx: 0, rewrite: true };
    let dst_opts = ObjectOptions { copy_plan: Some(Arc::new(plan)), ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), dst_opts)).await.expect("a copy whose plan the caller made");

    assert_eq!(copied.size, BODY.len() as i64, "the plan asked for a rewrite, so the destination holds the bytes again");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the name is still served with the content it was given");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_one_version_onto_itself_in_a_versioned_bucket_updates_that_version_in_place() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let written = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let ids = at_version(&written.version_id);
    let info = source_info(&pools, ids.clone()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), ids.clone(), ids)).await.expect("a copy that addresses one version of the name");

    assert_eq!(copied.version_id, written.version_id, "the copy updated the version it addressed instead of making a new one");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the version keeps the content it had");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_version_to_a_new_version_of_the_same_name_references_the_content_it_already_has() {
    let (pools, drives) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let info = source_info(&pools, at_version(&first.version_id)).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), at_version(&first.version_id), versioned())).await.expect("a copy that makes a new version of the name");

    assert!(!copied.version_id.is_empty() && copied.version_id != first.version_id, "the copy made another version of the name: {}", copied.version_id);
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the newest version is served from the content the first version wrote");
    assert_eq!(drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).count(), drives.len(), "a reference costs no new shards on the drives");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_whose_content_is_of_the_older_format_is_rewritten_with_the_bytes() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let mut info = copy_source(source_info(&pools, at_version(&first.version_id)).await, true);
    info.legacy = true;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, info, at_version(&first.version_id), versioned())).await.expect("a copy of a version the drives hold in the older format");

    assert_ne!(copied.version_id, first.version_id, "the new version is written in the current format");
    assert_eq!(copied.size, BODY.len() as i64, "the rewrite carried the content of the source again");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY, "the name is served with the rewritten content");
}

/// The modification time a caller of a write brings with it.
fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The tags a write carries, as the S3 layer hands them to the object layer.
fn tagged(tags: &str) -> ObjectOptions {
    ObjectOptions { user_defined: [(String::from("X-Amz-Tagging"), String::from(tags))].into_iter().collect(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_to_another_name_over_two_pools_places_the_copy_in_one_pool_and_leaves_the_source() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, COPY_NAME, copy_source(info, false), Default::default(), Default::default())).await.expect("a copy of a name to another name over two pools");

    assert_eq!((copied.name.as_str(), copied.size), (COPY_NAME, BODY.len() as i64), "the destination is a written object of its own");
    assert_eq!(read_back(&pools, COPY_NAME).await, BODY, "the copy is served from the pool it was placed in");
    let placed = [pool_holds(&drives, 0, COPY_NAME), pool_holds(&drives, 1, COPY_NAME)];
    assert_eq!(placed.iter().filter(|held| **held).count(), 1, "a new name is placed in exactly one pool of the node: {placed:?}");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT), "the source name keeps the copy the node wrote for it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_two_pools_hold_that_reconciles_the_replicas_leaves_one_copy() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, false), Default::default(), dst_opts)).await.expect("a copy that writes the name again in one pool");

    assert_eq!(copied.size, BODY.len() as i64, "the pool the copy chose holds the content again");
    assert_ne!(pool_holds(&drives, 0, WRITABLE_OBJECT), pool_holds(&drives, 1, WRITABLE_OBJECT), "the other pool gave its copy of the name up once the replacement was committed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_replicated_write_over_two_pools_retires_no_copy_of_the_name() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let dst_opts = ObjectOptions { replication_request: true, ..Default::default() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, false), Default::default(), dst_opts)).await.expect("a copy a replication asked for");

    assert_eq!(copied.size, BODY.len() as i64, "the replicated write landed in the pool it was told to write");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "a replicated write is not the reconciler of the name: every pool keeps its copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_moves_data_between_the_pools_of_a_name_keeps_the_copy_of_the_other_pool() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, versioned()).await;
    write_into_pool(&pools, 1, versioned()).await;
    let newest = source_info(&pools, versioned()).await;
    let src_opts = at_version(&newest.version_id);

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, data_movement: true, ..versioned() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(newest.clone(), true), src_opts, dst_opts)).await.expect("a movement that copies a version to a new version of the same name");

    assert!(!copied.version_id.is_empty() && copied.version_id != newest.version_id, "the movement made its own version of the name: {}", copied.version_id);
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "a movement cleans up the copy it moved itself: the reconciler retires nothing here");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciled_copy_that_never_wrote_the_name_retires_no_copy_of_the_other_pool() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
    let refused = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source_without_reader(info, false), Default::default(), dst_opts)).await;

    let err = refused.expect_err("a reconciled copy of the content needs the content");
    assert!(s3lite_errkit::has(&err, &RequestError::InvalidArgument), "the copy is refused before any pool is cleaned up: {err:#}");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "retiring the copies of the name happens only after a committed replacement");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_copy_of_one_version_two_pools_hold_that_does_not_reconcile_the_replicas_changes_the_pool_it_chose_only() {
    let (pools, drives) = writable_pools(2, 4);
    let older = ObjectOptions { m_time: at(1_700_000_100), versioned: true, version_id: V_ONE.into(), ..tagged("a=1") };
    let newer = ObjectOptions { m_time: at(1_700_000_300), versioned: true, version_id: V_ONE.into(), ..tagged("b=2") };
    write_into_pool(&pools, 0, older).await;
    write_into_pool(&pools, 1, newer).await;
    let ids = at_version(V_ONE);
    let info = source_info(&pools, ids.clone()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), ids.clone(), ids.clone())).await.expect("a metadata copy that is not a reconciliation");

    assert_eq!(copied.version_id, V_ONE);
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "only a reconciling copy retires the copies of the other pools");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_copy_of_one_version_two_pools_hold_merges_their_metadata_and_keeps_one_copy() {
    let (pools, drives) = writable_pools(2, 4);
    let older = ObjectOptions { m_time: at(1_700_000_100), versioned: true, version_id: V_ONE.into(), ..tagged("a=1") };
    let newer = ObjectOptions { m_time: at(1_700_000_300), versioned: true, version_id: V_ONE.into(), ..tagged("b=2") };
    write_into_pool(&pools, 0, older).await;
    write_into_pool(&pools, 1, newer).await;
    let ids = at_version(V_ONE);
    let info = source_info(&pools, ids.clone()).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..ids.clone() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), ids.clone(), dst_opts)).await.expect("a metadata copy of a version both pools hold");

    assert_eq!(copied.version_id, V_ONE, "the reconciled copy keeps the version the pools agree on");
    assert_ne!(pool_holds(&drives, 0, WRITABLE_OBJECT), pool_holds(&drives, 1, WRITABLE_OBJECT), "the merged copy is kept, the stale copy of the other pool is retired");
    let held = usize::from(pool_holds(&drives, 0, WRITABLE_OBJECT)) + usize::from(pool_holds(&drives, 1, WRITABLE_OBJECT));
    let surviving = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ids).await.expect("the surviving copy answers");
    assert_eq!((surviving.version_id.as_str(), surviving.size, surviving.delete_marker), (V_ONE, BODY.len() as i64, false), "the version the pools agree on is the one that is served: {surviving:?}");
    assert_eq!(held, 1, "one copy of the version is left on the node");
}

/// The refusal of a versions listing, taken out of the answer without asking the page to be printable.
fn listing_refusal(answer: Result<ListObjectVersionsInfo>) -> Error {
    match answer {
        Ok(_) => panic!("the listing was answered with a page although it had to be refused"),
        Err(err) => err,
    }
}

/// The request info of a client, as the HTTP layer puts it on the context for the loggers.
fn client_request(user_agent: &str) -> Ctx {
    let request = crate::internal::logger::ReqInfo { user_agent: user_agent.to_string(), api: "ListObjectVersions".to_string(), ..Default::default() };
    crate::internal::logger::set_req_info(&Ctx::background(), request)
}

/// The context of a Veeam backup client: it is the user agent the shortcut of the versions listing reads.
fn veeam_request() -> Ctx {
    client_request("APN/1.0 Veeam/1.0 Backup/10.0")
}

/// The arguments of a versions listing of one bucket.
fn versions_of<'a>(bucket: &'a str, prefix: &'a str, marker: &'a str, version_marker: &'a str, delimiter: &'a str, max_keys: i32) -> ListVersionsArgs<'a> {
    ListVersionsArgs { bucket, prefix, marker, version_marker, delimiter, max_keys }
}

/// The write of one version of the name in a versioned bucket.
async fn write_versioned(pools: &ErasureServerPools, bytes: &[u8]) -> ObjectInfo {
    let mut body = body_of(bytes);
    (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_listing_of_a_veeam_block_prefix_scans_the_block_the_client_named() {
    let (pools, _) = writable_pools(1, 4);

    let options = pools.version_list_options(&veeam_request(), &versions_of(WRITABLE_BUCKET, "backup/vm-1.disk.blk", "", "", "", 20)).await;

    assert_eq!(options.base_dir, "backup/vm-1.disk.blk", "the block prefix is the directory the listing scans, so the parent of the block is never walked");
    assert!(options.transient, "the entries of the block are not kept in the listing cache of the node");
    assert_eq!((options.incl_deleted, options.versioned), (true, true), "a versions listing asks the drives for the deleted versions as well");
    assert_eq!((options.limit, options.ask_disks.as_str()), (20, "strict"), "the page asks for exactly the max keys the client named, and the drives of the set are read as the strict quorum of the node asks");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_listing_of_a_veeam_request_for_a_plain_prefix_scans_the_bucket_as_usual() {
    let (pools, _) = writable_pools(1, 4);

    let options = pools.version_list_options(&veeam_request(), &versions_of(WRITABLE_BUCKET, "backup/", "", "", "", 20)).await;

    assert!(options.base_dir.is_empty(), "a prefix that is not a block keeps the directory the prefix itself gives");
    assert!(!options.transient, "an ordinary prefix is listed through the cache of the node like any other listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_a_drive_answers_with_a_missing_volume_is_answered_as_a_missing_bucket() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.walk_failures.lock().push_back(StorageError::VolumeNotFound);
    });
    write(&pools).await;

    let refused = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 20)).await;

    let err = listing_refusal(refused);
    assert!(is_err_bucket_not_found(&err), "a drive that does not hold the volume of the bucket is answered as a missing bucket: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_the_drives_refuse_keeps_the_fault_of_the_drives_it_answers_with() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.walk_failures.lock().push_back(StorageError::DiskFull);
    });
    write(&pools).await;

    let refused = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 20)).await;

    let err = listing_refusal(refused);
    let told = format!("{err:#}");
    assert!(told.contains("drive path full") && told.contains("/data/pool-0/disk-0"), "the refusal of the walk reaches the caller as the fault of the drives that refused, naming them, and never as an empty page: {told}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_that_answered_every_version_of_the_name_points_at_no_next_page() {
    let (pools, _) = writable_pools(1, 4);
    write_versioned(&pools, BODY).await;
    write_versioned(&pools, b"the bytes of the second version, which is longer").await;

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 100)).await.expect("the versions of the name");

    assert_eq!(page.objects.len(), 2, "both versions of the name answer the listing");
    assert!(page.objects.iter().all(|entry| entry.name == WRITABLE_OBJECT), "every entry names the versioned name");
    assert!(!page.is_truncated, "the walk of the drives ended before the limit of the page, so the listing is over and no next page is asked for");
    assert!(page.next_marker.is_empty() && page.next_version_id_marker.is_empty(), "a listing that is over hands no marker back to the client");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_page_of_one_entry_stops_at_the_limit_and_names_the_version_after_it() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_versioned(&pools, BODY).await;
    write_versioned(&pools, b"the bytes of the second version, which is longer").await;

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 1)).await.expect("one version of the name");

    assert_eq!(page.objects.len(), 1, "the page keeps as many versions as the client asked for");
    assert!(page.is_truncated, "the versions the limit dropped are asked for with the next page");
    assert!(!page.next_version_id_marker.is_empty(), "the next page starts after the version this one ended with");
    assert_ne!(page.next_version_id_marker, first.version_id, "the newest version is the one the page answered first");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_of_a_prefix_that_holds_nothing_answers_an_empty_page() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "nothing-here/", "", "", "", 20)).await.expect("a prefix with no object behind it");

    assert!(page.objects.is_empty() && page.prefixes.is_empty(), "nothing under the prefix, nothing to page through");
    assert!(!page.is_truncated, "a page without entries is the end of the listing, not a page to continue");
    assert!(page.next_marker.is_empty(), "no marker is handed back for a listing that answered nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_named_version_onto_itself_into_an_unversioned_destination_writes_the_content_again() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let info = source_info(&pools, at_version(&first.version_id)).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), at_version(&first.version_id), Default::default())).await.expect("a copy of a version into a destination that keeps no versions");

    assert_eq!(copied.size, BODY.len() as i64, "the destination holds the bytes again instead of a reference to the version");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_asks_for_a_new_version_without_naming_the_version_it_copies_writes_the_content_again() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), versioned())).await.expect("a copy of the latest version into a new version");

    assert!(!copied.version_id.is_empty() && copied.version_id != first.version_id, "the copy made another version: {}", copied.version_id);
    assert_eq!(copied.size, BODY.len() as i64);
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_between_names_the_node_cannot_address_is_refused_before_any_lock_is_taken() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = copy_source(source_info(&pools, Default::default()).await, false);
    let spec = |src_bucket: &'static str, dst_bucket: &'static str| CopySpec { src_bucket, src_object: WRITABLE_OBJECT, dst_bucket, dst_object: COPY_NAME, src_info: info.clone(), src_opts: Default::default(), dst_opts: Default::default() };

    let bad_source = copy(&pools, spec("x", WRITABLE_BUCKET)).await.err().expect("a source bucket of one letter is no bucket");
    let bad_destination = copy(&pools, spec(WRITABLE_BUCKET, "x")).await.err().expect("a destination bucket of one letter is no bucket");

    for refusal in [bad_source, bad_destination] {
        assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&refusal).is_some(), "{refusal:#}");
    }
    assert!(pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, COPY_NAME, Default::default()).await.is_err(), "nothing was written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_no_pool_holds_cannot_be_planned_and_is_refused() {
    let (pools, _) = writable_pools(2, 4);
    let info = ObjectInfo { metadata_only: true, ..Default::default() };

    let refusal = copy(&pools, copy_of("archive/gone.jpg", "archive/gone.jpg", info, Default::default(), Default::default())).await.err().expect("the source is not there");

    assert!(is_err_object_not_found(&refusal), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciling_copy_of_a_name_no_pool_holds_ends_with_the_absence_of_the_name() {
    let (pools, _) = writable_pools(2, 4);
    let info = ObjectInfo { metadata_only: true, ..Default::default() };
    let dst_opts = ObjectOptions { replica_lock_reconcile: true, copy_plan: Some(Arc::new(CopyObjectPlan { pool_idx: 0, rewrite: false })), ..Default::default() };

    let refusal = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, info, Default::default(), dst_opts)).await.err().expect("the copies of the name cannot be merged when there are none");

    assert!(is_err_object_not_found(&refusal), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciling_copy_whose_pool_refuses_the_metadata_ends_with_that_refusal_and_retires_nothing() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;
    for drive in &drives {
        drive.refuse_metadata_writes(StorageError::DiskFull);
    }

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
    let refusal = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), dst_opts)).await.err().expect("no drive takes the metadata");

    assert!(!is_err_object_not_found(&refusal), "{refusal:#}");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "nothing was retired behind a refused copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_stale_copies_cannot_be_retired_fails_instead_of_hiding_them_behind_a_success() {
    for metadata_only in [false, true] {
        let (pools, drives) = writable_pools(2, 4);
        write_into_pool(&pools, 0, Default::default()).await;
        write_into_pool(&pools, 1, Default::default()).await;
        let info = source_info(&pools, Default::default()).await;
        for drive in &drives {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }

        let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
        let refusal = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, metadata_only), Default::default(), dst_opts)).await.err().expect("the other pool refuses to give its copy up");

        assert!(!is_err_object_not_found(&refusal) && !is_err_version_not_found(&refusal), "metadata only {metadata_only}: {refusal:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_whose_request_ends_while_it_is_listed_is_answered_as_canceled() {
    let (pools, _, engine) = configured_writable_pools_with_engine(1, 4, |_, _, _| {});
    write_versioned(&pools, BODY).await;
    let request = Ctx::background().child();
    engine.cancel_after_the_listing(request.clone());

    let refused = pools.list_object_versions(&request, versions_of(WRITABLE_BUCKET, "", "", "", "", 20)).await;

    let err = listing_refusal(refused);
    assert!(s3lite_ctx::is_canceled(&err), "a page nobody waits for is not built: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciling_copy_of_one_version_to_a_new_version_is_an_ordinary_copy_of_that_version() {
    let (pools, drives) = writable_pools(2, 4);
    let older = ObjectOptions { m_time: at(1_700_000_100), versioned: true, version_id: V_ONE.into(), ..Default::default() };
    let newer = ObjectOptions { m_time: at(1_700_000_300), versioned: true, version_id: V_ONE.into(), ..Default::default() };
    write_into_pool(&pools, 0, older).await;
    write_into_pool(&pools, 1, newer).await;
    let info = source_info(&pools, at_version(V_ONE)).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..versioned() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), at_version(V_ONE), dst_opts)).await.expect("a copy of a version to a new version of the name");

    assert!(!copied.version_id.is_empty() && copied.version_id != V_ONE, "the copy made another version: {}", copied.version_id);
    let served = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, at_version(&copied.version_id)).await.expect("the new version answers");
    assert_eq!(served.size, BODY.len() as i64);
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) || pool_holds(&drives, 1, WRITABLE_OBJECT), "the name is still stored");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_that_the_limit_cuts_short_points_at_the_next_page() {
    let (pools, _) = writable_pools(1, 4);
    for name in ["archive/first.bin", "archive/second.bin"] {
        let mut body = body_of(BODY);
        (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, name), &mut body, versioned()).await.unwrap();
    }

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 1)).await.expect("the first name of the bucket");

    assert_eq!(page.objects.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["archive/first.bin"]);
    assert!(page.is_truncated, "a second name is left for the next page");
    assert!(!page.next_marker.is_empty() && !page.next_version_id_marker.is_empty(), "the page names where the next one starts");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_v2_listing_of_a_bucket_no_bucket_has_is_refused_with_that() {
    let (pools, _) = writable_pools(1, 4);
    let args = ListObjectsV2Args { bucket: "no-such-bucket", prefix: "", continuation_token: "", delimiter: "", max_keys: 0, fetch_owner: false, start_after: "" };

    let refused = (&*pools).list_objects_v2(&Ctx::background(), args).await.err().expect("the bucket does not exist");

    assert!(is_err_bucket_not_found(&refused), "{refused:#}");
}
