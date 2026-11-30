use super::ReleaseTarget;
use super::background_release::BackgroundRelease;
use super::locker_tests::{Locker, Operation, Reply, client};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn background_release_retries_after_a_transport_error() {
    let node = Arc::new(Locker::default());
    node.reply(Operation::ReadUnlock, [Reply::Error, Reply::Grant]);
    let ds = client(vec![Some(node.clone())]);
    let (peers, owner) = (ds.get_lockers)();
    let release = BackgroundRelease {
        clnt: ds,
        rest_clnts: peers,
        rel: ReleaseTarget {
            owner,
            is_read_lock: true,
            names: vec!["bucket/object".into()],
            tolerance: 0,
        },
        retry_min: Duration::ZERO,
        started: Instant::now(),
    };
    release
        .run(&CancellationToken::new(), vec!["read-request".into()])
        .await;
    let calls = node.calls(Operation::ReadUnlock);
    assert_eq!(calls.len(), 2);
    assert!(
        calls
            .iter()
            .all(|args| args.uid == "read-request" && args.resources == ["bucket/object"])
    );
}
