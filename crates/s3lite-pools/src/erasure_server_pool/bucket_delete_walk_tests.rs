//! The walk that proves a bucket empty before it is deleted, when it does not complete: it outlives its context, it
//! fails on the drives, or one of its tasks ends without a result.
use crate::erasure_server_pool::entry_converter::EntryConverter;
use crate::erasure_server_pool::listing_merge::ListingMerge;
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::{WRITABLE_BUCKET, WRITABLE_BYTES, WRITABLE_OBJECT, body_of, configured_writable_pools, writable_pools};
use crate::erasure_server_pool::set_listing::SetListing;
use crate::erasure_server_pool::walk_cancel::WalkCancel;
use crate::erasure_server_pool::walk_results::WalkResults;
use crate::{BucketNotFound, BucketPrefix, ErasureServerPools, ItemOrErr, MetaCacheEntry, ObjectInfo, ObjectRef, StorageError, WalkOptions};
use anyhow::Error;
use s3lite_ctx::Ctx;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::sync::watch;

async fn put(pools: &ErasureServerPools) {
    let mut body = body_of(WRITABLE_BYTES);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_whose_walk_outlives_its_deadline_fails_with_the_deadline() {
    let (arrived, open) = (Arc::new(watch::channel(false).0), Arc::new(watch::channel(false).0));
    let gate = (arrived, open.clone());
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive: &mut TestDrive| drive.listing_wait = Some(gate.clone()));
    put(&pools).await;
    let ctx = Ctx::background().with_timeout(Duration::from_millis(500));

    // The drives answer no listing until the gate is opened.
    let verdict = pools.verify_bucket_empty(ctx, WRITABLE_BUCKET.to_string()).await;
    open.send_replace(true);

    let error = verdict.expect_err("the walk did not complete, so nothing says that the bucket is empty");
    assert!(s3lite_ctx::is_deadline_exceeded(&error), "{error:#}");
}

// The end of a context is seen by whoever asks it before anything that waits on it has been woken: on a runtime of one
// thread the timer of the deadline cannot run while this task does not yield. So the closed results are all there is.
#[tokio::test]
async fn a_walk_cut_short_is_never_read_as_an_empty_bucket() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().with_timeout(Duration::from_millis(50));
    let (results, received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);
    std::thread::sleep(Duration::from_millis(100));
    drop(results);

    let verdict = pools.walk_verdict(&ctx, WRITABLE_BUCKET, received).await;

    let error = verdict.expect_err("a walk that was cut short was read as an empty bucket");
    assert!(s3lite_ctx::is_deadline_exceeded(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_listing_that_dies_is_not_a_set_without_names() {
    let (pools, _) = writable_pools(1, 4);
    let set = pools.server_pools[0].sets[0].clone();
    let (disks, infos, _) = set.get_online_disks_with_healing_and_info(true).await;
    let ctx = Ctx::background();
    let cancel = Arc::new(WalkCancel { ctx: ctx.child(), cause: Default::default() });
    let (out, listed) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
    let listing = SetListing { set, cancel: cancel.clone(), bucket: WRITABLE_BUCKET.to_string(), prefix: String::new(), options: WalkOptions::default(), disks, infos, out };
    // On a thread that is no part of the runtime the listing panics when it starts the walk of its first drive.
    let died = std::thread::spawn(move || {
        let mut run = Box::pin(listing.run());
        let _ = run.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    })
    .join();
    assert!(died.is_err(), "the listing panics outside a runtime");

    let (results, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(8);
    let (merged, merged_entries) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
    let (outcome, merge_outcome) = tokio::sync::oneshot::channel::<Option<Error>>();
    ListingMerge { pools: pools.clone(), cancel: cancel.clone(), bucket: WRITABLE_BUCKET.to_string() }.run(vec![listed], merged, outcome).await;
    let converter = EntryConverter {
        results: WalkResults { results, parent_ctx: ctx, cancel },
        bucket: WRITABLE_BUCKET.to_string(),
        options: WalkOptions::default(),
        versioning: None,
        deps: pools.deps.clone(),
    };
    converter.run(merged_entries, merge_outcome).await;

    let last = received.recv().await;
    assert!(last.is_some_and(|item| item.err.is_some()), "a set nobody finished listing reads as a set without names");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_whose_conversion_dies_is_not_a_completed_walk() {
    let (pools, _) = writable_pools(1, 4);
    put(&pools).await;
    let (results, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(8);
    // The filter runs in the task that converts the entries, which dies with it.
    let options = WalkOptions { filter: Some(Arc::new(|_| panic!("the filter of this walk fails"))), ..Default::default() };

    let api: &ErasureServerPools = &pools;
    api.walk(&Ctx::background(), BucketPrefix::new(WRITABLE_BUCKET, ""), results, options).await.expect("the walk starts");

    let last = received.recv().await;
    assert!(last.is_some_and(|item| item.err.is_some()), "a walk that died reads as a walk that found nothing");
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
