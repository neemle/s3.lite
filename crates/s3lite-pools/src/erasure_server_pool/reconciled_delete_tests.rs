//! The delete one pool cannot answer alone: a version that every pool holding a copy of it must
//! give up, the condition and the retention gate judged once on the logical version, and the order
//! that keeps the authoritative copy until every other pool has cleaned up.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use crate::prelude::*;
use futures::future::BoxFuture;
use crate::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

mod version_delete_callbacks;
mod purge_refusals_and_replication;

const FIRST: &[u8] = b"the bytes of the first write";
const SECOND: &[u8] = b"the bytes of the second write, which is longer";

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// What each judged callback was handed: the version it judged and how reading it as data ended.
type Judged = Arc<Mutex<Vec<String>>>;

fn judged() -> Judged {
    Arc::new(Mutex::new(Vec::new()))
}

fn answers_of(seen: &Judged) -> Vec<String> {
    seen.lock().unwrap().clone()
}

fn judge(seen: &Judged, info: &ObjectInfo, failure: Option<&Error>, role: &str) {
    let read = failure.map_or_else(
        || "read".to_string(),
        |err| {
            if is_err_object_not_found(&err) || is_err_version_not_found(&err) {
                "absent".to_string()
            } else {
                "refused".to_string()
            }
        },
    );
    seen.lock().unwrap().push(format!("{role}:{}:{read}", info.version_id));
}

/// The If-Match condition of a delete: it answers `answers` and records the version it judged.
fn condition(answers: bool, seen: Judged) -> CheckPreconditionFn {
    Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        judge(&seen, &info, None, "condition");
        Box::pin(async move { answers })
    })
}

/// The metadata callback of a delete: it records the logical version and can refuse the delete.
fn metadata_callback(seen: Judged, refuse: bool) -> EvalMetadataFn {
    eval_metadata_fn_sync(move |info: &mut ObjectInfo, failure: Option<Error>| {
        judge(&seen, info, failure.as_ref(), "metadata");
        if refuse {
            return (ReplicateDecision::default(), Some(anyhow::anyhow!("the bucket refused this delete")));
        }
        (ReplicateDecision::default(), None)
    })
}

/// The retention gate of a delete: it records the logical version and can refuse the delete.
fn retention_gate(seen: Judged, refuse: bool) -> EvalRetentionBypassFn {
    Arc::new(move |info: ObjectInfo, failure: Option<Error>| -> BoxFuture<'static, Result<()>> {
        judge(&seen, &info, failure.as_ref(), "gate");
        Box::pin(async move {
            if refuse {
                Err(anyhow::anyhow!("the retention of the version refuses this delete"))
            } else {
                Ok(())
            }
        })
    })
}

async fn write(pools: &ErasureServerPools, bytes: &'static [u8], options: ObjectOptions) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

/// The same write into one named pool, as the pools layer itself writes when a pool receives a copy.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, bytes: &'static [u8]) -> ObjectInfo {
    let mut body = body_of(bytes);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

async fn delete(pools: &ErasureServerPools, options: ObjectOptions) -> Result<ObjectInfo> {
    pools.delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await
}

async fn info_of(pools: &ErasureServerPools, options: ObjectOptions) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap()
}

async fn read_failure(pools: &ErasureServerPools, options: ObjectOptions) -> Error {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap_err()
}

/// The drives of one pool of a `writable_pools(2, 4)` node.
fn drives_of(drives: &[Arc<TestDrive>], pool: usize) -> &[Arc<TestDrive>] {
    &drives[pool * 4..pool * 4 + 4]
}

fn holds(drives: &[Arc<TestDrive>], pool: usize) -> bool {
    drives_of(drives, pool).iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT))
}

/// A write into one named pool with the options of the request that made it, so a test can put a
/// version of the name into a chosen pool and say the instant it was written.
async fn write_into_pool_with(pools: &ErasureServerPools, pool: usize, bytes: &'static [u8], options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(bytes);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap()
}

/// The answer of one named pool alone, so a test can check a copy without reading the whole node.
async fn info_in_pool(pools: &ErasureServerPools, pool: usize, options: ObjectOptions) -> ObjectInfo {
    pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap()
}

/// The instant a test writes a copy at: the copy with the newest time is the one that wins reads.
fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_unix(secs, 0).expect("an instant in range")
}

/// The metadata callback of a delete the bucket replicates: it decides that one target must take it.
fn replicating_metadata_callback(seen: Judged, arn: &'static str) -> EvalMetadataFn {
    eval_metadata_fn_sync(move |info: &mut ObjectInfo, failure: Option<Error>| {
        judge(&seen, info, failure.as_ref(), "metadata");
        let mut decision = ReplicateDecision::default();
        decision.set(ReplicateTargetDecision { replicate: true, arn: arn.to_string(), id: "replica-rule".to_string(), ..Default::default() });
        (decision, None)
    })
}

/// The options a replicated DELETE of a delete marker brings: the source says with
/// `x-s3lite-source-deletemarker` that the version it names is a marker, and the
/// If-Match header of the same request keeps the delete on the reconciled path.
fn replicated_marker_delete(version_id: String) -> ObjectOptions {
    ObjectOptions {
        versioned: true,
        version_id,
        delete_marker: true,
        replication_request: true,
        ..Default::default()
    }
}
