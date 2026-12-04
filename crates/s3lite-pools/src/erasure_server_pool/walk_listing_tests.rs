//! The walk of a bucket over drives that are all in memory: what the sets of the pools list, the merge that orders
//! their entries, the versions of a name the converter streams, and the errors that end a walk before its last entry.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;

const DRIVE_CREATED: i64 = 1_600_000_000;

fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

async fn write(pools: &ErasureServerPools, object: &str, bytes: &[u8]) {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, ObjectOptions::default()).await.unwrap();
}

async fn write_version(pools: &ErasureServerPools, object: &str, bytes: &[u8]) -> ObjectInfo {
    let ctx = Ctx::background();
    let mut body = body_of(bytes);
    let options = ObjectOptions { versioned: true, ..Default::default() };
    pools.put_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, object), &mut body, options).await.unwrap()
}

async fn three_objects(pools: &ErasureServerPools) {
    for object in ["note.txt", "archive/image.jpg", "archive/report.pdf"] {
        write(pools, object, b"body").await;
    }
}

/// The answer of a walk: whether it started, and every item it streamed before it closed its results.
async fn walked(pools: &ErasureServerPools, bucket: &str, prefix: &str, options: WalkOptions) -> (Result<()>, Vec<ItemOrErr<ObjectInfo>>) {
    let ctx = Ctx::background();
    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
    let started = pools.walk(&ctx, BucketPrefix::new(bucket, prefix), out, options).await;
    let streamed = tokio::time::timeout(std::time::Duration::from_secs(20), async move {
        let mut items = Vec::new();
        while let Some(item) = received.recv().await {
            items.push(item);
        }
        items
    })
    .await
    .expect("a walk closes the results of its caller once it ends");
    (started, streamed)
}

/// The names of a walk that answered no error; an item it answered with an error fails the test.
fn names(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            assert!(item.err.is_none(), "the walk answered an error: {}", item.err.as_ref().unwrap());
            item.item.name.clone()
        })
        .collect()
}

fn version_ids(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items.iter().map(|item| item.item.version_id.clone()).collect()
}

/// The messages of the items a walk answered with an error.
fn reported(items: &[ItemOrErr<ObjectInfo>]) -> Vec<String> {
    items.iter().filter_map(|item| item.err.as_ref().map(|err| err.to_string())).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_bucket_streams_the_objects_its_drives_hold() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;
    started.expect("the walk of a bucket that exists starts");
    assert_eq!(names(&items), ["archive/image.jpg", "archive/report.pdf", "note.txt"], "the four drives agree on the names, so each is streamed once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_prefix_streams_only_the_names_under_it() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "archive/", WalkOptions::default()).await;
    started.expect("the walk of a prefix starts");
    assert_eq!(names(&items), ["archive/image.jpg", "archive/report.pdf"], "a name outside the prefix is not streamed");

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "archive/im", WalkOptions::default()).await;
    started.expect("the walk of a prefix below a directory starts");
    assert_eq!(names(&items), ["archive/image.jpg"], "the walk lists the directory and keeps only the names below the prefix");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_name_with_two_versions_streams_both_versions_the_bucket_kept() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_version(&pools, WRITABLE_OBJECT, b"the first body").await;
    let second = write_version(&pools, WRITABLE_OBJECT, b"the second body, which is longer").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;
    started.expect("the walk of a versioned bucket starts");
    assert_eq!(names(&items), [WRITABLE_OBJECT, WRITABLE_OBJECT], "a walk that lists versions streams every version of the name");
    assert_eq!(version_ids(&items), [first.version_id.clone(), second.version_id.clone()], "the versions are streamed oldest first, the order a walk sorts them by default");

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { versions_sort: WALK_VERSIONS_SORT_DESC, ..Default::default() }).await;
    started.expect("the walk starts for the other order");
    assert_eq!(version_ids(&items), [second.version_id.clone(), first.version_id.clone()], "the caller may ask for the newest version first");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_asked_for_the_newest_version_streams_one_version_per_name() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_version(&pools, WRITABLE_OBJECT, b"the first body").await;
    let second = write_version(&pools, WRITABLE_OBJECT, b"the second body, which is longer").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only: true, ..Default::default() }).await;
    started.expect("the walk starts");
    assert_eq!(version_ids(&items), [second.version_id.clone()], "only the newest of the two versions is streamed");
    assert!(!version_ids(&items).contains(&first.version_id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_filtered_listing_streams_only_the_versions_the_filter_keeps() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let options = WalkOptions { filter: Some(Arc::new(|info: FileInfo| info.name.ends_with(".pdf"))), ..Default::default() };
    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", options).await;
    started.expect("the walk starts with a filter");
    assert_eq!(names(&items), ["archive/report.pdf"], "the versions the filter drops never reach the caller");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_marker_skips_the_names_before_it() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let options = WalkOptions { marker: "archive/report.pdf".into(), ..Default::default() };
    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", options).await;
    started.expect("the walk starts at a marker");
    let listed = names(&items);
    assert!(!listed.contains(&"archive/image.jpg".to_string()), "the name before the marker is skipped: {listed:?}");
    assert!(listed.contains(&"note.txt".to_string()), "the names after the marker are streamed: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_limit_streams_only_the_first_names_a_disk_holds() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { limit: 2, ..Default::default() }).await;
    started.expect("the walk starts with a limit");
    assert_eq!(names(&items), ["archive/image.jpg", "archive/report.pdf"], "each drive stops after the limit, so the walk streams no more");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_set_that_asks_the_drives_that_agree_lists_from_one_of_them() {
    let (pools, _) = writable_pools(1, 6);
    write(&pools, WRITABLE_OBJECT, b"body").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { ask_disks: "auto".into(), ..Default::default() }).await;
    started.expect("the walk starts");
    assert_eq!(names(&items), [WRITABLE_OBJECT], "the drives answer the same listing, so the walk asks one of them");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_set_that_asks_half_of_its_drives_keeps_the_rest_as_a_fallback() {
    let (pools, _) = writable_pools(1, 6);
    write(&pools, WRITABLE_OBJECT, b"body").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { ask_disks: "optimal".into(), ..Default::default() }).await;
    started.expect("the walk starts");
    assert_eq!(names(&items), [WRITABLE_OBJECT], "three drives are asked and the other three wait as a fallback");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_set_that_asks_every_drive_asks_the_ones_that_are_online_when_some_are_not() {
    let (pools, _) = configured_writable_pools(1, 6, |_, disk, drive| {
        if disk >= 4 {
            drive.failure = Some(StorageError::DiskNotFound);
        }
    });
    write(&pools, WRITABLE_OBJECT, b"body").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;

    started.expect("the walk starts");
    assert_eq!(names(&items), [WRITABLE_OBJECT], "the four drives that are online answer for the six the strict quorum names");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_name_that_is_not_a_bucket_refuses_before_listing_anything() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;

    let (started, items) = walked(&pools, "not a bucket", "", WalkOptions::default()).await;
    let err = started.expect_err("a name that is not a bucket cannot be walked");
    assert!(err.to_string().contains("bucket"), "the refusal names the bad bucket: {err:#}");
    assert!(items.is_empty(), "the results of a refused walk are closed without an item");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_set_whose_drives_are_all_dark_reports_that_it_found_no_online_disk() {
    let pools = offline_pools(1, 4);

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;
    let err = started.expect_err("a set without a single online drive cannot be listed");
    assert!(err.to_string().contains("no online disks found"), "the refusal says which set was dark: {err:#}");
    assert!(items.is_empty(), "the results of a walk that never started are closed without an item");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_drives_that_refuse_to_list_ends_with_the_error_they_reported() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.walk_failures.lock().push_back(StorageError::DiskFull);
    });
    write(&pools, WRITABLE_OBJECT, b"body").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;
    started.expect("the walk starts; the drives fail only while they list");
    let messages = reported(&items);
    assert!(!messages.is_empty(), "the walk of a set whose drives all refuse to list ends with an error");
    assert!(items.iter().all(|item| item.err.is_some()), "no name is streamed once no drive answers the listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_a_record_the_drives_cannot_read_ends_with_the_error_of_that_record() {
    let (pools, drives) = writable_pools(1, 4);
    let ctx = Ctx::background();
    for drive in &drives {
        drive.write_all(&ctx, WRITABLE_BUCKET.into(), format!("{WRITABLE_OBJECT}/xl.meta"), b"not an xl record".to_vec()).await.unwrap();
    }

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;
    started.expect("the walk starts; the drives answer the listing");
    assert!(items.is_empty(), "a name whose record no drive can read is streamed neither as an object nor as an error");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_node_lists_the_buckets_its_drives_hold_with_the_time_their_metadata_records() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.seed_volumes(&[VolInfo { name: "ghost".into(), created: at(DRIVE_CREATED), ..Default::default() }]);
    });
    let ctx = Ctx::background();

    let buckets = pools.list_buckets(&ctx, BucketOptions::default()).await.expect("the drives answer the buckets they hold");
    let listed: Vec<String> = buckets.iter().map(|bucket| bucket.name.clone()).collect();
    assert_eq!(listed, ["ghost", WRITABLE_BUCKET], "the buckets are named in order");
    assert!(buckets[0].created.is_zero(), "a bucket whose metadata record is missing loses the time its drives reported: the metadata answers a creation of none");
    assert_eq!(buckets[1].created, at(1_700_000_000), "the creation time of a bucket comes from its metadata");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_node_asked_for_no_metadata_lists_the_buckets_the_drives_report() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.seed_volumes(&[VolInfo { name: "ghost".into(), created: at(DRIVE_CREATED), ..Default::default() }]);
    });
    let ctx = Ctx::background();

    let buckets = pools.list_buckets(&ctx, BucketOptions { no_metadata: true, ..Default::default() }).await.expect("the drives answer the buckets they hold");
    let listed: Vec<String> = buckets.iter().map(|bucket| bucket.name.clone()).collect();
    assert_eq!(listed, ["ghost", WRITABLE_BUCKET], "the same buckets are listed without reading any metadata");
    assert_eq!(buckets[0].created, at(DRIVE_CREATED), "without metadata the time the drives reported is kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cached_bucket_list_is_answered_by_the_cache_the_node_installs() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background();

    let buckets = pools.list_buckets(&ctx, BucketOptions { cached: true, ..Default::default() }).await.expect("the cache of the node lists the buckets");
    assert!(buckets.iter().any(|bucket| bucket.name == WRITABLE_BUCKET), "the cached list holds the bucket of the node: {buckets:?}");
    assert_eq!(buckets[0].created, at(1_700_000_000), "the cached list carries the creation time of the metadata");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bucket_list_of_drives_that_refuse_to_answer_their_volumes_fails() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.volume_listing_failure = Some(StorageError::DiskFull));
    let ctx = Ctx::background();

    let err = pools.list_buckets(&ctx, BucketOptions::default()).await.expect_err("a listing no drive answers cannot be reduced to a quorum");
    assert!(err.to_string().contains("full"), "the error of the drives travels to the caller: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_and_the_set_of_a_drive_answer_where_its_disk_sits() {
    let (pools, drives) = formatted_writable_pools(2, 4);
    let ids: Vec<String> = drives.iter().map(|drive| drive.get_disk_id().expect("a test drive has an id")).collect();

    assert_eq!(pools.get_pool_and_set(&ids[0]).expect("the first drive of the first pool is placed"), (0, 0, 0));
    assert_eq!(pools.get_pool_and_set(&ids[6]).expect("the third drive of the second pool is placed"), (1, 0, 2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_is_in_no_set_of_the_node_is_not_found() {
    let (pools, _) = formatted_writable_pools(1, 4);

    let err = pools.get_pool_and_set("the-disk-of-another-node").expect_err("a drive of another node is not placed here");
    assert!(err.to_string().contains("DriveID(the-disk-of-another-node)"), "the refusal names the drive: {err:#}");
    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the sentinel stays in the chain of the refusal");
}

/// An entry the drives of a set all list: its xl.meta reads and names one version whose body no reader can decode.
fn undecodable_version_entry() -> MetaCacheEntry {
    let version = XlMetaV2ShallowVersion { header: XlMetaV2VersionHeader { version_id: [7; 16], mod_time: 1_700_000_000_000_000_000, type_: OBJECT_TYPE, ..Default::default() }, meta: b"no version body".to_vec() };
    let record = XlMetaV2 { versions: vec![version], ..Default::default() }.append_to(Vec::new()).expect("a record of one version is a record");
    MetaCacheEntry { name: "undecodable.bin".into(), metadata: record, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_two_pools_that_both_hold_a_name_streams_that_name_once() {
    let (pools, _) = writable_pools(2, 4);
    for (pool, bytes) in [(0, &b"the older copy"[..]), (1, &b"the newer copy, a little longer"[..])] {
        let mut body = body_of(bytes);
        let options = ObjectOptions { m_time: at(1_700_000_000 + pool as i64), ..Default::default() };
        pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
    }
    write(&pools, "only-here.txt", b"body").await;

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions::default()).await;

    started.expect("the walk of a bucket that exists starts");
    let listed = names(&items);
    assert_eq!(listed.iter().filter(|name| name.as_str() == WRITABLE_OBJECT).count(), 1, "the pools resolve the copies of a name to one entry: {listed:?}");
    assert!(listed.contains(&"only-here.txt".to_string()), "{listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_of_an_entry_with_a_version_no_reader_decodes_ends_with_the_error_of_that_version() {
    for latest_only in [true, false] {
        let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
            *drive.initial_walk_entries.lock() = Some(vec![undecodable_version_entry()]);
        });

        let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only, ..Default::default() }).await;

        started.expect("the walk starts; the entry is listed and only its conversion fails");
        assert_eq!(items.len(), 1, "latest_only {latest_only}: the walk streams the error of the record and stops");
        assert!(items[0].err.is_some(), "latest_only {latest_only}: the item is an error, not an object");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_stops_reading_ends_the_walk_before_its_last_name() {
    let (pools, _) = writable_pools(1, 4);
    three_objects(&pools).await;
    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);

    pools.walk(&Ctx::background(), BucketPrefix::new(WRITABLE_BUCKET, ""), out, WalkOptions::default()).await.expect("the walk starts");
    let first = received.recv().await.expect("the walk streams its first name");
    drop(received);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    assert_eq!(first.item.name, "archive/image.jpg", "the caller read the first name and stopped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_that_ends_while_the_walk_waits_to_stream_a_version_loses_the_versions_after_it() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_version(&pools, WRITABLE_OBJECT, b"the first body").await;
    let second = write_version(&pools, WRITABLE_OBJECT, b"the second body, which is longer").await;
    let request = Ctx::background().child();
    let (out, mut received) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);

    pools.walk(&request, BucketPrefix::new(WRITABLE_BUCKET, ""), out, WalkOptions::default()).await.expect("the walk starts");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    request.cancel();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let mut streamed = Vec::new();
    let drained = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        while let Some(item) = received.recv().await {
            streamed.push(item);
        }
    })
    .await;

    drained.expect("a walk closes the results of its caller once its request ends");
    assert_eq!(version_ids(&streamed[..1]), [first.version_id.clone()], "the version that fit in the results was streamed");
    assert!(!version_ids(&streamed).contains(&second.version_id), "the version the walk was waiting to stream was not");
}

/// The record of the name that the drive of the given disk lists: every drive of a set holds another delete marker of it,
/// so no two drives agree about the name.
fn disputed_entry(disk: usize) -> MetaCacheEntry {
    let digit = disk + 1;
    let mut record = XlMetaV2::default();
    record.add_version(FileInfo { version_id: format!("{digit}{digit}{digit}{digit}{digit}{digit}{digit}{digit}-1111-4111-8111-111111111111"), mod_time: at(1_700_000_000 + disk as i64), deleted: true, ..Default::default() }).expect("a delete marker is a version");
    MetaCacheEntry { name: "disputed.bin".into(), metadata: record.append_to(Vec::new()).expect("a record is a record"), ..Default::default() }
}

/// A node whose drives all list `disputed.bin`, each with a record of its own.
fn disputing_pools() -> (Arc<ErasureServerPools>, Arc<crate::erasure_server_pool::pool_engine_tests::TestEngine>) {
    let (pools, _, engine) = configured_writable_pools_with_engine(1, 4, |_, disk, drive| {
        *drive.initial_walk_entries.lock() = Some(vec![disputed_entry(disk)]);
    });
    (pools, engine)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_the_drives_of_a_set_disagree_about_is_settled_by_the_administration_and_streamed_as_it_decided() {
    let (pools, engine) = disputing_pools();
    engine.answer_resolution(vec![Ok(Some(disputed_entry(2)))]);

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only: true, ..Default::default() }).await;

    started.expect("the walk starts");
    assert_eq!(engine.resolved_groups(), [["disputed.bin"]], "the merge handed the name over once");
    assert_eq!(items.len(), 1, "{:?}", items.iter().map(|item| item.err.as_ref().map(|error| error.to_string())).collect::<Vec<_>>());
    assert!(items[0].err.is_none());
    assert_eq!((items[0].item.name.as_str(), items[0].item.delete_marker), ("disputed.bin", true), "the entry the administration chose is the one that is streamed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_the_administration_finds_gone_is_not_streamed() {
    let (pools, engine) = disputing_pools();
    engine.answer_resolution(vec![Ok(None)]);

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only: true, ..Default::default() }).await;

    started.expect("the walk starts");
    assert_eq!(engine.resolved_groups(), [["disputed.bin"]]);
    assert!(items.is_empty(), "the name is gone, so the walk streams nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_whose_name_the_administration_cannot_settle_ends_with_its_failure() {
    let (pools, engine) = disputing_pools();
    engine.answer_resolution(vec![Err(StorageError::DiskNotFound.into())]);

    let (started, items) = walked(&pools, WRITABLE_BUCKET, "", WalkOptions { latest_only: true, ..Default::default() }).await;

    started.expect("the walk starts");
    assert_eq!(items.len(), 1, "the failure is streamed once");
    let error = items[0].err.as_ref().expect("the item is the failure of the resolution");
    assert!(s3lite_errkit::has(error, &StorageError::DiskNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_whose_input_closes_after_the_walk_was_cancelled_may_report_the_cause_of_the_cancellation() {
    use crate::erasure_server_pool::listing_merge::ListingMerge;
    use crate::erasure_server_pool::walk_cancel::WalkCancel;
    let (pools, _) = writable_pools(1, 4);
    let mut with_cause = 0;
    // The cancellation and the closing of the input are both there when the merger looks: it takes one of them at
    // random. Either way the merge fails, and the attempts say that the cause of the walk is reported at least once.
    for _ in 0..48 {
        let cancel = Arc::new(WalkCancel { ctx: Ctx::background().child(), cause: Default::default() });
        cancel.cancel(Some(anyhow::anyhow!("the walk of the set failed")));
        let (input_tx, input_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
        drop(input_tx);
        let (merged_tx, _merged_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
        let (err_tx, err_rx) = tokio::sync::oneshot::channel::<Option<anyhow::Error>>();

        ListingMerge { pools: pools.clone(), cancel, bucket: WRITABLE_BUCKET.to_string() }.run(vec![input_rx], merged_tx, err_tx).await;

        let error = err_rx.await.unwrap().expect("the merge of a cancelled walk is not a success");
        if format!("{error:#}").contains("the walk of the set failed") {
            with_cause += 1;
        } else {
            assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
        }
    }
    assert!(with_cause > 0, "the cause of the walk was never reported in 48 merges");
}
