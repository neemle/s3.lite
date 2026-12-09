//! What the pools layer answers about a name across its pools: which pool holds which copy, what a write
//! condition is judged against, and whether a data movement may still retire the copy it moved.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::sync::Mutex;

mod pool_copy_lookup;
mod move_cleanup_refusals;
mod version_copy_retirement;

const V_ABSENT: &str = "11111111-1111-4111-8111-111111111111";
const FIRST: &[u8] = b"the bytes of the first pool";
const SECOND: &[u8] = b"the bytes of the second pool, which is longer";

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The write of a mover: one pool receives a copy of the name at a known time.
async fn write_in_pool(pools: &ErasureServerPools, pool: usize, bytes: &[u8], options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(bytes);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

async fn write_at(pools: &ErasureServerPools, pool: usize, bytes: &[u8], secs: i64) -> ObjectInfo {
    write_in_pool(pools, pool, bytes, ObjectOptions { m_time: at(secs), ..Default::default() }).await
}

/// The version a data movement walk saw in its source pool.
fn walked_version(version_id: &str, secs: i64, size: i64) -> FileInfo {
    FileInfo { version_id: version_id.to_string(), mod_time: at(secs), size, deleted: false, ..Default::default() }
}

fn moved<'a>(source: usize, versions: &'a [FileInfo]) -> MovedVersions<'a> {
    MovedVersions { object: ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), source, versions }
}

/// The write condition of a caller: it records the size of the version it judged and answers `decides`.
fn condition(decides: bool, seen: Arc<Mutex<Vec<i64>>>) -> CheckPreconditionFn {
    Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        seen.lock().unwrap().push(info.size);
        Box::pin(async move { decides })
    })
}

fn sizes(seen: &Arc<Mutex<Vec<i64>>>) -> Vec<i64> {
    seen.lock().unwrap().clone()
}

async fn copies_of(pools: &ErasureServerPools, version_id: &str) -> Vec<PoolObjInfo> {
    match pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), version_id).await.unwrap() {
        Some(copies) => copies,
        None => panic!("no pool holds the version {version_id}"),
    }
}

/// The resolver of an accepted data movement of the name.
async fn movement_resolver(pools: &ErasureServerPools, options: ObjectOptions) -> GetObjectInfoFn {
    match pools.check_data_movement_copies(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await {
        Ok(resolver) => resolver,
        Err(err) => panic!("the move of the version is accepted: {err:#}"),
    }
}

/// The refusal of a data movement of the name.
async fn movement_failure(pools: &ErasureServerPools, options: ObjectOptions) -> Error {
    match pools.check_data_movement_copies(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await {
        Ok(_) => panic!("the move of the version was accepted"),
        Err(err) => err,
    }
}

/// The refusal of a lookup of the copies of a name.
async fn pool_infos_failure(pools: &ErasureServerPools, bucket: &str, object: &str, options: ObjectOptions) -> Error {
    match pools.object_pool_infos(&Ctx::background(), bucket, object, options).await {
        Ok(copies) => panic!("the lookup of {object} answered {} copies", copies.len()),
        Err(err) => err,
    }
}

/// What the resolver of an accepted move answers for a name.
async fn answered(resolver: &GetObjectInfoFn, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
    resolver(Ctx::background(), WRITABLE_BUCKET.to_string(), object.to_string(), options).await
}

/// The wait a call makes for a lock another writer holds, cut to a tenth of a second.
fn impatient(pools: &ErasureServerPools) {
    pools.deps.operation_timeout.timeout.store(std::time::Duration::from_millis(100).as_nanos() as i64, std::sync::atomic::Ordering::SeqCst);
}
