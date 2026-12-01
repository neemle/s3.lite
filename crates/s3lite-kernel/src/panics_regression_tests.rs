use super::{TaskPanic, supervise};
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn supervision_returns_the_failures_as_soon_as_restarts_are_exhausted() {
    let backoff = Duration::from_secs(4);
    let panics = tokio::time::timeout(
        Duration::from_secs(6),
        supervise(|attempt| async move { panic!("worker attempt {attempt}") }, 1, backoff),
    )
    .await
    .expect("only the wait between attempts belongs to the restart budget");

    assert_eq!(
        panics,
        [
            TaskPanic { message: "worker attempt 0".into() },
            TaskPanic { message: "worker attempt 1".into() },
        ]
    );
}
