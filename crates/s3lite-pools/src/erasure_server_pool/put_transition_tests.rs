//! The calls of a client that the pools layer answers itself: the health of every set of every
//! pool, the metadata and the tags of an object that already exists, the tier transition of a
//! version, the abandoned parts of a name and the tiered object a decommissioning moves.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::erasure_server_pool::HealthOptions;
use crate::s3_client::pkg::tags;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;

mod health_and_transition_refusals;
mod tiered_version_transition;

const BODY: &[u8] = b"the bytes of the object the pools hold";

/// The write of one object through the pools layer, as a client of a non-versioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

/// The heal options of an administrator: whether the check may remove, whether it only looks, and
/// whether the caller already holds the lock of the name.
fn parts_check(remove: bool, dry_run: bool, no_lock: bool) -> admin_types::HealOpts {
    admin_types::HealOpts { remove, dry_run, no_lock, ..Default::default() }
}

/// How many names one drive was asked to clean of abandoned data.
fn cleaned_on(drive: &TestDrive) -> Vec<(String, String)> {
    drive.abandoned_cleanups.lock().clone()
}

fn cleaned_count(drives: &[Arc<TestDrive>]) -> usize {
    drives.iter().map(|drive| drive.abandoned_cleanups.lock().len()).sum()
}

/// The modification time a caller of a metadata write brings with it.
fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The tags of the object as the pools layer answers them for a client.
async fn tags_of(pools: &ErasureServerPools) -> tags::Tags {
    ErasureServerPools::get_object_tags(pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap()
}

fn drives_of(drives: &[Arc<TestDrive>], pool: usize) -> &[Arc<TestDrive>] {
    &drives[pool * 4..pool * 4 + 4]
}

/// The info the pools layer answers for a name.
async fn info_of(pools: &ErasureServerPools, object: &str) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, Default::default()).await.unwrap()
}

/// The node, with every request that takes the lock of the name given 100 ms to get it.
fn impatient(pools: &ErasureServerPools) {
    let short = std::time::Duration::from_millis(100).as_nanos() as i64;
    pools.deps.operation_timeout.timeout.store(short, std::sync::atomic::Ordering::SeqCst);
    pools.deps.delete_operation_timeout.timeout.store(short, std::sync::atomic::Ordering::SeqCst);
}

/// The caller holds the lock of the name, the others wait for it for a short while only.
async fn hold_the_name(pools: &ErasureServerPools) -> (Arc<dyn RWLocker>, LockContext) {
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(pools);
    (held, holder)
}

fn without_room(_pool: usize, _disk: usize, drive: &mut TestDrive) {
    drive.total_space = 0;
    drive.free_space = 0;
}
