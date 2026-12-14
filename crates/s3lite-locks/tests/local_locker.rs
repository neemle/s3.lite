//! The lock table of a node through its public calls and through the locker port: who is granted, who is refused, who may
//! release, and what a request that cannot be served is told.
mod common;

use common::{args, cancelled_token, locker, token};
use s3lite_dsync::NetLocker;
use s3lite_locks::{LocalLocker, QueueTicket, LOCK_MUTEX_WAIT_LIMIT};
use s3lite_types::reloc::misc::MAX_DELETE_LIST;

/// Fills the queue of the table past its limit; the requests stay queued while the tickets live.
fn overload(locker: &LocalLocker) -> Vec<QueueTicket<'_>> {
    (0..=LOCK_MUTEX_WAIT_LIMIT).map(|_| locker.wait_queue().enter()).collect()
}

fn too_many_resources() -> Vec<String> {
    (0..=MAX_DELETE_LIST).map(|number| format!("resource-{number}")).collect()
}

#[tokio::test]
async fn a_write_lock_refuses_everybody_else_until_its_own_request_releases_it() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["bucket/key"])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("b", &["bucket/key"])).await.unwrap());
    assert!(!locker.r_lock(token(), args("c", &["bucket/key"])).await.unwrap());
    assert!(!locker.unlock_exclusive(token(), args("b", &["bucket/key"])).await.unwrap());
    assert!(locker.unlock_exclusive(token(), args("a", &["bucket/key"])).await.unwrap());
    assert!(!locker.unlock_exclusive(token(), args("a", &["bucket/key"])).await.unwrap(), "released once");
    assert!(locker.dup_lock_map().is_empty());
}

#[tokio::test]
async fn an_unlock_that_names_another_owner_releases_nothing() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["key"])).await.unwrap());
    let mut other = args("a", &["key"]);
    other.owner = "somebody-else".to_string();
    assert!(!locker.unlock_exclusive(token(), other).await.unwrap());
    let mut anyone = args("a", &["key"]);
    anyone.owner = String::new();
    assert!(locker.unlock_exclusive(token(), anyone).await.unwrap(), "an empty owner matches the uid alone");
}

#[tokio::test]
async fn several_resources_are_locked_together_or_not_at_all() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["one", "one", "two"])).await.unwrap());
    let map = locker.dup_lock_map();
    assert_eq!(map.len(), 2);
    assert!(map["one"][0].group && map["one"][0].writer && map["one"][0].quorum == 1);
    assert!(!locker.lock_exclusive(token(), args("b", &["three", "two"])).await.unwrap());
    assert!(!locker.dup_lock_map().contains_key("three"), "a refused request takes nothing");
}

#[tokio::test]
async fn readers_share_a_resource_and_keep_writers_out() {
    let locker = locker();
    assert!(locker.r_lock(token(), args("a", &["key"])).await.unwrap());
    assert!(locker.r_lock(token(), args("b", &["key"])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("c", &["key"])).await.unwrap());
    let refused = locker.unlock_exclusive(token(), args("a", &["key"])).await.unwrap_err();
    assert_eq!(refused.to_string(), "unlock attempted on a read locked entity: key");
    assert!(locker.r_unlock(token(), args("a", &["key"])).await.unwrap());
    assert_eq!(locker.dup_lock_map()["key"].len(), 1);
    assert!(locker.r_unlock(token(), args("b", &["key"])).await.unwrap());
    assert!(locker.r_unlock(token(), args("b", &["key"])).await.unwrap(), "nothing held is not a failure");
}

#[tokio::test]
async fn a_read_unlock_cannot_release_a_write_lock() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["key"])).await.unwrap());
    let refused = locker.r_unlock(token(), args("a", &["key"])).await.unwrap_err();
    assert_eq!(refused.to_string(), "RUnlock attempted on a write locked entity: key");
}

#[tokio::test]
async fn requests_naming_the_wrong_number_of_resources_are_errors() {
    let locker = locker();
    let mut many = args("a", &[]);
    many.resources = too_many_resources();
    let lock = locker.lock_exclusive(token(), many.clone()).await.unwrap_err();
    assert!(lock.to_string().starts_with("internal error: localLocker.Lock called with more than"));
    let unlock = locker.unlock_exclusive(token(), many).await.unwrap_err();
    assert!(unlock.to_string().starts_with("internal error: localLocker.Unlock called with more than"));
    let read = locker.r_lock(token(), args("a", &["one", "two"])).await.unwrap_err();
    assert_eq!(read.to_string(), "internal error: localLocker.RLock called with more than one resource");
    let release = locker.r_unlock(token(), args("a", &[])).await.unwrap_err();
    assert_eq!(release.to_string(), "internal error: localLocker.RUnlock called with 0 resources, want one");
}

#[tokio::test]
async fn an_overloaded_table_refuses_new_locks_at_once() {
    let locker = locker();
    let tickets = overload(&locker);
    assert!(!locker.lock_exclusive(token(), args("a", &["key"])).await.unwrap());
    assert!(!locker.r_lock(token(), args("a", &["key"])).await.unwrap());
    drop(tickets);
    assert_eq!(locker.wait_queue().queued(), 0);
    assert!(locker.lock_exclusive(token(), args("a", &["key"])).await.unwrap());
}

#[tokio::test]
async fn a_cancelled_request_gets_an_error_and_takes_nothing() {
    let locker = locker();
    let calls = [
        locker.lock_exclusive(cancelled_token(), args("a", &["key"])).await,
        locker.r_lock(cancelled_token(), args("a", &["key"])).await,
        locker.refresh(cancelled_token(), args("a", &["key"])).await,
        locker.force_unlock(cancelled_token(), args("a", &["key"])).await,
    ];
    for call in calls {
        assert_eq!(call.unwrap_err().to_string(), "context canceled");
    }
    assert!(locker.dup_lock_map().is_empty());
}

#[tokio::test]
async fn a_forced_unlock_frees_by_resource_or_by_request() {
    let locker = locker();
    assert!(locker.r_lock(token(), args("a", &["shared"])).await.unwrap());
    assert!(locker.r_lock(token(), args("b", &["shared"])).await.unwrap());
    assert!(locker.lock_exclusive(token(), args("c", &["own"])).await.unwrap());
    assert!(locker.force_unlock(token(), args("a", &[])).await.unwrap());
    assert_eq!(locker.dup_lock_map()["shared"][0].uid, "b", "the other reader stays");
    assert!(!locker.force_unlock(token(), args("a", &[])).await.unwrap(), "the uid holds nothing anymore");
    assert!(locker.force_unlock(token(), args("", &["shared", "own", "absent"])).await.unwrap());
    assert!(locker.dup_lock_map().is_empty());
    assert!(!locker.refresh(token(), args("b", &[])).await.unwrap());
}

#[tokio::test]
async fn the_locker_port_reaches_the_same_table() {
    let local = locker();
    let port: &dyn NetLocker = &local;
    assert!(port.is_online() && port.is_local());
    assert_eq!(port.string(), "node-1:9000");
    assert!(port.lock_exclusive(token(), args("a", &["key"])).await.unwrap());
    assert!(port.refresh(token(), args("a", &[])).await.unwrap());
    assert!(port.unlock_exclusive(token(), args("a", &["key"])).await.unwrap());
    assert!(port.r_lock(token(), args("b", &["key"])).await.unwrap());
    assert!(port.r_unlock(token(), args("b", &["key"])).await.unwrap());
    assert!(port.r_lock(token(), args("c", &["key"])).await.unwrap());
    assert!(port.force_unlock(token(), args("c", &[])).await.unwrap());
    assert!(local.dup_lock_map().is_empty());
    port.close().unwrap();
}
