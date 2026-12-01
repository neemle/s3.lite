use super::lock_refresher::LockRefresher;
use super::locker_tests::{Locker, Operation, Reply, client};
use super::refresh_lock;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn refresh_distinguishes_lost_locks_from_unreachable_nodes() {
    let missing = Arc::new(Locker::default());
    missing.reply(Operation::Refresh, [Reply::Refuse]);
    let failed = Arc::new(Locker::default());
    failed.reply(Operation::Refresh, [Reply::Error]);
    let healthy = Arc::new(Locker::default());
    let ds = client(vec![None, Some(missing.clone()), Some(failed), Some(healthy.clone())]);
    assert!(
        !refresh_lock(&CancellationToken::new(), &ds, "held", "read", 3)
            .await
            .unwrap()
    );
    assert_eq!(missing.calls(Operation::Refresh)[0].uid, "held");
    assert_eq!(healthy.calls(Operation::Refresh)[0].uid, "held");

    let broken = Arc::new(Locker::default());
    broken.reply(Operation::Refresh, [Reply::Panic]);
    let ds = client(vec![Some(broken), None]);
    assert!(
        !refresh_lock(&CancellationToken::new(), &ds, "held", "read", 2)
            .await
            .unwrap()
    );
}

#[tokio::test(start_paused = true)]
async fn cancellation_interrupts_an_in_flight_refresh_round() {
    let delayed = Arc::new(Locker::default());
    delayed.reply(Operation::Refresh, [Reply::Delay(Duration::from_secs(1))]);
    let ds = client(vec![Some(delayed.clone())]);
    let ctx = CancellationToken::new();
    let cancel_after_request = async {
        delayed.wait_for(Operation::Refresh, 1).await;
        ctx.cancel();
    };
    let (result, ()) = tokio::join!(refresh_lock(&ctx, &ds, "held", "read", 1), cancel_after_request);
    assert_eq!(result.unwrap_err().to_string(), "context canceled");
    assert!(delayed.calls(Operation::ForceUnlock).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_refresh_round_force_releases_lost_quorum_before_calling_back() {
    let first = Arc::new(Locker::default());
    let second = Arc::new(Locker::default());
    for node in [&first, &second] {
        node.reply(Operation::Refresh, [Reply::Grant, Reply::Refuse]);
    }
    let ds = client(vec![Some(first.clone()), None, Some(second.clone())]);
    let callbacks = Arc::new(AtomicUsize::new(0));
    let called = callbacks.clone();
    let observed = first.clone();
    let refresher = LockRefresher {
        clnt: ds,
        interval: Duration::from_millis(15),
        id: "expiring-lock".into(),
        source: "object read".into(),
        quorum: 2,
        lock_loss_callback: Some(Arc::new(move || {
            assert_eq!(observed.calls(Operation::ForceUnlock).len(), 1);
            called.fetch_add(1, Ordering::SeqCst);
        })),
    };
    let ctx = CancellationToken::new();
    refresher.run(ctx.clone()).await;
    assert!(ctx.is_cancelled());
    assert_eq!(callbacks.load(Ordering::SeqCst), 1);
    for node in [&first, &second] {
        assert_eq!(node.calls(Operation::Refresh).len(), 2);
        let released = node.calls(Operation::ForceUnlock);
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].uid, "expiring-lock");
        assert!(released[0].resources.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_lock_is_cleaned_up_even_when_nobody_registered_a_callback() {
    let node = Arc::new(Locker::default());
    node.reply(Operation::Refresh, [Reply::Refuse]);
    let refresher = LockRefresher {
        clnt: client(vec![Some(node.clone())]),
        interval: Duration::from_millis(15),
        id: "expired-writer".into(),
        source: "object write".into(),
        quorum: 1,
        lock_loss_callback: None,
    };
    refresher.run(CancellationToken::new()).await;
    assert_eq!(node.calls(Operation::ForceUnlock)[0].uid, "expired-writer");
}
