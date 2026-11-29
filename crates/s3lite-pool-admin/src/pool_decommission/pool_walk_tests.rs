use super::*;
use crate::pool_admin_test_support::offline_pools;
use std::task::Poll;

#[tokio::test(start_paused = true)]
async fn canceling_a_retry_backoff_stops_the_set_listing() {
    let pools = offline_pools(2);
    let ctx = Ctx::background().child();
    let source = &pools.server_pools[0];
    let bucket = DecomBucketInfo {
        name: pools.sys().meta().into(),
        ..Default::default()
    };
    let walk = Arc::new(PoolWalk::new(pools.clone(), ctx.clone(), 0, source, &bucket).await.unwrap());
    let listing = walk.list_set(&source.sets[0], 0);
    tokio::pin!(listing);

    // Missing drives fail immediately and leave the retry timer pending.
    assert_eq!(futures::poll!(&mut listing), Poll::Pending);
    ctx.cancel();
    assert_eq!(futures::poll!(&mut listing), Poll::Ready(()));
    assert_eq!(walk.removed.load(std::sync::atomic::Ordering::SeqCst), 0);
}
