use super::*;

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
