//! The taking of several namespace locks as one transaction by a node whose drives are all in memory: the locks of a
//! copy taken together and given back together, the acquisition that names no lock, the name another writer holds and
//! the budget spent on it, the caller that goes away while a blocked name is waited for alone, the name that frees
//! itself while it is waited for alone and the acquisition that goes through afterwards, the read lock of such a name,
//! and the lock of one set over several names that a bulk delete of a local node takes name by name.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool_locks::{NsLockRequest, get_ns_locks};
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::locking::RWLocker;

const FIRST: &str = "copy/first.jpg";
const SECOND: &str = "copy/second.jpg";

/// The whole budget of one acquisition; the minimum equals the timeout, so the wait of the test never shrinks.
fn budget(wait: Duration) -> Arc<DynamicTimeout> {
    new_dynamic_timeout(wait, wait)
}

/// The error of a lock or an acquisition that was not granted.
fn refused<T>(result: std::result::Result<T, Error>) -> Error {
    match result {
        Ok(_) => panic!("the lock was granted, though another writer held it"),
        Err(error) => error,
    }
}

/// One object lock of the node, exactly as a copy takes it: a fresh instance per attempt, atomic.
fn object_lock(pools: &Arc<ErasureServerPools>, object: &str, write: bool) -> NsLockRequest<'static> {
    let (pools, bucket, object) = (pools.clone(), WRITABLE_BUCKET.to_string(), object.to_string());
    NsLockRequest { new_lock: Box::new(move || pools.new_object_ns_lock(&bucket, &object)), write, atomic: true }
}

/// The lock of one erasure set over several names, as the bulk delete of a local node takes it: not atomic, because
/// the local backend holds the first name while it waits for the next.
fn set_group_lock(pools: &Arc<ErasureServerPools>, names: &[&str]) -> NsLockRequest<'static> {
    let set = pools.server_pools[0].sets[0].clone();
    let bucket = WRITABLE_BUCKET.to_string();
    let resources: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    NsLockRequest { new_lock: Box::new(move || set.new_ns_lock(&bucket, &resources)), write: true, atomic: false }
}

/// A writer that takes the lock of one name and holds it for the whole test.
async fn hold_write(pools: &Arc<ErasureServerPools>, object: &str) -> (Arc<dyn RWLocker>, LockContext) {
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, object);
    let held = lock.get_lock(&Ctx::background(), &budget(Duration::from_secs(30))).await.unwrap();
    (lock, held)
}

/// A writer that takes the lock of one name and gives it back after `after`.
async fn writer_for_a_while(pools: &Arc<ErasureServerPools>, object: &str, after: Duration) -> tokio::task::JoinHandle<()> {
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, object);
    let held = lock.get_lock(&Ctx::background(), &budget(Duration::from_secs(30))).await.unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(after).await;
        lock.unlock_exclusive(held);
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_locks_of_a_copy_are_taken_together_and_given_back_together() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (_lock_ctx, unlock) = pools
        .lock_objects(
            &ctx,
            &[
                ObjectLockRequest { bucket: WRITABLE_BUCKET.into(), object: FIRST.into(), write: true },
                ObjectLockRequest { bucket: WRITABLE_BUCKET.into(), object: SECOND.into(), write: false },
            ],
        )
        .await
        .unwrap();
    let first = pools.new_object_ns_lock(WRITABLE_BUCKET, FIRST);
    let error = refused(first.get_lock(&ctx, &budget(Duration::from_millis(100))).await);
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "the copy still holds the write lock of its first name: {error:#}");
    unlock();
    let granted = first.get_lock(&ctx, &budget(Duration::from_millis(100))).await;
    assert!(granted.is_ok(), "giving the locks back frees every name of the copy");
    if let Ok(lkctx) = granted {
        first.unlock_exclusive(lkctx);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_acquisition_that_names_no_lock_is_granted_at_once() {
    let (_pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (lock_ctx, unlock) = get_ns_locks(&ctx, Vec::new(), &budget(Duration::from_millis(100))).await.unwrap();
    assert!(lock_ctx.context().err().is_none(), "no lock was taken, so the caller keeps the context it came with");
    unlock();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_another_writer_holds_is_refused_when_the_budget_of_the_acquisition_is_spent() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (held, held_ctx) = hold_write(&pools, FIRST).await;
    let error = refused(get_ns_locks(&ctx, vec![object_lock(&pools, FIRST, true)], &budget(Duration::from_millis(100))).await);
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "the whole budget went to the name that was held: {error:#}");
    held.unlock_exclusive(held_ctx);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_goes_away_while_a_blocked_name_is_waited_for_alone_ends_the_acquisition() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().child();
    let (held, held_ctx) = hold_write(&pools, SECOND).await;
    let gone = ctx.clone();
    let watcher = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2_400)).await;
        gone.cancel();
    });
    let locks = vec![object_lock(&pools, FIRST, true), object_lock(&pools, SECOND, true)];
    let error = refused(get_ns_locks(&ctx, locks, &budget(Duration::from_secs(8))).await);
    assert!(s3lite_ctx::is_canceled(&error), "the caller was gone while the blocked name was waited for alone: {error:#}");
    held.unlock_exclusive(held_ctx);
    watcher.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_frees_itself_while_it_is_waited_for_alone_lets_the_acquisition_through() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let writer = writer_for_a_while(&pools, SECOND, Duration::from_millis(2_400)).await;
    let locks = vec![object_lock(&pools, FIRST, true), object_lock(&pools, SECOND, true)];
    let (_lock_ctx, unlock) = get_ns_locks(&ctx, locks, &budget(Duration::from_secs(8))).await.unwrap();
    unlock();
    writer.await.unwrap();
    let second = pools.new_object_ns_lock(WRITABLE_BUCKET, SECOND);
    let granted = second.get_lock(&ctx, &budget(Duration::from_millis(100))).await;
    assert!(granted.is_ok(), "the acquisition that went through gave every name back");
    if let Ok(lkctx) = granted {
        second.unlock_exclusive(lkctx);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_read_lock_of_a_name_that_frees_itself_while_waited_for_alone_is_given_back_as_a_read_lock() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let writer = writer_for_a_while(&pools, SECOND, Duration::from_millis(2_400)).await;
    let locks = vec![object_lock(&pools, FIRST, true), object_lock(&pools, SECOND, false)];
    let (_lock_ctx, unlock) = get_ns_locks(&ctx, locks, &budget(Duration::from_secs(8))).await.unwrap();
    unlock();
    writer.await.unwrap();
    let second = pools.new_object_ns_lock(WRITABLE_BUCKET, SECOND);
    let granted = second.get_r_lock(&ctx, &budget(Duration::from_millis(100))).await;
    assert!(granted.is_ok(), "the read lock the acquisition waited for alone is back for a reader");
    if let Ok(lkctx) = granted {
        second.r_unlock(lkctx);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lock_of_one_set_over_several_names_holds_every_name_of_the_group() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let names = ["group/one.jpg", "group/two.jpg"];
    let (_lock_ctx, unlock) = get_ns_locks(&ctx, vec![set_group_lock(&pools, &names)], &budget(Duration::from_secs(5))).await.unwrap();
    let set = pools.server_pools[0].sets[0].clone();
    for name in names {
        let probe = set.new_ns_lock(WRITABLE_BUCKET, name);
        let error = refused(probe.get_lock(&ctx, &budget(Duration::from_millis(100))).await);
        assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "the group lock holds {name}: {error:#}");
    }
    unlock();
    for name in names {
        let probe = set.new_ns_lock(WRITABLE_BUCKET, name);
        let granted = probe.get_lock(&ctx, &budget(Duration::from_millis(100))).await;
        assert!(granted.is_ok(), "the group lock gave {name} back");
        if let Ok(lkctx) = granted {
            probe.unlock_exclusive(lkctx);
        }
    }
}
