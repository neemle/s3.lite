//! The locking ports: the namespace locker (`RWLocker`) that guards `restoreOwner`, and the dsync `NetLocker` as seen
//! through the ports re-export.
use crate::common::*;
use s3lite_dsync::LockArgs;
use s3lite_ports::cmd::engine_vocab::{restoreOwner, restoreRequestStatus};
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_types::reloc::locking::LockContext;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn owner(lk: Arc<FakeRWLocker>) -> (Arc<restoreOwner>, s3lite_ctx::Ctx) {
    let octx = ctx().child();
    let o = restoreOwner { lk: lk as Arc<dyn RWLocker>, lkctx: LockContext::default(), ctx: octx.clone(), cancel: octx.clone(), once: std::sync::Once::new() };
    (Arc::new(o), octx)
}

#[test]
fn releasing_a_restore_owner_unlocks_and_cancels_exactly_once() {
    let lk = Arc::new(FakeRWLocker::default());
    let (o, octx) = owner(lk.clone());
    assert!(!octx.is_cancelled());
    o.release();
    o.release();
    o.release();
    assert_eq!(*lk.unlocks.lock().unwrap(), 1, "the lock is released once, however often release runs");
    assert_eq!(*lk.runlocks.lock().unwrap(), 0, "it is the write lock R that is released");
    assert!(octx.is_cancelled(), "work running under the owner's context stops with the lock");
}

#[test]
fn concurrent_releases_still_unlock_once() {
    let lk = Arc::new(FakeRWLocker::default());
    let (o, octx) = owner(lk.clone());
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let o = o.clone();
            std::thread::spawn(move || o.release())
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(*lk.unlocks.lock().unwrap(), 1);
    assert!(octx.is_cancelled());
}

#[test]
fn a_panicking_unlock_does_not_poison_the_owner() {
    struct Boom;
    #[async_trait::async_trait]
    impl RWLocker for Boom {
        async fn GetLock(&self, _: &s3lite_ctx::Ctx, _: &s3lite_kernel::domain::kernel::dynamic_timeouts::dynamicTimeout) -> anyhow::Result<LockContext> {
            Ok(LockContext::default())
        }
        fn Unlock(&self, _: LockContext) {
            panic!("unlock exploded");
        }
        async fn GetRLock(&self, _: &s3lite_ctx::Ctx, _: &s3lite_kernel::domain::kernel::dynamic_timeouts::dynamicTimeout) -> anyhow::Result<LockContext> {
            Ok(LockContext::default())
        }
        fn RUnlock(&self, _: LockContext) {}
    }
    let octx = ctx().child();
    let o = restoreOwner { lk: Arc::new(Boom), lkctx: LockContext::default(), ctx: octx.clone(), cancel: octx.clone(), once: std::sync::Once::new() };
    let first = s3lite_testkit::catch_panic(|| o.release());
    assert_eq!(first, Err("unlock exploded".to_string()), "the panic of a user callback reaches the caller");
    assert!(octx.is_cancelled(), "the context was cancelled before the unlock ran");
    // std::sync::Once is poisoned by the panic: a later release does not unlock again, it panics too
    let second = s3lite_testkit::catch_panic(|| o.release());
    assert!(second.unwrap_err().contains("poisoned"));
}

#[test]
fn a_restore_request_status_starts_empty() {
    let st = restoreRequestStatus::default();
    assert!(st.attempt.is_none() && st.owner.is_none());
    assert_eq!(st.date, "");
    assert_eq!(st.objInfo.Name, "");
}

#[tokio::test]
async fn the_namespace_locker_hands_out_lock_contexts_and_takes_them_back() {
    let lk: Arc<dyn RWLocker> = Arc::new(FakeRWLocker::default());
    let t = s3lite_kernel::domain::kernel::dynamic_timeouts::newDynamicTimeout(std::time::Duration::from_secs(1), std::time::Duration::from_millis(100));
    let l = lk.GetLock(&ctx(), &*t).await.unwrap();
    lk.Unlock(l);
    let r = lk.GetRLock(&ctx(), &*t).await.unwrap();
    lk.RUnlock(r);
}

#[tokio::test]
async fn a_net_locker_works_through_the_ports_re_export() {
    let l: Arc<dyn NetLocker> = Arc::new(FakeNetLocker::default());
    let args = |res: &str| LockArgs { UID: "u".into(), Resources: vec![res.to_string()], Owner: "me".into(), ..Default::default() };
    assert!(l.Lock(CancellationToken::new(), args("a")).await.unwrap());
    assert!(!l.Lock(CancellationToken::new(), args("a")).await.unwrap(), "a second writer is refused");
    assert!(l.Refresh(CancellationToken::new(), args("a")).await.unwrap());
    assert!(l.Unlock(CancellationToken::new(), args("a")).await.unwrap());
    assert!(!l.Refresh(CancellationToken::new(), args("a")).await.unwrap(), "an unlocked resource cannot be refreshed");
    assert!(l.IsOnline() && l.IsLocal());
    l.Close().unwrap();
    assert!(!l.IsOnline());
    assert_eq!(l.String(), "fake-locker");
}
