//! The completion of a multipart upload that replaces a name more than one pool holds: the stale copy the pool of the
//! upload retires after the completion, the one it cannot retire, and the replicated write that retires nothing.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::CompletePart;
use std::sync::Arc;

const KEY: &str = "archive/big.bin";
const PART: &[u8] = b"the only part of the upload, which is the last one";
const OLD: &[u8] = b"the older copy a first pool keeps";

fn upload_of(id: &str) -> UploadRef<'_> {
    UploadRef::new(WRITABLE_BUCKET, KEY, id)
}

/// The name written in the first pool, and an upload of the same name with one part started in the second pool.
async fn stale_copy_and_upload(pools: &ErasureServerPools) -> (String, Vec<CompletePart>) {
    let mut old = body_of(OLD);
    pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, KEY), &mut old, Default::default()).await.unwrap();
    let id = pools.server_pools[1].new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, Default::default()).await.unwrap().upload_id;
    let mut body = body_of(PART);
    let part = pools.put_object_part(&Ctx::background(), PartRef { upload: upload_of(&id), part_id: 1 }, &mut body, Default::default()).await.unwrap();
    (id, vec![CompletePart { part_number: part.part_number, e_tag: part.e_tag, size: part.size, ..Default::default() }])
}

fn holds(drives: &[Arc<TestDrive>], pool: usize) -> bool {
    drives[pool * 4..pool * 4 + 4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, KEY))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completion_that_reconciles_the_replicas_retires_the_older_copy_of_the_other_pool() {
    let (pools, drives) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;
    let (id, parts) = stale_copy_and_upload(pools).await;

    let completed = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts, ObjectOptions { replica_lock_reconcile: true, ..Default::default() }).await.expect("the upload completes");

    assert_eq!(completed.size, PART.len() as i64);
    assert!(holds(&drives, 1) && !holds(&drives, 0), "the pool of the upload keeps the name and the other pool gave its copy up");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completion_whose_older_copy_cannot_be_retired_fails_instead_of_hiding_it_behind_a_success() {
    let (pools, drives) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;
    let (id, parts) = stale_copy_and_upload(pools).await;
    for drive in &drives[..4] {
        drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
    }

    let refused = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts, ObjectOptions { replica_lock_reconcile: true, ..Default::default() }).await.err().expect("the first pool refuses to give its copy up");

    assert!(!is_err_object_not_found(&refused) && !is_err_version_not_found(&refused), "{refused:#}");
    assert!(holds(&drives, 0), "the stale copy is still on its drives");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_completion_leaves_the_copies_of_the_other_pools_where_they_are() {
    let (pools, drives) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;
    let (id, parts) = stale_copy_and_upload(pools).await;

    let completed = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts, ObjectOptions { replication_request: true, ..Default::default() }).await.expect("the upload completes");

    assert_eq!(completed.size, PART.len() as i64);
    assert!(holds(&drives, 0) && holds(&drives, 1), "a replicated write is not the reconciler of the name");
}
