use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_walker_orders_objects_and_common_prefixes_and_skips_unstored_objects() {
    let (directory, drive) = LocalDirectory::drive();
    for key in ["year/2025/report.csv", "year/2024/report.csv", "archive/"] {
        directory.write_object(key);
    }
    std::fs::create_dir(directory.0.join(BUCKET).join("empty")).unwrap();
    std::fs::write(directory.0.join(BUCKET).join("leftover.tmp"), b"not object metadata").unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let listed = listing(&drive, options.clone()).await;
    let names: Vec<_> = listed.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["archive/", "year/"]);
    assert!(!listed[0].metadata.is_empty());
    assert!(listed[1].metadata.is_empty());

    let listed = listing(&drive, WalkDirOptions { recursive: true, ..options }).await;
    let names: Vec<_> = listed.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["archive/", "year/", "year/2024/", "year/2024/report.csv", "year/2025/", "year/2025/report.csv"]);
    assert!(!listed[5].metadata.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_walker_resumes_from_the_marker_and_stops_after_one_object() {
    let (directory, drive) = LocalDirectory::drive();
    for key in ["archive/report.csv", "year/2024/report.csv", "year/2025/report.csv", "year/2026/report.csv"] {
        directory.write_object(key);
    }
    let options = WalkDirOptions {
        bucket: BUCKET.into(),
        filter_prefix: "year".into(),
        forward_to: "year/2025/report.csv".into(),
        recursive: true,
        limit: 1,
        ..Default::default()
    };
    let listed = listing(&drive, options).await;
    let names: Vec<_> = listed.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/", "year/2025/", "year/2025/report.csv"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_walker_handles_a_base_that_is_an_object_or_a_directory_marker() {
    let (directory, drive) = LocalDirectory::drive();
    directory.write_object("report.csv");
    directory.write_object("archive/");
    for name in ["report.csv", "archive/"] {
        let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: name.into(), ..Default::default() };
        let listed = listing(&drive, options).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, name);
        assert!(!listed[0].metadata.is_empty());
    }

    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "report.csv/".into(), ..Default::default() };
    let error = xl_storage_walk_dir(&drive, &Ctx::background(), options, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unavailable_volume_or_canceled_request_ends_the_drive_walk() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let absent = WalkDirOptions { bucket: "absent-reports".into(), ..Default::default() };
    let error = xl_storage_walk_dir(&drive, &ctx, absent, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound));

    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    ctx.cancel();
    let error = xl_storage_walk_dir(&drive, &ctx, options, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gone_prefix_is_empty_unless_the_caller_requested_a_missing_error() {
    let (_directory, drive) = LocalDirectory::drive();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "deleted/".into(), ..Default::default() };
    assert!(listing(&drive, options.clone()).await.is_empty());

    let options = WalkDirOptions { report_not_found: true, ..options };
    let error = xl_storage_walk_dir(&drive, &Ctx::background(), options, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_set_listing_keeps_names_with_quorum_and_skips_a_minority_copy() {
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for position in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        directory.write_object("2025/report.csv");
        if position == 0 {
            directory.write_object("2025/incomplete.csv");
        }
        if position < 2 {
            directory.write_object("2025/quorum.csv");
        }
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = Arc::new(erasure_set(disks));
    let ctx = Ctx::background();
    let options = ListPathOptions {
        bucket: BUCKET.into(),
        base_dir: "2025/".into(),
        ask_disks: "auto".into(),
        recursive: true,
        versioned: true,
        limit: 2,
        stop_disk_at_limit: true,
        ..Default::default()
    };
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let status = set.list_path(&ctx, options, &sender).await;
    assert!(status.is_ok() || status.as_ref().is_err_and(|error| s3lite_errkit::is_stream_end(error)), "{status:?}");
    drop(sender);
    let mut names = Vec::new();
    while let Some(entry) = receiver.recv().await {
        names.push(entry.name);
    }
    assert_eq!(names, ["2025/quorum.csv", "2025/report.csv"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_larger_set_can_list_with_a_one_drive_quorum() {
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for _ in 0..8 {
        let (directory, disk) = LocalDirectory::online_drive();
        directory.write_object("year/report.csv");
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = Arc::new(erasure_set(disks));
    let ctx = Ctx::background();
    let options = ListPathOptions { bucket: BUCKET.into(), base_dir: "year/".into(), ask_disks: "disk".into(), ..Default::default() };
    let (send, mut receive) = tokio::sync::mpsc::channel(2);
    let result = set.list_path(&ctx, options, &send).await;
    assert!(result.is_ok() || result.as_ref().is_err_and(|error| s3lite_errkit::is_stream_end(error)), "{result:?}");
    drop(send);
    let entry = receive.recv().await.unwrap();
    assert_eq!(entry.name, "year/report.csv");
    assert!(!entry.metadata.is_empty());
    assert!(receive.recv().await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn recursive_heal_visits_agreed_and_partial_entries_and_single_object_heal_is_exact() {
    use crate::{HealListing, admin_types::HEAL_DEEP_SCAN};
    use std::sync::Mutex;

    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for position in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        directory.write_object("2025/report.csv");
        if position == 0 {
            directory.write_object("2025/report.csv.bak");
        }
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = erasure_set(disks);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let heal: crate::HealEntryFn = Arc::new({
        let seen = seen.clone();
        move |bucket, entry, scan| {
            let seen = seen.clone();
            Box::pin(async move {
                assert_eq!(bucket, BUCKET);
                assert_eq!(scan, HEAL_DEEP_SCAN);
                seen.lock().unwrap().push(entry.name);
                Ok(())
            })
        }
    });
    let ctx = Ctx::background();
    let recursive = HealListing {
        bucket: BUCKET,
        prefix: "2025/",
        recursive: true,
        scan_mode: HEAL_DEEP_SCAN,
    };
    set.list_and_heal(&ctx, recursive, heal.clone()).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), ["2025/report.csv", "2025/report.csv.bak"]);

    seen.lock().unwrap().clear();
    let exact = HealListing {
        bucket: BUCKET,
        prefix: "2025/report.csv",
        recursive: false,
        scan_mode: HEAL_DEEP_SCAN,
    };
    set.list_and_heal(&ctx, exact, heal).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), ["2025/report.csv"]);

    let failed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let failing_heal: crate::HealEntryFn = Arc::new({
        let failed = failed.clone();
        move |_, _, _| {
            failed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Err(anyhow::anyhow!("heal request failed on this object")) })
        }
    });
    let recursive = HealListing {
        bucket: BUCKET,
        prefix: "2025/",
        recursive: true,
        scan_mode: HEAL_DEEP_SCAN,
    };
    let stopped = set.list_and_heal(&ctx, recursive, failing_heal).await.unwrap_err();
    assert!(stopped.to_string().contains("context canceled"), "{stopped:#}");
    assert_eq!(failed.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_heal_listing_requires_a_drive_that_is_not_itself_being_healed() {
    let set = erasure_set(vec![None, None, None, None]);
    let listing = crate::HealListing {
        bucket: BUCKET,
        prefix: "2025/",
        recursive: true,
        scan_mode: crate::admin_types::HEAL_DEEP_SCAN,
    };
    let error = set
        .list_and_heal(
            &Ctx::background(),
            listing,
            Arc::new(|_, _, _| panic!("no drive can list an entry")),
        )
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "listAndHeal: No non-healing drives found");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn deep_heal_replaces_the_corrupt_streamed_shard() {
    use crate::admin_types::{DRIVE_STATE_CORRUPT, DRIVE_STATE_OK, HEAL_DEEP_SCAN, HealOpts};
    use s3lite_ports::ports::object::ObjectRef;

    let (set, directories) = heal_drive_set();
    let (version, file, data) = write_streamed_report(&set, 48 * 1024).await;
    let ctx = Ctx::background();
    let object = ObjectRef::new(BUCKET, "report.csv");
    let part = directories[1]
        .0
        .join(BUCKET)
        .join(object.object)
        .join(file.data_dir)
        .join("part.1");
    let intact = std::fs::read(&part).unwrap();
    let mut corrupt = intact.clone();
    corrupt[0] ^= 0xff;
    std::fs::write(&part, corrupt).unwrap();

    let options = HealOpts {
        scan_mode: HEAL_DEEP_SCAN,
        ..Default::default()
    };
    let (reported, error) = set.heal_object(&ctx, object, &version.version_id, options).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(reported.before.drives[1].state, DRIVE_STATE_CORRUPT);
    assert_eq!(reported.after.drives[1].state, DRIVE_STATE_OK);
    assert_eq!(std::fs::read(part).unwrap(), intact);
    let mut opened = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), version)
        .await
        .unwrap();
    let mut read = Vec::new();
    opened.reader.read_to_end(&mut read).await.unwrap();
    assert_eq!(read, data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_heal_listing_that_fails_keeps_the_cause_of_the_failure() {
    let (set, _directories) = heal_drive_set();
    let listing = crate::HealListing {
        bucket: "no-such-bucket",
        prefix: "",
        recursive: true,
        scan_mode: crate::admin_types::HEAL_DEEP_SCAN,
    };

    let error = set
        .list_and_heal(
            &Ctx::background(),
            listing,
            Arc::new(|_, _, _| panic!("a volume no drive holds has no entry")),
        )
        .await
        .unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound), "{error:#}");
}
