//! The read, the write and the delete of one name by a node of several pools: the answer of the Veeam capacity
//! document, the lock each call takes and gives up, a write whose condition is judged over every pool, a write
//! that retires the copies of the other pools, and the arguments a delete refuses.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use std::sync::{Arc, Mutex};

const FIRST: &[u8] = b"the bytes the name holds before the write";
const SECOND: &[u8] = b"the bytes of the write that follows, a little longer";

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

async fn write(pools: &ErasureServerPools, bytes: &[u8], options: ObjectOptions) -> Result<ObjectInfo> {
    let mut body = body_of(bytes);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await
}

async fn write_into_pool(pools: &ErasureServerPools, pool: usize, bytes: &[u8], secs: i64) {
    let mut body = body_of(bytes);
    let options = ObjectOptions { m_time: at(secs), ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
}

async fn pools_holding(pools: &ErasureServerPools) -> Vec<usize> {
    match pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), NULL_VERSION_ID).await.unwrap() {
        Some(copies) => {
            let mut held: Vec<usize> = copies.iter().map(|copy| copy.index).collect();
            held.sort_unstable();
            held
        }
        None => Vec::new(),
    }
}

async fn size_of(pools: &ErasureServerPools) -> i64 {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap().size
}

/// The wait of every call for a lock another writer holds, cut to a tenth of a second.
fn impatient(pools: &ErasureServerPools) {
    let short = std::time::Duration::from_millis(100).as_nanos() as i64;
    pools.deps.operation_timeout.timeout.store(short, std::sync::atomic::Ordering::SeqCst);
    pools.deps.delete_operation_timeout.timeout.store(short, std::sync::atomic::Ordering::SeqCst);
}

/// The write condition of a caller: it records the size of the version it judged and answers `refuses`.
fn condition(refuses: bool, seen: Arc<Mutex<Vec<i64>>>) -> CheckPreconditionFn {
    Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        seen.lock().unwrap().push(info.size);
        Box::pin(async move { refuses })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_document_veeam_asks_for_is_answered_by_the_node_itself_in_any_bucket() {
    let (pools, _) = writable_pools(2, 4);

    let info = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, crate::SYSTEM_XML_OBJECT, Default::default()).await.expect("the node answers its system document");

    assert_eq!(info.name, crate::SYSTEM_XML_OBJECT);
    assert!(info.size > 0 && !info.e_tag.is_empty(), "the document has a body and a tag: {info:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_calls_that_take_the_lock_of_a_name_end_when_another_writer_holds_it_for_longer_than_they_wait() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await.unwrap();
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);
    let ctx = Ctx::background();

    let read = pools.get_object_info(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.err();
    let put = write(&pools, SECOND, Default::default()).await.err();
    let delete = ErasureServerPools::delete_object(&pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.err();
    held.unlock_exclusive(holder);

    for (call, answer) in [("read", read), ("write", put), ("delete", delete)] {
        let error = answer.unwrap_or_else(|| panic!("the {call} got the lock the other writer holds"));
        assert!(!s3lite_ctx::is_canceled(&error), "the {call} timed out, the request did not end: {error:#}");
    }
    assert_eq!(size_of(&pools).await, FIRST.len() as i64, "no call that was refused changed the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_whose_caller_holds_the_lock_of_the_name_does_not_take_it_again() {
    let (pools, _) = writable_pools(2, 4);
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let written = write(&pools, FIRST, ObjectOptions { no_lock: true, ..Default::default() }).await;
    held.unlock_exclusive(holder);

    assert_eq!(written.expect("the caller that holds the lock writes under it").size, FIRST.len() as i64);
    assert_eq!(size_of(&pools).await, FIRST.len() as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_with_a_condition_is_judged_on_the_current_object_of_every_pool_and_does_not_judge_again_below() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST, 1_700_000_000).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let refused = write(&pools, SECOND, ObjectOptions { check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() }).await;
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused.expect_err("the condition refuses the write")).is_some());
    assert_eq!(size_of(&pools).await, FIRST.len() as i64, "a refused write changes nothing");

    let accepted = write(&pools, SECOND, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await;
    assert_eq!(accepted.expect("the condition accepts the write").size, SECOND.len() as i64);
    assert_eq!(*seen.lock().unwrap(), [FIRST.len() as i64, FIRST.len() as i64], "each condition was judged once, on the object the pools held, not again by the pool that stored the write");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_reconciles_the_replicas_leaves_the_name_in_one_pool() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST, 1_700_000_000).await;
    write_into_pool(&pools, 1, FIRST, 1_700_000_001).await;
    assert_eq!(pools_holding(&pools).await, [0, 1]);

    let written = write(&pools, SECOND, ObjectOptions { replica_lock_reconcile: true, ..Default::default() }).await.expect("the write replaces the copies of the name");

    assert_eq!(written.size, SECOND.len() as i64);
    assert_eq!(pools_holding(&pools).await.len(), 1, "the pools that did not store the write gave their copies up");
    assert_eq!(size_of(&pools).await, SECOND.len() as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_that_asks_for_every_version_without_the_right_to_it_or_for_a_prefix_that_expires_is_refused() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await.unwrap();
    let ctx = Ctx::background();

    let everything = ObjectOptions { delete_all_versions: true, version_id: "a-version".into(), ..Default::default() };
    let refused = ErasureServerPools::delete_object(&pools, &ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, everything).await.expect_err("all versions and one version cannot both be asked for");
    assert!(s3lite_errkit::find::<_, InvalidArgument>(&refused).is_some(), "{refused:#}");

    let expiring_prefix = ObjectOptions { delete_prefix: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };
    let refused = ErasureServerPools::delete_object(&pools, &ctx, WRITABLE_BUCKET, "a/prefix/", expiring_prefix).await.expect_err("an expiry never deletes a prefix");
    assert!(s3lite_errkit::find::<_, InvalidArgument>(&refused).is_some(), "{refused:#}");

    assert_eq!(size_of(&pools).await, FIRST.len() as i64, "nothing was deleted");
}

/// A pool that is being decommissioned takes no heal of a name.
fn decommission(pools: &ErasureServerPools, pool: usize) {
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[pool].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_a_name_skips_a_pool_that_is_being_decommissioned() {
    let (pools, _) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST, 1_700_000_000).await;
    decommission(&pools, 1);

    let (item, error) = pools.heal_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "", Default::default()).await;

    assert!(error.is_none(), "the pool that holds the name is healed: {error:?}");
    assert_eq!((item.bucket.as_str(), item.object.as_str()), (WRITABLE_BUCKET, WRITABLE_OBJECT));
}
