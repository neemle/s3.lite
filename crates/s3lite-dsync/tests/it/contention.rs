//! Contention: mutual exclusion under many writers, lock timeouts, cancellation and late grants.
use crate::common::{advance, dsync_of, lockers, mutex, settle, token, within};
use s3lite_dsync::{Dsync, LockOwner, NetLocker, Options, locker};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

struct Probe {
    inside: AtomicUsize,
    max_inside: AtomicUsize,
    done: AtomicUsize,
}

async fn writer(ds: Arc<Dsync>, id: usize, probe: Arc<Probe>) {
    let dm = mutex(&ds, &["shared"]);
    dm.lock_exclusive(&format!("writer-{id}"), "contention").await;
    let now = probe.inside.fetch_add(1, Ordering::SeqCst) + 1;
    probe.max_inside.fetch_max(now, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(100)).await;
    probe.inside.fetch_sub(1, Ordering::SeqCst);
    dm.unlock_exclusive(token());
    probe.done.fetch_add(1, Ordering::SeqCst);
}

#[tokio::test(start_paused = true)]
async fn writers_exclude_each_other_and_all_get_their_turn() {
    let ls = lockers(5);
    let ds = dsync_of(&ls);
    let probe = Arc::new(Probe { inside: AtomicUsize::new(0), max_inside: AtomicUsize::new(0), done: AtomicUsize::new(0) });
    let tasks: Vec<_> = (0..6).map(|i| tokio::spawn(writer(ds.clone(), i, probe.clone()))).collect();
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(probe.done.load(Ordering::SeqCst), 6, "every writer finished");
    assert_eq!(probe.max_inside.load(Ordering::SeqCst), 1, "never two writers inside");
    settle().await;
    assert!(ls.iter().all(|locker| locker.holders("shared") == 0), "all entries were released");
}

#[tokio::test(start_paused = true)]
async fn get_lock_gives_up_when_its_timeout_elapses_and_leaves_no_partial_grants() {
    let ls = lockers(3);
    let ds = dsync_of(&ls);
    let holder = mutex(&ds, &["k"]);
    assert!(holder.get_lock(token(), None, LockOwner { id: "holder", source: "s" }, within(300)).await);
    let started = Instant::now();
    let waiter = mutex(&ds, &["k"]);
    let opts = Options { timeout: Duration::from_millis(500), retry_interval: Duration::from_millis(100) };
    assert!(!waiter.get_lock(token(), None, LockOwner { id: "waiter", source: "s" }, opts).await);
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(500) && took < Duration::from_secs(2), "took {took:?}");
    settle().await;
    assert!(ls.iter().all(|locker| locker.holder_uids("k") == vec!["holder".to_string()]), "only the holder is registered");
}

#[tokio::test(start_paused = true)]
async fn the_default_retry_interval_uses_the_randomised_backoff() {
    let ls = lockers(3);
    let ds = dsync_of(&ls);
    let holder = mutex(&ds, &["k"]);
    assert!(holder.get_lock(token(), None, LockOwner { id: "holder", source: "s" }, within(300)).await);
    let waiter = mutex(&ds, &["k"]);
    let opts = Options { timeout: Duration::from_secs(2), retry_interval: Duration::ZERO };
    assert!(!waiter.get_lock(token(), None, LockOwner { id: "waiter", source: "s" }, opts).await);
    let attempts = ls[0].calls("Lock") - 1;
    assert!((3..=60).contains(&attempts), "backed off between attempts, saw {attempts}");
}

#[tokio::test(start_paused = true)]
async fn cancelling_the_context_aborts_the_wait() {
    let ls = lockers(3);
    let ds = dsync_of(&ls);
    let holder = mutex(&ds, &["k"]);
    assert!(holder.get_lock(token(), None, LockOwner { id: "holder", source: "s" }, within(300)).await);
    let ctx = token();
    let c2 = ctx.clone();
    tokio::spawn(async move {
        advance(1).await;
        c2.cancel();
    });
    let started = Instant::now();
    let waiter = mutex(&ds, &["k"]);
    let opts = Options { timeout: Duration::from_hours(1), retry_interval: Duration::from_millis(100) };
    assert!(!waiter.get_lock(ctx, None, LockOwner { id: "waiter", source: "s" }, opts).await);
    assert!(started.elapsed() < Duration::from_secs(5), "returned right after the cancel");
}

#[tokio::test(start_paused = true)]
async fn an_already_cancelled_context_never_calls_a_locker() {
    let ls = lockers(3);
    let ctx = token();
    ctx.cancel();
    let dm = mutex(&dsync_of(&ls), &["k"]);
    assert!(!dm.get_lock(ctx, None, LockOwner { id: "u", source: "s" }, within(300)).await);
    assert!(ls.iter().all(|locker| locker.calls("Lock") == 0));
}

#[tokio::test(start_paused = true)]
async fn a_slow_locker_is_outvoted_and_its_late_grant_is_released() {
    let ls = lockers(3);
    ls[0].set_delay(Duration::from_secs(3)); // slower than the 1 s acquire timeout
    let dm = mutex(&dsync_of(&ls), &["k"]);
    let started = Instant::now();
    assert!(dm.get_lock(token(), None, LockOwner { id: "u", source: "s" }, within(5000)).await, "two prompt grants are a quorum");
    assert!(started.elapsed() < Duration::from_secs(2), "decided at the acquire timeout, not after 3 s");
    assert_eq!(ls[0].holders("k"), 0, "the slow locker has not answered yet");
    ls[0].set_delay(Duration::ZERO); // the call in flight keeps its 3 s, the release does not wait
    advance(5).await;
    assert_eq!(ls[0].holders("k"), 0, "its late grant was handed back");
    assert_eq!(ls[0].calls("Unlock"), 1);
    assert_eq!(ls[1].holders("k") + ls[2].holders("k"), 2);
}

#[tokio::test(start_paused = true)]
async fn lockers_that_answer_after_the_acquire_timeout_do_not_leave_grants_behind() {
    let ls = lockers(3);
    ls.iter().for_each(|locker| locker.set_delay(Duration::from_secs(3)));
    let dm = mutex(&dsync_of(&ls), &["k"]);
    let opts = Options { timeout: Duration::from_millis(1500), retry_interval: Duration::from_secs(10) };
    assert!(!dm.get_lock(token(), None, LockOwner { id: "u", source: "s" }, opts).await, "no locker answered within the acquire timeout");
    advance(20).await; // the drain releases the late grants one after the other, 3 s per call
    assert!(ls.iter().all(|locker| locker.holders("k") == 0), "every late grant was released");
    assert!(ls.iter().all(|locker| locker.calls("Unlock") == 1));
}
