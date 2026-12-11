use super::*;

pub(super) async fn wait_for_lock_release(lockers: &[Arc<LocalLocker>]) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while lockers.iter().any(|locker| !locker.dup_lock_map().is_empty()) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the locker should finish its background release");
}

#[tokio::test]
async fn resolving_a_walk_with_a_canceled_request_does_not_read_the_drive() {
    let disk = listing_disk(None, None);
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    ctx.cancel();

    let result = pools.resolve_listing_group(&ctx, BUCKET, vec![walked(&pools, 0)]).await;

    let error = result.err().expect("a canceled request cannot acquire a listing lock");
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(pools.server_pools[0].sets[0].ns_mutex.lock_map.lock().is_empty());
}

#[tokio::test]
async fn a_zero_limit_checks_that_the_bucket_exists_without_walking_it() {
    let disk = listing_disk(None, None);
    let pools = pools_with_disks(vec![disk]);
    pools
        .deps
        .buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketMetadataLookup)));
    let mut options = ListPathOptions {
        limit: 0,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(page.entries().is_empty());
    let error = error.unwrap();
    assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
}

#[tokio::test]
async fn a_marker_outside_the_prefix_and_a_leading_slash_return_empty_pages() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    pools
        .deps
        .buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketMetadataLookup)));
    let ctx = Ctx::background();

    for (prefix, marker) in [("album/", "other/item"), ("/album/", ""), ("album/", "album/item")] {
        let mut options = ListPathOptions {
            prefix: prefix.into(),
            marker: marker.into(),
            limit: if marker == "album/item" { 0 } else { 4 },
            ..listing_options()
        };
        let (page, error) = pools.list_path(&ctx, &mut options).await;
        assert!(page.entries().is_empty());
        let error = error.unwrap();
        assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
    }
}

#[tokio::test]
async fn a_cache_record_that_reports_missing_files_ends_the_continuation() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let ctx = Ctx::background();
    let original = ListPathOptions {
        id: "empty-listing".into(),
        create: true,
        ..listing_options()
    };
    let bucket_cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    let mut record = bucket_cache.find_cache(original.clone());
    record.file_not_found = true;
    bucket_cache.update_cache_entry(record).unwrap();
    let mut options = ListPathOptions {
        marker: original.encode_marker(""),
        ..listing_options()
    };

    let (page, error) = pools.list_path(&ctx, &mut options).await;

    assert!(page.entries().is_empty());
    let error = error.unwrap();
    assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
    assert_eq!(options.id, original.id);
}

#[tokio::test]
async fn a_cancelled_request_leaves_before_starting_a_drive_walk() {
    let disk = listing_disk(None, None);
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    ctx.cancel();

    let (page, error) = pools.list_path(&ctx, &mut listing_options()).await;

    assert!(page.entries().is_empty());
    assert!(s3lite_ctx::is_canceled(&error.unwrap()));
}

#[tokio::test]
async fn a_missing_source_requires_an_authoritative_answer_from_other_pools() {
    let origin = listing_disk(None, None);
    let unknown = Arc::new(ListingDisk {
        file: None,
        walk: None,
        read_error: StorageError::DiskAccessDenied,
        has_volume: true,
        has_space: true,
        cache_writes: None,
        walk_limit: None,
        cancel_during_read: None,
    });
    let pools = pools_with_disks(vec![origin, unknown]);
    let group = vec![walked(&pools, 0)];

    let outcome = pools.resolve_listing_group(&Ctx::background(), BUCKET, group).await;

    let error = outcome.err().expect("an unavailable pool cannot prove absence");
    let quorum = error.downcast_ref::<InsufficientReadQuorum>().unwrap();
    assert_eq!((&*quorum.bucket, &*quorum.object), (BUCKET, COVER));
}

#[tokio::test]
async fn discarding_a_disconnected_peers_listing_abandons_the_update() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let peer = Arc::new(MetacachePeerClient(disconnected_peer(attempts.clone())));
    super::super::mark_cache::mark_cache_unused(peer, listing_options()).await;

    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "failed lookup leaves nothing to update"
    );
}
