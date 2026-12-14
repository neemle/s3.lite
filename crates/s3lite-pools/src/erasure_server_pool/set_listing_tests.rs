//! The cause a set listing ends its walk with: a cancelled request is answered as one, every other failure is a message
//! that no caller classifies.
use super::*;
use crate::erasure_server_pool::pool_fixture_tests::{WRITABLE_BUCKET, configured_writable_pools};
use s3lite_ctx::{Ctx, CtxError};

/// Lists the one set of a pool whose drives refuse with `refusal`, in the walk of `ctx`; returns what the walk ended with.
async fn cause_of_listing(ctx: Ctx, refusal: Option<StorageError>) -> Error {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        if let Some(refusal) = refusal {
            drive.walk_failures.lock().push_back(refusal);
        }
    });
    let set = pools.server_pools[0].sets[0].clone();
    let (disks, infos, _) = set.get_online_disks_with_healing_and_info(true).await;
    let cancel = Arc::new(WalkCancel { ctx, cause: parking_lot::Mutex::new(None) });
    let (out, _received) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
    let listing = SetListing { set, cancel: cancel.clone(), bucket: WRITABLE_BUCKET.to_string(), prefix: String::new(), options: WalkOptions::default(), disks, infos, out };

    listing.run().await;

    cancel.cause()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_its_cancelled_request_stops_ends_the_walk_with_the_cancellation() {
    let ended = Ctx::background().child();
    ended.cancel();

    let cause = cause_of_listing(ended, None).await;

    assert!(s3lite_errkit::has(&cause, &CtxError::Canceled), "the cancellation itself, not its text: {cause:#}");
    assert!(cause.to_string().starts_with("listPathRaw returned context canceled: "), "the message still says what failed: {cause}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_runs_out_of_time_is_not_classified_as_a_deadline() {
    let expired = Ctx::background().with_timeout(std::time::Duration::ZERO);

    let cause = cause_of_listing(expired, None).await;

    assert!(!s3lite_ctx::is_deadline_exceeded(&cause) && !s3lite_ctx::is_canceled(&cause), "{cause:#}");
    assert!(cause.to_string().starts_with("listPathRaw returned context deadline exceeded: "), "{cause}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_volume_that_one_set_lacks_is_not_classified_as_a_missing_volume() {
    let cause = cause_of_listing(Ctx::background().child(), Some(StorageError::VolumeNotFound)).await;

    assert!(!s3lite_errkit::has(&cause, &StorageError::VolumeNotFound), "{cause:#}");
    assert!(cause.to_string().starts_with(&format!("listPathRaw returned {}: ", StorageError::VolumeNotFound)), "{cause}");
}
