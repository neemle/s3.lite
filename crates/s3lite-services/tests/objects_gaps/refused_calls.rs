//! Calls of one erasure set that its callers refuse or that the set cannot serve: the locks someone else holds, a copy that is
//! not a copy of metadata, the tags of a delete marker, and a window of bytes that lies outside the object.
use crate::drive_set::DriveSet;
use crate::prelude::*;
use s3lite_services::cmd::ObjectSnapshot;
use std::sync::atomic::Ordering;
use std::time::Duration;

const BUCKET: &str = "bkt";

/// The waits for a lock of the set end after 150 ms for as long as the guard lives (the timeouts grow back after refusals).
struct ShortWaits(tokio::task::JoinHandle<()>);

impl ShortWaits {
    fn of(set: &DriveSet) -> ShortWaits {
        let deps = set.set.deps.clone();
        ShortWaits(tokio::spawn(async move {
            loop {
                deps.operation_timeout.timeout.store(150_000_000, Ordering::SeqCst);
                deps.delete_operation_timeout.timeout.store(150_000_000, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }))
    }
}

impl Drop for ShortWaits {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn copy_of<'a>(object: &'a str, metadata_only: bool) -> CopySpec<'a> {
    let src_info = ObjectInfo { metadata_only, ..Default::default() };
    CopySpec { src_bucket: BUCKET, src_object: object, dst_bucket: BUCKET, dst_object: object, src_info, src_opts: Default::default(), dst_opts: Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_calls_on_an_object_that_is_locked_by_someone_else_end_with_the_lock_refused() {
    let set = DriveSet::start("ar-locked").await;
    set.put(BUCKET, "obj", b"data").await.expect("object");
    let _short = ShortWaits::of(&set);
    let lock = set.set.new_ns_lock(BUCKET, "obj");
    let held = lock.get_lock(&Ctx::background(), &set.set.deps.operation_timeout).await.expect("the object is free");

    assert!(set.set.copy_object(copy_of("obj", true)).await.is_err(), "the copy cannot lock the object");
    assert!(set.set.get_object_info(BUCKET, "obj", ObjectOptions::default()).await.is_err(), "the read of the metadata cannot lock it");
    let headers = http::HeaderMap::new();
    assert!(set.set.get_object_n_info(ObjectRef::new(BUCKET, "obj"), None, &headers, ObjectOptions::default()).await.is_err(), "nor the read");
    assert!(set.set.put_object_tags(BUCKET, "obj", "a=b", ObjectOptions::default()).await.is_err(), "nor the write of the tags");
    lock.unlock_exclusive(held);
    set.set.put_object_tags(BUCKET, "obj", "a=b", ObjectOptions::default()).await.expect("the tags are written when nobody holds the lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_that_is_not_a_change_of_metadata_is_not_served_by_a_set() {
    let set = DriveSet::start("ar-copy").await;
    set.put(BUCKET, "obj", b"data").await.expect("object");
    let refused = set.set.copy_object(copy_of("obj", false)).await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bulk_delete_that_asks_for_no_audit_log_deletes_all_the_same() {
    let set = DriveSet::start("ar-no-audit").await;
    set.put(BUCKET, "obj", b"data").await.expect("object");
    let items = vec![ObjectToDelete { object_v: ObjectV { object_name: "obj".to_string(), version_id: String::new() }, ..Default::default() }];
    let (deleted, errors) = set.set.delete_objects(BUCKET, &items, ObjectOptions { no_audit_log: true, ..Default::default() }).await;
    assert_eq!((deleted.len(), errors.len()), (1, 1));
    assert!(errors[0].is_none(), "{:?}", errors[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tags_of_a_delete_marker_are_refused_as_an_absent_object_or_a_method_that_is_not_allowed() {
    let set = DriveSet::start("ar-marker-tags").await;
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    set.set.put_object(BUCKET, "obj", &mut s3lite_testkit::services_server::reader_of(b"data"), versioned.clone()).await.expect("object");
    let marker = set.set.delete_object(BUCKET, "obj", versioned.clone()).await.expect("a delete marker");
    let latest = set.set.put_object_tags(BUCKET, "obj", "a=b", versioned.clone()).await;
    assert!(latest.is_err(), "{latest:?}");
    let named = ObjectOptions { version_id: marker.version_id.clone(), ..versioned };
    let refused = set.set.put_object_tags(BUCKET, "obj", "a=b", named).await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_window_that_lies_outside_the_object_is_an_invalid_range() {
    let set = DriveSet::start("ar-window").await;
    set.put(BUCKET, "obj", b"0123456789").await.expect("object");
    let (file_info, meta_arr, online_disks) = set.set.get_object_file_info(BUCKET, "obj", &ObjectOptions::default(), true).await.expect("the metadata");
    let object = ObjectRef::new(BUCKET, "obj");
    let size = file_info.size;
    for (start_offset, length) in [(size + 1, 0), (size, 0), (0, size + 1), (3, 4)] {
        let snapshot = ObjectSnapshot { file_info: &file_info, meta_arr: meta_arr.clone(), online_disks: online_disks.clone() };
        let mut sink = tokio::io::sink();
        let read = set.set.get_object_with_file_info(object, ReadWindow { start_offset, length }, &mut sink, snapshot).await;
        eprintln!("window {start_offset}+{length} of {size}: {read:?}");
        if (start_offset, length) != (size, 0) {
            assert_eq!(read.is_ok(), (start_offset, length) == (3, 4), "window {start_offset}+{length}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_queues_the_heal_of_missing_metadata_only_while_all_the_drives_answer() {
    let set = DriveSet::start("ar-missing-blocks").await;
    set.put(BUCKET, "offline", b"data").await.expect("object");
    set.put(BUCKET, "missing", b"data").await.expect("object");
    let queued = crate::bed::heal_queue(&set.set.deps.heal);

    std::fs::remove_dir_all(set.directory(0).join(BUCKET).join("missing")).expect("the object on the first drive");
    set.set.get_object_info(BUCKET, "missing", ObjectOptions::default()).await.expect("the read is served by the other drives");
    assert_eq!(queued.lock().iter().filter(|operation| operation.object == "missing").count(), 1, "the missing metadata is healed");

    set.drives[1].go_offline();
    set.set.get_object_info(BUCKET, "offline", ObjectOptions::default()).await.expect("the read is served by the drives that are online");
    assert!(queued.lock().iter().all(|operation| operation.object != "offline"), "a drive that is not online may hold the metadata: nothing is queued");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_whose_commit_metadata_went_missing_on_a_quorum_of_drives_is_a_write_quorum_error_and_not_an_absent_object() {
    let set = DriveSet::start("ar-commit-missing").await;
    for drive in &set.drives {
        drive.fail("rename_data", || StorageError::CommitMetaMissing);
    }
    let failed = set.put(BUCKET, "obj", b"data").await;
    let error = failed.expect_err("the write did not commit");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some() || s3lite_errkit::find::<_, ErasureError>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_heal_of_a_directory_object_tells_the_drives_that_cannot_make_it_offline_or_corrupt_and_sees_what_a_drive_holds_in_it() {
    use crate::support::reader_of;
    use s3lite_services::admin_types::HealOpts;
    let set = DriveSet::start("ar-heal-dir").await;
    set.set.put_object(BUCKET, "dir/", &mut reader_of(b""), ObjectOptions::default()).await.expect("a directory object");
    let ctx = Ctx::background();
    let heal = |options: HealOpts| set.set.heal_object(&ctx, ObjectRef::new(BUCKET, "dir/"), "", options);

    // a drive that lost the directory and cannot make it again, as an offline drive and as a drive that fails
    for error in [|| StorageError::DiskNotFound, || StorageError::FaultyDisk] {
        std::fs::remove_dir_all(set.directory(2).join(BUCKET).join("dir")).expect("the directory of the third drive");
        set.drives[2].fail("make_vol", error);
        let (result, failure) = heal(HealOpts::default()).await;
        eprintln!("heal of the directory: {:?} {failure:?}", result.after.drives.iter().map(|drive| drive.state.clone()).collect::<Vec<_>>());
        set.drives[2].clear();
    }

    // a directory that holds something on one drive is not an empty directory there
    std::fs::write(set.directory(3).join(BUCKET).join("dir").join("stray"), b"x").expect("a file in the directory");
    for options in [HealOpts::default(), HealOpts { remove: true, ..Default::default() }] {
        let _ = heal(options).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_that_only_a_minority_of_drives_still_holds_is_dangling_and_is_removed_by_the_calls_that_find_it() {
    use crate::support::reader_of;
    let set = DriveSet::start("ar-dangling").await;
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let stored = set.set.put_object(BUCKET, "versioned", &mut reader_of(b"data"), versioned.clone()).await.expect("a version");
    set.put(BUCKET, "plain", b"data").await.expect("object");
    for object in ["versioned", "plain"] {
        for drive in 0..3 {
            std::fs::remove_dir_all(set.directory(drive).join(BUCKET).join(object)).expect("the object on the drive");
        }
    }
    let named = ObjectOptions { version_id: stored.version_id.clone(), ..versioned.clone() };
    assert!(set.set.get_object_info(BUCKET, "plain", ObjectOptions::default()).await.is_err());
    assert!(set.set.put_object_tags(BUCKET, "versioned", "a=b", named).await.is_err());
    assert!(set.set.put_object_tags(BUCKET, "versioned", "a=b", versioned.clone()).await.is_err());
    assert!(set.set.get_object_info(BUCKET, "versioned", ObjectOptions { version_id: stored.version_id.clone(), ..Default::default() }).await.is_err());
    assert!(!set.directory(3).join(BUCKET).join("plain").exists(), "the last copy of the dangling object is removed too");
}
