use super::locker_tests::{Locker, Operation, Reply, client};
use super::{LockAttempt, LockOwner, LockRequest, Options, lock, new_drw_mutex};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const OWNER: LockOwner<'static> = LockOwner {
    id: "request-9",
    source: "object read path",
};

#[tokio::test(start_paused = true)]
async fn a_read_lock_uses_half_the_even_set_and_records_the_sorted_names() {
    let first = Arc::new(Locker::default());
    let third = Arc::new(Locker::default());
    let ds = client(vec![Some(first.clone()), None, Some(third.clone()), None]);
    let mutex = new_drw_mutex(ds, vec!["bucket/z".into(), "bucket/a".into()]);
    let options = Options {
        timeout: Duration::from_millis(100),
        ..Default::default()
    };
    assert!(mutex.get_r_lock(CancellationToken::new(), None, OWNER, options).await);
    for node in [&first, &third] {
        let calls = node.calls(Operation::ReadLock);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].uid, OWNER.id);
        assert_eq!(calls[0].source, OWNER.source);
        assert_eq!(calls[0].owner, "owner-node");
        assert_eq!(calls[0].quorum, Some(2));
        assert_eq!(calls[0].resources, ["bucket/a", "bucket/z"]);
    }
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    mutex.r_unlock(cancelled);
    for node in [&first, &third] {
        node.wait_for(Operation::ReadUnlock, 1).await;
        assert_eq!(node.calls(Operation::ReadUnlock)[0].uid, OWNER.id);
    }
}

#[tokio::test(start_paused = true)]
async fn a_write_retries_after_releasing_a_partial_grant() {
    let first = Arc::new(Locker::default());
    let second = Arc::new(Locker::default());
    second.reply(Operation::WriteLock, [Reply::Refuse]);
    let ds = client(vec![Some(first.clone()), Some(second.clone())]);
    let mutex = new_drw_mutex(ds, vec!["bucket/object".into()]);
    let delay = Duration::from_millis(11);
    let options = Options {
        timeout: Duration::from_millis(100),
        retry_interval: delay,
    };
    let started = Instant::now();
    assert!(mutex.get_lock(CancellationToken::new(), None, OWNER, options).await);
    assert!(started.elapsed() >= delay);
    assert_eq!(first.calls(Operation::WriteLock).len(), 2);
    assert_eq!(second.calls(Operation::WriteLock).len(), 2);
    assert!(
        second
            .calls(Operation::WriteLock)
            .iter()
            .all(|args| args.quorum == Some(2))
    );
    first.wait_for(Operation::WriteUnlock, 1).await;
    assert_eq!(first.calls(Operation::WriteUnlock)[0].uid, OWNER.id);

    mutex.unlock_exclusive(CancellationToken::new());
    first.wait_for(Operation::WriteUnlock, 2).await;
    second.wait_for(Operation::WriteUnlock, 1).await;
}

#[tokio::test(start_paused = true)]
async fn a_grant_that_arrives_after_the_acquire_timeout_is_released() {
    let slow = Arc::new(Locker::default());
    slow.reply(Operation::WriteLock, [Reply::Delay(Duration::from_millis(35))]);
    let ds = client(vec![Some(slow.clone())]);
    let request = LockRequest {
        id: "slow-writer",
        source: "object write path",
        is_read_lock: false,
    };
    let names = ["bucket/item".to_owned()];
    let attempt = LockAttempt {
        req: request,
        quorum: 1,
        tolerance: 0,
        names: &names,
    };
    let mut slots = vec![String::new()];
    let started = Instant::now();
    assert!(!lock(&CancellationToken::new(), &ds, &mut slots, &attempt).await);
    assert_eq!(started.elapsed(), ds.timeouts.acquire);
    assert_eq!(slots, [""]);
    slow.wait_for(Operation::WriteUnlock, 1).await;
    assert_eq!(slow.calls(Operation::WriteUnlock)[0].uid, "slow-writer");
}

#[tokio::test(start_paused = true)]
async fn a_late_refusal_needs_no_unlock() {
    let slow = Arc::new(Locker::default());
    slow.reply(Operation::WriteLock, [Reply::RefuseAfter(Duration::from_millis(35))]);
    let ds = client(vec![Some(slow.clone())]);
    let names = ["bucket/item".into()];
    let attempt = LockAttempt {
        req: LockRequest {
            id: "slow",
            source: "write path",
            is_read_lock: false,
        },
        quorum: 1,
        tolerance: 0,
        names: &names,
    };
    let mut slots = Vec::new();
    assert!(!lock(&CancellationToken::new(), &ds, &mut slots, &attempt).await);
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert_eq!(slots, [""]);
    assert!(slow.calls(Operation::WriteUnlock).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_failed_quorum_reports_failure_when_its_partial_grants_cannot_be_rolled_back() {
    let granted: Vec<_> = (0..2).map(|_| Arc::new(Locker::default())).collect();
    for peer in &granted {
        peer.reply(Operation::WriteUnlock, [Reply::Error]);
    }
    let denied: Vec<_> = (0..2).map(|_| Arc::new(Locker::default())).collect();
    for peer in &denied {
        peer.reply(Operation::WriteLock, [Reply::RefuseAfter(Duration::from_millis(5))]);
    }
    let ds = client(granted.iter().chain(&denied).cloned().map(Some).collect());
    let names = ["bucket/item".into()];
    let attempt = LockAttempt {
        req: LockRequest {
            id: "partial",
            source: "write path",
            is_read_lock: false,
        },
        quorum: 3,
        tolerance: 1,
        names: &names,
    };
    let mut slots = Vec::new();
    assert!(!lock(&CancellationToken::new(), &ds, &mut slots, &attempt).await);
    assert_eq!(slots, ["partial", "partial", "", ""]);
    for peer in granted {
        assert_eq!(peer.calls(Operation::WriteUnlock)[0].uid, "partial");
    }
}

#[tokio::test(start_paused = true)]
async fn a_panicking_locker_does_not_abort_a_read_quorum() {
    let broken = Arc::new(Locker::default());
    broken.reply(Operation::ReadLock, [Reply::Panic]);
    let healthy = Arc::new(Locker::default());
    let ds = client(vec![Some(broken), Some(healthy.clone())]);
    let mutex = new_drw_mutex(ds, vec!["bucket/object".into()]);
    mutex.r_lock("reader", "read path").await;
    assert_eq!(healthy.calls(Operation::ReadLock)[0].quorum, Some(1));
    mutex.r_unlock(CancellationToken::new());
    healthy.wait_for(Operation::ReadUnlock, 1).await;
    assert_eq!(healthy.calls(Operation::ReadUnlock)[0].uid, "reader");
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_or_timed_out_request_never_keeps_a_lock() {
    let node = Arc::new(Locker::default());
    node.reply(Operation::WriteLock, [Reply::Error]);
    let ds = client(vec![Some(node.clone())]);
    let mutex = new_drw_mutex(ds, vec!["bucket/object".into()]);
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let options = Options {
        timeout: Duration::from_millis(7),
        retry_interval: Duration::from_secs(1),
    };
    assert!(!mutex.get_lock(cancelled, None, OWNER, options).await);
    assert!(node.calls(Operation::WriteLock).is_empty());

    let started = Instant::now();
    assert!(!mutex.get_lock(CancellationToken::new(), None, OWNER, options).await);
    assert_eq!(started.elapsed(), options.timeout);
    assert_eq!(node.calls(Operation::WriteLock).len(), 1);
    assert!(node.calls(Operation::WriteUnlock).is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_offline_peer_is_retried_until_the_request_times_out() {
    let ds = client(vec![None]);
    let mutex = new_drw_mutex(ds, vec!["bucket/object".into()]);
    let options = Options {
        timeout: Duration::from_millis(7),
        ..Default::default()
    };
    let started = Instant::now();
    assert!(!mutex.get_r_lock(CancellationToken::new(), None, OWNER, options).await);
    assert_eq!(started.elapsed(), options.timeout);
}
