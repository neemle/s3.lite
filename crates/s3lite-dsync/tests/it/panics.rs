//! Panic paths: run-time errors raised on purpose, and panicking locker / callback code. The mutex state must stay
//! usable afterwards (its internal lock is a parking_lot mutex: a panic never poisons it).
use crate::common::{advance, dsync_of, lockers, lockers_ttl, mutex, settle, token, within};
use s3lite_dsync::{LockArgs, LockOwner, NetLocker, backoff_wait, locker, retry_interval_from_env};
use s3lite_testkit::catch_panic;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn unlock_without_lock_is_a_runtime_error_and_the_mutex_stays_usable() {
    let ls = lockers(3);
    let dm = mutex(&dsync_of(&ls), &["p"]);
    let error = catch_panic(|| dm.unlock_exclusive(token())).unwrap_err();
    assert!(error.contains("Trying to Unlock() while no Lock() is active"), "{error}");
    let error = catch_panic(|| dm.r_unlock(token())).unwrap_err();
    assert!(error.contains("Trying to RUnlock() while no RLock() is active"), "{error}");
    assert!(dm.get_lock(token(), None, LockOwner { id: "u", source: "s" }, within(300)).await, "the state is not poisoned");
    dm.unlock_exclusive(token());
    settle().await;
    assert!(ls.iter().all(|locker| locker.holders("p") == 0));
}

#[test]
fn constructors_reject_invalid_configuration() {
    let caught = catch_panic(|| backoff_wait(Duration::from_millis(1), Duration::from_secs(3601), Duration::from_secs(1)));
    assert_eq!(caught.err().as_deref(), Some("unit cannot exceed one hour"));
    assert!(catch_panic(|| backoff_wait(Duration::from_millis(1), Duration::from_hours(1), Duration::from_secs(1))).is_ok());
    let caught = catch_panic(|| retry_interval_from_env("soon")).unwrap_err();
    assert!(caught.contains("invalid digit"), "{caught}");
    let caught = catch_panic(|| retry_interval_from_env("-5")).unwrap_err();
    assert!(caught.contains("invalid digit"), "{caught}");
}

#[tokio::test(start_paused = true)]
async fn a_panicking_locker_is_outvoted_and_isolated_in_its_task() {
    let ls = lockers(3);
    ls[1].panic_on("Lock");
    let dm = mutex(&dsync_of(&ls), &["p"]);
    assert!(dm.get_lock(token(), None, LockOwner { id: "u", source: "s" }, within(300)).await, "the other two lockers form a quorum");
    assert_eq!((ls[0].holders("p"), ls[1].holders("p"), ls[2].holders("p")), (1, 0, 1));
    dm.unlock_exclusive(token());
    settle().await;
    assert!(ls.iter().all(|locker| locker.holders("p") == 0));
}

#[tokio::test(start_paused = true)]
async fn when_every_locker_panics_the_lock_fails_instead_of_hanging_and_recovers_later() {
    let ls = lockers(3);
    ls.iter().for_each(|locker| locker.panic_on("RLock"));
    let dm = mutex(&dsync_of(&ls), &["p"]);
    assert!(!dm.get_r_lock(token(), None, LockOwner { id: "u", source: "s" }, within(300)).await);
    ls.iter().for_each(|locker| locker.stop_panicking("RLock"));
    assert!(dm.get_r_lock(token(), None, LockOwner { id: "u", source: "s" }, within(300)).await, "the same mutex works once the lockers behave");
}

#[tokio::test(start_paused = true)]
async fn a_panicking_refresh_does_not_stop_the_refresh_loop_or_cost_the_lock() {
    let ls = lockers(3);
    let dm = mutex(&dsync_of(&ls), &["p"]);
    let lost = Arc::new(AtomicUsize::new(0));
    let l2 = lost.clone();
    let cb: Option<Arc<dyn Fn() + Send + Sync>> = Some(Arc::new(move || { l2.fetch_add(1, Ordering::SeqCst); }));
    assert!(dm.get_lock(token(), cb, LockOwner { id: "u", source: "s" }, within(300)).await);
    ls[0].panic_on("Refresh");
    ls[1].panic_on("Refresh");
    advance(45).await;
    assert_eq!(lost.load(Ordering::SeqCst), 0, "panicking lockers are neither refreshed nor lost");
    assert!(ls.iter().all(|locker| locker.calls("Refresh") >= 4), "the loop kept running");
    assert_eq!(ls[2].holders("p"), 1, "the lock is still held");
}

#[tokio::test(start_paused = true)]
async fn a_panicking_lock_loss_callback_leaves_the_locks_cleaned_and_the_mutex_usable() {
    let ls = lockers(3);
    let ds = dsync_of(&ls);
    let dm = mutex(&ds, &["p"]);
    let called = Arc::new(AtomicUsize::new(0));
    let c2 = called.clone();
    let cb: Option<Arc<dyn Fn() + Send + Sync>> = Some(Arc::new(move || {
        c2.fetch_add(1, Ordering::SeqCst);
        panic!("callback exploded");
    }));
    assert!(dm.get_lock(token(), cb, LockOwner { id: "u", source: "s" }, within(300)).await);
    ls[0].forget("u");
    ls[1].forget("u");
    advance(11).await;
    assert_eq!(called.load(Ordering::SeqCst), 1);
    assert!(ls.iter().all(|locker| locker.holders("p") == 0), "the force unlock ran before the callback");
    assert!(catch_panic(|| dm.unlock_exclusive(token())).is_ok(), "the owner can still unlock");
    let other = mutex(&ds, &["p"]);
    assert!(other.get_lock(token(), None, LockOwner { id: "v", source: "s" }, within(300)).await);
}

#[tokio::test(start_paused = true)]
async fn a_locker_panicking_while_releasing_a_failed_attempt_surfaces_to_the_caller_only() {
    let ls = lockers(3);
    for locker in &ls[1..] {
        let blocker = LockArgs { uid: "blocker".into(), resources: vec!["p".into()], ..Default::default() };
        assert!(locker.lock_exclusive(token(), blocker).await.unwrap());
    }
    ls[0].panic_on("Unlock");
    let dm = Arc::new(mutex(&dsync_of(&ls), &["p"]));
    let d2 = dm.clone();
    let task = tokio::spawn(async move { d2.get_lock(token(), None, LockOwner { id: "u", source: "s" }, within(300)).await });
    assert!(task.await.unwrap_err().is_panic(), "the panic of the locker callback reaches its caller");
    ls[0].stop_panicking("Unlock");
    ls[0].forget("u");
    for locker in &ls[1..] {
        locker.forget("blocker");
    }
    assert!(dm.get_lock(token(), None, LockOwner { id: "u2", source: "s" }, within(300)).await, "the mutex itself is intact");
}

#[tokio::test(start_paused = true)]
async fn a_panicking_unlock_task_leaves_entries_to_expire_and_a_successor_gets_in_later() {
    let ls = lockers_ttl(3, Duration::from_secs(30));
    let ds = dsync_of(&ls);
    let drw_mutex = mutex(&ds, &["p"]);
    assert!(drw_mutex.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls[0].panic_on("Unlock");
    drw_mutex.unlock_exclusive(token());
    settle().await;
    ls[0].stop_panicking("Unlock");
    let rival_mutex = mutex(&ds, &["p"]);
    assert!(!rival_mutex.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "the aborted release left entries behind");
    advance(31).await;
    assert!(rival_mutex.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "they expire without a refresh");
}
