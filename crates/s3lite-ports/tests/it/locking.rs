//! The locking ports: the namespace locker (`RWLocker`) that guards `restoreOwner`, and the dsync `NetLocker` as seen
//! through the ports re-export.
use anyhow::anyhow;
use async_trait::async_trait;
use crate::common::{FakeNetLocker, FakeRWLocker, ctx};
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_dsync::LockArgs;
use s3lite_ports::cmd::engine_vocab::{RestoreOwner, RestoreRequestStatus};
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_types::reloc::locking::LockContext;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn owner(lk: Arc<FakeRWLocker>) -> (Arc<RestoreOwner>, s3lite_ctx::Ctx) {
    let octx = ctx().child();
    let restore_owner = RestoreOwner::new(lk as Arc<dyn RWLocker>, LockContext::default(), octx.clone(), octx.clone());
    (Arc::new(restore_owner), octx)
}

#[test]
fn releasing_a_restore_owner_unlocks_and_cancels_exactly_once() {
    let lk = Arc::new(FakeRWLocker::default());
    let (restore_owner, octx) = owner(lk.clone());
    assert!(!octx.is_cancelled());
    restore_owner.release();
    restore_owner.release();
    restore_owner.release();
    assert_eq!(*lk.unlocks.lock().unwrap(), 1, "the lock is released once, however often release runs");
    assert_eq!(*lk.runlocks.lock().unwrap(), 0, "it is the write lock R that is released");
    assert!(octx.is_cancelled(), "work running under the owner's context stops with the lock");
}

#[test]
fn concurrent_releases_still_unlock_once() {
    let lk = Arc::new(FakeRWLocker::default());
    let (owner_handle, octx) = owner(lk.clone());
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let owner_handle = owner_handle.clone();
            std::thread::spawn(move || owner_handle.release())
        })
        .collect();
    for test_thread in threads {
        test_thread.join().unwrap();
    }
    assert_eq!(*lk.unlocks.lock().unwrap(), 1);
    assert!(octx.is_cancelled());
}

#[test]
fn a_panicking_unlock_leaves_the_release_retryable() {
    struct Boom(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl RWLocker for Boom {
        async fn get_lock(&self, _: &s3lite_ctx::Ctx, _: &s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout) -> anyhow::Result<LockContext> {
            Ok(LockContext::default())
        }
        fn unlock_exclusive(&self, _: LockContext) {
            // the first call explodes, the retry goes through
            if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                panic!("unlock exploded");
            }
        }
        async fn get_r_lock(&self, _: &s3lite_ctx::Ctx, _: &s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout) -> anyhow::Result<LockContext> {
            Ok(LockContext::default())
        }
        fn r_unlock(&self, _: LockContext) {}
    }
    let octx = ctx().child();
    let boom = Arc::new(Boom(Default::default()));
    let restore_owner = RestoreOwner::new(boom.clone(), LockContext::default(), octx.clone(), octx.clone());
    let first = s3lite_testkit::catch_panic(|| restore_owner.release());
    assert_eq!(first, Err("unlock exploded".to_string()), "the panic of a user callback reaches the caller");
    assert!(octx.is_cancelled(), "the context was cancelled before the unlock ran");
    // the state is not poisoned: the next release runs the unlock again, and only then is the owner released for good
    assert_eq!(s3lite_testkit::catch_panic(|| restore_owner.release()), Ok(()), "the retry unlocks");
    restore_owner.release();
    assert_eq!(boom.0.load(std::sync::atomic::Ordering::SeqCst), 2, "two attempts, the second one succeeded and ended it");
}

#[test]
fn a_restore_request_status_starts_empty() {
    let state = RestoreRequestStatus::default();
    assert!(state.attempt.is_none() && state.owner.is_none());
    assert_eq!(state.date, "");
    assert_eq!(state.obj_info.name, "");
}

#[tokio::test]
async fn the_namespace_locker_hands_out_lock_contexts_and_takes_them_back() {
    let lk: Arc<dyn RWLocker> = Arc::new(FakeRWLocker::default());
    let dynamic_timeout = s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout(std::time::Duration::from_secs(1), std::time::Duration::from_millis(100));
    let lock = lk.get_lock(&ctx(), &*dynamic_timeout).await.unwrap();
    lk.unlock_exclusive(lock);
    let r_lock = lk.get_r_lock(&ctx(), &*dynamic_timeout).await.unwrap();
    lk.r_unlock(r_lock);
}

#[tokio::test]
async fn a_net_locker_works_through_the_ports_re_export() {
    let net_locker: Arc<dyn NetLocker> = Arc::new(FakeNetLocker::default());
    let args = |res: &str| LockArgs { uid: "u".into(), resources: vec![res.to_string()], owner: "me".into(), ..Default::default() };
    assert!(net_locker.lock_exclusive(CancellationToken::new(), args("a")).await.unwrap());
    assert!(!net_locker.lock_exclusive(CancellationToken::new(), args("a")).await.unwrap(), "a second writer is refused");
    assert!(net_locker.refresh(CancellationToken::new(), args("a")).await.unwrap());
    assert!(net_locker.unlock_exclusive(CancellationToken::new(), args("a")).await.unwrap());
    assert!(!net_locker.refresh(CancellationToken::new(), args("a")).await.unwrap(), "an unlocked resource cannot be refreshed");
    assert!(net_locker.is_online() && net_locker.is_local());
    net_locker.close().unwrap();
    assert!(!net_locker.is_online());
    assert_eq!(net_locker.string(), "fake-locker");
}
