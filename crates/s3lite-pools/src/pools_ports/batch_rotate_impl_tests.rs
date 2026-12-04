//! The batch key rotation port on the pool layer: what the rotation of the key of one version asks of a node of
//! several pools, over drives that are all in memory. The callers are the rewrite of a version
//! (crates/s3lite-batch/src/batch_rotate/object_rewrite.rs) and the copy a replication job pushes
//! (crates/s3lite-batch/src/batch_handlers/push_copy.rs).
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool_rebalance::{RebalanceInfo, REBAL_STARTED};
use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use tokio::io::AsyncReadExt;

const BODY: &[u8] = b"the bytes of the version whose key is rotated";
const OTHER: &[u8] = b"the bytes a later write of the same name gave it, which are longer than the first";

/// The write of one name into one named pool, as the pools layer writes when one pool receives a copy.
async fn write_into_pool(pools: &ErasureServerPools, pool: usize, body: &[u8], options: ObjectOptions) -> ObjectInfo {
    let mut reader = body_of(body);
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut reader, options).await.unwrap()
}

/// Whether the drives of one pool of a `writable_pools(n, 4)` node hold one name.
fn pool_holds(drives: &[Arc<TestDrive>], pool: usize, object: &str) -> bool {
    drives[pool * 4..pool * 4 + 4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, object))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_of_one_pool_answers_the_rotation_with_the_version_it_was_handed() {
    let (pools, drives) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let written = write_into_pool(&pools, 0, BODY, Default::default()).await;
    assert!(written.version_id.is_empty(), "the write of a name of an unversioned bucket answers no version id of its own");

    // A caller that names a version the drives do not hold: with one pool the port answers with that very version,
    // because the object layer of the node routes the rewrite itself and needs no pool index to do it.
    let handed = ObjectInfo { version_id: "00000000-0000-4000-8000-000000000000".to_string(), ..written.clone() };
    let version = BatchRotatePools::batch_authoritative_version(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, handed.clone()).await.unwrap();
    assert_eq!(version.version_id, handed.version_id, "a node of one pool is not asked for the version of its copy");

    let opened = BatchRotatePools::batch_authoritative_read(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, handed.clone()).await.unwrap();
    assert_eq!(opened.version_id, handed.version_id, "a version opened for reading is answered the same way");

    assert!(BatchRotatePools::batch_rotate_read(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap().is_none(), "a node of one pool names no pool for the rewrite");
    assert!(!BatchRotatePools::pool_is_moving(&*pools, 0), "a node that runs no decommission and no rebalance moves no pool");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT), "the port read the version without changing the copy of the pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rotation_of_a_node_of_two_pools_reads_the_copy_of_the_pool_that_holds_the_key() {
    let (pools, drives) = writable_pools(2, 4);
    let ctx = Ctx::background();
    write_into_pool(&pools, 1, BODY, Default::default()).await;

    let (info, pool) = BatchRotatePools::batch_rotate_read(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap().expect("the pools name the copy they hold");
    assert_eq!((info.name.as_str(), info.size), (WRITABLE_OBJECT, BODY.len() as i64), "the version a rotation rewrites is the copy the drives hold");
    assert_eq!(pool, 1, "the rewrite is asked of the pool that holds the copy, not of the first pool of the node");
    assert!(pool_holds(&drives, 1, WRITABLE_OBJECT) && !pool_holds(&drives, 0, WRITABLE_OBJECT), "only the second pool of the node was written");

    let error = BatchRotatePools::batch_rotate_read(&*pools, &ctx, WRITABLE_BUCKET, "archive/gone.jpg", ObjectOptions::default()).await.err().expect("a key no pool of the node holds is refused, not answered with an empty version");
    assert!(is_err_object_not_found(&error), "the refusal is the one the object layer gives for an absent key: {error}");
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_a_rotation_rewrites_is_the_version_the_pools_hold_and_not_the_metadata_handed_to_it() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();
    let written = write_into_pool(&pools, 0, BODY, Default::default()).await;

    // A caller that hands only the name of the key: the port answers with the version the drives hold, so the
    // rewrite works on the metadata of the copy and not on the empty metadata of the request.
    let unnamed = ObjectInfo { name: WRITABLE_OBJECT.to_string(), ..Default::default() };
    let merged = BatchRotatePools::batch_authoritative_version(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, unnamed.clone()).await.unwrap();
    assert_eq!((merged.name.as_str(), merged.size), (WRITABLE_OBJECT, BODY.len() as i64), "the answer is the copy the drives hold, not the metadata the caller handed");
    assert_eq!(merged.e_tag, written.e_tag, "the version read back from the pools is the one the write of the name left there");

    let opened = BatchRotatePools::batch_authoritative_read(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, unnamed.clone()).await.unwrap();
    assert_eq!((opened.name.as_str(), opened.size), (WRITABLE_OBJECT, BODY.len() as i64), "the read of a version takes the same route, under the lock of the name");

    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, WRITABLE_OBJECT);
    let held = lock.get_lock(&ctx, &pools.deps.infra.operation_timeout).await.expect("the read of the version gave the lock of the name back");
    lock.unlock_exclusive(held);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_of_one_version_asks_the_pools_for_that_version_and_not_for_the_latest_of_the_name() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let older = write_into_pool(&pools, 0, BODY, versioned.clone()).await;
    let newer = write_into_pool(&pools, 1, OTHER, versioned).await;
    assert!(!older.version_id.is_empty() && !newer.version_id.is_empty() && older.version_id != newer.version_id, "a versioned bucket gives every write of the name its own version id");

    let merged = BatchRotatePools::batch_authoritative_version(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, older.clone()).await.unwrap();
    assert_eq!((merged.version_id.as_str(), merged.size), (older.version_id.as_str(), BODY.len() as i64), "the port asks the pools for the version it was named, although another pool holds a newer one of the same name");

    let latest = BatchRotatePools::batch_authoritative_version(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, newer.clone()).await.unwrap();
    assert_eq!((latest.version_id.as_str(), latest.size), (newer.version_id.as_str(), OTHER.len() as i64), "the newer version of the name is the one its own id addresses");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rotation_opens_the_copy_of_the_pool_it_was_told_to_read() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();
    write_into_pool(&pools, 1, BODY, Default::default()).await;
    let (info, pool) = BatchRotatePools::batch_rotate_read(&*pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap().expect("the second pool names its copy");
    assert_eq!(pool, 1, "the copy the rotation reads sits in the second pool");

    // The options the rotation hands the source of its rewrite (batch_rotate/object_rewrite.rs:155): the version of
    // the copy, no audit log, and no lock, because the rewrite of the version already holds the lock of the name.
    let read_opts = ObjectOptions { version_id: info.version_id.clone(), no_audit_log: true, no_lock: true, ..Default::default() };
    let mut source = BatchRotatePools::open_pool_source(&*pools, pool as usize, WRITABLE_BUCKET, &encode_dir_object(WRITABLE_OBJECT), read_opts).await.unwrap();
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).await.unwrap();
    source.close().unwrap();
    assert_eq!(bytes, BODY, "the pool that was named answers the content of its own copy");
    assert_eq!((source.obj_info.name.as_str(), source.obj_info.size), (WRITABLE_OBJECT, BODY.len() as i64), "the reader carries the version it opened");
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rotation_rewrites_the_copy_of_one_pool_in_that_pool_and_in_no_other() {
    let (pools, drives) = writable_pools(2, 4);
    let ctx = Ctx::background();
    let written = write_into_pool(&pools, 0, BODY, Default::default()).await;

    // What the rewrite of a version hands the pool layer (batch_rotate/object_rewrite.rs:58-63 and :216): the version
    // it read, marked metadata only and key rotating, carrying the encryption metadata the new key gave it.
    let mut source = written.clone();
    source.metadata_only = true;
    source.key_rotation = true;
    source.user_defined.insert("rotation".to_string(), "second-key".to_string());
    let source_opts = ObjectOptions { version_id: written.version_id.clone(), ..Default::default() };
    let destination = ObjectOptions { version_id: written.version_id.clone(), no_lock: true, ..Default::default() };

    BatchRotatePools::copy_in_pool(&*pools, 0, WRITABLE_BUCKET, &encode_dir_object(WRITABLE_OBJECT), source, source_opts, destination).await.expect("the pool that holds the copy rewrites it in place");

    let stored = pools.server_pools[0].get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(stored.user_defined.get("rotation").map(String::as_str), Some("second-key"), "the rewrite replaced the metadata of the version in the pool that was asked");
    assert!(!pool_holds(&drives, 1, WRITABLE_OBJECT), "the rewrite stayed in the pool the rotation named");

    let request = s3lite_ports::ports::object::ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = (&*pools).get_object_n_info(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), request, ObjectOptions::default()).await.unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    reader.close().unwrap();
    assert_eq!(bytes, BODY, "a rewrite of the metadata of a version leaves the content of the version where it is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_whose_decommission_or_rebalance_is_running_is_reported_as_moving() {
    let (pools, _drives) = writable_pools(2, 4);

    // The record of a node in the middle of a rebalance: the first pool gives its data away, the second keeps its own.
    *pools.rebal_meta.write() = Some(RebalanceMeta {
        id: "rebalance-1".to_string(),
        pool_stats: vec![
            Some(RebalanceStats { participating: true, info: RebalanceInfo { status: REBAL_STARTED, ..Default::default() }, ..Default::default() }),
            Some(RebalanceStats { participating: false, ..Default::default() }),
        ],
        ..Default::default()
    });
    assert!(BatchRotatePools::pool_is_moving(&*pools, 0), "a pool that gives its data away in a running rebalance is moving");
    assert!(!BatchRotatePools::pool_is_moving(&*pools, 1), "the pool that did not join the rebalance holds still");

    // The record of a node whose first pool is being decommissioned and has not finished.
    pools.pool_meta.write().pools = vec![
        PoolStatus { cmd_line: "/data/pool-0/disk-{0...3}".to_string(), decommission: Some(PoolDecommissionInfo::default()), ..Default::default() },
        PoolStatus { cmd_line: "/data/pool-1/disk-{0...3}".to_string(), ..Default::default() },
    ];
    assert!(BatchRotatePools::pool_is_moving(&*pools, 0), "a pool whose decommission is running is moving");
    assert!(!BatchRotatePools::pool_is_moving(&*pools, 1), "a pool with no decommission and no rebalance of its own holds still");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rotation_of_a_null_version_is_refused_when_the_pools_hold_a_legal_hold_on_it() {
    let (pools, drives) = object_lock_writable_pools(2, 4);
    let ctx = Ctx::background();
    let retention = pools.deps.object_lock().get_value(WRITABLE_BUCKET).await.unwrap();
    assert!(retention.lock_enabled, "the bucket of the node was made for WORM, which is the rule the rewrite check applies");
    write_into_pool(&pools, 0, BODY, Default::default()).await;
    let mut hold = HashMap::new();
    hold.insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    write_into_pool(&pools, 1, BODY, ObjectOptions { user_defined: hold, ..Default::default() }).await;

    let held = pools.server_pools[1].get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(held.user_defined.get(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD).map(String::as_str), Some("ON"), "the second pool holds the copy of the name with the legal hold on it");
    let plain = pools.server_pools[0].get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert!(!plain.user_defined.contains_key(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD), "the copy the rewrite works on carries no hold of its own");

    // What the rewrite of the null version hands the pool layer (batch_rotate/object_rewrite.rs:58, :123-124 and :216):
    // the version it read, metadata only and key rotating, and a destination naming the null version of the name.
    let mut source = plain.clone();
    source.metadata_only = true;
    source.key_rotation = true;
    source.user_defined.insert("rotation".to_string(), "second-key".to_string());
    let source_opts = ObjectOptions { version_id: String::new(), ..Default::default() };
    let destination = ObjectOptions { version_id: NULL_VERSION_ID.to_string(), versioned: true, no_lock: true, ..Default::default() };

    let error = BatchRotatePools::copy_in_pool(&*pools, 0, WRITABLE_BUCKET, &encode_dir_object(WRITABLE_OBJECT), source, source_opts, destination)
        .await
        .err()
        .expect("an Object Lock bucket re-checks the version an in-place rewrite replaces before it writes it");
    let locked = s3lite_errkit::find::<_, s3lite_types::cmd::ObjectLocked>(&error).expect("the refusal is the Object Lock refusal, not a storage failure");
    assert_eq!((locked.bucket.as_str(), locked.version_id.as_str()), (WRITABLE_BUCKET, NULL_VERSION_ID), "the refusal names the null version the rewrite would have replaced: {error}");

    let stored = pools.server_pools[0].get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert!(!stored.user_defined.contains_key("rotation"), "the refused rewrite wrote no metadata into the pool it was asked in");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "both copies of the protected version are where they were");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rotation_of_an_unprotected_null_version_of_an_object_lock_bucket_lands() {
    let (pools, drives) = object_lock_writable_pools(2, 4);
    let ctx = Ctx::background();
    let written = write_into_pool(&pools, 0, BODY, Default::default()).await;

    let mut source = written.clone();
    source.metadata_only = true;
    source.key_rotation = true;
    source.user_defined.insert("rotation".to_string(), "second-key".to_string());
    let source_opts = ObjectOptions { version_id: String::new(), ..Default::default() };
    let destination = ObjectOptions { version_id: NULL_VERSION_ID.to_string(), versioned: true, no_lock: true, ..Default::default() };

    BatchRotatePools::copy_in_pool(&*pools, 0, WRITABLE_BUCKET, &encode_dir_object(WRITABLE_OBJECT), source, source_opts, destination)
        .await
        .expect("a null version no copy of the name protects is rewritten as any other");

    let stored = pools.server_pools[0].get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions::default()).await.unwrap();
    assert_eq!(stored.user_defined.get("rotation").map(String::as_str), Some("second-key"), "the rewrite of the unprotected null version replaced its metadata");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && !pool_holds(&drives, 1, WRITABLE_OBJECT), "the rewrite stayed in the pool the rotation named");
}