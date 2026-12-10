//! The staged restore of a tiered version over the pools of a node whose drives are all in memory: the restore lock
//! a caller takes for itself, the pool that must still hold the version, the copy the tier gives back to the drives,
//! and the marker a restore that published nothing leaves and clears again.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::internal::http as xhttp;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_types::reloc::ilm::is_restored_object_on_disk;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;

mod restore_stage_versions;
mod restore_stage_locks;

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

/// The bytes a read through the pools answers for the writable name.
async fn read_back(pools: &ErasureServerPools) -> Vec<u8> {
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = pools.get_object_n_info(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), request, ObjectOptions::default()).await.unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    bytes
}

/// The node of `pool_count` pools whose drives are in memory, holding one tiered version of the writable name,
/// with the tier that holds the copy the transition moved there.
async fn tiered_node(pool_count: usize) -> (Arc<ErasureServerPools>, Arc<MemoryTier>) {
    let (pools, _) = writable_pools(pool_count, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    (pools, tier)
}

/// The version of the writable name that a restore of the unversioned bucket addresses.
fn version() -> VersionRef<'static> {
    VersionRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT, version_id: NULL_VERSION }
}

/// The name of the writable object as the pools layer keeps it.
fn object() -> ObjRef<'static> {
    ObjRef { bucket: WRITABLE_BUCKET, object: WRITABLE_OBJECT }
}

/// The POST of a client who wants the version back for `days` and no longer than `expiry`.
fn post(days: i32, expiry: s3lite_time::Timestamp) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })), restore_expiry: expiry, ..Default::default() }, ..Default::default() }
}

/// The POST restore of the writable name as the version the client was shown.
async fn posted(pools: &ErasureServerPools, options: ObjectOptions) -> RestoreRequestStatus {
    let target = info_of(pools).await;
    match pools.restore_request(&Ctx::background(), object(), options, &target).await {
        Ok(status) => status,
        Err(error) => panic!("the POST of the restore was refused: {error:#}"),
    }
}

/// Releases the restore lock a POST handed over, so a later test can tell what a caller without it does.
fn release(status: &RestoreRequestStatus) {
    if let Some(owner) = &status.owner {
        owner.release();
    }
}

/// The options of the worker that finishes the POST: the attempt it must finish, the version by its own id, the
/// request the POST recorded, and the restore lock the POST hands over while it still holds it.
fn worker_options(status: &RestoreRequestStatus, hand_over_lock: bool) -> ObjectOptions {
    ObjectOptions {
        version_id: NULL_VERSION.into(),
        transition: TransitionOptions {
            restore_request: Some(Arc::new(RestoreObjectRequest { days: 3, ..Default::default() })),
            attempt: status.attempt.clone().map(Arc::new),
            owner: hand_over_lock.then(|| status.owner.clone()).flatten(),
            restore_date: status.date.clone(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The options of a caller that restores the version itself: no attempt, so no marker of POST.
fn own_options(days: i32, version_id: &str) -> ObjectOptions {
    ObjectOptions { version_id: version_id.into(), transition: TransitionOptions { restore_request: Some(Arc::new(RestoreObjectRequest { days, ..Default::default() })), ..Default::default() }, ..Default::default() }
}

/// The options that name the pool a running restore works on: the attempt of the POST and nothing else.
fn attempt_options(status: &RestoreRequestStatus) -> ObjectOptions {
    ObjectOptions { transition: TransitionOptions { attempt: status.attempt.clone().map(Arc::new), ..Default::default() }, ..Default::default() }
}

/// The node whose drives are handed back too, so a test can damage what they hold.
async fn tiered_node_and_drives(pool_count: usize) -> (Arc<ErasureServerPools>, Vec<Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>>) {
    let (pools, drives) = writable_pools(pool_count, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    (pools, drives)
}

/// The record of the writable name is no valid record on any drive, so no pool can say what it holds.
fn damage_every_record(drives: &[Arc<crate::erasure_server_pool::pool_drive_tests::TestDrive>]) {
    for drive in drives {
        drive.hold_xl_meta(WRITABLE_BUCKET, WRITABLE_OBJECT, b"this is no xl.meta".to_vec());
    }
}

async fn wait_until_the_marker_is_gone(pools: &ErasureServerPools) {
    for _ in 0..40 {
        if !info_of(pools).await.restore_ongoing {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the marker of the attempt was not cleared");
}
