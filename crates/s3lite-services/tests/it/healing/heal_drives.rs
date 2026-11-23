use crate::prelude::*;
use crate::drive_set::DriveSet;
use s3lite_admin_types::{HEAL_DEEP_SCAN, HealOpts};
use std::path::PathBuf;
use crate::healing::constants::BUCKET;
use crate::healing::an_drive::{body_of, collecting_healer, heal, object_dir, shard_file, states};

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
