//! Entries that are not refreshed expire at the locker; a stale owner must not disturb the new holder.
use crate::common::{advance, dsync_of, lockers_ttl, mutex, settle, token, within};
use s3lite_dsync::{NetLocker, locker};
use s3lite_dsync::LockOwner;
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn an_unrefreshed_lock_expires_and_can_be_taken_over() {
    let ls = lockers_ttl(3, Duration::from_secs(15));
    let ds = dsync_of(&ls);
    let drw_mutex = mutex(&ds, &["r"]);
    assert!(drw_mutex.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls.iter().for_each(|locker| locker.fail("Refresh")); // the owner is partitioned from the lockers' maintenance
    let rival_mutex = mutex(&ds, &["r"]);
    assert!(!rival_mutex.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "a is still within its ttl");
    advance(20).await;
    assert!(rival_mutex.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await, "a's entries expired");
    assert_eq!(ls[0].holder_uids("r"), vec!["b".to_string()]);
}

#[tokio::test(start_paused = true)]
async fn a_stale_owner_unlocking_does_not_release_the_new_holder() {
    let ls = lockers_ttl(3, Duration::from_secs(15));
    let ds = dsync_of(&ls);
    let drw_mutex = mutex(&ds, &["r"]);
    assert!(drw_mutex.get_lock(token(), None, LockOwner { id: "a", source: "s" }, within(300)).await);
    ls.iter().for_each(|locker| locker.fail("Refresh"));
    advance(20).await;
    let rival_mutex = mutex(&ds, &["r"]);
    assert!(rival_mutex.get_lock(token(), None, LockOwner { id: "b", source: "s" }, within(300)).await);
    drw_mutex.unlock_exclusive(token());
    settle().await;
    let holders: Vec<_> = ls.iter().map(|locker| locker.holder_uids("r")).collect();
    assert!(holders.iter().filter(|locker_holders| **locker_holders == vec!["b".to_string()]).count() >= 2, "b keeps its quorum: {holders:?}");
    assert!(holders.iter().all(|locker_holders| !locker_holders.contains(&"a".to_string())));
}

#[tokio::test(start_paused = true)]
async fn read_locks_expire_like_write_locks() {
    let ls = lockers_ttl(3, Duration::from_secs(15));
    let ds = dsync_of(&ls);
    let reader = mutex(&ds, &["r"]);
    assert!(reader.get_r_lock(token(), None, LockOwner { id: "rd", source: "s" }, within(300)).await);
    ls.iter().for_each(|locker| locker.fail("Refresh"));
    let writer = mutex(&ds, &["r"]);
    assert!(!writer.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await);
    advance(20).await;
    assert!(writer.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await);
}
