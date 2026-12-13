use super::*;

pub(super) fn disconnected_peer(attempts: Arc<AtomicUsize>) -> Arc<PeerRESTClient> {
    let host = must_parse_host("listing-peer:9000");
    let mut peer = new_peer_rest_client(&host, "http://listing-peer:9000", Arc::new(DefaultRpcClientHost));
    peer.grid_conn = Box::new(move || {
        attempts.fetch_add(1, Ordering::SeqCst);
        None
    });
    Arc::new(peer)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disconnected_cache_owner_causes_the_listing_to_continue_locally() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let pools = pools_with_disks(vec![listing_disk(None, Some(walk_bytes(&[entry]).await))]);
    let attempts = Arc::new(AtomicUsize::new(0));
    pools
        .deps
        .notify
        .notification_sys
        .svc_set(Some(Arc::new(ListingPeer(disconnected_peer(attempts.clone())))));
    let stale = ListPathOptions {
        id: "prior-page".into(),
        ..listing_options()
    };
    let mut options = ListPathOptions {
        marker: stale.encode_marker(""),
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(options.transient);
    assert_ne!(options.id, stale.id);
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transient_listing_ignores_the_old_cache_id_in_a_continuation() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let pools = pools_with_disks(vec![listing_disk(None, Some(walk_bytes(&[entry]).await))]);
    let attempts = Arc::new(AtomicUsize::new(0));
    pools
        .deps
        .notify
        .notification_sys
        .svc_set(Some(Arc::new(ListingPeer(disconnected_peer(attempts.clone())))));
    let stale = ListPathOptions {
        id: "prior-page".into(),
        ..listing_options()
    };
    let mut options = ListPathOptions {
        marker: stale.encode_marker(""),
        separator: "/".into(),
        recursive: true,
        transient: true,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(page.list_id.is_empty());
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_bad_cached_set_location_requests_retirement_from_the_peer() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let attempts = Arc::new(AtomicUsize::new(0));
    pools
        .deps
        .notify
        .notification_sys
        .svc_set(Some(Arc::new(ListingPeer(disconnected_peer(attempts.clone())))));
    let ctx = Ctx::background();
    let mut options = ListPathOptions {
        id: "unreachable-listing".into(),
        set: 3,
        ..listing_options()
    };

    let flow = pools.continue_cached_listing(&ctx, &mut options).await;

    assert!(matches!(flow, std::ops::ControlFlow::Continue(_)));
    assert!(options.id.is_empty());
    tokio::time::timeout(Duration::from_secs(3), async {
        while attempts.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_listing_reads_the_entries_persisted_by_its_first_page() {
    let files = [
        file(COVER, FIRST_VERSION, 1_700_000_000),
        file("album/second", NEXT_VERSION, 1_700_000_010),
    ];
    let mut disk = listing_disk(None, Some(walk_bytes(&files).await));
    let writes = Arc::new(CacheWrites::default());
    Arc::get_mut(&mut disk).unwrap().cache_writes = Some(writes.clone());
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    let mut options = ListPathOptions {
        marker: ListPathOptions::default().encode_marker(""),
        limit: 1,
        ..listing_options()
    };
    let (page, error) = pools.list_path(&ctx, &mut options).await;
    assert!(error.is_none(), "{error:?}");
    let names: Vec<&str> = page.entries().iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [COVER]);
    assert!(!options.id.is_empty());
    tokio::time::timeout(Duration::from_secs(3), async {
        while writes.objects.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    for (path, file) in writes.objects.lock().unwrap().iter() {
        assert_eq!(path.volume, pools.sys().meta());
        assert_eq!(path.path, options.object_path(0));
        assert!(file.data.as_ref().is_some_and(|bytes| !bytes.is_empty()));
    }

    let resume_ctx = Ctx::background().with_timeout(Duration::from_secs(3));
    let mut resume = ListPathOptions {
        marker: options.encode_marker("album/second"),
        ..listing_options()
    };
    let (page, error) = pools.list_path(&resume_ctx, &mut resume).await;
    resume_ctx.cancel();
    ctx.cancel();

    let end = error.expect("resuming at the final entry should reach the end");
    assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    assert!(page.reuse);
    let names: Vec<&str> = page.entries().iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["album/second"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_continuation_with_a_stale_set_location_restarts_in_place() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let pools = pools_with_disks(vec![listing_disk(None, Some(walk_bytes(&[entry]).await))]);
    let ctx = Ctx::background();
    let stale = ListPathOptions {
        id: "stale-set".into(),
        create: true,
        set: 3,
        ..listing_options()
    };
    let cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    cache.find_cache(stale.clone());
    let mut requested = ListPathOptions {
        marker: stale.encode_marker(""),
        ..listing_options()
    };

    let (page, error) = pools.list_path(&ctx, &mut requested).await;
    ctx.cancel();

    let end = error.expect("the walk contains only one entry");
    assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(requested.id.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_refusal_marks_the_listing_cache_failed() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let mut disk = listing_disk(None, Some(walk_bytes(&[entry]).await));
    Arc::get_mut(&mut disk).unwrap().cache_writes = Some(Arc::new(CacheWrites {
        refuse: true,
        ..Default::default()
    }));
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    let mut requested = ListPathOptions {
        marker: ListPathOptions::default().encode_marker(""),
        ..listing_options()
    };

    pools.list_path(&ctx, &mut requested).await;
    let bucket_cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    let failure = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let failed = bucket_cache.clone_caches().into_values().find(|record| record.status == SCAN_STATE_ERROR);
            if let Some(failed) = failed {
                break failed.error;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    ctx.cancel();

    assert!(!failure.is_empty());
}

#[tokio::test]
async fn an_expired_cached_listing_preserves_the_request_deadline() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let ctx = Ctx::background().with_timeout(Duration::ZERO);
    ctx.cancelled().await;
    let mut options = ListPathOptions {
        id: "continued-listing".into(),
        ..listing_options()
    };

    let std::ops::ControlFlow::Break((page, error)) = pools.continue_cached_listing(&ctx, &mut options).await else {
        panic!("an expired request cannot restart its listing");
    };

    assert!(page.entries().is_empty());
    assert!(s3lite_ctx::is_deadline_exceeded(&error.unwrap()));
    assert_eq!(options.id, "continued-listing");
}

#[tokio::test]
async fn a_canceled_cached_listing_preserves_the_request_cancellation() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let ctx = Ctx::background();
    ctx.cancel();
    let mut options = ListPathOptions {
        id: "continued-listing".into(),
        ..listing_options()
    };

    let std::ops::ControlFlow::Break((page, error)) = pools.continue_cached_listing(&ctx, &mut options).await else {
        panic!("a canceled request cannot restart its listing");
    };

    assert!(page.entries().is_empty());
    assert!(s3lite_ctx::is_canceled(&error.unwrap()));
    assert_eq!(options.id, "continued-listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_in_place_page_allocates_a_continuation_when_more_keys_remain() {
    let files = [
        file(COVER, FIRST_VERSION, 1_700_000_000),
        file("album/second", NEXT_VERSION, 1_700_000_010),
    ];
    let disk = listing_disk(None, Some(walk_bytes(&files).await));
    let pools = pools_with_disks(vec![disk]);
    let mut options = ListPathOptions {
        limit: 1,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(error.is_none(), "{error:?}");
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(!page.list_id.is_empty());
}
