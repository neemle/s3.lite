use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_listing_of_a_veeam_block_prefix_scans_the_block_the_client_named() {
    let (pools, _) = writable_pools(1, 4);

    let options = pools.version_list_options(&veeam_request(), &versions_of(WRITABLE_BUCKET, "backup/vm-1.disk.blk", "", "", "", 20)).await;

    assert_eq!(options.base_dir, "backup/vm-1.disk.blk", "the block prefix is the directory the listing scans, so the parent of the block is never walked");
    assert!(options.transient, "the entries of the block are not kept in the listing cache of the node");
    assert_eq!((options.incl_deleted, options.versioned), (true, true), "a versions listing asks the drives for the deleted versions as well");
    assert_eq!((options.limit, options.ask_disks.as_str()), (20, "strict"), "the page asks for exactly the max keys the client named, and the drives of the set are read as the strict quorum of the node asks");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_listing_of_a_veeam_request_for_a_plain_prefix_scans_the_bucket_as_usual() {
    let (pools, _) = writable_pools(1, 4);

    let options = pools.version_list_options(&veeam_request(), &versions_of(WRITABLE_BUCKET, "backup/", "", "", "", 20)).await;

    assert!(options.base_dir.is_empty(), "a prefix that is not a block keeps the directory the prefix itself gives");
    assert!(!options.transient, "an ordinary prefix is listed through the cache of the node like any other listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_a_drive_answers_with_a_missing_volume_is_answered_as_a_missing_bucket() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.walk_failures.lock().push_back(StorageError::VolumeNotFound);
    });
    write(&pools).await;

    let refused = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 20)).await;

    let err = listing_refusal(refused);
    assert!(is_err_bucket_not_found(&err), "a drive that does not hold the volume of the bucket is answered as a missing bucket: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_the_drives_refuse_keeps_the_fault_of_the_drives_it_answers_with() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.walk_failures.lock().push_back(StorageError::DiskFull);
    });
    write(&pools).await;

    let refused = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 20)).await;

    let err = listing_refusal(refused);
    let told = format!("{err:#}");
    assert!(told.contains("drive path full") && told.contains("/data/pool-0/disk-0"), "the refusal of the walk reaches the caller as the fault of the drives that refused, naming them, and never as an empty page: {told}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_that_answered_every_version_of_the_name_points_at_no_next_page() {
    let (pools, _) = writable_pools(1, 4);
    write_versioned(&pools, BODY).await;
    write_versioned(&pools, b"the bytes of the second version, which is longer").await;

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 100)).await.expect("the versions of the name");

    assert_eq!(page.objects.len(), 2, "both versions of the name answer the listing");
    assert!(page.objects.iter().all(|entry| entry.name == WRITABLE_OBJECT), "every entry names the versioned name");
    assert!(!page.is_truncated, "the walk of the drives ended before the limit of the page, so the listing is over and no next page is asked for");
    assert!(page.next_marker.is_empty() && page.next_version_id_marker.is_empty(), "a listing that is over hands no marker back to the client");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_page_of_one_entry_stops_at_the_limit_and_names_the_version_after_it() {
    let (pools, _) = writable_pools(1, 4);
    let first = write_versioned(&pools, BODY).await;
    write_versioned(&pools, b"the bytes of the second version, which is longer").await;

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 1)).await.expect("one version of the name");

    assert_eq!(page.objects.len(), 1, "the page keeps as many versions as the client asked for");
    assert!(page.is_truncated, "the versions the limit dropped are asked for with the next page");
    assert!(!page.next_version_id_marker.is_empty(), "the next page starts after the version this one ended with");
    assert_ne!(page.next_version_id_marker, first.version_id, "the newest version is the one the page answered first");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_of_a_prefix_that_holds_nothing_answers_an_empty_page() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "nothing-here/", "", "", "", 20)).await.expect("a prefix with no object behind it");

    assert!(page.objects.is_empty() && page.prefixes.is_empty(), "nothing under the prefix, nothing to page through");
    assert!(!page.is_truncated, "a page without entries is the end of the listing, not a page to continue");
    assert!(page.next_marker.is_empty(), "no marker is handed back for a listing that answered nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_named_version_onto_itself_into_an_unversioned_destination_writes_the_content_again() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let info = source_info(&pools, at_version(&first.version_id)).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), at_version(&first.version_id), Default::default())).await.expect("a copy of a version into a destination that keeps no versions");

    assert_eq!(copied.size, BODY.len() as i64, "the destination holds the bytes again instead of a reference to the version");
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_asks_for_a_new_version_without_naming_the_version_it_copies_writes_the_content_again() {
    let (pools, _) = writable_pools(1, 4);
    let mut body = body_of(BODY);
    let first = (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, versioned()).await.unwrap();
    let info = source_info(&pools, Default::default()).await;

    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), versioned())).await.expect("a copy of the latest version into a new version");

    assert!(!copied.version_id.is_empty() && copied.version_id != first.version_id, "the copy made another version: {}", copied.version_id);
    assert_eq!(copied.size, BODY.len() as i64);
    assert_eq!(read_back(&pools, WRITABLE_OBJECT).await, BODY);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_between_names_the_node_cannot_address_is_refused_before_any_lock_is_taken() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;
    let info = copy_source(source_info(&pools, Default::default()).await, false);
    let spec = |src_bucket: &'static str, dst_bucket: &'static str| CopySpec { src_bucket, src_object: WRITABLE_OBJECT, dst_bucket, dst_object: COPY_NAME, src_info: info.clone(), src_opts: Default::default(), dst_opts: Default::default() };

    let bad_source = copy(&pools, spec("x", WRITABLE_BUCKET)).await.err().expect("a source bucket of one letter is no bucket");
    let bad_destination = copy(&pools, spec(WRITABLE_BUCKET, "x")).await.err().expect("a destination bucket of one letter is no bucket");

    for refusal in [bad_source, bad_destination] {
        assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&refusal).is_some(), "{refusal:#}");
    }
    assert!(pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, COPY_NAME, Default::default()).await.is_err(), "nothing was written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_a_name_no_pool_holds_cannot_be_planned_and_is_refused() {
    let (pools, _) = writable_pools(2, 4);
    let info = ObjectInfo { metadata_only: true, ..Default::default() };

    let refusal = copy(&pools, copy_of("archive/gone.jpg", "archive/gone.jpg", info, Default::default(), Default::default())).await.err().expect("the source is not there");

    assert!(is_err_object_not_found(&refusal), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciling_copy_of_a_name_no_pool_holds_ends_with_the_absence_of_the_name() {
    let (pools, _) = writable_pools(2, 4);
    let info = ObjectInfo { metadata_only: true, ..Default::default() };
    let dst_opts = ObjectOptions { replica_lock_reconcile: true, copy_plan: Some(Arc::new(CopyObjectPlan { pool_idx: 0, rewrite: false })), ..Default::default() };

    let refusal = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, info, Default::default(), dst_opts)).await.err().expect("the copies of the name cannot be merged when there are none");

    assert!(is_err_object_not_found(&refusal), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciling_copy_whose_pool_refuses_the_metadata_ends_with_that_refusal_and_retires_nothing() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, Default::default()).await;
    write_into_pool(&pools, 1, Default::default()).await;
    let info = source_info(&pools, Default::default()).await;
    for drive in &drives {
        drive.refuse_metadata_writes(StorageError::DiskFull);
    }

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
    let refusal = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), Default::default(), dst_opts)).await.err().expect("no drive takes the metadata");

    assert!(!is_err_object_not_found(&refusal), "{refusal:#}");
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) && pool_holds(&drives, 1, WRITABLE_OBJECT), "nothing was retired behind a refused copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_stale_copies_cannot_be_retired_fails_instead_of_hiding_them_behind_a_success() {
    for metadata_only in [false, true] {
        let (pools, drives) = writable_pools(2, 4);
        write_into_pool(&pools, 0, Default::default()).await;
        write_into_pool(&pools, 1, Default::default()).await;
        let info = source_info(&pools, Default::default()).await;
        for drive in &drives {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }

        let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..Default::default() };
        let refusal = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, metadata_only), Default::default(), dst_opts)).await.err().expect("the other pool refuses to give its copy up");

        assert!(!is_err_object_not_found(&refusal) && !is_err_version_not_found(&refusal), "metadata only {metadata_only}: {refusal:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_whose_request_ends_while_it_is_listed_is_answered_as_canceled() {
    let (pools, _, engine) = configured_writable_pools_with_engine(1, 4, |_, _, _| {});
    write_versioned(&pools, BODY).await;
    let request = Ctx::background().child();
    engine.cancel_after_the_listing(request.clone());

    let refused = pools.list_object_versions(&request, versions_of(WRITABLE_BUCKET, "", "", "", "", 20)).await;

    let err = listing_refusal(refused);
    assert!(s3lite_ctx::is_canceled(&err), "a page nobody waits for is not built: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reconciling_copy_of_one_version_to_a_new_version_is_an_ordinary_copy_of_that_version() {
    let (pools, drives) = writable_pools(2, 4);
    let older = ObjectOptions { m_time: at(1_700_000_100), versioned: true, version_id: V_ONE.into(), ..Default::default() };
    let newer = ObjectOptions { m_time: at(1_700_000_300), versioned: true, version_id: V_ONE.into(), ..Default::default() };
    write_into_pool(&pools, 0, older).await;
    write_into_pool(&pools, 1, newer).await;
    let info = source_info(&pools, at_version(V_ONE)).await;

    let dst_opts = ObjectOptions { replica_lock_reconcile: true, ..versioned() };
    let copied = copy(&pools, copy_of(WRITABLE_OBJECT, WRITABLE_OBJECT, copy_source(info, true), at_version(V_ONE), dst_opts)).await.expect("a copy of a version to a new version of the name");

    assert!(!copied.version_id.is_empty() && copied.version_id != V_ONE, "the copy made another version: {}", copied.version_id);
    let served = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, at_version(&copied.version_id)).await.expect("the new version answers");
    assert_eq!(served.size, BODY.len() as i64);
    assert!(pool_holds(&drives, 0, WRITABLE_OBJECT) || pool_holds(&drives, 1, WRITABLE_OBJECT), "the name is still stored");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versions_listing_that_the_limit_cuts_short_points_at_the_next_page() {
    let (pools, _) = writable_pools(1, 4);
    for name in ["archive/first.bin", "archive/second.bin"] {
        let mut body = body_of(BODY);
        (&*pools).put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, name), &mut body, versioned()).await.unwrap();
    }

    let page = pools.list_object_versions(&Ctx::background(), versions_of(WRITABLE_BUCKET, "", "", "", "", 1)).await.expect("the first name of the bucket");

    assert_eq!(page.objects.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["archive/first.bin"]);
    assert!(page.is_truncated, "a second name is left for the next page");
    assert!(!page.next_marker.is_empty() && !page.next_version_id_marker.is_empty(), "the page names where the next one starts");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_v2_listing_of_a_bucket_no_bucket_has_is_refused_with_that() {
    let (pools, _) = writable_pools(1, 4);
    let args = ListObjectsV2Args { bucket: "no-such-bucket", prefix: "", continuation_token: "", delimiter: "", max_keys: 0, fetch_owner: false, start_after: "" };

    let refused = (&*pools).list_objects_v2(&Ctx::background(), args).await.err().expect("the bucket does not exist");

    assert!(is_err_bucket_not_found(&refused), "{refused:#}");
}
