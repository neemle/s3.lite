//! The part every set of a node shares while its namespace is scanned: the report each set publishes, the merged
//! usage the node answers with, and the ways a scan stops without answering one - a set that reported nothing,
//! drives that refuse every bucket, and a caller who cancels.

use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::scan_shared::ScanShared;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::usage_cache::{DATA_USAGE_ROOT, DataUsageCache, DataUsageCacheInfo, DataUsageEntry};
use std::sync::Arc;

/// The names a scan sizes, with different sizes so that a merged total which mixed them is visible.
const FIRST_NAME: &str = "one.jpg";
const SECOND_NAME: &str = "two.jpg";
const FIRST_BYTES: &[u8] = b"the bytes of the first name";
const SECOND_BYTES: &[u8] = b"and the shorter bytes of the second one";
/// The object the node keeps the merged usage of every set in, as the scan of a set reads it before it walks.
const USAGE_CACHE_OBJECT: &str = "buckets/.usage-cache.bin";

/// A name written into the pools of the node, so that a drive holds a version of it to scan.
async fn write(pools: &Arc<ErasureServerPools>, object: &str, bytes: &[u8]) {
    let mut body = body_of(bytes);
    (&**pools)
        .put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, object), &mut body, ObjectOptions::default())
        .await
        .expect("a name written into the pools of the node");
}

/// One namespace scan of the node, and every usage update it answered: the scan closes its updates when it ends,
/// which is how the caller of the scanner knows that the scan is over.
async fn scan(pools: &Arc<ErasureServerPools>, ctx: &Ctx) -> (Result<()>, Vec<DataUsageInfo>) {
    let (updates, mut received) = tokio::sync::mpsc::channel::<DataUsageInfo>(16);
    let collector = tokio::spawn(async move {
        let mut answers = Vec::new();
        while let Some(update) = received.recv().await {
            answers.push(update);
        }
        answers
    });
    let scanned = pools.ns_scanner(ctx, updates, 7, admin_types::HEAL_NORMAL_SCAN).await;
    let answers = collector.await.expect("the collector of the usage updates runs to the end of the channel");
    (scanned, answers)
}

/// The report a set publishes at the end of its scan: the bucket under the root of the usage with the totals its
/// drives counted, and the time of the report (crates/s3lite-objects/src/erasure/namespace_scan.rs:136).
fn reported(objects: u64, size: i64) -> DataUsageCache {
    let mut cache = DataUsageCache {
        info: DataUsageCacheInfo { name: DATA_USAGE_ROOT.to_string(), last_update: Timestamp::now(), ..Default::default() },
        ..Default::default()
    };
    cache.replace(WRITABLE_BUCKET, DATA_USAGE_ROOT, DataUsageEntry { objects, size, versions: objects, ..Default::default() });
    cache
}

/// The shared part of a scan of this node over the reports its sets published.
fn shared(ctx: Ctx, results: Vec<DataUsageCache>) -> ScanShared {
    ScanShared {
        ctx,
        all_buckets: vec![BucketInfo { name: WRITABLE_BUCKET.to_string(), ..Default::default() }],
        results: parking_lot::Mutex::new(results),
        first_err: parking_lot::Mutex::new(None),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_scan_of_a_node_answers_the_usage_of_the_versions_its_drives_hold() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST_NAME, FIRST_BYTES).await;
    write(&pools, SECOND_NAME, SECOND_BYTES).await;

    let (scanned, answers) = scan(&pools, &Ctx::background()).await;
    scanned.expect("the scan of a node whose drives answer for their buckets ends well");

    let [usage] = answers.as_slice() else {
        panic!("a finished scan answers exactly one merged usage, not {answers:?}");
    };
    let total = (FIRST_BYTES.len() + SECOND_BYTES.len()) as u64;
    assert_eq!(usage.objects_total_count, 2, "both names are counted once, wherever the placement put them");
    assert_eq!(usage.versions_total_count, 2, "each of the names holds one version");
    assert_eq!(usage.objects_total_size, total, "the merged usage is the size of both names, not of the drive that reported last");
    assert_eq!(usage.buckets_count, 1, "the node holds one bucket");
    let bucket = usage.buckets_usage.get(WRITABLE_BUCKET).expect("the usage names the bucket it scanned");
    assert_eq!((bucket.size, bucket.objects_count, bucket.versions_count), (total, 2, 2), "the bucket carries the same totals as the node");
    assert!(usage.last_update > Timestamp::default(), "the update says when it was measured");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_scan_of_a_node_whose_drives_refuse_every_bucket_answers_no_usage() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.scan_failure = Some(StorageError::DiskFull));
    write(&pools, FIRST_NAME, FIRST_BYTES).await;

    let (scanned, answers) = scan(&pools, &Ctx::background()).await;
    scanned.expect("the refusal of a bucket is logged and the scan of the set still ends: only the failure of the whole set is answered");
    assert!(answers.is_empty(), "a set that reported no bucket has no root to merge, so no usage is answered: {answers:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_scan_of_a_node_answers_nothing_while_one_of_its_pools_holds_no_reachable_drive() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            // A drive the node cannot reach: its probe answers an error, so the set has no disk left to scan with
            // (crates/s3lite-objects/src/erasure/disk_tiers.rs:19 skips a disk whose probe failed).
            drive.failure = Some(StorageError::DiskNotFound);
        }
    });

    let (scanned, answers) = scan(&pools, &Ctx::background()).await;
    scanned.expect("a set with no drive to scan skips its cycle instead of failing the scan");
    assert!(answers.is_empty(), "the set that skipped its cycle never reported, and a merge over half the sets is never answered: {answers:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_scan_of_a_node_whose_drives_cannot_answer_for_the_usage_cache_of_the_node_fails() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_failure = Some((USAGE_CACHE_OBJECT.to_string(), StorageError::DiskFull)));
    write(&pools, FIRST_NAME, FIRST_BYTES).await;

    let (scanned, answers) = scan(&pools, &Ctx::background()).await;
    let error = scanned.expect_err("a set that cannot read the usage cache of the node cannot start its scan");
    assert!(s3lite_errkit::find::<_, StorageFull>(&error).is_some(), "the scan answers the refusal of its drives for the usage cache of the node as the failure of the set: {error}");
    assert!(answers.is_empty(), "the set that never reported leaves its slot of the results at zero, so no half usage is answered: {answers:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_updater_of_the_scan_answers_the_merged_usage_when_the_channel_that_says_the_scans_are_done_closes() {
    let shared = shared(Ctx::background(), vec![reported(3, 30), reported(3, 30)]);
    let (updates, mut received) = tokio::sync::mpsc::channel::<DataUsageInfo>(8);
    let (closer, closer_rx) = tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<()>>(1);
    drop(closer);

    shared.update_until_done(&updates, closer_rx).await;
    drop(updates);

    let usage = received.recv().await.expect("the updater answers the merged usage before it stops");
    assert_eq!(usage.objects_total_count, 6, "both sets reported the same bucket and the merge adds their totals");
    assert_eq!(usage.objects_total_size, 60, "the merged size is the size of both reports");
    assert!(received.recv().await.is_none(), "the updater closes the updates of the scan when it stops");
    assert!(shared.first_err.lock().is_none(), "an updater that was told the scans are done by a closed channel reports no error");
}

#[tokio::test(start_paused = true)]
async fn the_updater_of_the_scan_answers_the_merged_usage_every_thirty_seconds_and_not_again_for_the_same_report() {
    let shared = Arc::new(shared(Ctx::background(), vec![reported(2, 20)]));
    let (updates, mut received) = tokio::sync::mpsc::channel::<DataUsageInfo>(8);
    let (closer, closer_rx) = tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<()>>(1);
    let updater = {
        let shared = shared.clone();
        tokio::spawn(async move { shared.update_until_done(&updates, closer_rx).await })
    };

    tokio::time::sleep(std::time::Duration::from_secs(31)).await;
    let usage = received.recv().await.expect("thirty seconds of a running scan answer the merged usage");
    assert_eq!(usage.objects_total_count, 2, "the update of the ticker carries the report the set published");

    drop(closer);
    updater.await.expect("the updater runs to its end when it is told the scans are done");
    assert!(received.recv().await.is_none(), "the same report is not answered twice: the merged usage is no newer than the one already given");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_updater_of_a_canceled_scan_stops_without_answering_another_usage() {
    let ctx = Ctx::background();
    let shared = shared(ctx.child(), vec![reported(2, 20)]);
    let (updates, mut received) = tokio::sync::mpsc::channel::<DataUsageInfo>(8);
    let (_closer, closer_rx) = tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<()>>(1);
    ctx.cancel();

    shared.update_until_done(&updates, closer_rx).await;
    drop(updates);

    assert!(received.recv().await.is_none(), "a scan that was canceled answers no further usage");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scan_that_finds_the_updater_gone_ends_without_waiting_for_its_last_answer() {
    let shared = shared(Ctx::background(), vec![reported(2, 20)]);
    let (closer, closer_rx) = tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<()>>(1);
    drop(closer_rx);

    shared.finish_updates(&closer).await;

    assert!(shared.first_err.lock().is_none(), "an updater that is already gone is not an error of the scan");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scan_canceled_before_it_asks_the_updater_for_its_last_answer_reports_that_it_was_canceled() {
    let ctx = Ctx::background();
    let shared = shared(ctx.child(), vec![reported(2, 20)]);
    let (closer, _closer_rx) = tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<()>>(1);
    let (held, _held_rx) = tokio::sync::oneshot::channel::<()>();
    closer.send(held).await.expect("the channel of the updater holds a request, so it cannot take this one");

    ctx.cancel();
    shared.finish_updates(&closer).await;

    let held = shared.first_err.lock();
    let error = held.as_ref().expect("the scan that was canceled before the updater was asked names the cancellation");
    assert!(s3lite_errkit::find::<_, s3lite_ctx::CtxError>(error).is_some(), "the error of the canceled scan is the cancellation: {error}");
}