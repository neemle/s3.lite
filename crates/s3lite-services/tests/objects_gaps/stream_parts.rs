//! The read of the cache blocks of a listing from the drives of a set (the stream a listing page continues from): the entries it
//! returns for a marker and a limit, how it waits for a block that cannot be read yet and when it gives up.
use crate::bed::is_a;
use crate::drive_set::DriveSet;
use anyhow::anyhow;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::ports::object::{ListObjectsArgs, ObjectLayer};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::BucketMetadataStore;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, PoolDecommissionControl, RemoteTargetAdministration};
use s3lite_types::cmd::storage_errors::StorageError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_metacache::cmd::MetaCacheEntriesSorted;
use s3lite_types::cmd::InsufficientReadQuorum;
use std::time::Duration;

const BUCKET: &str = "bkt";
const KEYS: [&str; 6] = ["k01", "k02", "k03", "k04", "k05", "k06"];
const CACHED: [&str; 5] = ["k02", "k03", "k04", "k05", "k06"];

fn names(entries: &MetaCacheEntriesSorted) -> Vec<String> {
    entries.entries.0.iter().map(|entry| entry.name.clone()).collect()
}

fn path_of_block(set: &DriveSet, drive: usize, id: &str) -> std::path::PathBuf {
    set.system_directory(drive).join("buckets").join(BUCKET).join(".metacache").join(id).join("block-0.s2")
}

/// A set with six objects whose listing, by pages of two keys, left a cache on the drives; the id of the cache.
async fn set_with_cache(tag: &str) -> (DriveSet, String) {
    let set = DriveSet::start(tag).await;
    for key in KEYS {
        set.put(BUCKET, key, b"data").await.expect("object");
    }
    let objects = set.server.objects();
    let ctx = Ctx::background().with_timeout(Duration::from_secs(40));
    let first = objects.list_objects(&ctx, ListObjectsArgs { bucket: BUCKET, prefix: "", marker: "", delimiter: "", max_keys: 2 }).await.expect("first page");
    let second = objects.list_objects(&ctx, ListObjectsArgs { bucket: BUCKET, prefix: "", marker: &first.next_marker, delimiter: "", max_keys: 2 }).await.expect("second page");
    ctx.cancel();
    let id = second.next_marker.split("id:").nth(1).and_then(|rest| rest.split(',').next()).expect("the id of the cache").to_string();
    // the blocks are written behind the page: wait for the scan to finish
    let caches = set.set.deps.metacache.clone();
    for _ in 0..400 {
        let known = caches.get_bucket(&Ctx::background(), BUCKET).await.clone_caches();
        let written = (0..4).all(|drive| path_of_block(&set, drive, &id).exists());
        if written && known.get(&id).is_some_and(|cache| cache.status == s3lite_metacache::cmd::SCAN_STATE_SUCCESS) {
            return (set, id);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the listing cache {id} was not written");
}

fn options(id: &str) -> ListPathOptions {
    ListPathOptions { id: id.to_string(), bucket: BUCKET.to_string(), recursive: true, limit: 100, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_blocks_of_a_cache_give_the_entries_of_the_listing_from_a_marker_up_to_a_limit() {
    let (set, id) = set_with_cache("sp-entries").await;
    let ctx = Ctx::background().with_timeout(Duration::from_secs(30));

    let (all, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;
    // the cache of the second page starts at the marker of the page: it does not hold what the first page listed
    assert_eq!(names(&all), CACHED);
    assert!(error.as_ref().is_none_or(|error| s3lite_errkit::is_stream_end(error)), "the end of the cache is the end of the stream: {error:?}");

    let (limited, error) = set.set.stream_metadata_parts(&ctx, ListPathOptions { limit: 3, ..options(&id) }).await;
    assert_eq!(names(&limited), ["k02", "k03", "k04"]);
    assert!(error.is_none(), "a listing that stops within the cache has no error: {error:?}");

    let (resumed, _) = set.set.stream_metadata_parts(&ctx, ListPathOptions { marker: "k04".to_string(), ..options(&id) }).await;
    assert_eq!(names(&resumed), ["k04", "k05", "k06"]);

    let (beyond, error) = set.set.stream_metadata_parts(&ctx, ListPathOptions { marker: "zzz".to_string(), ..options(&id) }).await;
    assert!(names(&beyond).is_empty());
    assert!(error.as_ref().is_some_and(|error| s3lite_errkit::is_stream_end(error)), "a marker beyond the end of the cache ends the stream: {error:?}");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_cannot_be_read_by_a_quorum_is_waited_for_and_read_once_the_drives_answer() {
    let (set, id) = set_with_cache("sp-recover").await;
    set.drives[0].go_offline();
    for drive in &set.drives[1..] {
        drive.fail("read_xl", || StorageError::FaultyDisk);
        drive.fail("read_version", || StorageError::FaultyDisk);
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(60));
    let reading = {
        let (set, ctx, id) = (set.set.clone(), ctx.clone(), id.clone());
        tokio::spawn(async move { set.stream_metadata_parts(&ctx, options(&id)).await })
    };
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!reading.is_finished(), "the stream waits for the drives");

    for drive in &set.drives[1..] {
        drive.clear();
    }
    let (entries, error) = reading.await.expect("the stream");

    assert_eq!(names(&entries), CACHED, "the listing went on from the block as soon as a drive had it");
    assert!(error.as_ref().is_none_or(|error| s3lite_errkit::is_stream_end(error)), "{error:?}");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_block_that_fails_for_another_reason_than_a_missing_quorum_is_retried_once_and_then_reported() {
    let (set, id) = set_with_cache("sp-other").await;
    for drive in &set.drives {
        drive.fail_with("read_xl", || anyhow::anyhow!("the drive went up in smoke"));
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(30));

    let (entries, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;

    assert!(names(&entries).is_empty());
    let error = error.expect("the failure is reported to the listing");
    assert!(format!("{error:#}").contains("reading first part metadata"), "{error:#}");
    assert!(!is_a::<InsufficientReadQuorum>(&error));
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cache_the_node_does_not_know_stops_the_stream_with_the_state_of_the_listing() {
    let (set, _) = set_with_cache("sp-unknown").await;
    let ctx = Ctx::background().with_timeout(Duration::from_secs(30));

    let (entries, error) = set.set.stream_metadata_parts(&ctx, options("6b9f2c1e-7a53-4f0e-9a41-0d2c3b4a5f60")).await;

    assert!(names(&entries).is_empty());
    let error = error.expect("no listing runs under that id");
    assert!(format!("{error:#}").contains("remote listing canceled"), "{error:#}");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_waits_for_a_block_that_is_gone_until_its_caller_gives_up() {
    let (set, id) = set_with_cache("sp-gone").await;
    for drive in 0..4 {
        std::fs::remove_dir_all(path_of_block(&set, drive, &id).parent().expect("directory of the block")).expect("the blocks of the cache");
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(2));

    let (entries, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;

    assert!(names(&entries).is_empty());
    assert!(error.is_some(), "the caller gave up: the stream ends with an error");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_of_a_canceled_context_returns_at_once_with_the_cancellation() {
    let (set, id) = set_with_cache("sp-canceled").await;
    let ctx = Ctx::background().child();
    ctx.cancel();

    let (entries, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;

    assert!(names(&entries).is_empty());
    assert!(error.is_some_and(|error| s3lite_ctx::is_canceled(&error)));
}
