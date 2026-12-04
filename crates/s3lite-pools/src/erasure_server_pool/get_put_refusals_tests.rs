//! The read, the write and the delete of one name that a node refuses before any pool is asked or after the pools have
//! answered: a bucket name no bucket has, a node with no room, a write that retires nothing for a replicated write,
//! a write that moves data without the time of the data, and a delete that carries an approval it has no right to.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::BucketNameInvalid;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const OLD: &[u8] = b"the bytes the name holds before the write";
const NEW: &[u8] = b"the bytes of the write that follows, a little longer";

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

fn without_room(_pool: usize, _disk: usize, drive: &mut TestDrive) {
    drive.total_space = 0;
    drive.free_space = 0;
}

async fn write_into_pool(pools: &ErasureServerPools, pool: usize, bytes: &[u8], secs: i64) {
    let mut body = body_of(bytes);
    let options = ObjectOptions { m_time: at(secs), ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
}

async fn write(pools: &ErasureServerPools, bucket: &str, bytes: &[u8], options: ObjectOptions) -> Result<ObjectInfo> {
    let mut body = body_of(bytes);
    pools.put_object(&Ctx::background(), ObjectRef::new(bucket, WRITABLE_OBJECT), &mut body, options).await
}

fn holds(drives: &[Arc<TestDrive>], pool: usize) -> bool {
    drives[pool * 4..pool * 4 + 4].iter().any(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT))
}

/// A condition that accepts the write and counts how many times it was asked.
fn condition(asked: Arc<AtomicUsize>) -> CheckPreconditionFn {
    Arc::new(move |_: ObjectInfo| -> BoxFuture<'static, bool> {
        asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { false })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_name_no_bucket_has_is_refused_by_the_read_the_write_and_the_delete() {
    let (pools, _) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;
    let ctx = Ctx::background();

    let read = pools.get_object_info(&ctx, "x", WRITABLE_OBJECT, Default::default()).await.err();
    let put = write(pools, "x", NEW, Default::default()).await.err();
    let delete = pools.delete_object(&ctx, "x", WRITABLE_OBJECT, Default::default()).await.err();

    for (call, refusal) in [("read", read), ("write", put), ("delete", delete)] {
        let refusal = refusal.unwrap_or_else(|| panic!("{call} accepted a bucket name of one letter"));
        assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&refusal).is_some(), "{call}: {refusal:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_whose_caller_holds_the_lock_of_the_name_is_answered_without_taking_it() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, OLD, 1_700_000_000).await;

    let info = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { no_lock: true, ..Default::default() }).await.expect("the read of a caller that holds the lock");

    assert_eq!(info.size, OLD.len() as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_with_no_room_for_a_new_name_refuses_the_write_whatever_the_number_of_its_pools() {
    for pool_count in [1, 2] {
        let (pools, _) = configured_writable_pools(pool_count, 4, without_room);

        let refusal = write(&pools, WRITABLE_BUCKET, NEW, Default::default()).await.err().expect("no pool has room for the name");

        assert!(s3lite_errkit::find::<_, StorageFull>(&refusal).is_some(), "{pool_count} pools: {refusal:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_write_is_judged_once_by_the_pool_that_stores_it_and_retires_no_copy() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, OLD, 1_700_000_000).await;
    write_into_pool(&pools, 1, OLD, 1_700_000_001).await;
    let asked = Arc::new(AtomicUsize::new(0));

    let written = write(&pools, WRITABLE_BUCKET, NEW, ObjectOptions { replication_request: true, check_precond_fn: Some(condition(asked.clone())), ..Default::default() }).await;

    assert_eq!(written.expect("a replicated write keeps its own addressed-version rules").size, NEW.len() as i64);
    assert_eq!(asked.load(Ordering::SeqCst), 1, "the pools layer did not judge the condition across the pools, the pool that stores the write judged it once");
    assert!(holds(&drives, 0) && holds(&drives, 1), "every pool keeps its copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_reconciles_the_replicas_fails_when_a_stale_copy_cannot_be_retired() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, OLD, 1_700_000_000).await;
    write_into_pool(&pools, 1, OLD, 1_700_000_001).await;
    for drive in &drives {
        drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
    }

    let refusal = write(&pools, WRITABLE_BUCKET, NEW, ObjectOptions { replica_lock_reconcile: true, ..Default::default() }).await.err().expect("the other pool refuses to give its copy up");

    assert!(!is_err_object_not_found(&refusal) && !is_err_version_not_found(&refusal), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_moves_data_without_the_time_of_the_data_is_refused_before_a_pool_stores_it() {
    let (pools, drives) = writable_pools(2, 4);

    let refusal = write(&pools, WRITABLE_BUCKET, NEW, ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() }).await.err().expect("a move that carries no time moves nothing");

    assert!(s3lite_errkit::has(&refusal, &RequestError::InvalidArgument), "{refusal:#}");
    assert!(!holds(&drives, 0) && !holds(&drives, 1), "nothing was stored");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_carries_an_approval_without_asking_for_every_version_is_refused() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, OLD, 1_700_000_000).await;
    let authorize: Arc<dyn Fn(Vec<ObjectInfo>) -> BoxFuture<'static, Result<()>> + Send + Sync> = Arc::new(|_| Box::pin(async { Ok(()) }));
    let options = ObjectOptions { delete_all_authorize: Some(authorize), ..Default::default() };

    let refusal = ErasureServerPools::delete_object(&pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.err().expect("only a purge of all versions authorizes what it deletes");

    assert!(s3lite_errkit::find::<_, InvalidArgument>(&refusal).is_some(), "{refusal:#}");
    assert!(pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.is_ok(), "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_reconciles_the_replicas_is_judged_by_the_pool_that_stores_it_and_not_across_the_pools() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, OLD, 1_700_000_000).await;
    let asked = Arc::new(AtomicUsize::new(0));

    let reconciled = write(&pools, WRITABLE_BUCKET, NEW, ObjectOptions { replica_lock_reconcile: true, check_precond_fn: Some(condition(asked.clone())), ..Default::default() }).await.expect("a reconciling write keeps its own rules");

    assert_eq!(reconciled.size, NEW.len() as i64);
    assert_eq!(asked.load(Ordering::SeqCst), 1, "the pool that stores the write judged the condition once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_moves_a_version_is_judged_by_the_pool_that_stores_it_and_not_across_the_pools() {
    let (pools, drives) = writable_pools(2, 4);
    let mut body = body_of(OLD);
    let versioned = ObjectOptions { versioned: true, m_time: at(1_700_000_000), ..Default::default() };
    let source = pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned).await.unwrap();
    super::multipart_new_tests::decommission(&pools, 0);
    let asked = Arc::new(AtomicUsize::new(0));
    let movement = ObjectOptions { data_movement: true, src_pool_idx: 0, versioned: true, m_time: source.mod_time, version_id: source.version_id.clone(), check_precond_fn: Some(condition(asked.clone())), ..Default::default() };

    let moved = write(&pools, WRITABLE_BUCKET, OLD, movement).await.expect("the version moves to the other pool");

    assert_eq!(moved.version_id, source.version_id, "the moved copy is the version it was");
    assert!(holds(&drives, 1), "the other pool stores the copy");
    assert_eq!(asked.load(Ordering::SeqCst), 1, "the pool that stores the move judged the condition once");
}
