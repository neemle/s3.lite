use super::BackgroundRelease;
use crate::drwmutex::ReleaseTarget;
use crate::drwmutex::locker_tests::{Locker, Operation, Reply, client};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn the_release_deadline_includes_time_spent_in_retries() {
    let node = Arc::new(Locker::default());
    node.reply(
        Operation::WriteUnlock,
        [
            Reply::RefuseAfter(Duration::from_millis(40)),
            Reply::Delay(Duration::from_secs(1)),
        ],
    );
    let ds = client(vec![Some(node.clone())]);
    let (peers, owner) = (ds.get_lockers)();
    let limit = ds.timeouts.unlock_call;
    let start = Instant::now();
    let release = BackgroundRelease {
        clnt: ds,
        rel: ReleaseTarget {
            owner,
            is_read_lock: false,
            names: vec!["bucket/object".into()],
            tolerance: 0,
        },
        rest_clnts: peers,
        retry_min: Duration::ZERO,
        started: start,
    };
    release
        .run(&CancellationToken::new(), vec!["write-request".into()])
        .await;
    assert_eq!(node.calls(Operation::WriteUnlock).len(), 2);
    assert_eq!(start.elapsed(), limit);
}
