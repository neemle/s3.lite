//! Entries that are not refreshed expire at the locker; a stale owner must not disturb the new holder.
use crate::common::*;
use s3lite_dsync::LockOwner;
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn an_unrefreshed_lock_expires_and_can_be_taken_over() {
    let ls = lockers_ttl(3, Duration::from_secs(15));
    let ds = dsync_of(&ls);
    let a = mutex(&ds, &["r"]);
    assert!(a.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls.iter().for_each(|l| l.fail("Refresh")); // the owner is partitioned from the lockers' maintenance
    let b = mutex(&ds, &["r"]);
    assert!(!b.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "a is still within its ttl");
    advance(20).await;
    assert!(b.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "a's entries expired");
    assert_eq!(ls[0].holder_uids("r"), vec!["b".to_string()]);
}

#[tokio::test(start_paused = true)]
async fn a_stale_owner_unlocking_does_not_release_the_new_holder() {
    let ls = lockers_ttl(3, Duration::from_secs(15));
    let ds = dsync_of(&ls);
    let a = mutex(&ds, &["r"]);
    assert!(a.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls.iter().for_each(|l| l.fail("Refresh"));
    advance(20).await;
    let b = mutex(&ds, &["r"]);
    assert!(b.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await);
    a.unlock_exclusive(token());
    settle().await;
    let holders: Vec<_> = ls.iter().map(|l| l.holder_uids("r")).collect();
    assert!(holders.iter().filter(|h| **h == vec!["b".to_string()]).count() >= 2, "b keeps its quorum: {holders:?}");
    assert!(holders.iter().all(|h| !h.contains(&"a".to_string())));
}

#[tokio::test(start_paused = true)]
async fn read_locks_expire_like_write_locks() {
    let ls = lockers_ttl(3, Duration::from_secs(15));
    let ds = dsync_of(&ls);
    let reader = mutex(&ds, &["r"]);
    assert!(reader.get_r_lock(token(), None, LockOwner { id: "rd", source: "s" }, within(300)).await);
    ls.iter().for_each(|l| l.fail("Refresh"));
    let writer = mutex(&ds, &["r"]);
    assert!(!writer.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await);
    advance(20).await;
    assert!(writer.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await);
}
