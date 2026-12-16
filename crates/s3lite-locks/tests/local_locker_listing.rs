//! A listing recovery read and the writer it blocks (or the reader a writer blocks) get one more look at the table inside
//! the same request. The tests run on the paused clock and act while the request is counted as waiting.
mod common;

use common::{args, listing_args, locker, token};
use s3lite_dsync::LockArgs;
use s3lite_locks::{LocalLocker, LISTING_LOCK_WAIT_LIMIT, LOCK_MUTEX_WAIT_LIMIT};
use std::sync::Arc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
enum Kind {
    Read,
    Write,
}

/// Starts the request and returns once the table counts it as waiting.
async fn waiting(locker: &Arc<LocalLocker>, kind: Kind, ctx: CancellationToken, request: LockArgs) -> JoinHandle<anyhow::Result<bool>> {
    let owned = locker.clone();
    let task = tokio::spawn(async move {
        match kind {
            Kind::Read => owned.r_lock(ctx, request).await,
            Kind::Write => owned.lock_exclusive(ctx, request).await,
        }
    });
    while locker.get_mutex().listing_waiters == 0 {
        tokio::task::yield_now().await;
    }
    task
}

/// A table where a listing read holds `key`.
async fn listed() -> Arc<LocalLocker> {
    let locker = Arc::new(locker());
    assert!(locker.r_lock(token(), listing_args("list", &["key"])).await.unwrap());
    locker
}

/// A table where a writer holds `key`.
async fn written() -> Arc<LocalLocker> {
    let locker = Arc::new(locker());
    assert!(locker.lock_exclusive(token(), args("write", &["key"])).await.unwrap());
    locker
}

#[tokio::test(start_paused = true)]
async fn a_writer_gets_in_when_the_listing_read_leaves_while_it_waits() {
    let locker = listed().await;
    let task = waiting(&locker, Kind::Write, token(), args("w", &["key"])).await;
    assert!(locker.r_unlock(token(), listing_args("list", &["key"])).await.unwrap());
    assert!(task.await.unwrap().unwrap());
    assert_eq!(locker.get_mutex().listing_waiters, 0);
    assert_eq!(locker.dup_lock_map()["key"][0].uid, "w");
}

#[tokio::test(start_paused = true)]
async fn a_writer_is_refused_when_the_listing_read_stays() {
    let locker = listed().await;
    let task = waiting(&locker, Kind::Write, token(), args("w", &["key"])).await;
    assert!(!task.await.unwrap().unwrap());
    assert_eq!(locker.get_mutex().listing_waiters, 0);
}

#[tokio::test(start_paused = true)]
async fn a_reader_of_a_listing_gets_in_when_the_writer_leaves_while_it_waits() {
    let locker = written().await;
    let task = waiting(&locker, Kind::Read, token(), listing_args("r", &["key"])).await;
    assert!(locker.unlock_exclusive(token(), args("write", &["key"])).await.unwrap());
    assert!(task.await.unwrap().unwrap());
    assert_eq!(locker.dup_lock_map()["key"][0].uid, "r");
}

#[tokio::test(start_paused = true)]
async fn a_cancel_during_the_wait_ends_the_request_and_frees_its_place() {
    for kind in [Kind::Write, Kind::Read] {
        let locker = match kind {
            Kind::Read => written().await,
            Kind::Write => listed().await,
        };
        let ctx = token();
        let task = waiting(&locker, kind, ctx.clone(), listing_args("late", &["key"])).await;
        ctx.cancel();
        assert_eq!(task.await.unwrap().unwrap_err().to_string(), "context canceled");
        assert_eq!(locker.get_mutex().listing_waiters, 0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_table_that_overloads_during_the_wait_refuses_the_request() {
    for kind in [Kind::Write, Kind::Read] {
        let locker = match kind {
            Kind::Read => written().await,
            Kind::Write => listed().await,
        };
        let task = waiting(&locker, kind, token(), listing_args("late", &["key"])).await;
        let tickets: Vec<_> = (0..=LOCK_MUTEX_WAIT_LIMIT).map(|_| locker.wait_queue().enter()).collect();
        assert!(!task.await.unwrap().unwrap());
        drop(tickets);
    }
}

#[tokio::test]
async fn no_more_than_the_limit_of_requests_wait_at_once() {
    let locker = listed().await;
    locker.get_mutex().listing_waiters = LISTING_LOCK_WAIT_LIMIT;
    assert!(!locker.lock_exclusive(token(), args("w", &["key"])).await.unwrap());
    let locker = written().await;
    locker.get_mutex().listing_waiters = LISTING_LOCK_WAIT_LIMIT;
    assert!(!locker.r_lock(token(), listing_args("r", &["key"])).await.unwrap());
}

#[tokio::test]
async fn only_a_single_resource_behind_listing_reads_is_worth_a_wait() {
    let locker = listed().await;
    assert!(!locker.lock_exclusive(token(), args("w", &["key", "other"])).await.unwrap());
    assert!(locker.r_lock(token(), args("plain", &["key"])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("w", &["key"])).await.unwrap(), "one holder is not a listing");
    assert_eq!(locker.get_mutex().listing_waiters, 0);
}
