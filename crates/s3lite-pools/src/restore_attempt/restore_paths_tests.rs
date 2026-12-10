//! What the pools layer records for a POST restore of a tiered version: the marker it writes on the copy that is to be
//! rehydrated, the attempt and the lock it hands to the worker, which pool the attempt rehydrates, and how the marker of
//! a failed attempt is cleared again.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

mod restore_attempt_recovery;
mod restore_post_paths;

const BODY: &[u8] = b"the bytes of the object the pools hold";
/// The version a write of an unversioned bucket leaves, as a restore addresses it.
const NULL_VERSION: &str = NULL_VERSION_ID;

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The write of one object through the pools layer, as a client of a non-versioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

/// The info the pools layer answers for the writable name.
async fn info_of(pools: &ErasureServerPools) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap()
}

/// The node of `pool_count` pools whose drives are in memory, holding one tiered version of the writable name: the
/// version a POST restore addresses.
async fn tiered_node(pool_count: usize) -> Arc<ErasureServerPools> {
    let (pools, _) = writable_pools(pool_count, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    pools
}

/// The version of the writable name that a restore of the unversioned bucket addresses.
fn version() -> VersionRef<'static> {
    VersionRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT, version_id: NULL_VERSION }
}

/// The POST of a client who wants the version back for `days` and no longer than `expiry`.
fn post(days: i32, expiry: s3lite_time::Timestamp) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })), restore_expiry: expiry, ..Default::default() }, ..Default::default() }
}

/// The POST restore of the writable name as the version the client was shown.
async fn posted(pools: &ErasureServerPools, options: ObjectOptions) -> RestoreRequestStatus {
    let target = info_of(pools).await;
    match pools.restore_request(&Ctx::background(), ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }, options, &target).await {
        Ok(status) => status,
        Err(error) => panic!("the POST of the restore was refused: {error:#}"),
    }
}

/// The refusal of a POST restore of the writable name.
async fn post_refused(pools: &ErasureServerPools, options: ObjectOptions) -> Error {
    let target = info_of(pools).await;
    match pools.restore_request(&Ctx::background(), ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }, options, &target).await {
        Ok(status) => panic!("the POST of the restore was accepted with attempt {:?}", status.attempt.map(|attempt| attempt.id)),
        Err(error) => error,
    }
}

/// The attempt a POST started, released no matter what the test asserts next.
fn attempt_of(status: &RestoreRequestStatus) -> RestoreAttempt {
    status.attempt.clone().expect("the POST started a restore attempt")
}

/// The node of `tiered_node` together with its drives, so that a test can make them go bad after the version is tiered.
async fn tiered_node_and_drives(pool_count: usize) -> (Arc<ErasureServerPools>, Vec<Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>>) {
    let (pools, drives) = writable_pools(pool_count, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    (pools, drives)
}

/// The pool that holds the tiered version.
async fn holding_pool(pools: &ErasureServerPools) -> usize {
    let copies = pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), NULL_VERSION).await.unwrap();
    copies.expect("a pool holds the tiered version")[0].index
}

/// A pool that is being decommissioned serves no restore.
fn decommission(pools: &ErasureServerPools, pool: usize) {
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[pool].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;
}

/// The next `reads` reads of the record of the writable name that each drive is asked for are refused.
fn refuse_reads(drives: &[Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>], reads: usize) {
    for drive in drives {
        for _ in 0..reads {
            drive.raw_read_refusals.lock().push_back((WRITABLE_OBJECT.to_string(), StorageError::DiskFull));
        }
    }
}

fn marker_of(attempt: &RestoreAttempt) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { attempt: Some(Arc::new(attempt.clone())), ..Default::default() }, ..Default::default() }
}

fn object_ref() -> ObjRef<'static> {
    ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }
}
