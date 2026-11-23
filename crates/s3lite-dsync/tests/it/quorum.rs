//! Quorum arithmetic: how many lockers must grant a write / read lock for `n` configured lockers.
use crate::common::{MemLocker, advance, dsync_of, dsync_slots, locker, lockers, mutex, settle, slots, token, within};
use s3lite_dsync::{DEFAULT_TIMEOUTS, LockOwner, NetLocker};
use s3lite_testkit::catch_panic;
use std::sync::Arc;

/// Builds `n` lockers of which only the first `online` answer `op`; returns whether `GetLock`/`GetRLock` succeeded.
async fn attempt(n: usize, online: usize, read: bool) -> (bool, Vec<Arc<MemLocker>>) {
    let ls = lockers(n);
    for locker in ls.iter().skip(online) {
        locker.fail(if read { "RLock" } else { "Lock" });
    }
    let dm = mutex(&dsync_of(&ls), &["bucket/object"]);
    let got = if read {
        dm.get_r_lock(token(), None, LockOwner { id: "uid-1", source: "quorum" }, within(300)).await
    } else {
        dm.get_lock(token(), None, LockOwner { id: "uid-1", source: "quorum" }, within(300)).await
    };
    settle().await;
    (got, ls)
}

fn held(ls: &[Arc<MemLocker>]) -> usize {
    ls.iter().filter(|locker| locker.holders("bucket/object") > 0).count()
}

#[tokio::test(start_paused = true)]
async fn write_lock_needs_a_majority_and_one_more_when_the_split_is_even() {
    // n -> required write quorum: 1 -> 1, 2 -> 2 (even split needs +1), 3 -> 2, 4 -> 3, 5 -> 3, 6 -> 4
    for (n, quorum) in [(1, 1), (2, 2), (3, 2), (4, 3), (5, 3), (6, 4)] {
        let (ok, ls) = attempt(n, quorum, false).await;
        assert!(ok, "n={n}: {quorum} grants must be enough for a write lock");
        assert_eq!(held(&ls), quorum, "n={n}: exactly the answering lockers hold the lock");
        let (ok, ls) = attempt(n, quorum - 1, false).await;
        assert!(!ok, "n={n}: {} grants must not be enough for a write lock", quorum - 1);
        assert_eq!(held(&ls), 0, "n={n}: a failed attempt must not leave partial grants behind");
    }
}

#[tokio::test(start_paused = true)]
async fn read_lock_needs_a_plain_majority() {
    // n -> required read quorum: 1 -> 1, 2 -> 1, 3 -> 2, 4 -> 2, 5 -> 3, 6 -> 3
    for (n, quorum) in [(1, 1), (2, 1), (3, 2), (4, 2), (5, 3), (6, 3)] {
        let (ok, ls) = attempt(n, quorum, true).await;
        assert!(ok, "n={n}: {quorum} grants must be enough for a read lock");
        assert_eq!(held(&ls), quorum);
        let (ok, ls) = attempt(n, quorum - 1, true).await;
        assert!(!ok, "n={n}: {} grants must not be enough for a read lock", quorum - 1);
        assert_eq!(held(&ls), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn missing_lockers_count_as_failures() {
    let ls = lockers(3);
    let mut test_slots = slots(&ls);
    test_slots[2] = None;
    let dm = mutex(&dsync_slots(test_slots.clone(), DEFAULT_TIMEOUTS), &["r"]);
    assert!(dm.get_lock(token(), None, LockOwner { id: "u1", source: "src" }, within(300)).await, "two of three lockers are enough");
    dm.unlock_exclusive(token());
    settle().await;
    test_slots[1] = None;
    let dm = mutex(&dsync_slots(test_slots, DEFAULT_TIMEOUTS), &["r"]);
    assert!(!dm.get_lock(token(), None, LockOwner { id: "u2", source: "src" }, within(300)).await, "one of three lockers is not");
    settle().await;
    assert_eq!(ls[0].holders("r"), 0, "the lone grant was released");
}

#[tokio::test(start_paused = true)]
async fn an_empty_cluster_grants_nothing_for_writes() {
    let dm = mutex(&dsync_slots(vec![], DEFAULT_TIMEOUTS), &["r"]);
    assert!(!dm.get_lock(token(), None, LockOwner { id: "u", source: "src" }, within(200)).await);
    assert!(dm.get_r_lock(token(), None, LockOwner { id: "u", source: "src" }, within(200)).await, "read quorum of zero lockers is zero");
    let unlock = catch_panic(|| dm.r_unlock(token()));
    assert!(unlock.is_err(), "no locker recorded a grant, so RUnlock is a run-time error");
}

#[tokio::test(start_paused = true)]
async fn the_request_carries_owner_source_uid_resources_and_quorum() {
    let ls = lockers(4);
    let dm = mutex(&dsync_of(&ls), &["zeta", "alpha"]);
    assert_eq!(dm.names, vec!["alpha".to_string(), "zeta".to_string()], "names are sorted");
    assert!(dm.get_lock(token(), None, LockOwner { id: "uid-7", source: "caller.rs:12" }, within(300)).await);
    let last_args = ls[0].last_args("Lock").expect("the locker saw a Lock call");
    assert_eq!(last_args.uid, "uid-7");
    assert_eq!(last_args.owner, "owner-1");
    assert_eq!(last_args.source, "caller.rs:12");
    assert_eq!(last_args.resources, vec!["alpha".to_string(), "zeta".to_string()]);
    assert_eq!(last_args.quorum, Some(3), "4 lockers: write quorum is majority + 1");
    dm.unlock_exclusive(token());
    settle().await;
    let drw_mutex = mutex(&dsync_of(&ls), &["alpha"]);
    assert!(drw_mutex.get_r_lock(token(), None, LockOwner { id: "uid-8", source: "src" }, within(300)).await);
    assert_eq!(ls[0].last_args("RLock").unwrap().quorum, Some(2), "4 lockers: read quorum is half");
}

#[tokio::test(start_paused = true)]
async fn readers_share_and_exclude_writers() {
    let ls = lockers(3);
    let ds = dsync_of(&ls);
    let (r1, r2, w) = (mutex(&ds, &["x"]), mutex(&ds, &["x"]), mutex(&ds, &["x"]));
    assert!(r1.get_r_lock(token(), None, LockOwner { id: "r1", source: "s" }, within(300)).await);
    assert!(r2.get_r_lock(token(), None, LockOwner { id: "r2", source: "s" }, within(300)).await, "a second reader is admitted");
    assert!(!w.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await, "a writer waits for the readers");
    r1.r_unlock(token());
    settle().await;
    assert!(!w.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await, "one reader is still in");
    r2.r_unlock(token());
    settle().await;
    assert!(w.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await, "no readers left");
    assert!(!r1.get_r_lock(token(), None, LockOwner { id: "r1", source: "s" }, within(300)).await, "a writer excludes readers");
    w.unlock_exclusive(token());
}

#[tokio::test(start_paused = true)]
async fn overlapping_resource_sets_conflict_disjoint_ones_do_not() {
    let ls = lockers(3);
    let ds = dsync_of(&ls);
    let (ab, bc, de) = (mutex(&ds, &["a", "b"]), mutex(&ds, &["b", "c"]), mutex(&ds, &["d", "e"]));
    assert!(ab.get_lock(token(), None, LockOwner { id: "ab", source: "s" }, within(300)).await);
    assert!(!bc.get_lock(token(), None, LockOwner { id: "bc", source: "s" }, within(300)).await, "b is shared");
    assert!(de.get_lock(token(), None, LockOwner { id: "de", source: "s" }, within(300)).await, "disjoint names are independent");
    settle().await;
    assert_eq!(ls[0].holders("c"), 0, "the failed attempt did not keep a partial grant on c");
}

#[tokio::test(start_paused = true)]
async fn blocking_lock_and_rlock_wait_for_the_holder() {
    let ls = lockers(3);
    let ds = dsync_of(&ls);
    let first = mutex(&ds, &["k"]);
    first.lock_exclusive("first", "s").await;
    let second = Arc::new(mutex(&ds, &["k"]));
    let s2 = second.clone();
    let waiter = tokio::spawn(async move { s2.lock_exclusive("second", "s").await });
    advance(5).await;
    assert!(!waiter.is_finished(), "Lock blocks while the first holder is in");
    first.unlock_exclusive(token());
    waiter.await.unwrap();
    let second_holders = ls.iter().filter(|locker| locker.holder_uids("k") == vec!["second".to_string()]).count();
    assert!(second_holders >= 2, "the waiter holds a quorum once the first holder released");
    assert!(ls.iter().all(|locker| !locker.holder_uids("k").contains(&"first".to_string())));
    let reader = Arc::new(mutex(&ds, &["k"]));
    let r2 = reader.clone();
    let rw = tokio::spawn(async move { r2.r_lock("reader", "s").await });
    advance(5).await;
    assert!(!rw.is_finished(), "RLock blocks while a writer is in");
    second.unlock_exclusive(token());
    rw.await.unwrap();
    reader.r_unlock(token());
    settle().await;
    assert!(ls.iter().all(|locker| locker.holders("k") == 0));
}
