//! The limits of the lock table of a node: a burst of waiters is refused at once, the bounded wait for a listing reader or writer
//! (what it grants, what it refuses, how many may wait), and the entries a request keeps when only part of what it holds is released.
use crate::local_locker::{is_listing_read_holder, LocalLocker, QueueTicket, LISTING_LOCK_WAIT_LIMIT, LOCK_MUTEX_WAIT_LIMIT};
use s3lite_dsync::LockArgs;
use s3lite_host_ports::HostBed;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const LISTING_SOURCE: &str = "[metacache-server-pool.go:42:(*erasureServerPools).listingRLock()]";

fn locker() -> Arc<LocalLocker> {
    let bed: &'static HostBed = Box::leak(Box::new(HostBed::new()));
    Arc::new(LocalLocker::new(bed.ports(), Box::new(|| "node-1".to_string())))
}

fn args(uid: &str, owner: &str, resources: &[&str]) -> LockArgs {
    LockArgs { uid: uid.to_string(), resources: resources.iter().map(|resource| resource.to_string()).collect(), owner: owner.to_string(), source: String::new(), quorum: None }
}

fn listing(uid: &str, resource: &str) -> LockArgs {
    LockArgs { source: LISTING_SOURCE.to_string(), ..args(uid, "owner", &[resource]) }
}

fn token() -> CancellationToken {
    CancellationToken::new()
}

/// More requests than the limit, queued for the table.
fn burst(locker: &LocalLocker) -> Vec<QueueTicket<'_>> {
    (0..=LOCK_MUTEX_WAIT_LIMIT).map(|_| locker.wait_queue().enter()).collect()
}

#[tokio::test]
async fn a_burst_of_waiters_is_refused_at_once_by_every_kind_of_lock_request() {
    let locker = locker();
    let queued = burst(&locker);
    assert!(locker.wait_queue().is_overloaded());
    assert!(!locker.lock_exclusive(token(), args("w", "owner", &["k"])).await.unwrap());
    assert!(!locker.r_lock(token(), args("r", "owner", &["k"])).await.unwrap());
    drop(queued);
    assert!(!locker.wait_queue().is_overloaded());
    assert!(locker.lock_exclusive(token(), args("w", "owner", &["k"])).await.unwrap(), "nothing was granted to the refused requests");
}

#[tokio::test(start_paused = true)]
async fn a_writer_that_waited_for_a_listing_reader_is_granted_the_lock_when_the_reader_left_and_refused_when_a_burst_came() {
    let locker = locker();
    // the reader leaves while the writer waits
    assert!(locker.r_lock(token(), listing("reader", "k")).await.unwrap());
    let waiting = tokio::spawn({
        let locker = locker.clone();
        async move { locker.lock_exclusive(token(), args("writer", "owner", &["k"])).await.unwrap() }
    });
    tokio::task::yield_now().await;
    assert!(locker.r_unlock(token(), listing("reader", "k")).await.unwrap());
    assert!(waiting.await.unwrap(), "the resource is free after the wait");
    assert!(locker.unlock_exclusive(token(), args("writer", "owner", &["k"])).await.unwrap());

    // a burst of waiters queues up while the writer waits: it is refused even though the reader is gone by then
    assert!(locker.r_lock(token(), listing("reader", "k")).await.unwrap());
    let waiting = tokio::spawn({
        let locker = locker.clone();
        async move { locker.lock_exclusive(token(), args("writer", "owner", &["k"])).await.unwrap() }
    });
    tokio::task::yield_now().await;
    assert!(locker.r_unlock(token(), listing("reader", "k")).await.unwrap());
    let queued = burst(&locker);
    assert!(!waiting.await.unwrap());
    drop(queued);
}

#[tokio::test(start_paused = true)]
async fn a_listing_reader_that_waited_for_a_writer_is_refused_when_a_burst_came_or_when_it_was_cancelled() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("writer", "owner", &["k"])).await.unwrap());
    let waiting = tokio::spawn({
        let locker = locker.clone();
        async move { locker.r_lock(token(), listing("reader", "k")).await.unwrap() }
    });
    tokio::task::yield_now().await;
    let queued = burst(&locker);
    assert!(!waiting.await.unwrap());
    drop(queued);

    let cancelled = token();
    let waiting = tokio::spawn({
        let (locker, cancelled) = (locker.clone(), cancelled.clone());
        async move { locker.r_lock(cancelled, listing("reader", "k")).await }
    });
    tokio::task::yield_now().await;
    cancelled.cancel();
    assert_eq!(waiting.await.unwrap().unwrap_err().to_string(), "context canceled");
    assert_eq!(locker.wait_queue().queued(), 0);
}

#[tokio::test(start_paused = true)]
async fn only_so_many_requests_wait_for_listing_readers_and_for_writers_and_the_rest_are_refused_at_once() {
    // writers behind a listing reader
    let locker = locker();
    assert!(locker.r_lock(token(), listing("reader", "k")).await.unwrap());
    let mut waiting = Vec::new();
    for number in 0..LISTING_LOCK_WAIT_LIMIT {
        let locker = locker.clone();
        waiting.push(tokio::spawn(async move { locker.lock_exclusive(token(), args(&format!("w{number}"), "owner", &["k"])).await.unwrap() }));
    }
    while locker.mutex.lock().listing_waiters < LISTING_LOCK_WAIT_LIMIT {
        tokio::task::yield_now().await;
    }
    let refused_at_once = tokio::time::timeout(Duration::ZERO, locker.lock_exclusive(token(), args("one-too-many", "owner", &["k"]))).await;
    assert!(!refused_at_once.expect("no wait").unwrap(), "the waiting places are taken");
    for handle in waiting {
        assert!(!handle.await.unwrap(), "the reader stayed");
    }

    // listing readers behind a writer
    let locker = self::locker();
    assert!(locker.lock_exclusive(token(), args("writer", "owner", &["k"])).await.unwrap());
    let mut waiting = Vec::new();
    for number in 0..LISTING_LOCK_WAIT_LIMIT {
        let locker = locker.clone();
        waiting.push(tokio::spawn(async move { locker.r_lock(token(), listing(&format!("r{number}"), "k")).await.unwrap() }));
    }
    while locker.mutex.lock().listing_waiters < LISTING_LOCK_WAIT_LIMIT {
        tokio::task::yield_now().await;
    }
    let refused_at_once = tokio::time::timeout(Duration::ZERO, locker.r_lock(token(), listing("one-too-many", "k"))).await;
    assert!(!refused_at_once.expect("no wait").unwrap());
    for handle in waiting {
        assert!(!handle.await.unwrap());
    }
}

#[tokio::test]
async fn a_lock_is_released_by_its_owner_and_a_request_that_names_no_owner_is_matched_by_its_id() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", "alice", &["k"])).await.unwrap());
    assert!(!locker.unlock_exclusive(token(), args("a", "bob", &["k"])).await.unwrap(), "another owner of the same request id cannot release it");
    assert!(locker.unlock_exclusive(token(), args("a", "", &["k"])).await.unwrap(), "a request that names no owner is matched by its id");
}

#[tokio::test]
async fn a_request_that_releases_one_of_its_resources_keeps_the_others_and_a_forced_unlock_of_it_leaves_the_other_holders() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", "owner", &["one", "two"])).await.unwrap());
    assert!(locker.unlock_exclusive(token(), args("a", "owner", &["one"])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("b", "owner", &["two"])).await.unwrap(), "the other resource is still held");
    assert!(locker.unlock_exclusive(token(), args("a", "owner", &["two"])).await.unwrap());

    // two readers of a resource: forcing the unlock of one request leaves the other reader
    assert!(locker.r_lock(token(), args("r1", "owner", &["shared"])).await.unwrap());
    assert!(locker.r_lock(token(), args("r2", "owner", &["shared"])).await.unwrap());
    assert!(locker.force_unlock(token(), args("r1", "owner", &[])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("w", "owner", &["shared"])).await.unwrap(), "the second reader still holds it");
    assert!(locker.r_unlock(token(), args("r2", "owner", &["shared"])).await.unwrap());
}

#[test]
fn a_source_that_is_long_enough_but_is_not_the_listing_of_the_pool_is_no_listing_reader() {
    let holder = |source: &str| crate::local_locker::LockRequesterInfo { source: source.to_string(), ..Default::default() };
    assert!(!is_listing_read_holder(&holder(&"x".repeat(200))), "it does not start with the prefix");
    let wrong_end = format!("[metacache-server-pool.go:42:{}", "y".repeat(80));
    assert!(!is_listing_read_holder(&holder(&wrong_end)), "it does not end with the suffix");
}
