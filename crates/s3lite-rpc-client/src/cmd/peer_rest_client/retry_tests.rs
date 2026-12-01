use super::pause_before_retry;
use crate::internal::grid;
use std::time::Duration;
use tokio::time::Instant;

#[tokio::test(start_paused = true)]
async fn cancelling_in_the_retry_delay_stops_the_peer_stream_without_another_attempt() {
    let ctx = grid::Ctx::background().child();
    let started = Instant::now();
    let mut retry = std::pin::pin!(pause_before_retry(&ctx));
    assert!(futures::poll!(&mut retry).is_pending());
    tokio::time::advance(Duration::from_secs(1)).await;
    ctx.cancel();
    assert!(!retry.await, "cancellation must end the retry loop");
    assert_eq!(started.elapsed(), Duration::from_secs(1));
}
