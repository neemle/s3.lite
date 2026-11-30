use super::locker_tests::{Locker, Operation, Reply, client};
use super::{ReleaseTarget, release_all};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn a_refused_release_keeps_its_slot_pending_for_retry() {
    let locker = Arc::new(Locker::default());
    locker.reply(Operation::WriteUnlock, [Reply::Refuse, Reply::Grant]);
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
