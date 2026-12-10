use super::*;

#[tokio::test]
async fn a_walk_of_the_system_volume_is_never_access_checked() {
    let (_directory, drive) = LocalDirectory::drive();
    let sys = SysDirs::standard();
    let options = WalkDirOptions { bucket: sys.meta().into(), ..Default::default() };

    let entries = listing(&drive, options).await;

    assert!(entries.iter().all(|entry| !entry.name.is_empty()), "the system volume is walked without a stat of its own");
}

#[tokio::test]
async fn a_forward_marker_names_the_next_name_of_the_directory_it_points_into() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), forward_to: "year/2025/report.csv".into(), ..Default::default() };
    let (walker, _out) = walk_state(&drive, &ctx, &options);

    assert_eq!(walker.forward_component("year/"), "2025", "the next name inside the directory");
    assert_eq!(walker.forward_component("year/2025/"), "report.csv");
    // A marker that points below the directory rather than inside it keeps the slash that follows.
    assert_eq!(walker.forward_component("year"), "/2025/report.csv");
    assert_eq!(walker.forward_component("archive/"), String::new(), "the marker is in another directory");
}

#[tokio::test]
async fn a_listing_failure_that_is_not_a_missing_folder_only_leaves_a_log() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "year/".into(), report_not_found: true, ..Default::default() };
    let (walker, _out) = walk_state(&drive, &ctx, &options);

    let broken = anyhow::Error::new(StorageError::FaultyDisk);
    assert!(walker.listing_failure(&broken, "year/").is_ok(), "a faulty drive is not a missing folder");

    let missing = anyhow::Error::new(StorageError::FileNotFound);
    let reported = walker.listing_failure(&missing, "year/").unwrap_err();
    assert!(s3lite_errkit::has(&reported, &StorageError::FileNotFound), "the caller asked about a missing base");

    assert!(walker.listing_failure(&missing, "year/2024/").is_ok(), "only the base directory of the listing is reported");
    assert!(walker.listing_failure(&anyhow::Error::new(StorageError::VolumeNotFound), "year/").is_ok());
}

#[tokio::test]
async fn an_empty_directory_ends_the_walk_of_that_directory() {
    let (directory, drive) = LocalDirectory::drive();
    std::fs::create_dir(directory.0.join(BUCKET).join("empty")).unwrap();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "empty/".into(), ..Default::default() };
    let (walker, _out) = walk_state(&drive, &ctx, &options);

    let listed = walker.list_entries("empty/").await;

    assert!(matches!(listed, ControlFlow::Break(Ok(()))), "an empty folder has no name to classify");
}

#[tokio::test]
async fn a_canceled_request_stops_classifying_the_listed_names() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let (mut walker, _out) = walk_state(&drive, &ctx, &options);
    ctx.cancel();
    let mut listing = DirectoryListing::new("", String::new());

    let done = walker.classify_entry(&mut listing, "report.csv".to_string()).await;

    assert!(matches!(done, ControlFlow::Break(Err(_))), "the walk ends with the reason the request is done");
}

#[test]
fn only_the_two_filesystems_that_keep_names_as_given_are_not_legacy() {
    assert!(!legacy_fs_of(XFS), "XFS stores every name exactly as it was given");
    assert!(!legacy_fs_of(EXT4), "ext4 stores every name exactly as it was given");
    assert!(legacy_fs_of("overlayfs"), "any other filesystem of a drive needs the legacy names");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_base_directory_whose_xl_meta_is_a_folder_is_not_taken_for_an_object() {
    let (directory, drive) = LocalDirectory::drive();
    let bucket = directory.0.join(BUCKET);
    std::fs::create_dir_all(bucket.join("year").join(XL_STORAGE_FORMAT_FILE)).unwrap();
    directory.write_object("year/2026.csv");

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), base_dir: "year/".into(), ..Default::default() }).await;

    let [entry] = entries.as_slice() else { panic!("the base is listed as a folder, not sent as an object") };
    assert_eq!(entry.name, "year/2026.csv");
    assert!(!entry.metadata.is_empty(), "the object below the base is read as usual");
}

#[tokio::test]
async fn a_listing_counts_only_indexed_metadata_that_shows_a_version() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), limit: 3, ..Default::default() };
    let (mut walker, _out) = walk_state(&drive, &ctx, &options);

    walker.count_returned(b"not an xl.meta at all");
    assert_eq!(walker.objects_returned, 0, "a name whose metadata is not indexed v2 is not an object of the listing");

    let hidden = XlMetaV2::default().append_to(Vec::new()).unwrap();
    assert!(
        s3lite_types::cmd::is_indexed_meta_v2(&hidden).unwrap().0.is_some_and(|versions| versions.all_hidden(true)),
        "a metadata that holds no version shows nothing of the object"
    );
    walker.count_returned(&hidden);
    assert_eq!(walker.objects_returned, 0, "an object with no version to show is not counted against the limit");

    let mut stored = XlMetaV2::default();
    stored.add_version(object_info()).unwrap();
    walker.count_returned(&stored.append_to(Vec::new()).unwrap());
    assert_eq!(walker.objects_returned, 1, "a stored version is one object of the listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_walker_stops_at_the_limit_before_the_next_listed_name() {
    let (directory, drive) = LocalDirectory::drive();
    for key in ["year/2026.csv", "year/2027.csv"] {
        directory.write_object(key);
    }
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "year/".into(), limit: 1, ..Default::default() };
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let volume = drive.get_vol_dir(BUCKET).unwrap();
    let mut walker = super::super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    walker.scan_directory("year/".to_string()).await.unwrap();

    assert_eq!(walker.objects_returned, 1, "the first object of the folder filled the limit of one");
    assert_eq!(receive.try_recv().unwrap().name, "year/2026.csv", "the object that filled the limit is still returned");
    assert!(receive.try_recv().is_err(), "the walk leaves before the next listed name once the limit is reached");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_on_a_drive_in_the_current_format_skips_the_leftover_old_metadata_name() {
    let (directory, drive) = LocalDirectory::drive();
    directory.write_object("report.csv");
    std::fs::write(directory.0.join(BUCKET).join(crate::XL_STORAGE_FORMAT_FILE_V1), br#"{"version":"1.0.1","format":"xl"}"#).unwrap();

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), ..Default::default() }).await;

    let [entry] = entries.as_slice() else { panic!("only the stored object is listed") };
    assert_eq!(entry.name, "report.csv", "the old name of an unmigrated object is not an object on a drive that is not legacy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_drive_that_cannot_read_the_old_metadata_keeps_the_name_as_a_folder() {
    let (directory, drive) = LocalDirectory::drive_with_distribution("CRCMOD");
    let bucket = directory.0.join(BUCKET);
    // An unmigrated object whose old metadata could not be read: the name stays a folder of the listing.
    std::fs::create_dir_all(bucket.join("old.csv").join(crate::XL_STORAGE_FORMAT_FILE_V1)).unwrap();

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() }).await;

    let [entry] = entries.as_slice() else { panic!("the unreadable name is kept as a folder") };
    assert_eq!(entry.name, "old.csv/");
    assert!(entry.metadata.is_empty(), "a folder carries no metadata");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_whose_scan_the_client_canceled_ends_the_walk() {
    let (directory, drive) = LocalDirectory::drive();
    directory.write_object("year/2026.csv");
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let mut walker = super::super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    let mut visit = std::pin::pin!(walker.visit_directory_logging_scan_error("year/".to_string()));
    let wait_for_the_folder = std::future::poll_fn(|task| {
        assert!(visit.as_mut().poll(task).is_pending(), "the object inside the folder has nowhere to go");
        if receive.is_empty() { std::task::Poll::Pending } else { std::task::Poll::Ready(()) }
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), wait_for_the_folder).await.unwrap();
    ctx.cancel();

    let error = visit.await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "the canceled scan of a folder ends the walk instead of being logged away: {error:#}");
    assert_eq!(receive.try_recv().unwrap().name, "year/", "the folder itself reached the caller before its scan was canceled");
    assert!(receive.try_recv().is_err(), "the object inside the folder never reaches the caller");
}

#[tokio::test]
async fn an_entry_cannot_be_handed_on_when_the_reader_of_the_walk_has_gone() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let (mut walker, _out) = walk_state(&drive, &ctx, &options);

    let error = walker.send(MetaCacheEntry { name: "year/2025/report.csv".into(), ..Default::default() }).await.unwrap_err();

    assert_eq!(error.to_string(), "metacache stream closed", "the walk names the closed stream instead of waiting for a reader that is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_listing_limit_cuts_each_drive_only_when_the_caller_asks_for_it() {
    async fn listed(set: &Arc<ErasureObjects>, stop_disk_at_limit: bool) -> Vec<String> {
        let options = ListPathOptions {
            bucket: BUCKET.into(),
            base_dir: "2025/".into(),
            ask_disks: "auto".into(),
            recursive: true,
            versioned: true,
            limit: 2,
            stop_disk_at_limit,
            ..Default::default()
        };
        let (sender, mut receiver) = tokio::sync::mpsc::channel(32);
        let status = set.list_path(&Ctx::background(), options, &sender).await;
        assert!(status.as_ref().is_ok() || status.as_ref().is_err_and(|error| s3lite_errkit::is_stream_end(error)), "{status:?}");
        drop(sender);
        let mut names = Vec::new();
        while let Some(entry) = receiver.recv().await {
            names.push(entry.name);
        }
        names
    }

    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for _ in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        for entry in 0..10 {
            directory.write_object(&format!("2025/report{entry:02}.csv"));
        }
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = Arc::new(erasure_set(disks));

    let uncapped = listed(&set, false).await;
    assert_eq!(uncapped.len(), 10, "without stop_disk_at_limit every drive lists all it holds and the caller cuts the list: {uncapped:?}");
    let capped = listed(&set, true).await;
    assert_eq!(capped.len(), 6, "with stop_disk_at_limit each drive stops after the limit plus the over-read the resolver needs: {capped:?}");
    assert!(capped.iter().all(|name| uncapped.contains(name)), "the capped listing is a subset of the uncapped one: {capped:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_refuses_a_volume_name_that_names_no_volume() {
    let (_directory, drive) = LocalDirectory::drive();
    for name in ["", ".", ".."] {
        let options = WalkDirOptions { bucket: name.into(), ..Default::default() };
        let error = xl_storage_walk_dir(&drive, &Ctx::background(), options, Box::new(tokio::io::sink())).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound), "{name:?} is not a volume and must be refused before any access check");
    }
}

#[tokio::test]
async fn a_queued_folder_that_cannot_be_handed_on_ends_the_name_that_finished_it() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let (send, receive) = tokio::sync::mpsc::channel(1);
    drop(receive);
    let volume = drive.get_vol_dir(BUCKET).unwrap();
    let mut walker = super::super::WalkDirState::new(&drive, &ctx, &options, send, volume);
    let listing = DirectoryListing::new("", String::new());
    let mut stack = vec!["a/".to_string()];

    let error = walker.process_entry(&listing, &mut stack, "zebra.csv").await.unwrap_err();

    assert_eq!(error.to_string(), "metacache stream closed", "the folder queued before the listed name never reached the reader");
    assert_eq!(stack, ["a/"], "a folder whose hand-off failed is not marked finished");
}
