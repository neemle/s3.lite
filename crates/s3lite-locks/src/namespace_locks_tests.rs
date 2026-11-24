//! The namespace lock map: the local instance, the distributed instance over a locker that can lose the lock.
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_dsync::{LockArgs, NetLocker};
use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
use crate::{get_source, new_ns_lock};
use s3lite_types::reloc::locking::LockContext;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A locker that grants everything and answers a refresh with what `known` says.
struct Grants {
    known: AtomicBool,
}

#[async_trait]
impl NetLocker for Grants {
    async fn r_lock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn lock_exclusive(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn r_unlock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn unlock_exclusive(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn refresh(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(self.known.load(Ordering::SeqCst))
    }
    async fn force_unlock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    fn string(&self) -> String {
        "grants".to_string()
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

type Lockers = Arc<dyn Fn() -> (Vec<Option<Arc<dyn NetLocker>>>, String) + Send + Sync>;

fn lockers_of(grants: &Arc<Grants>) -> Lockers {
    let grants = grants.clone();
    Arc::new(move || (vec![Some(grants.clone() as Arc<dyn NetLocker>)], "owner".to_string()))
}

fn timeout() -> Arc<s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(5), Duration::from_secs(1))
}

#[test]
fn releasing_a_resource_nobody_holds_is_a_no_op() {
    new_ns_lock(false).unlock("volume", "path", false);
    new_ns_lock(false).unlock("volume", "path", true);
}

#[test]
fn the_source_of_a_lock_names_the_file_and_the_line() {
    let source = get_source(1);
    assert!(source.starts_with("[namespace_locks_tests.rs:") && source.ends_with(":()]"), "{source}");
}

#[tokio::test]
async fn a_local_lock_is_released_with_or_without_a_canceler() {
    let ns = new_ns_lock(false);
    let lock = ns.new_ns_lock(lockers_of(&Arc::new(Grants { known: AtomicBool::new(true) })), "volume", "path");
    let held = lock.get_lock(&Ctx::background(), &timeout()).await.unwrap();
    assert!(held.cancel.is_some());
    lock.unlock_exclusive(LockContext { ctx: held.ctx.clone(), cancel: None });
    let shared = lock.get_r_lock(&Ctx::background(), &timeout()).await.unwrap();
    lock.r_unlock(shared);
}

#[tokio::test]
async fn a_distributed_lock_is_released_with_or_without_a_canceler() {
    let ns = new_ns_lock(true);
    let lock = ns.new_ns_lock(lockers_of(&Arc::new(Grants { known: AtomicBool::new(true) })), "volume", "path");
    let held = lock.get_lock(&Ctx::background(), &timeout()).await.unwrap();
    lock.unlock_exclusive(LockContext { ctx: held.ctx.clone(), cancel: None });
    let shared = lock.get_r_lock(&Ctx::background(), &timeout()).await.unwrap();
    lock.r_unlock(shared);
    let again = lock.get_r_lock(&Ctx::background(), &timeout()).await.unwrap();
    lock.r_unlock(LockContext { ctx: again.ctx.clone(), cancel: None });
}

#[tokio::test(start_paused = true)]
async fn a_distributed_lock_that_the_lockers_lost_cancels_its_context() {
    let grants = Arc::new(Grants { known: AtomicBool::new(true) });
    let lock = new_ns_lock(true).new_ns_lock(lockers_of(&grants), "volume", "path");
    let held = lock.get_lock(&Ctx::background(), &timeout()).await.unwrap();
    assert!(!held.ctx.is_cancelled());
    grants.known.store(false, Ordering::SeqCst);
    // the refresh runs every 10 seconds of the (paused) clock
    for _ in 0..12 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert!(held.ctx.is_cancelled(), "the loss of the lock ends the context of the holder");
}

/// A locker that refuses every lock.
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

fn no_lockers() -> Lockers {
    Arc::new(|| (Vec::new(), String::new()))
}

fn short() -> Arc<s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout> {
    new_dynamic_timeout(Duration::from_millis(40), Duration::from_millis(10))
}

#[tokio::test]
async fn a_lock_that_cannot_be_had_in_time_times_out_and_the_paths_taken_before_it_are_released_again() {
    let ns = new_ns_lock(false);
    let holder = ns.new_ns_lock(no_lockers(), "vol", vec!["b".to_string()]);
    let held = holder.get_lock(&Ctx::background(), &short()).await.unwrap();

    let wants_both = ns.new_ns_lock(no_lockers(), "vol", vec!["b".to_string(), "a".to_string()]);
    let error = wants_both.get_lock(&Ctx::background(), &short()).await.err().expect("the lock times out");
    assert!(error.downcast_ref::<s3lite_types::cmd::OperationTimedOut>().is_some(), "{error}");
    assert!(wants_both.get_r_lock(&Ctx::background(), &short()).await.is_err(), "a reader waits for the writer too");

    let only_a = ns.new_ns_lock(no_lockers(), "vol", vec!["a".to_string()]);
    let taken = only_a.get_lock(&Ctx::background(), &short()).await.expect("the path taken before the failure was released");
    only_a.unlock_exclusive(taken);
    holder.unlock_exclusive(held);
    let both = wants_both.get_lock(&Ctx::background(), &short()).await.expect("free again");
    wants_both.unlock_exclusive(both);
}

#[tokio::test]
async fn a_cancelled_wait_fails_as_cancelled_and_a_wait_that_ran_out_as_timed_out() {
    let ctx = Ctx::background().child();
    assert!(crate::lock_failure(&Ctx::background()).downcast_ref::<s3lite_types::cmd::OperationTimedOut>().is_some());
    ctx.cancel();
    assert!(crate::lock_failure(&ctx).to_string().to_lowercase().contains("cancel"));
}
