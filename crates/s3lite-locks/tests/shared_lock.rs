//! The leader lock a node shares between its users: one background routine takes the lock in the metadata namespace and hands
//! its context to whoever asks; when the lock is lost it is taken again, when the node stops the routine ends.
#[path = "common/lock_only_objects.rs"]
mod lock_only_objects;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use lock_only_objects::LockOnlyObjects;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::{new_dynamic_timeout, DynamicTimeout};
use s3lite_locks::{merge_context, new_shared_lock, RWLocker, SharedLock};
use s3lite_types::reloc::locking::LockContext;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// The namespace lock of the leader: it refuses its first `refusals` requests, then grants.
#[derive(Default)]
struct Leader {
    refusals: AtomicUsize,
}

#[async_trait]
impl RWLocker for Leader {
    async fn get_lock(&self, _ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        if self.refusals.load(Ordering::SeqCst) > 0 {
            self.refusals.fetch_sub(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            return Err(anyhow!("no quorum"));
        }
        // the context of a grant belongs to the quorum that holds the lock, not to the caller that asked
        Ok(LockContext { ctx: Ctx::background().child(), cancel: None })
    }
    fn unlock_exclusive(&self, _lk_ctx: LockContext) {
        unreachable!("the shared lock is never released")
    }
    async fn get_r_lock(&self, _ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        unreachable!("the shared lock is a write lock")
    }
    fn r_unlock(&self, _lk_ctx: LockContext) {
        unreachable!("the shared lock is a write lock")
    }
}

fn objects_of(refusals: usize) -> Arc<LockOnlyObjects> {
    let locker = Arc::new(Leader { refusals: AtomicUsize::new(refusals) });
    Arc::new(LockOnlyObjects { locker, asked: Mutex::new(Vec::new()) })
}

fn timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(5), Duration::from_secs(1))
}

/// The next grant that still holds.
async fn live_grant(shared: &SharedLock) -> LockContext {
    loop {
        let grant = shared.lock_context_rx.lock().await.recv().await.expect("the routine runs");
        if !grant.context().is_cancelled() {
            return grant;
        }
    }
}

#[tokio::test]
async fn users_get_the_context_of_the_lock_and_a_lost_lock_is_taken_again() {
    let node = Ctx::background().child();
    let objects = objects_of(2);
    let shared = new_shared_lock(node.clone(), objects.clone(), "leader".to_string(), timeout());

    let first = live_grant(&shared).await;
    first.context().cancel();
    let second = live_grant(&shared).await;
    assert!(!second.context().is_cancelled());
    let asked = objects.asked.lock().unwrap().clone();
    assert!(asked.len() >= 4, "two refusals and two grants: {asked:?}");
    assert!(asked.iter().all(|name| name == ".s3lite.sys leader"), "{asked:?}");

    let caller = Ctx::background().child();
    let merged = shared.get_lock(&caller).await;
    caller.cancel();
    merged.cancelled().await;

    // the supervised routine ends with the node and lets go of the shared lock
    node.cancel();
    while Arc::strong_count(&shared) > 1 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn the_routine_ends_with_the_node_whether_it_holds_the_lock_or_not() {
    let (sender, receiver) = mpsc::channel(1);
    let shared = Arc::new(SharedLock {
        lock_context: sender,
        lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)),
        timeout: timeout(),
    });
    let node = Ctx::background().child();
    let (routine, ctx) = (shared.clone(), node.clone());
    let task = tokio::spawn(async move { routine.background_routine(ctx, objects_of(0), "leader".to_string()).await });
    let grant = live_grant(&shared).await;
    node.cancel();
    task.await.unwrap();
    assert!(!grant.context().is_cancelled(), "stopping does not revoke the grant");

    let objects = objects_of(0);
    shared.background_routine(node, objects.clone(), "leader".to_string()).await;
    assert!(objects.asked.lock().unwrap().is_empty(), "a stopped node does not ask for the lock");
}

#[tokio::test]
async fn a_merged_context_ends_with_either_of_the_two_or_on_its_own() {
    let (one, two) = (Ctx::background().child(), Ctx::background().child());
    let first = merge_context(&one, &two);
    one.cancel();
    first.cancelled().await;

    let one = Ctx::background().child();
    let second = merge_context(&one, &two);
    two.cancel();
    second.cancelled().await;

    let third = merge_context(&one, &Ctx::background());
    third.cancel();
    third.cancelled().await;
    assert!(!one.is_cancelled());
}
