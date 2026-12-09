//! The purge barrier rules that decide without any drive: what a record says, where it lives, which request the
//! barrier may reject, which purge it must remember, and what one pass of the sweeper does with a record.
use super::*;
use crate::internal::bucket::replication;
use s3lite_time::Timestamp;

mod purge_record_writes;
mod purge_record_sweeps;

const RETENTION_NANOS: i64 = 30 * 24 * 3600 * 1_000_000_000;

fn options(marker: bool, replication_request: bool, version_id: &str) -> ObjectOptions {
    ObjectOptions { delete_marker: marker, replication_request, version_id: version_id.to_string(), ..Default::default() }
}

fn marker_info(status: &replication::VersionPurgeStatusType) -> ObjectInfo {
    ObjectInfo { delete_marker: true, version_purge_status: status.clone(), ..Default::default() }
}

// --------------------------------------------------------------------------- the barrier over the drives

use crate::erasure_server_pool::pool_fixture_tests::*;
use s3lite_types::cmd::StorageError;

const BODY: &[u8] = b"the bytes a client wrote";
const RECORDED: &str = "album/one.jpg";
const FRESH: &str = "album/fresh.jpg";
/// A version id no drive of the node holds, and one no record was written for.
const V_FRESH: &str = "11111111-1111-4111-8111-111111111111";
const V_BARRIER: &str = "22222222-2222-4222-8222-222222222222";
/// One version id per sweeper test, so that no record of one pass answers for the name of another.
const V_OLD: &str = "33333333-3333-4333-8333-333333333331";
const V_RECENT: &str = "44444444-4444-4444-8444-444444444441";
const V_UNCONFIRMED: &str = "55555555-5555-4555-8555-555555555551";
const V_DAMAGED: &str = "66666666-6666-4666-8666-666666666661";
/// A bucket this node never loaded: its metadata has to come off the drives.
const UNREADABLE_BUCKET: &str = "vault";
/// A second bucket of the node, so that a sweep has another bucket to take after the first one.
const OTHER_BUCKET: &str = "album";
const DAY_NANOS: i64 = 24 * 3600 * 1_000_000_000;

/// The record of one version as the drives of the node hold it, or none when the barrier wrote nothing.
async fn stored_record(pools: &ErasureServerPools, bucket: &str, object: &str, version_id: &str) -> Option<PurgeRecord> {
    match read_config(&Ctx::background(), pools, &purge_record_path(bucket, object, version_id)).await {
        Ok(buffer) => Some(PurgeRecord::decode(&buffer).expect("a record the sweeper can read")),
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => None,
        Err(error) => panic!("the record cannot be read: {error:#}"),
    }
}

/// The record the sweeper is asked about, written by the node that purged the version.
async fn store_record(pools: &ErasureServerPools, bucket: &str, record: &PurgeRecord) {
    let path = purge_record_path(bucket, record.object.as_str(), record.version_id.as_str());
    save_config(&Ctx::background(), pools, &path, &record.encode()).await.expect("a record is stored under the system prefix");
}

/// A version of the name written by a client of a versioned bucket.
async fn write_version(pools: &ErasureServerPools, bucket: &str, object: &str) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(bucket, object), &mut body, ObjectOptions { versioned: true, ..Default::default() }).await.expect("a version written into the pools")
}

/// The delete marker that hiding the name leaves behind, with the version id the peer addresses.
async fn hide(pools: &ErasureServerPools, bucket: &str, object: &str) -> ObjectInfo {
    pools.delete_object(&Ctx::background(), bucket, object, ObjectOptions { versioned: true, ..Default::default() }).await.expect("hiding a name of a versioned bucket leaves a marker")
}

/// The delete of one named version as a client of the S3 layer asks it: a version delete, never a purge.
async fn remove_version(pools: &ErasureServerPools, bucket: &str, object: &str, version_id: &str) {
    pools.delete_object(&Ctx::background(), bucket, object, ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }).await.expect("a version of a versioned bucket is removed");
}

/// The delete of one named version, as the pools layer of the node answers it under the barrier.
async fn purge(pools: &ErasureServerPools, bucket: &str, object: &str, version_id: &str, received: bool) -> Result<ObjectInfo> {
    pools.delete_object_with_barrier(&Ctx::background(), bucket, object, ObjectOptions { versioned: true, version_id: version_id.to_string(), replication_request: received, ..Default::default() }).await
}

/// The creation of a marker with one version id, as the peer of a replication sends it.
fn creation(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), delete_marker: true, replication_request: true, ..Default::default() }
}

/// The refusal of a delete, taken out of the answer without asking the object to be printable.
fn refused(answer: Result<ObjectInfo>) -> Error {
    match answer {
        Ok(info) => panic!("the delete was answered with {info:?} although it had to be refused"),
        Err(error) => error,
    }
}

/// The versions of a name the node answers, as the S3 layer of a client reads them.
async fn versions_of(pools: &ErasureServerPools, object: &str) -> Vec<ObjectInfo> {
    let args = ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix: object, marker: "", version_marker: "", delimiter: "", max_keys: 100 };
    pools.list_object_versions(&Ctx::background(), args).await.expect("the versions of the name").objects
}

// --------------------------------------------------------------------------- the sweeper over the drives

/// A record written long enough ago that a confirmed one is already past its retention.
fn long_ago() -> i64 {
    unix_nanos() - RETENTION_NANOS - DAY_NANOS
}

/// The record of one version as the sweeper is handed it: confirmed or not, and aged as the test asks.
fn record_of(object: &str, version_id: &str, purged_at: i64, confirmed: bool) -> PurgeRecord {
    PurgeRecord { object: object.to_string(), version_id: version_id.to_string(), purged_at, confirmed }
}

/// One version id for every record of the paginated sweep: the records differ only by their name, which is what the page marker moves past.
const V_PAGE: &str = "77777777-7777-4777-8777-777777777771";

/// The refusal of a read that had to answer a document, taken out of the answer without asking it to be printable.
fn refused_ok<T>(answer: Result<T>) -> Error {
    match answer {
        Ok(_) => panic!("the read answered although it had to be refused"),
        Err(error) => error,
    }
}
