//! The walk that proves a bucket empty before it is deleted, when it does not complete: it outlives its context, it
//! fails on the drives, or the merge of its listings ends without a result.
use crate::erasure_server_pool::entry_converter::EntryConverter;
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::{WRITABLE_BUCKET, WRITABLE_BYTES, WRITABLE_OBJECT, body_of, configured_writable_pools, writable_pools};
use crate::erasure_server_pool::walk_cancel::WalkCancel;
use crate::erasure_server_pool::walk_results::WalkResults;
use crate::{BucketNotFound, ErasureServerPools, ItemOrErr, MetaCacheEntry, ObjectInfo, ObjectRef, StorageError, WalkOptions};
use anyhow::Error;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// A node of one pool that holds an object and whose drives answer no listing until the gate is opened.
struct HungListing {
    pools: Arc<ErasureServerPools>,
    reached: watch::Receiver<bool>,
    arrived: Arc<watch::Sender<bool>>,
    open: Arc<watch::Sender<bool>>,
}

async fn hung_listing() -> HungListing {
    let (arrived, reached) = watch::channel(false);
    let (arrived, open) = (Arc::new(arrived), Arc::new(watch::channel(false).0));
    let gate = (arrived.clone(), open.clone());
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive: &mut TestDrive| drive.listing_wait = Some(gate.clone()));
    let mut body = body_of(WRITABLE_BYTES);
    let api: &ErasureServerPools = &pools;
    api.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap();
    HungListing { pools, reached, arrived, open }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_whose_walk_outlives_its_deadline_fails_with_the_deadline() {
    let node = hung_listing().await;
    let ctx = Ctx::background().with_timeout(Duration::from_millis(500));

    let verdict = node.pools.verify_bucket_empty(ctx, WRITABLE_BUCKET.to_string()).await;
    node.open.send_replace(true);

    let error = verdict.expect_err("the walk did not complete, so nothing says that the bucket is empty");
    assert!(s3lite_ctx::is_deadline_exceeded(&error), "{error:#}");
}

// The check is left unpolled while its walk winds down, so that the end of the context and the closing of the results
// are both there when it looks again. Which of the two it takes first, and whether the walk could still queue its
// error, is chosen at random: the rounds make every combination occur.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_cut_short_is_never_read_as_an_empty_bucket() {
    let mut node = hung_listing().await;

    for round in 0..200 {
        node.arrived.send_replace(false);
        node.open.send_replace(false);
        let ctx = Ctx::background().child();
        let mut check = Box::pin(node.pools.verify_bucket_empty(ctx.clone(), WRITABLE_BUCKET.to_string()));
        tokio::select! {
            verdict = &mut check => panic!("round {round}: the check answered before a drive was listed: {verdict:?}"),
            reached = node.reached.wait_for(|reached| *reached) => { reached.expect("the drives are there"); }
        }
        let early = tokio::time::timeout(Duration::from_millis(10), &mut check).await;
        assert!(early.is_err(), "round {round}: the check answered while the listing hung: {early:?}");

        ctx.cancel();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let verdict = check.await;
        node.open.send_replace(true);
        tokio::time::sleep(Duration::from_millis(10)).await;

        let Err(error) = verdict else { panic!("round {round}: a walk that was cut short was read as an empty bucket") };
        assert!(s3lite_ctx::is_canceled(&error), "round {round}: {error:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_that_fails_on_the_drives_refuses_the_delete_with_the_cause_of_the_failure() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive: &mut TestDrive| {
        drive.walk_failures.lock().push_back(StorageError::VolumeNotFound);
    });

    let api: &ErasureServerPools = &pools;
    let error = api.delete_bucket(&Ctx::background(), WRITABLE_BUCKET, Default::default()).await.expect_err("the bucket cannot be proven empty");

    assert!(s3lite_errkit::find::<_, BucketNotFound>(&error).is_some(), "{error:#}");
}

#[tokio::test]
async fn a_walk_whose_merge_ends_without_a_result_is_not_a_completed_walk() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let (results, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);
    let cancel = Arc::new(WalkCancel { ctx: ctx.child(), cause: Default::default() });
    let converter = EntryConverter {
        results: WalkResults { results, parent_ctx: ctx, cancel },
        bucket: WRITABLE_BUCKET.to_string(),
        options: WalkOptions::default(),
        versioning: None,
        deps: pools.deps.clone(),
    };
    let (merged, merged_entries) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
    let (outcome, merge_outcome) = tokio::sync::oneshot::channel::<Option<Error>>();
    // A merge task that dies drops both ends without having said how the merge ended.
    drop(merged);
    drop(outcome);

    converter.run(merged_entries, merge_outcome).await;

    let last = received.recv().await;
    assert!(last.is_some_and(|item| item.err.is_some()), "a listing nobody finished reads as a listing with no more names");
}
