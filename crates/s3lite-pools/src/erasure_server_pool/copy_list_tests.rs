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

mod copy_across_pools;
mod version_listing;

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

/// The modification time a caller of a write brings with it.
fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The tags a write carries, as the S3 layer hands them to the object layer.
fn tagged(tags: &str) -> ObjectOptions {
    ObjectOptions { user_defined: [(String::from("X-Amz-Tagging"), String::from(tags))].into_iter().collect(), ..Default::default() }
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
