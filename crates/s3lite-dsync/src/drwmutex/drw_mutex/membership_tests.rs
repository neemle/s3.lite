use crate::drwmutex::locker_tests::{Locker, Operation, TEST_TIMEOUTS};
use crate::{Dsync, NetLocker, new_drw_mutex};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn every_grant_is_released_when_a_peer_appeared_after_mutex_creation() {
    let first = Arc::new(Locker::default());
    let added = Arc::new(Locker::default());
    let has_second = Arc::new(AtomicBool::new(false));
    let get_lockers = {
        let first = first.clone();
        let added = added.clone();
        let has_second = has_second.clone();
        Arc::new(move || {
            let mut peers: Vec<Option<Arc<dyn NetLocker>>> = vec![Some(first.clone())];
            if has_second.load(Ordering::SeqCst) {
                peers.push(Some(added.clone()));
            }
            (peers, "owner-node".into())
        })
    };
    let ds = Arc::new(Dsync {
        get_lockers,
        timeouts: TEST_TIMEOUTS,
    });
    let mutex = new_drw_mutex(ds, vec!["bucket/object".into()]);

    has_second.store(true, Ordering::SeqCst);
    mutex.lock_exclusive("held", "write path").await;
    assert_eq!(added.calls(Operation::WriteLock)[0].quorum, Some(2));
    mutex.unlock_exclusive(CancellationToken::new());
    for peer in [&first, &added] {
        timeout(Duration::from_millis(200), peer.wait_for(Operation::WriteUnlock, 1))
            .await
            .unwrap();
        assert_eq!(peer.calls(Operation::WriteUnlock)[0].uid, "held");
    }
}

#[tokio::test(start_paused = true)]
async fn a_release_returns_the_grant_to_the_acquiring_peer_and_owner() {
    let original = Arc::new(Locker::default());
    let replacement = Arc::new(Locker::default());
    let replaced = Arc::new(AtomicBool::new(false));
    let get_lockers = {
        let original = original.clone();
        let replacement = replacement.clone();
        let replaced = replaced.clone();
        Arc::new(move || {
            let (peer, owner): (Arc<dyn NetLocker>, _) = if replaced.load(Ordering::SeqCst) {
                (replacement.clone(), "new-owner")
            } else {
                (original.clone(), "old-owner")
            };
            (vec![Some(peer)], owner.into())
        })
    };
    let ds = Arc::new(Dsync {
        get_lockers,
        timeouts: TEST_TIMEOUTS,
    });
    let mutex = new_drw_mutex(ds, vec!["bucket/object".into()]);
    mutex.r_lock("held", "object read").await;

    replaced.store(true, Ordering::SeqCst);
    mutex.r_unlock(CancellationToken::new());
    timeout(Duration::from_millis(200), original.wait_for(Operation::ReadUnlock, 1))
        .await
        .unwrap();
    assert_eq!(original.calls(Operation::ReadUnlock)[0].owner, "old-owner");
    assert!(replacement.calls(Operation::ReadUnlock).is_empty());
}
