//! The delete of one name from the pools that hold it: the purge handed to the administration, the
//! prefix taken from every pool, the marker that hides a name already hidden, the pool a replication
//! delete chooses, the version no pool holds, and the condition a conditional delete judges before
//! it removes anything.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::{Arc, Mutex};

mod delete_versions_across_pools;
mod movement_and_replicated_deletes;

const BODY: &[u8] = b"the bytes a client wrote";
/// One version id no drive of the node holds: the object layer reads and writes versions by a uuid.
const V_ABSENT: &str = "11111111-1111-4111-8111-111111111111";

/// The write of one object through the pools layer, as a client of an unversioned bucket does it.
async fn write(pools: &ErasureServerPools, object: &str) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, object), &mut body, Default::default()).await.unwrap()
}

/// The same write into one named pool, as the pools layer writes when a pool receives a copy.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, object: &str, options: ObjectOptions) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, object), &mut body, options).await.unwrap()
}

/// The options of a caller of a versioned bucket: the flag the S3 layer sets from the bucket metadata.
fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// The options of a caller of a versioned bucket that addresses one version of a name.
fn at_version(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

/// Whether any drive of any pool still holds a version of the name.
fn anywhere_holds(drives: &[Arc<TestDrive>], object: &str) -> bool {
    drives.iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, object))
}

/// The delete of one name through the pools layer, as the S3 layer of a node does it.
async fn delete(pools: &ErasureServerPools, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
    pools.delete_object(&Ctx::background(), WRITABLE_BUCKET, object, options).await
}

/// The refusal of a delete, taken out of the answer without asking the object to be printable.
fn refused(answer: Result<ObjectInfo>) -> Error {
    match answer {
        Ok(info) => panic!("the delete was answered with {info:?} although it had to be refused"),
        Err(err) => err,
    }
}

/// The versions of a name the node answers, as the S3 layer of a client reads them.
async fn versions_of(pools: &ErasureServerPools, object: &str) -> Vec<ObjectInfo> {
    let args = ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix: object, marker: "", version_marker: "", delimiter: "", max_keys: 100 };
    pools.list_object_versions(&Ctx::background(), args).await.expect("the versions of the name").objects
}

/// The If-Match condition of a delete: it answers `answers` and records the version it judged.
fn condition(answers: bool, seen: Arc<Mutex<Vec<String>>>) -> CheckPreconditionFn {
    Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        seen.lock().unwrap().push(format!("{}:{}", info.name, info.version_id));
        Box::pin(async move { answers })
    })
}

const V_MOVED: &str = "22222222-2222-4222-8222-222222222222";

async fn pool_holds_moved_version(pools: &ErasureServerPools, pool: usize) -> bool {
    let options = ObjectOptions { versioned: true, version_id: V_MOVED.to_string(), ..Default::default() };
    pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.is_ok()
}
