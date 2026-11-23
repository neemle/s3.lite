use s3lite_services::cmd::*;
use s3lite_services::internal::dsync::{LockArgs, NetLocker};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::local_locker::lock_resource::{args, listing_args, listing_source, locker, read_lock, token, write_lock};

#[tokio::test]
async fn the_net_locker_view_answers_like_the_locker_itself() {
    let locker: Box<dyn NetLocker> = Box::new(super::locker());
    assert!(locker.lock_exclusive(token(), args("writer", &["a"])).await.unwrap());
    assert!(!locker.r_lock(token(), args("reader", &["a"])).await.unwrap());
    assert!(locker.refresh(token(), args("writer", &[])).await.unwrap());
    assert!(locker.unlock_exclusive(token(), args("writer", &["a"])).await.unwrap());
    assert!(locker.r_lock(token(), args("reader", &["a"])).await.unwrap());
    assert!(locker.r_unlock(token(), args("reader", &["a"])).await.unwrap());
    assert!(locker.lock_exclusive(token(), args("writer", &["a"])).await.unwrap());
    assert!(locker.force_unlock(token(), args("writer", &[])).await.unwrap());
}

/// Entries of the wait queue: a request that finds more than the limit queued is refused at once.
fn fill_queue(locker: &LocalLocker) -> Vec<QueueTicket<'_>> {
    (0..=1000).map(|_| locker.wait_queue().enter()).collect()
}

#[tokio::test]
async fn requests_are_refused_while_the_lock_queue_is_over_its_limit() {
    let locker = locker();
    let tickets = fill_queue(&locker);
    assert!(locker.wait_queue().is_overloaded());
    assert_eq!(locker.stats().lock_queue, 1001);
    assert!(!write_lock(&locker, "writer", &["a"]).await);
    assert!(!read_lock(&locker, "reader", "a").await);
    drop(tickets);
    assert_eq!(locker.wait_queue().queued(), 0);
    assert!(write_lock(&locker, "writer", &["a"]).await, "the queue is short again");
}

#[tokio::test]
async fn a_queue_at_its_limit_still_serves() {
    let locker = locker();
    let tickets: Vec<_> = (0..1000).map(|_| locker.wait_queue().enter()).collect();
    assert!(!locker.wait_queue().is_overloaded());
    assert!(write_lock(&locker, "writer", &["a"]).await);
    drop(tickets);
}

#[tokio::test]
async fn a_writer_waits_once_for_a_listing_read_that_ends_meanwhile() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "bucket/object", "412")).await.unwrap());
    let waiting = locker.lock_exclusive(token(), args("writer", &["bucket/object"]));
    let release = async { locker.r_unlock(token(), args("listing", &["bucket/object"])).await.unwrap() };
    let (granted, released) = tokio::join!(waiting, release);
    assert!(released);
    assert!(granted.unwrap(), "the listing finished within the wait");
    assert!(locker.dup_lock_map()["bucket/object"][0].writer);
}

#[tokio::test]
async fn a_writer_is_refused_when_the_listing_read_outlasts_the_wait() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "bucket/object", "412")).await.unwrap());
    assert!(!write_lock(&locker, "writer", &["bucket/object"]).await);
    assert_eq!(locker.dup_lock_map()["bucket/object"].len(), 1, "the listing read keeps its lock");
}

#[tokio::test]
async fn a_writer_does_not_wait_for_reads_that_are_not_listing_recovery() {
    let locker = locker();
    let sources = [
        ("ordinary", "test".to_string()),
        ("no line", listing_source("")),
        ("leading zero", listing_source("0412")),
        ("not a number", listing_source("41x")),
        ("another function", "[metacache-server-pool.go:412:(*erasureServerPools).listingRLocx()]".to_string()),
    ];
    for (index, (what, source)) in sources.into_iter().enumerate() {
        let resource = format!("bucket/object-{index}");
        let reader = LockArgs { source, ..args("reader", &[&resource]) };
        assert!(locker.r_lock(token(), reader).await.unwrap());
        let waiting = locker.lock_exclusive(token(), args("writer", &[&resource]));
        let release = async { locker.r_unlock(token(), args("reader", &[&resource])).await.unwrap() };
        let (granted, _) = tokio::join!(waiting, release);
        assert!(!granted.unwrap(), "{what}: refused at once, the release came too late");
    }
}

#[tokio::test]
async fn a_writer_does_not_wait_for_a_mix_of_a_listing_read_and_another_read() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "r", "9")).await.unwrap());
    assert!(read_lock(&locker, "ordinary", "r").await);
    let waiting = locker.lock_exclusive(token(), args("writer", &["r"]));
    let release = async {
        locker.r_unlock(token(), args("listing", &["r"])).await.unwrap();
        locker.r_unlock(token(), args("ordinary", &["r"])).await.unwrap();
    };
    let (granted, ()) = tokio::join!(waiting, release);
    assert!(!granted.unwrap());
}

#[tokio::test]
async fn only_a_single_resource_writer_waits_for_a_listing_read() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "a", "7")).await.unwrap());
    let waiting = locker.lock_exclusive(token(), args("writer", &["a", "b"]));
    let release = async { locker.r_unlock(token(), args("listing", &["a"])).await.unwrap() };
    let (granted, _) = tokio::join!(waiting, release);
    assert!(!granted.unwrap(), "a group lock is refused at once");
}

#[tokio::test]
async fn a_listing_read_waits_once_for_the_writer_that_blocks_it() {
    let locker = locker();
    assert!(write_lock(&locker, "writer", &["bucket/object"]).await);
    let waiting = locker.r_lock(token(), listing_args("listing", "bucket/object", "412"));
    let release = async { locker.unlock_exclusive(token(), args("writer", &["bucket/object"])).await.unwrap() };
    let (granted, released) = tokio::join!(waiting, release);
    assert!(released);
    assert!(granted.unwrap(), "the writer finished within the wait");
}

#[tokio::test]
async fn a_listing_read_is_refused_when_the_writer_outlasts_the_wait() {
    let locker = locker();
    assert!(write_lock(&locker, "writer", &["bucket/object"]).await);
    assert!(!locker.r_lock(token(), listing_args("listing", "bucket/object", "412")).await.unwrap());
    assert!(!read_lock(&locker, "ordinary", "bucket/object").await, "an ordinary reader is refused without waiting");
}

#[tokio::test]
async fn a_waiting_request_ends_with_an_error_when_it_is_canceled() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "a", "7")).await.unwrap());
    let canceled = token();
    let waiting_writer = locker.lock_exclusive(canceled.clone(), args("writer", &["a"]));
    let cancel = async { canceled.cancel() };
    let (outcome, ()) = tokio::join!(waiting_writer, cancel);
    assert!(outcome.unwrap_err().to_string().contains("context canceled"));

    let other = locker_with_writer("b").await;
    let canceled = token();
    let waiting_reader = other.r_lock(canceled.clone(), listing_args("listing", "b", "7"));
    let cancel = async { canceled.cancel() };
    let (outcome, ()) = tokio::join!(waiting_reader, cancel);
    assert!(outcome.unwrap_err().to_string().contains("context canceled"));
}

async fn locker_with_writer(resource: &str) -> LocalLocker {
    let locker = locker();
    assert!(write_lock(&locker, "writer-0", &[resource]).await);
    locker
}

#[tokio::test]
async fn a_request_that_waited_is_refused_when_the_queue_filled_up_meanwhile() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "a", "7")).await.unwrap());
    let waiting_writer = locker.lock_exclusive(token(), args("writer", &["a"]));
    let (outcome, tickets) = tokio::join!(waiting_writer, async { fill_queue(&locker) });
    assert!(!outcome.unwrap());
    drop(tickets);

    let other = locker_with_writer("b").await;
    let waiting_reader = other.r_lock(token(), listing_args("listing", "b", "7"));
    let release = async {
        other.unlock_exclusive(token(), args("writer-0", &["b"])).await.unwrap();
        fill_queue(&other)
    };
    let (outcome, tickets) = tokio::join!(waiting_reader, release);
    assert!(!outcome.unwrap(), "the writer is gone, but the queue is over its limit");
    drop(tickets);
}

#[tokio::test]
async fn at_most_sixty_four_requests_wait_for_listing_recoveries_at_once() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "hot", "7")).await.unwrap());
    let writers: Vec<_> = (0..70).map(|index| locker.lock_exclusive(token(), args(&format!("writer-{index}"), &["hot"]))).collect();
    let release = async { locker.r_unlock(token(), args("listing", &["hot"])).await.unwrap() };
    let (outcomes, released) = tokio::join!(futures::future::join_all(writers), release);
    assert!(released);
    let granted = outcomes.into_iter().filter(|outcome| *outcome.as_ref().unwrap()).count();
    assert_eq!(granted, 1, "the first waiter to look again takes the resource, the others find it taken");

    let hot = locker_with_writer("busy").await;
    let readers: Vec<_> = (0..70).map(|index| hot.r_lock(token(), listing_args(&format!("late-{index}"), "busy", "9"))).collect();
    let (outcomes, ()) = tokio::join!(futures::future::join_all(readers), async {
        hot.unlock_exclusive(token(), args("writer-0", &["busy"])).await.unwrap();
    });
    let granted = outcomes.into_iter().filter(|outcome| *outcome.as_ref().unwrap()).count();
    assert_eq!(granted, 64, "the waiters are admitted up to the limit; the others were refused at once");
}
