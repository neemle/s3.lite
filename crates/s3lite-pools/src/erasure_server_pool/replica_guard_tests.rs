//! The guard a replica of a version passes before it may replace what the pools store: a name nobody holds is open to
//! it, a name the drives cannot read is refused with their failure, and a version under a legal hold keeps its content
//! against a replica whose content differs.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::internal::bucket::object::lock as objectlock;
use crate::*;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;

const STORED: &[u8] = b"the bytes the protected version holds";
const OTHER: &str = "archive/other.bin";

async fn write(pools: &ErasureServerPools, object: &str, bytes: &[u8], user_defined: HashMap<String, String>) {
    let mut body = body_of(bytes);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, object), &mut body, ObjectOptions { user_defined, ..Default::default() }).await.unwrap();
}

/// The content a replica carries is read from the first pool, so its source name is written there.
async fn write_source(pools: &ErasureServerPools, object: &str, bytes: &[u8]) {
    let mut body = body_of(bytes);
    pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, object), &mut body, ObjectOptions::default()).await.unwrap();
}

fn legal_hold() -> HashMap<String, String> {
    HashMap::from([(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string())])
}

/// A replica of the writable name whose content is the content of `source`, a name of the first pool.
fn replica_of(pools: &Arc<ErasureServerPools>, info: ObjectInfo, source: &'static str) -> IncomingReplica {
    let pool = pools.server_pools[0].clone();
    let open_content: ReplicaContentOpenFn = Arc::new(move || {
        let pool = pool.clone();
        Box::pin(async move { pool.get_object_n_info(ObjectRef::new(WRITABLE_BUCKET, source), None, &::http::HeaderMap::default(), ObjectOptions::default()).await })
    });
    IncomingReplica { bucket: WRITABLE_BUCKET.to_string(), object: WRITABLE_OBJECT.to_string(), info, open_content }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_of_a_name_no_pool_holds_passes_the_guard() {
    let (pools, _) = writable_pools(2, 4);
    write_source(&pools, OTHER, STORED).await;

    let verdict = pools.guard_replica_content(&Ctx::background(), replica_of(&pools, ObjectInfo::default(), OTHER)).await;

    verdict.expect("there is no stored version to protect");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_of_a_name_the_drives_cannot_read_is_refused_with_their_failure() {
    let (pools, _) = configured_writable_pools(2, 4, |_, disk, drive| {
        if disk >= 1 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });

    let verdict = pools.guard_replica_content(&Ctx::background(), replica_of(&pools, ObjectInfo::default(), OTHER)).await;

    let error = verdict.expect_err("the stored version cannot be read, so it cannot be judged");
    assert!(!is_err_object_not_found(&error) && !is_err_version_not_found(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_that_carries_the_content_of_a_version_under_legal_hold_passes_and_one_that_changes_it_is_refused() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, WRITABLE_OBJECT, STORED, legal_hold()).await;
    write_source(&pools, "archive/same.bin", STORED).await;
    write_source(&pools, "archive/different.bin", b"bytes of another content").await;
    let stored = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();

    let same = pools.guard_replica_content(&Ctx::background(), replica_of(&pools, stored.clone(), "archive/same.bin")).await;
    let different = pools.guard_replica_content(&Ctx::background(), replica_of(&pools, stored, "archive/different.bin")).await;

    same.expect("a replica that retransmits the protected content may update the version");
    let error = different.expect_err("a replica may not replace the content of a protected version");
    assert!(s3lite_errkit::find::<_, ObjectLocked>(&error).is_some(), "{error:#}");
}
