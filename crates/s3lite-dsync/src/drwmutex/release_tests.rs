use super::locker_tests::{Locker, Operation, Reply, client};
use super::{LockOwner, Options, ReleaseTarget, new_drw_mutex, release_all};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn a_failed_release_keeps_its_slot_pending_for_retry() {
    let locker = Arc::new(Locker::default());
    locker.reply(Operation::WriteUnlock, [Reply::Error, Reply::Grant]);
    let ds = client(vec![Some(locker.clone())]);
    let (peers, owner) = (ds.get_lockers)();
    let target = ReleaseTarget {
        owner,
        is_read_lock: false,
        names: vec!["bucket/object".into()],
        tolerance: 0,
    };
    let mut slots = vec!["write-request".into()];
    let ctx = CancellationToken::new();

    assert!(!release_all(&ctx, &ds, &mut slots, &peers, &target).await);
    assert_eq!(slots, ["write-request"]);
    assert!(release_all(&ctx, &ds, &mut slots, &peers, &target).await);
    assert_eq!(slots, [""]);
    for args in locker.calls(Operation::WriteUnlock) {
        assert_eq!(args.uid, "write-request");
        assert_eq!(args.owner, "owner-node");
        assert_eq!(args.resources, ["bucket/object"]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_mutex_cannot_release_the_same_acquisition_twice() {
    for (read, unlock) in [(false, Operation::WriteUnlock), (true, Operation::ReadUnlock)] {
        let node = Arc::new(Locker::default());
        let mutex = new_drw_mutex(client(vec![Some(node.clone())]), vec!["bucket/object".into()]);
        let release = || {
            if read {
                mutex.r_unlock(CancellationToken::new());
            } else {
                mutex.unlock_exclusive(CancellationToken::new());
            }
        };
        if read {
            mutex.r_lock("held", "object read").await;
        } else {
            mutex.lock_exclusive("held", "object write").await;
        }

        release();
        node.wait_for(unlock, 1).await;
        assert!(std::panic::catch_unwind(AssertUnwindSafe(release)).is_err());
        assert_eq!(node.calls(unlock).len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_locker_set_grants_a_read_quorum_of_zero_and_refuses_a_write() {
    let mutex = new_drw_mutex(client(Vec::new()), vec!["bucket/object".into()]);
    let owner = LockOwner { id: "reader", source: "object read" };
    let options = Options { timeout: Duration::from_millis(12), retry_interval: Duration::from_millis(4) };
    assert!(mutex.get_r_lock(CancellationToken::new(), None, owner, options).await);
    let writer = new_drw_mutex(client(Vec::new()), vec!["bucket/object".into()]);
    let owner = LockOwner { id: "writer", source: "object write" };
    assert!(!writer.get_lock(CancellationToken::new(), None, owner, options).await);
}
