//! The cause a set listing ends its walk with when its request was cancelled.
use super::*;
use crate::erasure_server_pool::pool_fixture_tests::{WRITABLE_BUCKET, writable_pools};
use s3lite_ctx::{Ctx, CtxError};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_its_cancelled_request_stops_ends_the_walk_with_the_cancellation() {
    let (pools, _) = writable_pools(1, 4);
    let set = pools.server_pools[0].sets[0].clone();
    let (disks, infos, _) = set.get_online_disks_with_healing_and_info(true).await;
    let ended = Ctx::background().child();
    ended.cancel();
    let cancel = Arc::new(WalkCancel { ctx: ended, cause: parking_lot::Mutex::new(None) });
    let (out, _received) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
    let listing = SetListing { set, cancel: cancel.clone(), bucket: WRITABLE_BUCKET.to_string(), prefix: String::new(), options: WalkOptions::default(), disks, infos, out };

    listing.run().await;

    let cause = cancel.cause();
    assert!(s3lite_errkit::has(&cause, &CtxError::Canceled), "the cancellation itself, not its text: {cause:#}");
    assert!(cause.to_string().starts_with("listPathRaw returned context canceled: "), "the message still says what failed: {cause}");
}
