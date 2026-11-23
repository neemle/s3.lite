//! Continuous lock refresh: a held lock is refreshed every 10 s, a lost quorum force-unlocks and notifies the owner.
use crate::common::{
    MemLocker, advance, dsync_of, dsync_slots, locker, lockers, lockers_ttl, mutex, settle, slots,
    token, within,
};
use s3lite_dsync::{DEFAULT_TIMEOUTS, LockArgs, LockOwner, NetLocker, force_unlock, refresh_lock};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

type Callback = Option<Arc<dyn Fn() + Send + Sync>>;

fn counter() -> (Arc<AtomicUsize>, Callback) {
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    (n, Some(Arc::new(move || { n2.fetch_add(1, Ordering::SeqCst); })))
}

fn refreshes(ls: &[Arc<MemLocker>]) -> Vec<usize> {
    ls.iter().map(|locker| locker.calls("Refresh")).collect()
}

async fn grab(ls: &[Arc<MemLocker>], uid: &str) {
    for locker in ls {
        let args = LockArgs { uid: uid.to_string(), resources: vec!["r".to_string()], ..Default::default() };
        assert!(locker.lock_exclusive(token(), args).await.unwrap());
    }
}

#[tokio::test(start_paused = true)]
async fn refresh_keeps_a_lock_alive_beyond_the_locker_ttl() {
    let ls = lockers_ttl(3, Duration::from_secs(25));
    let ds = dsync_of(&ls);
    let drw_mutex = mutex(&ds, &["r"]);
    assert!(drw_mutex.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    advance(100).await;
    assert!(refreshes(&ls).iter().all(|n| *n >= 9), "refreshed every 10 s: {:?}", refreshes(&ls));
    assert_eq!(ls[0].holder_uids("r"), vec!["a".to_string()], "the entry outlived its ttl through refreshes");
    let rival_mutex = mutex(&ds, &["r"]);
    assert!(!rival_mutex.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "still held by a");
    drw_mutex.unlock_exclusive(token());
    settle().await;
    assert!(rival_mutex.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "free after the unlock");
}

#[tokio::test(start_paused = true)]
async fn losing_the_quorum_force_unlocks_everywhere_and_calls_back_once() {
    let ls = lockers(3);
    let drw_mutex = mutex(&dsync_of(&ls), &["r"]);
    let (lost, cb) = counter();
    assert!(drw_mutex.get_lock(token(), cb, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls[0].forget("a");
    ls[1].forget("a");
    advance(11).await;
    assert_eq!(lost.load(Ordering::SeqCst), 1, "the owner is told that the lock is gone");
    assert!(ls.iter().all(|locker| locker.calls("ForceUnlock") == 1), "every locker got a force unlock");
    assert_eq!(ls[2].holders("r"), 0, "the surviving entry was removed as well");
    advance(60).await;
    assert_eq!(lost.load(Ordering::SeqCst), 1, "the refresh loop ended after the loss");
    assert_eq!(refreshes(&ls), vec![1, 1, 1]);
}

#[tokio::test(start_paused = true)]
async fn a_lost_lock_is_cleaned_up_even_when_nobody_asked_to_be_told() {
    let ls = lockers(3);
    let test_mutex = mutex(&dsync_of(&ls), &["r"]);
    assert!(test_mutex.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls[0].forget("a");
    ls[1].forget("a");
    advance(11).await;
    assert!(ls.iter().all(|item| item.calls("ForceUnlock") == 1), "every locker got a force unlock");
    assert_eq!(ls[2].holders("r"), 0);
}

#[tokio::test(start_paused = true)]
async fn losing_a_minority_keeps_the_lock() {
    let ls = lockers(3);
    let drw_mutex = mutex(&dsync_of(&ls), &["r"]);
    let (lost, cb) = counter();
    assert!(drw_mutex.get_lock(token(), cb, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls[0].forget("a");
    advance(45).await;
    assert_eq!(lost.load(Ordering::SeqCst), 0, "two of three still know the lock: quorum holds");
    assert!(ls.iter().all(|locker| locker.calls("ForceUnlock") == 0));
    assert!(refreshes(&ls).iter().all(|n| *n >= 4), "refreshing continues");
}

#[tokio::test(start_paused = true)]
async fn unreachable_lockers_are_not_counted_as_lost() {
    let ls = lockers(3);
    let drw_mutex = mutex(&dsync_of(&ls), &["r"]);
    let (lost, cb) = counter();
    assert!(drw_mutex.get_lock(token(), cb, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls[0].fail("Refresh");
    ls[1].fail("Refresh");
    advance(45).await;
    assert_eq!(lost.load(Ordering::SeqCst), 0, "an unreachable locker says nothing about the lock");
    assert!(ls[2].calls("Refresh") >= 4);
}

#[tokio::test(start_paused = true)]
async fn unlock_stops_the_refresh_loop() {
    let ls = lockers(3);
    let drw_mutex = mutex(&dsync_of(&ls), &["r"]);
    assert!(drw_mutex.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    drw_mutex.unlock_exclusive(token());
    advance(60).await;
    assert_eq!(refreshes(&ls), vec![0, 0, 0]);
}

#[tokio::test(start_paused = true)]
async fn unlock_during_a_refresh_ends_the_loop_without_a_loss_report() {
    let ls = lockers(3);
    let drw_mutex = mutex(&dsync_of(&ls), &["r"]);
    let (lost, cb) = counter();
    assert!(drw_mutex.get_lock(token(), cb, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls.iter().for_each(|locker| {
        locker.set_delay(Duration::from_secs(3));
        locker.ignore_cancel(); // the calls are on the wire: only the caller side sees the cancel
    });
    advance(11).await; // the refresh started at 10 s is still waiting for the slow lockers
    drw_mutex.unlock_exclusive(token());
    advance(60).await;
    assert_eq!(lost.load(Ordering::SeqCst), 0);
    assert!(ls.iter().all(|locker| locker.calls("ForceUnlock") == 0), "a cancelled refresh is not a lost lock");
    assert_eq!(refreshes(&ls), vec![1, 1, 1], "no refresh after the unlock");
}

#[tokio::test(start_paused = true)]
async fn refresh_lock_reports_whether_a_quorum_still_knows_the_lock() {
    let ls = lockers(3);
    grab(&ls, "u").await;
    let ds = dsync_of(&ls);
    assert!(!refresh_lock(&token(), &ds, "u", "s", 2).await.unwrap(), "all three know it");
    ls[0].forget("u");
    assert!(!refresh_lock(&token(), &ds, "u", "s", 2).await.unwrap(), "two of three still do");
    ls[1].forget("u");
    assert!(refresh_lock(&token(), &ds, "u", "s", 2).await.unwrap(), "only one does: no quorum");
    assert!(refresh_lock(&token(), &ds, "other", "s", 2).await.unwrap(), "an unknown uid is not found anywhere");
}

#[tokio::test(start_paused = true)]
async fn refresh_lock_treats_missing_and_failing_lockers_as_offline() {
    let ls = lockers(3);
    grab(&ls, "u").await;
    let mut test_slots = slots(&ls);
    test_slots[0] = None;
    ls[1].fail("Refresh");
    let ds = dsync_slots(test_slots, DEFAULT_TIMEOUTS);
    assert!(!refresh_lock(&token(), &ds, "u", "s", 2).await.unwrap(), "offline is neither refreshed nor lost");
    assert_eq!(ls[1].calls("Refresh"), 1);
}

#[tokio::test(start_paused = true)]
async fn refresh_calls_are_cut_by_the_refresh_timeout() {
    let ls = lockers(3);
    grab(&ls, "u").await;
    ls.iter().for_each(|locker| locker.set_delay(Duration::from_mins(1)));
    let ds = dsync_of(&ls);
    let started = tokio::time::Instant::now();
    let test_refresh_lock = refresh_lock(&token(), &ds, "u", "s", 2).await;
    assert!(!test_refresh_lock.unwrap(), "timed out calls are offline, not lost");
    assert!(started.elapsed() < Duration::from_secs(10), "bounded by RefreshCall (5 s), took {:?}", started.elapsed());
}

#[tokio::test(start_paused = true)]
async fn refresh_lock_with_a_cancelled_caller_fails_with_context_canceled() {
    let ls = lockers(3);
    grab(&ls, "u").await;
    let ctx = token();
    ctx.cancel();
    let error = refresh_lock(&ctx, &dsync_of(&ls), "u", "s", 2).await.unwrap_err();
    assert!(error.to_string().contains("context canceled"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn refresh_lock_returns_promptly_when_the_caller_cancels_midway() {
    let ls = lockers(3);
    grab(&ls, "u").await;
    ls.iter().for_each(|locker| locker.set_delay(Duration::from_mins(1)));
    let ds = dsync_of(&ls);
    let ctx = token();
    let c2 = ctx.clone();
    tokio::spawn(async move {
        advance(1).await;
        c2.cancel();
    });
    let started = tokio::time::Instant::now();
    // The cancel also aborts the locker calls, so either the cancellation or their "offline" answers win the race.
    let test_refresh_lock = refresh_lock(&ctx, &ds, "u", "s", 2).await;
    assert!(test_refresh_lock.is_err() || !test_refresh_lock.unwrap(), "a cancelled refresh never reports a lost lock");
    assert!(started.elapsed() < Duration::from_secs(3), "returned at the cancel, not at the 5 s call timeout");
}

#[tokio::test(start_paused = true)]
async fn force_unlock_removes_the_uid_from_every_reachable_locker() {
    let ls = lockers(3);
    grab(&ls, "u").await;
    let mut test_slots = slots(&ls);
    test_slots[2] = None;
    ls[1].fail("ForceUnlock");
    force_unlock(&token(), &dsync_slots(test_slots, DEFAULT_TIMEOUTS), "u").await;
    assert_eq!(ls[0].holders("r"), 0, "reachable locker cleaned");
    assert_eq!(ls[1].holders("r"), 1, "a failing locker keeps its entry (it expires on its own)");
    assert_eq!(ls[2].calls("ForceUnlock"), 0, "a missing locker is skipped");
    assert_eq!(ls[0].last_args("ForceUnlock").unwrap().uid, "u");
}
