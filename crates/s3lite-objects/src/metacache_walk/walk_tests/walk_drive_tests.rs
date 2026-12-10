use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn heal_removes_a_version_with_too_many_missing_shards_only_after_a_dry_run() {
    use crate::{admin_types::{DRIVE_STATE_MISSING, DRIVE_STATE_OK, HealOpts}, is_err_version_not_found};
    use s3lite_ports::ports::object::ObjectRef;

    let (set, directories) = heal_drive_set();
    let (version, file, _) = write_streamed_report(&set, 768 * 1024).await;
    let object = ObjectRef::new(BUCKET, "report.csv");
    let roots: Vec<_> = directories.iter().map(|directory| directory.0.join(object.bucket).join(object.object)).collect();
    for directory in &roots[..3] {
        std::fs::remove_file(directory.join(&file.data_dir).join("part.1")).unwrap();
    }

    let ctx = Ctx::background();
    let dry_run = HealOpts { dry_run: true, ..Default::default() };
    let (reported, error) = set.heal_object(&ctx, object, &version.version_id, dry_run).await;
    assert!(error.is_none(), "{error:?}");
    assert!(reported.before.drives[..3].iter().all(|drive| drive.state == DRIVE_STATE_MISSING));
    assert_eq!(reported.before.drives[3].state, DRIVE_STATE_OK);
    assert!(roots.iter().all(|directory| directory.join(XL_STORAGE_FORMAT_FILE).is_file()));

    let (_, error) = set.heal_object(&ctx, object, &version.version_id, HealOpts::default()).await;
    let error = error.unwrap();
    assert!(is_err_version_not_found(&error), "{error:#}");
    let error = set.get_object_info(object.bucket, object.object, version).await.unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:#}");
    assert!(roots.iter().all(|directory| !directory.join(XL_STORAGE_FORMAT_FILE).exists()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reads_and_heals_refuse_a_version_from_a_different_erasure_set_layout() {
    use crate::{FileInfoOpts, ObjectOptions, admin_types::HealOpts, get_file_info, new_file_info};
    use s3lite_ports::ports::object::ObjectRef;

    let (set, directories) = heal_drive_set();
    let object = ObjectRef::new(BUCKET, "report.csv");
    let mut info = object_info();
    info.erasure = new_file_info(object.object, 3, 2).erasure;
    info.transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive-key".into();
    info.transition_version_id = "remote-revision-1".into();
    let roots: Vec<_> = directories.iter().map(|directory| directory.0.join(object.bucket).join(object.object)).collect();
    for (index, root) in roots[..3].iter().enumerate() {
        let mut shard = info.clone();
        shard.erasure.index = info.erasure.distribution[index];
        let mut metadata = XlMetaV2::default();
        metadata.add_version(shard).unwrap();
        std::fs::create_dir(root).unwrap();
        std::fs::write(root.join(XL_STORAGE_FORMAT_FILE), metadata.append_to(Vec::new()).unwrap()).unwrap();
    }

    let options = ObjectOptions { version_id: info.version_id.clone(), versioned: true, ..Default::default() };
    let error = set.get_object_info(object.bucket, object.object, options).await.unwrap_err();
    assert!(error.to_string().contains("unexpected file distribution"), "{error:#}");
    let (_, error) = set.heal_object(&Ctx::background(), object, &info.version_id, HealOpts::default()).await;
    let error = error.unwrap();
    assert!(error.to_string().contains("unexpected file distribution"), "{error:#}");

    for root in &roots[..3] {
        let bytes = std::fs::read(root.join(XL_STORAGE_FORMAT_FILE)).unwrap();
        let kept = get_file_info(&bytes, object.bucket, object.object, &info.version_id, FileInfoOpts::default()).unwrap();
        assert_eq!(kept.erasure.distribution, info.erasure.distribution);
        assert_eq!(kept.transition_version_id, info.transition_version_id);
    }
    assert!(!roots[3].exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn healing_an_archived_version_removes_shards_from_the_drive_that_missed_the_transition() {
    use crate::admin_types::{DRIVE_STATE_MISSING, DRIVE_STATE_OK, HealOpts};
    use crate::internal::bucket::lifecycle;
    use s3lite_ports::ports::object::ObjectRef;
    use s3lite_ports::ports::storage::{DeleteVersionOpts, StoragePath, VersionLoc};

    let (set, directories) = heal_drive_set();
    let (version, mut file, _) = write_streamed_report(&set, 768 * 1024).await;
    let object = ObjectRef::new(BUCKET, "report.csv");
    let path = StoragePath::new(object.bucket, object.object);
    let stale_part = directories[3].0.join(object.bucket).join(object.object).join(&file.data_dir).join("part.1");
    file.transition_status = lifecycle::TRANSITION_COMPLETE.into();
    file.transition_tier = "archive".into();
    file.transitioned_obj_name = "archive-key".into();
    file.transition_version_id = "remote-revision-1".into();
    let drives = set.get_disks();
    let ctx = Ctx::background();
    for drive in drives[..3].iter().flatten() {
        let options = DeleteVersionOpts { force_del_marker: false, opts: crate::DeleteOptions::default() };
        drive.delete_version(&ctx, path.clone(), file.clone(), options).await.unwrap();
    }
    assert!(stale_part.is_file());

    let (reported, error) = set.heal_object(&ctx, object, &version.version_id, HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(reported.before.drives[3].state, DRIVE_STATE_MISSING);
    assert_eq!(reported.after.drives[3].state, DRIVE_STATE_OK);
    assert!(!stale_part.exists());
    let location = VersionLoc { path, version_id: version.version_id, ..Default::default() };
    let healed = drives[3].as_ref().unwrap().read_version(&ctx, location, crate::ReadOptions::default()).await.unwrap();
    assert!(healed.is_remote());
    assert_eq!(healed.transitioned_obj_name, file.transitioned_obj_name);
    assert_eq!(healed.transition_version_id, file.transition_version_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trash_cleanup_removes_only_staged_deletions_on_the_local_drive() {
    let (directory, disk) = LocalDirectory::online_drive();
    directory.write_object("kept.csv");
    let sys = SysDirs::standard();
    let trash = directory.0.join(sys.trash());
    std::fs::create_dir_all(trash.join("deleted-version")).unwrap();
    std::fs::write(trash.join("deleted-version").join("part.1"), b"removed version").unwrap();
    std::fs::write(trash.join("old-file"), b"removed metadata").unwrap();

    let set = erasure_set(vec![Some(disk), None, None, None]);
    set.cleanup_deleted_objects(&Ctx::background()).await;
    assert_eq!(std::fs::read_dir(trash).unwrap().count(), 0);
    let live = directory.0.join(BUCKET).join("kept.csv").join(XL_STORAGE_FORMAT_FILE);
    assert!(live.is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_on_a_legacy_drive_can_list_the_xl_json_of_an_unmigrated_object() {
    use crate::{FileInfoOpts, XL_STORAGE_FORMAT_FILE_V1, get_file_info};

    let (directory, drive) = LocalDirectory::drive_with_distribution("CRCMOD");
    let key = "year/report.csv";
    let location = directory.0.join(BUCKET).join(key);
    std::fs::create_dir_all(&location).unwrap();
    let metadata = br#"{
        "version":"1.0.1","format":"xl","stat":{"size":4,"modTime":"2023-11-14T22:13:20Z"},
        "erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,
                   "blockSize":1048576,"index":1,"distribution":[1,2,3,4]},
        "s3lite":{"release":"RELEASE.2021-12-10T23-03-39Z"},
        "meta":{"content-type":"text/csv"},
        "parts":[{"number":1,"size":4,"actualSize":4}]
    }"#;
    std::fs::write(location.join(XL_STORAGE_FORMAT_FILE_V1), metadata).unwrap();
    for base in ["year/", key] {
        let options = WalkDirOptions {
            bucket: BUCKET.into(),
            base_dir: base.into(),
            recursive: true,
            ..Default::default()
        };
        let entries = listing(&drive, options).await;
        let [entry] = entries.as_slice() else { panic!("one legacy object in the directory") };
        assert_eq!(entry.name, key);
        assert_eq!(entry.metadata, metadata);
        let info = get_file_info(&entry.metadata, BUCKET, key, "null", FileInfoOpts::default()).unwrap();
        assert!(info.xlv1);
        assert_eq!(info.size, 4);
        assert_eq!(info.metadata["content-type"], "text/csv");
    }
}

#[tokio::test]
async fn a_walk_ends_when_the_client_cancels_with_a_full_result_channel() {
    let (directory, drive) = LocalDirectory::drive();
    for name in ["april.csv", "may.csv", "june.csv"] {
        directory.write_object(name);
    }
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let mut walk = std::pin::pin!(super::super::WalkDirState::new(&drive, &ctx, &options, send, volume).walk());
    let wait_for_first_entry = std::future::poll_fn(|task| {
        assert!(walk.as_mut().poll(task).is_pending(), "the one-entry channel is full");
        if receive.is_empty() { std::task::Poll::Pending } else { std::task::Poll::Ready(()) }
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), wait_for_first_entry).await.unwrap();
    ctx.cancel();

    let error = walk.await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert_eq!(receive.try_recv().unwrap().name, "april.csv");
    assert!(receive.try_recv().is_err());
}

#[tokio::test]
async fn a_walk_keeps_prefixes_when_xl_meta_is_a_directory_and_skips_unreadable_metadata() {
    let (directory, drive) = LocalDirectory::drive();
    let bucket = directory.0.join(BUCKET);
    std::fs::create_dir_all(bucket.join("year").join(XL_STORAGE_FORMAT_FILE)).unwrap();
    directory.write_object("year/2026.csv");
    directory.write_object("damaged");
    let damaged = bucket.join("damaged").join(XL_STORAGE_FORMAT_FILE);
    let mut bytes = std::fs::read(&damaged).unwrap();
    bytes.truncate(9);
    std::fs::write(damaged, bytes).unwrap();
    let abandoned = bucket.join(encode_dir_object("abandoned/"));
    std::fs::create_dir(&abandoned).unwrap();

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), ..Default::default() }).await;
    let [prefix] = entries.as_slice() else { panic!("only the readable prefix should be returned") };
    assert_eq!(prefix.name, "year/");
    assert!(prefix.metadata.is_empty());
}

#[tokio::test]
async fn a_walk_drops_metadata_that_vanishes_after_the_drive_lists_it() {
    use crate::XL_STORAGE_FORMAT_FILE_V1;

    let (directory, drive) = LocalDirectory::drive_with_distribution("CRCMOD");
    let bucket = directory.0.join(BUCKET);
    let volume = bucket.to_str().unwrap().to_owned();
    directory.write_object("report.csv");
    let object_dir = bucket.join("report.csv");
    let latest = object_dir.join(XL_STORAGE_FORMAT_FILE);
    let legacy = object_dir.join(XL_STORAGE_FORMAT_FILE_V1);
    std::fs::write(&legacy, b"old metadata").unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(2);
    let mut walker = super::super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    for path in [&legacy, &latest] {
        assert!(path.is_file());
        std::fs::remove_file(path).unwrap();
    }
    assert!(walker.send_root_xl_meta("report.csv", XL_STORAGE_FORMAT_FILE).await.is_none());
    assert!(walker.send_root_legacy_meta("report.csv", XL_STORAGE_FORMAT_FILE_V1).await.is_none());
    assert!(matches!(receive.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn a_walk_skips_an_xl_meta_that_was_cut_short_while_it_was_written() {
    let (directory, drive) = LocalDirectory::drive();
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let object_dir = directory.0.join(BUCKET).join("half-written.csv");
    std::fs::create_dir_all(&object_dir).unwrap();
    // The header of metadata version 1.1 and a metadata bin16 that claims 1000 bytes, and the file ends right there.
    std::fs::write(object_dir.join(XL_STORAGE_FORMAT_FILE), [b'X', b'L', b'2', b' ', 1, 0, 1, 0, 0xc5, 0x03, 0xe8]).unwrap();

    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(2);
    let mut walker = WalkDirState::new(&drive, &ctx, &options, send, volume.clone());

    let err = walker.read_xl_meta(path_join(&[&volume, "half-written.csv", XL_STORAGE_FORMAT_FILE])).await.unwrap_err();
    assert!(s3lite_errkit::is_end_or_truncated(&err), "the drive keeps the io failure that says the file was cut short: {err:#}");
    assert!(walker.send_root_xl_meta("half-written.csv", XL_STORAGE_FORMAT_FILE).await.is_none(), "a metadata file cut short is skipped, not sent");
    assert!(receive.try_recv().is_err(), "and the walk hands the caller nothing for it");
}

#[tokio::test]
async fn a_folder_whose_scan_failed_is_reported_and_the_walk_goes_on() {
    let (directory, drive) = LocalDirectory::drive();
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "deleted/".into(), report_not_found: true, recursive: true, ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let mut walker = super::super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    walker.visit_directory_logging_scan_error("deleted/".to_string()).await.unwrap();

    assert_eq!(receive.try_recv().unwrap().name, "deleted/", "the folder itself is still reported to the caller");
    assert!(receive.try_recv().is_err(), "a folder that cannot be listed contributes no names");
}

#[tokio::test]
async fn a_canceled_request_stops_flushing_the_folders_left_on_the_stack() {
    let (directory, drive) = LocalDirectory::drive();
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let mut walker = super::super::WalkDirState::new(&drive, &ctx, &options, send, volume);
    ctx.cancel();

    let error = walker.flush_directories(&mut vec!["year/".to_string()]).await.unwrap_err();

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(receive.try_recv().is_err(), "the canceled folder is never sent");
}
