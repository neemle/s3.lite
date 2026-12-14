//! The namespace lock map: the reference count of its entries, what a waiter is told when the lock cannot be had, and the
//! distributed instance over a locker that refuses.
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::{Ctx, CtxError};
use s3lite_dsync::{LockArgs, NetLocker};
use s3lite_kernel::domain::kernel::dynamic_timeouts::{new_dynamic_timeout, DynamicTimeout};
use s3lite_locks::{lock_failure, new_ns_lock, LockRequest, NsLockMap, RWLocker};
use s3lite_types::cmd::OperationTimedOut;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A locker that answers every lock request with a refusal.
struct Refuses;

#[async_trait]
impl NetLocker for Refuses {
    async fn r_lock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(false)
    }
    async fn lock_exclusive(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(false)
    }
    async fn r_unlock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn unlock_exclusive(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn refresh(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(false)
    }
    async fn force_unlock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    fn string(&self) -> String {
        "refuses".to_string()
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
    fn is_online(&self) -> bool {
        true
    }
    fn is_local(&self) -> bool {
        false
    }
}

fn instance(ns: &Arc<NsLockMap>, paths: &[&str]) -> Arc<dyn RWLocker> {
    let lockers = Arc::new(|| (vec![Some(Arc::new(Refuses) as Arc<dyn NetLocker>)], "owner".to_string()));
    ns.new_ns_lock(lockers, "volume", paths)
}

fn timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(1), Duration::from_secs(1))
}

fn cancelled() -> Ctx {
    let ctx = Ctx::background().child();
    ctx.cancel();
    ctx
}

fn request(path: &str, read_lock: bool) -> LockRequest<'_> {
    LockRequest { volume: "volume", path, read_lock, timeout: Duration::from_secs(1) }
}

#[test]
fn an_entry_stays_while_somebody_refers_to_it() {
    let ns = new_ns_lock(false);
    let first = ns.acquire_entry("volume/path");
    let second = ns.acquire_entry("volume/path");
    assert_eq!(second.r#ref.load(Ordering::SeqCst), 2);
    ns.release_entry("volume/path", &first);
    assert_eq!(ns.lock_map.lock().len(), 1);
    ns.release_entry("volume/path", &second);
    assert!(ns.lock_map.lock().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_held_resource_is_refused_after_the_wait_and_leaves_no_reference() {
    let ns = new_ns_lock(false);
    assert!(ns.lock(&Ctx::background(), &request("path", false)).await);
    assert!(!ns.lock(&Ctx::background(), &request("path", true)).await);
    assert!(!ns.lock(&Ctx::background(), &request("path", false)).await);
    assert_eq!(ns.lock_map.lock()["volume/path"].r#ref.load(Ordering::SeqCst), 1);
    ns.unlock("volume", "path", false);
    assert!(ns.lock(&Ctx::background(), &request("path", true)).await);
    ns.unlock("volume", "path", true);
    ns.unlock("volume", "path", true);
    assert!(ns.lock_map.lock().is_empty());
}

#[tokio::test(start_paused = true)]
async fn when_one_path_cannot_be_locked_the_others_are_released_again() {
    let ns = new_ns_lock(false);
    let holder = instance(&ns, &["b"]);
    let held = holder.get_lock(&Ctx::background(), &timeout()).await.unwrap();
    let both = instance(&ns, &["b", "a"]);
    let refused = both.get_lock(&Ctx::background(), &timeout()).await.err().unwrap();
    assert!(refused.downcast_ref::<OperationTimedOut>().is_some(), "{refused}");
    assert_eq!(ns.lock_map.lock().keys().collect::<Vec<_>>(), ["volume/b"]);
    holder.unlock_exclusive(held);
    let taken = both.get_r_lock(&Ctx::background(), &timeout()).await.unwrap();
    assert_eq!(ns.lock_map.lock().len(), 2);
    both.r_unlock(taken);
    assert!(ns.lock_map.lock().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_caller_is_told_so_and_not_that_the_wait_ran_out() {
    let ns = new_ns_lock(false);
    let holder = instance(&ns, &["path"]);
    let held = holder.get_lock(&Ctx::background(), &timeout()).await.unwrap();
    let refused = instance(&ns, &["path"]).get_lock(&cancelled(), &timeout()).await.err().unwrap();
    assert_eq!(refused.downcast_ref::<CtxError>(), Some(&CtxError::Canceled));
    holder.unlock_exclusive(held);
}

#[test]
fn the_failure_of_a_lock_is_a_timeout_unless_the_context_was_cancelled() {
    assert!(lock_failure(&Ctx::background()).downcast_ref::<OperationTimedOut>().is_some());
    assert_eq!(lock_failure(&cancelled()).downcast_ref::<CtxError>(), Some(&CtxError::Canceled));
    let late = Ctx::background().with_timeout(Duration::ZERO);
    assert!(lock_failure(&late).downcast_ref::<OperationTimedOut>().is_some(), "a deadline that passed is a timeout");
}

#[tokio::test(start_paused = true)]
async fn a_distributed_lock_that_no_quorum_grants_fails_for_readers_and_writers() {
    let lock = instance(&new_ns_lock(true), &["path"]);
    let write = lock.get_lock(&Ctx::background(), &timeout()).await.err().unwrap();
    assert!(write.downcast_ref::<OperationTimedOut>().is_some(), "{write}");
    let read = lock.get_r_lock(&Ctx::background(), &timeout()).await.err().unwrap();
    assert!(read.downcast_ref::<OperationTimedOut>().is_some(), "{read}");
    let abandoned = lock.get_lock(&cancelled(), &timeout()).await.err().unwrap();
    assert_eq!(abandoned.downcast_ref::<CtxError>(), Some(&CtxError::Canceled));
}
