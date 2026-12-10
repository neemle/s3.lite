use super::*;

#[tokio::test]
async fn a_directory_of_the_drive_is_listed_with_the_limit_it_was_given() {
    let drive = drive("listing", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    for name in ["tree/a", "tree/b", "tree/c"] {
        disk.write_all(&ctx, "photos".to_string(), name.to_string(), b"x".to_vec()).await.unwrap();
    }
    disk.write_all(&ctx, "photos".to_string(), "tree/nested/deep".to_string(), b"x".to_vec()).await.unwrap();

    let mut all = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "tree"), -1).await.unwrap();
    all.sort();
    assert_eq!(all, vec!["a".to_string(), "b".to_string(), "c".to_string(), "nested/".to_string()], "a directory entry is named with a trailing slash");

    let limited = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "tree"), 2).await.unwrap();
    assert_eq!(limited.len(), 2, "the count limits the listing");

    // The original volume of the request has to be accessible before anything is read.
    assert_eq!(disk.list_dir(&ctx, "photos".to_string(), StoragePath::new("photos", "tree"), -1).await.unwrap().len(), 4);
    let error = disk.list_dir(&ctx, "nowhere".to_string(), StoragePath::new("photos", "tree"), -1).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the request names an original volume that is not there: {error:#}");

    // A directory that is not there in a volume that is: the read error stands as it is.
    let error = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "not-here"), -1).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    // A directory of a volume that is not there is told by the volume instead.
    let error = disk.list_dir(&ctx, String::new(), StoragePath::new("nowhere", "tree"), -1).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A canceled context asks the drive for nothing.
    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = disk.list_dir(&canceled, String::new(), StoragePath::new("photos", "tree"), -1).await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");

    // A volume that is not there cannot be removed, forced or not.
    let error = disk.delete_vol(&ctx, "nowhere".to_string(), false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = disk.delete_vol(&ctx, "nowhere".to_string(), true).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
}

#[tokio::test]
async fn the_cleaner_of_an_immediate_purge_takes_what_it_is_handed_and_stops_with_the_drive() {
    let drive = drive("purge", true);
    let stale = drive.directory.join("purge-me");
    std::fs::create_dir_all(stale.join("inner")).unwrap();
    std::fs::write(stale.join("inner/file"), b"x").unwrap();

    let ctx = Ctx::background().child();
    let storage = drive.storage.clone();
    let running = ctx.clone();
    let cleaner = tokio::spawn(async move { storage.cleanup_trash_immediate_callers(&running).await });

    drive.storage.immediate_purge.send(stale.to_str().unwrap().to_string()).await.unwrap();
    for _ in 0..100 {
        if !stale.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!stale.exists(), "the cleaner removes the directory it was handed, with everything inside it");

    // The cleaner ends with the context of the drive; a second one finds no queue to take.
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), cleaner).await.unwrap().unwrap();
    let storage = drive.storage.clone();
    let idle = Ctx::background();
    tokio::time::timeout(Duration::from_secs(10), storage.cleanup_trash_immediate_callers(&idle)).await.unwrap();

    // A drive opened with the cleaner of the server removes the same way without being asked for it.
    let started = drive_with("purge-started", FORMAT, true);
    let stale = started.directory.join("purge-too");
    std::fs::create_dir_all(&stale).unwrap();
    started.storage.immediate_purge.send(stale.to_str().unwrap().to_string()).await.unwrap();
    for _ in 0..100 {
        if !stale.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!stale.exists(), "the cleaner the drive started itself takes the directory");
}

// --- what the wrapper counts, reports and traces about the calls it lets through ---------------------

#[tokio::test]
async fn the_calls_of_a_drive_are_counted_timed_and_reported_as_its_metrics() {
    let drive = drive("metrics", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    disk.begin(&ctx, StorageMetric::ReadAll, &["bucket", "obj"]).unwrap().finish(7, Ok(())).unwrap();

    let metrics = disk.get_metrics();
    assert_eq!(metrics.api_calls.get("ReadAll").copied(), Some(1), "the call of the drive is counted");
    assert_eq!(metrics.last_minute.len(), STORAGE_METRIC_NAMES.len(), "every counted call reports a latency");
    assert_eq!(metrics.last_minute["ReadAll"].n, 1, "the call of the drive is timed once");
    assert_eq!((metrics.total_errors_availability, metrics.total_errors_timeout), (0, 0), "a call that answered is no error");

    // A faulty answer is counted at once: only the per-call part of the report is cached.
    let faulty: Error = StorageError::FaultyDisk.into();
    disk.update_storage_metrics(StorageMetric::ReadAll, &[])(0, Some(&faulty));
    let cached = disk.get_metrics();
    assert_eq!(cached.api_calls.get("ReadAll").copied(), Some(1), "the report is refreshed at most every five seconds");
    assert_eq!(cached.total_errors_availability, 1, "the error counters are read live, never cached");

    let mut info = DiskInfo::default();
    disk.fill_metrics(&mut info, false);
    assert!(info.metrics.api_calls.is_empty(), "the per-call metrics are only taken when they are asked for");
    assert_eq!(info.metrics.total_errors_availability, 1, "the counters of the drive are always set");

    disk.add_writes(2);
    disk.add_deletes(1);
    disk.fill_metrics(&mut info, true);
    assert_eq!(info.metrics.api_calls.get("ReadAll").copied(), Some(1), "the cached report is filled in when it is asked for");
    assert_eq!((info.metrics.total_writes, info.metrics.total_deletes), (2, 1), "what the drive wrote and deleted is counted");
}

#[tokio::test]
async fn the_disk_info_of_a_drive_must_come_from_the_drive_whose_id_is_remembered() {
    let drive = drive("disk-info", true);
    let disk = drive.disk.clone();
    let ctx = Ctx::background();

    // Nothing is remembered yet: whatever the drive reports about itself is accepted.
    let mut info = DiskInfo::default();
    disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut info).await.unwrap();
    assert_eq!(info.id, DISK_ID, "format.json names this drive");
    assert_eq!(info.mount_path, drive.directory.to_str().unwrap(), "the drive reports the directory it is in");
    assert!(!info.healing, "a formatted drive heals nothing");

    // A drive that is not the one remembered is refused.
    disk.set_disk_id("disk-b");
    let error = disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut info).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "the drive is not the one remembered: {error:#}");

    disk.set_disk_id(DISK_ID);
    disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut info).await.unwrap();
    assert_eq!(info.id, DISK_ID, "the remembered ID is the one the drive reports");

    // A call that asks for nothing gets nothing.
    let mut asked_for_nothing = DiskInfo::default();
    disk.disk_info_outcome(&ctx, DiskInfoOptions { no_op: true, ..Default::default() }, &mut asked_for_nothing).await.unwrap();
    assert_eq!(asked_for_nothing.id, "", "no_op does not ask the drive at all");

    // A faulty drive is reported as faulty, without being asked.
    disk.health.faulty.store(true, Ordering::SeqCst);
    let error = disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut asked_for_nothing).await.unwrap_err();
    assert!(is(&error, StorageError::FaultyDisk), "{error:#}");
}

#[tokio::test]
async fn a_call_made_inside_a_tracked_call_is_counted_but_not_tracked_again() {
    let drive = drive("nested-call", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    let outer = disk.begin(&ctx, StorageMetric::Delete, &["bucket"]).unwrap();
    assert_eq!(disk.waiting_calls(), 1, "the call of the server is tracked");
    assert!(outer.ctx.value::<Arc<HealthDiskCtxValue>>().is_some(), "the tracked context carries the health of the drive");

    let inner = disk.begin(&outer.ctx, StorageMetric::ReadAll, &["bucket"]).unwrap();
    assert_eq!(disk.waiting_calls(), 1, "a call made while a tracked call is on the way is not tracked again");
    assert_eq!(inner.timeout, Duration::from_secs(30), "the deadline of the drive still applies to it");
    inner.finish(0, Ok(())).unwrap();
    assert_eq!(disk.waiting_calls(), 1, "ending the inner call takes nothing from the wait");

    outer.finish(0, Ok(())).unwrap();
    assert_eq!(disk.waiting_calls(), 0, "the tracked call ends the wait");
    assert_eq!(disk.api_calls[StorageMetric::ReadAll as usize].load(Ordering::SeqCst), 1, "the inner call is counted all the same");
}

#[tokio::test]
async fn a_finished_call_of_a_drive_is_published_to_the_storage_trace() {
    let drive = drive("trace", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    drive.host.trace().subscribe(crate::admin_types::TRACE_STORAGE, sender, done.token().clone(), None).unwrap();

    let missing: Error = StorageError::FileNotFound.into();
    disk.update_storage_metrics(StorageMetric::ReadXL, &["bucket", "obj/one"])(7, Some(&missing));
    disk.update_storage_metrics(StorageMetric::ReadAll, &[])(3, None);

    let event = receiver.recv().await.unwrap();
    assert_eq!(event.func_name, "storage.ReadXL", "the trace names the counted call of the drive");
    assert_eq!(event.path, format!("{} bucket obj/one", drive.directory.to_str().unwrap()), "the drive and the paths of the call travel with it");
    assert_eq!(event.bytes, 7, "the call moved seven bytes");
    assert_eq!(event.error, missing.to_string(), "the error of the call is told as it is");
    assert_eq!(event.custom.get("total-errs-availability").map(String::as_str), Some("0"), "the error counters of the drive go with the event");

    let event = receiver.recv().await.unwrap();
    assert_eq!(event.func_name, "storage.ReadAll", "a call of another kind is named by its own metric");
    assert_eq!(event.error, "", "a call that answered carries no error");
    assert_eq!(event.path, drive.directory.to_str().unwrap(), "a call without paths names only the drive");
    assert_eq!(event.bytes, 3);
}

#[tokio::test]
async fn the_host_of_library_use_answers_with_the_pre_start_defaults() {
    let drive = drive("host-defaults", true);
    let host = crate::host::DefaultXlStorageHost::default();

    assert_eq!(host.drive_max_timeout(), Duration::from_secs(30), "the pre-start timeout of a call of a drive");
    assert_eq!(host.inline_block(), 128 * 1024, "an object up to 128 KiB is stored inline");
    assert_eq!(host.root_disk_threshold(), 0, "the device check decides what a root disk is");
    assert!(host.scanner_should_sleep(), "the scanner throttles between folders");
    assert_eq!(host.local_node_name(), "", "the library host names no node");
    assert!(!host.is_testing() && !host.is_cicd() && !host.is_erasure_sd(), "the library host is neither a test nor a CI run");
    assert!(!host.fs_osync() && !host.odirect_enabled(), "no extra durability is asked for by default");
    assert!(host.get_byte_buffer(16).is_empty(), "a buffer is handed out empty");
    assert_eq!(host.trace().subscribers(), 0, "nobody listens to the trace of a library host");
    assert!(host.os_metrics().report().life_time_ops.is_none(), "no OS call of this host is counted yet");

    let (updates, mut received) = tokio::sync::mpsc::channel(1);
    let request = crate::host::NsScanRequest {
        cache: s3lite_types::reloc::usage_cache::DataUsageCache::default(),
        updates: Some(updates),
        scan_mode: crate::admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| true),
    };
    let error = host.ns_scanner(&drive.storage, &Ctx::background(), request).await.unwrap_err();
    assert_eq!(error.to_string(), "data scanner is not installed", "without the server a scan is refused");
    assert!(received.recv().await.is_none(), "the entries channel of a refused scan is closed");

    let error = host.walk_dir(&drive.storage, &Ctx::background(), WalkDirOptions::default(), Box::new(tokio::io::sink())).await.unwrap_err();
    assert_eq!(error.to_string(), "directory walker is not installed", "without the server a listing is refused");
}

#[tokio::test]
async fn a_rename_writes_the_metadata_of_an_object_under_its_final_name() {
    let drive = drive("rename-new", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let staged = inline_version("photos", ".tmp/one", V1, b"hello");
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", ".tmp/one"), staged.clone()).await.unwrap();

    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/one", "a/b.txt"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "nothing was replaced, so the caller has nothing to purge");
    assert!(res.sign.is_empty(), "the answer of a rename carries no signature");

    let read = read_one(&disk, &ctx, "photos", "a/b.txt", "").await;
    assert_eq!(read.name, "a/b.txt", "the object answers under its final name");
    assert_eq!(read.version_id, V1);
    assert_eq!(read.size, 5);
    assert!(drive.directory.join("photos/a/b.txt/xl.meta").is_file(), "the metadata now lives under the final name");
    assert!(!drive.directory.join("photos/.tmp/one").exists(), "the emptied directory of the staged name is taken away");
}

#[tokio::test]
async fn a_rename_that_replaces_a_version_keeps_the_metadata_of_the_replaced_one_as_a_backup() {
    let drive = drive("rename-overwrite", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let replaced = staged_version("photos", "obj", "", DATA_DIR);
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "obj"), replaced).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();

    let fresh = inline_version("photos", "obj", "", b"fresh");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/two", "obj"), fresh, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, DATA_DIR, "the caller is told which data directory it has to purge");

    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/xl.meta.bkp")).is_file(), "the metadata of the replaced version is kept inside its own data directory");
    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1")).is_file(), "its payload stays until the caller purges it");
    let read = read_one(&disk, &ctx, "photos", "obj", "").await;
    assert_eq!(read.size, 5, "the object now answers with the version that replaced the old one");
}
