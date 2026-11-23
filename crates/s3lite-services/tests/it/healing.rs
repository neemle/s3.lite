//! Healing of objects on real drives: shards and metadata that are missing, damaged or outdated are rebuilt from the others.
use crate::drive_set::DriveSet;
use s3lite_admin_types::{HEAL_DEEP_SCAN, HealOpts};
use anyhow::anyhow;
use crate::prelude::Error;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_iam::passes;
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_pools::{HealEntryFn, HealListing};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectDeleter, done};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_xl_storage::host::XlStorageHost;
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
use std::path::PathBuf;

const BUCKET: &str = "bkt";

fn body_of(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 7 % 251) as u8).collect()
}

/// The first `part.1` below the directory of an object on a drive.
fn shard_file(set: &DriveSet, drive: usize, object: &str) -> PathBuf {
    let directory = set.directory(drive).join(BUCKET).join(object);
    std::fs::read_dir(&directory)
        .expect("object directory")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path().join("part.1"))
        .find(|candidate| candidate.exists())
        .expect("a shard file")
}

fn object_dir(set: &DriveSet, drive: usize, object: &str) -> PathBuf {
    set.directory(drive).join(BUCKET).join(object)
}

async fn heal(set: &DriveSet, object: &str, options: HealOpts) -> (s3lite_admin_types::HealResultItem, Option<Error>) {
    set.set.heal_object(&Ctx::background(), ObjectRef::new(BUCKET, object), "", options).await
}

fn states(drives: &s3lite_admin_types::HealResultDrives) -> Vec<String> {
    drives.drives.iter().map(|drive| drive.state.clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_directory_that_vanished_from_one_drive_is_healed_back() {
    let set = DriveSet::start("heal-missing").await;
    let body = body_of(300_000);
    set.put(BUCKET, "dir/obj", &body).await.unwrap();
    std::fs::remove_dir_all(object_dir(&set, 0, "dir/obj")).unwrap();

    let (result, error) = heal(&set, "dir/obj", HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(result.object, "dir/obj");
    assert_eq!(result.disk_count, 4);
    assert!(states(&result.before).iter().any(|state| state == "missing"), "{:?}", states(&result.before));
    assert!(states(&result.after).iter().all(|state| state == "ok"), "{:?}", states(&result.after));
    assert!(object_dir(&set, 0, "dir/obj").join("xl.meta").exists());
    assert_eq!(set.read(BUCKET, "dir/obj").await.unwrap(), body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_shard_is_found_by_the_deep_scan_and_rewritten() {
    let set = DriveSet::start("heal-bitrot").await;
    let body = body_of(300_000);
    set.put(BUCKET, "obj", &body).await.unwrap();
    let shard = shard_file(&set, 1, "obj");
    let original = std::fs::read(&shard).unwrap();
    let mut damaged = original.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0xff;
    std::fs::write(&shard, &damaged).unwrap();

    let (normal, error) = heal(&set, "obj", HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert!(states(&normal.before).iter().all(|state| state == "ok"), "a normal scan does not read the shards");
    assert_eq!(std::fs::read(&shard).unwrap(), damaged);

    let (deep, error) = heal(&set, "obj", HealOpts { scan_mode: HEAL_DEEP_SCAN, ..Default::default() }).await;
    assert!(error.is_none(), "{error:?}");
    assert!(states(&deep.before).iter().any(|state| state == "corrupt"), "{:?}", states(&deep.before));
    assert_eq!(std::fs::read(&shard).unwrap(), original, "the shard is rebuilt from the others");
    assert_eq!(set.read(BUCKET, "obj").await.unwrap(), body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dry_run_reports_what_is_wrong_and_writes_nothing() {
    let set = DriveSet::start("heal-dry").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    std::fs::remove_dir_all(object_dir(&set, 2, "obj")).unwrap();

    let (result, error) = heal(&set, "obj", HealOpts { dry_run: true, ..Default::default() }).await;
    assert!(error.is_none(), "{error:?}");
    assert!(states(&result.before).iter().any(|state| state == "missing"));
    assert!(!object_dir(&set, 2, "obj").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_inline_object_is_healed_into_the_metadata_of_the_drive() {
    let set = DriveSet::start("heal-inline").await;
    let body = body_of(100);
    set.put(BUCKET, "small", &body).await.unwrap();
    std::fs::remove_dir_all(object_dir(&set, 3, "small")).unwrap();

    let (_, error) = heal(&set, "small", HealOpts { no_lock: true, ..Default::default() }).await;
    assert!(error.is_none(), "{error:?}");
    assert!(object_dir(&set, 3, "small").join("xl.meta").exists());
    assert_eq!(set.read(BUCKET, "small").await.unwrap(), body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_that_exists_nowhere_is_reported_as_not_found() {
    let set = DriveSet::start("heal-gone").await;
    let (result, error) = heal(&set, "never-written", HealOpts::default()).await;
    let error = error.expect("an error");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some(), "an object is looked up as its null version: {error}");
    assert_eq!(result.bucket, BUCKET);
    let (_, error) = set.set.heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "never-written"), "9b3b5a52-2b0e-4f1e-8d57-3b6d6f8b1a11", HealOpts::default()).await;
    let error = error.expect("an error");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some(), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_that_lost_its_metadata_on_most_drives_is_dangling_and_removed() {
    let set = DriveSet::start("heal-dangling").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    for drive in 0..3 {
        std::fs::remove_dir_all(object_dir(&set, drive, "obj")).unwrap();
    }
    let (_, error) = heal(&set, "obj", HealOpts { dry_run: true, ..Default::default() }).await;
    assert!(error.is_some());
    assert!(object_dir(&set, 3, "obj").exists(), "a dry run keeps what is left");

    let (_, error) = heal(&set, "obj", HealOpts::default()).await;
    assert!(error.is_some());
    assert!(!object_dir(&set, 3, "obj").exists(), "the remains of a dangling object are deleted");
}

/// Empty directories as the legacy layout holds them (no xl.meta inside), on the given drives only.
fn make_empty_dirs(set: &DriveSet, object: &str, drives: &[usize]) {
    for drive in drives {
        std::fs::create_dir_all(object_dir(set, *drive, object)).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_directory_is_made_again_on_the_drive_that_lost_it() {
    let set = DriveSet::start("heal-dir").await;
    make_empty_dirs(&set, "folder", &[1, 2, 3]);
    let (result, error) = heal(&set, "folder/", HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(result.object, "folder/");
    assert_eq!(states(&result.before), ["missing", "ok", "ok", "ok"]);
    assert!(object_dir(&set, 0, "folder").is_dir());
    assert_eq!(states(&result.after), ["ok"; 4]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dangling_empty_directory_is_removed_only_when_asked() {
    let set = DriveSet::start("heal-dir-dangling").await;
    make_empty_dirs(&set, "folder", &[3]);
    let (_, kept) = heal(&set, "folder/", HealOpts { dry_run: true, remove: true, ..Default::default() }).await;
    assert!(kept.is_some());
    assert!(object_dir(&set, 3, "folder").exists(), "a dry run removes nothing");
    let (_, left) = heal(&set, "folder/", HealOpts::default()).await;
    assert!(left.is_some());
    assert!(object_dir(&set, 3, "folder").exists(), "nothing is removed unless asked");
    let (_, removed) = heal(&set, "folder/", HealOpts { remove: true, ..Default::default() }).await;
    assert!(removed.is_some());
    assert!(!object_dir(&set, 3, "folder").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dry_run_of_a_directory_reports_the_missing_and_the_offline_drive_and_creates_nothing() {
    let set = DriveSet::start("heal-dir-dry").await;
    make_empty_dirs(&set, "folder", &[0, 2, 3]);
    set.drives[2].go_offline();
    let (result, error) = heal(&set, "folder/", HealOpts { dry_run: true, ..Default::default() }).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(states(&result.before), ["ok", "missing", "offline", "ok"]);
    assert!(!object_dir(&set, 1, "folder").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_missed_an_overwrite_gets_the_new_version() {
    let set = DriveSet::start("heal-outdated").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    set.drives[0].go_offline();
    let newer = body_of(200_000).into_iter().rev().collect::<Vec<u8>>();
    set.put(BUCKET, "obj", &newer).await.unwrap();
    set.drives[0].clear();

    let (_, error) = heal(&set, "obj", HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    set.drives[1].go_offline();
    set.drives[2].go_offline();
    assert_eq!(set.read(BUCKET, "obj").await.unwrap(), newer, "drive 0 and drive 3 alone serve the new version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_heal_whose_drive_cannot_take_the_data_fails() {
    let set = DriveSet::start("heal-rename").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    std::fs::remove_dir_all(object_dir(&set, 0, "obj")).unwrap();
    set.drives[0].fail("rename_data", || StorageError::FaultyDisk);
    let (_, error) = heal(&set, "obj", HealOpts::default()).await;
    assert!(error.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn data_directories_the_metadata_no_longer_names_are_removed_as_abandoned() {
    let set = DriveSet::start("heal-abandoned").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    let abandoned = object_dir(&set, 0, "obj").join("0d5a2d3c-6b5e-4d0e-9a39-0f6e4e0d5a11");
    std::fs::create_dir_all(&abandoned).unwrap();
    std::fs::write(abandoned.join("part.1"), b"left behind").unwrap();

    let ctx = Ctx::background();
    set.set.check_abandoned_parts(&ctx, BUCKET, "obj", &HealOpts { remove: false, ..Default::default() }).await.unwrap();
    assert!(abandoned.exists(), "nothing is removed unless asked");
    set.set.check_abandoned_parts(&ctx, BUCKET, "obj", &HealOpts { remove: true, dry_run: true, ..Default::default() }).await.unwrap();
    assert!(abandoned.exists(), "a dry run removes nothing");
    set.set.check_abandoned_parts(&ctx, BUCKET, "obj", &HealOpts { remove: true, no_lock: true, ..Default::default() }).await.unwrap();
    assert!(!abandoned.exists());
    assert_eq!(set.read(BUCKET, "obj").await.unwrap(), body_of(300_000));
}

fn collecting_healer(names: &std::sync::Arc<parking_lot::Mutex<Vec<String>>>, fail_on: Option<&'static str>) -> HealEntryFn {
    let names = names.clone();
    std::sync::Arc::new(move |_bucket: String, entry: MetaCacheEntry, _mode| {
        let names = names.clone();
        Box::pin(async move {
            names.lock().push(entry.name.clone());
            if fail_on == Some(entry.name.as_str()) { Err(anyhow::anyhow!("the heal of {} failed", entry.name)) } else { Ok(()) }
        })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_listing_heal_visits_every_object_below_the_prefix() {
    let set = DriveSet::start("heal-list").await;
    for object in ["a", "dir/b", "dir/sub/c"] {
        set.put(BUCKET, object, &body_of(1000)).await.unwrap();
    }
    std::fs::remove_dir_all(object_dir(&set, 0, "dir/b")).unwrap();
    let ctx = Ctx::background();
    let listing = |prefix, recursive| HealListing { bucket: BUCKET, prefix, recursive, scan_mode: s3lite_admin_types::HEAL_NORMAL_SCAN };

    let everything = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    set.set.list_and_heal(&ctx, listing("", true), collecting_healer(&everything, None)).await.expect("listing");
    let objects_of = |names: &std::sync::Arc<parking_lot::Mutex<Vec<String>>>| {
        let mut seen: Vec<String> = names.lock().iter().filter(|name| !name.ends_with('/')).cloned().collect();
        seen.sort();
        seen.dedup();
        seen
    };
    assert_eq!(objects_of(&everything), ["a", "dir/b", "dir/sub/c"]);

    let below = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    set.set.list_and_heal(&ctx, listing("dir/", true), collecting_healer(&below, None)).await.expect("listing");
    assert_eq!(objects_of(&below), ["dir/b", "dir/sub/c"]);

    let exact = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    set.set.list_and_heal(&ctx, listing("dir/b", false), collecting_healer(&exact, None)).await.expect("listing");
    assert!(exact.lock().iter().all(|name| name == "dir/b"));
    assert!(!exact.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_heal_stops_the_listing_and_a_set_without_drives_cannot_be_listed() {
    let set = DriveSet::start("heal-list-fail").await;
    for index in 0..20 {
        set.put(BUCKET, &format!("obj{index:02}"), &body_of(100)).await.unwrap();
    }
    let ctx = Ctx::background();
    let names = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let listing = HealListing { bucket: BUCKET, prefix: "", recursive: true, scan_mode: s3lite_admin_types::HEAL_NORMAL_SCAN };
    let result = set.set.list_and_heal(&ctx, listing, collecting_healer(&names, Some("obj03"))).await;
    assert!(result.is_err() || names.lock().len() < 20 * 4, "the listing ends early: {result:?}");

    for drive in &set.drives {
        drive.go_offline();
    }
    let listing = HealListing { bucket: BUCKET, prefix: "", recursive: true, scan_mode: s3lite_admin_types::HEAL_NORMAL_SCAN };
    let error = set.set.list_and_heal(&ctx, listing, collecting_healer(&names, None)).await.unwrap_err();
    assert!(error.to_string().contains("No non-healing drives"), "{error}");
}

fn marker_options() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_marker_that_vanished_from_a_drive_is_healed_back() {
    let set = DriveSet::start("heal-marker").await;
    set.put(BUCKET, "obj", &body_of(1000)).await.unwrap();
    let marker = set.set.delete_object(BUCKET, "obj", marker_options()).await.expect("a delete marker");
    assert!(marker.delete_marker && !marker.version_id.is_empty());
    let xl_meta = object_dir(&set, 0, "obj").join("xl.meta");
    let before = std::fs::read(&xl_meta).unwrap();
    std::fs::remove_file(&xl_meta).unwrap();

    let (result, error) = set.set.heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "obj"), &marker.version_id, HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(states(&result.before), ["missing", "ok", "ok", "ok"]);
    assert!(xl_meta.exists(), "the metadata of the marker is written again");
    assert!(std::fs::read(&xl_meta).unwrap().len() < before.len(), "only the healed version is in it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_whose_data_is_gone_on_most_drives_is_dangling_and_removed() {
    let set = DriveSet::start("heal-parts-lost").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    for drive in 0..3 {
        std::fs::remove_file(shard_file(&set, drive, "obj")).unwrap();
    }
    let (_, error) = heal(&set, "obj", HealOpts { remove: true, ..Default::default() }).await;
    assert!(error.is_some());
    assert!(!object_dir(&set, 3, "obj").exists(), "the metadata that is left names data nobody has");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_heal_that_cannot_write_on_the_drive_that_needs_it_reports_all_drives_failed() {
    let set = DriveSet::start("heal-no-write").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    std::fs::remove_dir_all(object_dir(&set, 0, "obj")).unwrap();
    set.drives[0].fail_create_file_after_reading(|| StorageError::FaultyDisk);
    let (_, error) = heal(&set, "obj", HealOpts::default()).await;
    assert!(error.is_some(), "the only drive that needed the data could not take it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_fails_while_the_data_is_written_is_left_out_and_the_others_are_healed() {
    let set = DriveSet::start("heal-partial-write").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    std::fs::remove_dir_all(object_dir(&set, 0, "obj")).unwrap();
    std::fs::remove_dir_all(object_dir(&set, 1, "obj")).unwrap();
    set.drives[1].fail("create_file", || StorageError::FaultyDisk);
    let (_, error) = heal(&set, "obj", HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert!(object_dir(&set, 0, "obj").join("xl.meta").exists());
    assert!(!object_dir(&set, 1, "obj").join("xl.meta").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_heal_of_a_set_with_more_drives_than_the_object_was_written_to_is_refused() {
    let set = DriveSet::start("heal-distribution").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    std::fs::remove_dir_all(object_dir(&set, 0, "obj")).unwrap();
    let mut wider = (*set.set).clone();
    let disks = (set.set.get_disks)();
    let endpoints = (set.set.get_endpoints)();
    let (mut wider_disks, mut wider_endpoints) = (disks.clone(), endpoints.clone());
    wider_disks.push(disks[0].clone());
    wider_endpoints.push(endpoints[0].clone());
    wider.get_disks = std::sync::Arc::new(move || wider_disks.clone());
    wider.get_endpoints = std::sync::Arc::new(move || wider_endpoints.clone());
    let (_, error) = wider.heal_object(&Ctx::background(), ObjectRef::new(BUCKET, "obj"), "", HealOpts::default()).await;
    let error = error.expect("an error");
    assert!(error.to_string().contains("unexpected file distribution"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn subscribers_of_the_heal_trace_see_every_pass_with_its_outcome() {
    let set = DriveSet::start("heal-trace").await;
    set.put(BUCKET, "obj", &body_of(300_000)).await.unwrap();
    let (sender, mut received) = tokio::sync::mpsc::channel(16);
    let done = tokio_util::sync::CancellationToken::new();
    set.server.app.tele.trace.subscribe(s3lite_admin_types::TRACE_HEALING, sender, done.clone(), None).expect("subscribed");

    heal(&set, "obj", HealOpts { dry_run: true, ..Default::default() }).await;
    let healed = received.recv().await.expect("a trace");
    assert_eq!(healed.func_name, "heal.Object");
    assert_eq!(healed.path, "bkt/obj");
    assert_eq!(healed.custom.get("dry").map(String::as_str), Some("true"));
    assert!(healed.error.is_empty());

    std::fs::remove_dir_all(object_dir(&set, 0, "obj")).unwrap();
    set.drives[0].fail_create_file_after_reading(|| StorageError::FaultyDisk);
    heal(&set, "obj", HealOpts::default()).await;
    let mut passes = Vec::new();
    while let Ok(Some(trace)) = tokio::time::timeout(std::time::Duration::from_millis(300), received.recv()).await {
        if trace.func_name == "heal.Object" {
            passes.push(trace);
        }
        if passes.last().is_some_and(|trace| !trace.error.is_empty()) {
            break;
        }
    }
    assert!(passes.iter().any(|trace| !trace.error.is_empty()), "the trace carries the error of a failed pass: {} traces", passes.len());

    set.set.check_abandoned_parts(&Ctx::background(), BUCKET, "obj", &HealOpts { remove: true, ..Default::default() }).await.unwrap();
    let cleanup = received.recv().await.expect("a trace");
    assert_eq!(cleanup.func_name, "heal.CheckAbandonedParts");
    done.cancel();
}
