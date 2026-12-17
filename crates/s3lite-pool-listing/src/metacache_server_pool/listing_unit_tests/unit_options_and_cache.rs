use super::*;

fn pools_without_sets() -> Arc<ErasureServerPools> {
    let deps = ObjectLayerDeps::standalone();
    deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    Arc::new_cyclic(|weak| ErasureServerPools {
        pool_meta_mutex: Default::default(),
        pool_meta: Default::default(),
        rebal_mu: Default::default(),
        rebal_meta: Default::default(),
        rebal_cancel: Default::default(),
        deployment_id: [0; 16],
        distribution_algo: String::new(),
        server_pools: Vec::new(),
        decommission_cancelers: Default::default(),
        s3_peer: Arc::new(S3PeerSys { peer_clients: Vec::new(), pools_count: 0, heal: deps.heal }),
        mp_cache: Default::default(),
        deps,
        self_ref: weak.clone(),
        engine: Default::default(),
    })
}

#[tokio::test]
async fn listing_options_normalize_the_marker_delimiter_and_prefix() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let mut options = ListPathOptions {
        bucket: "photos".to_string(), prefix: "shots/new".to_string(), marker: "old/marker".to_string(),
        separator: "/".to_string(), limit: 2, ..Default::default()
    };
    assert!(pools.settle_list_options(&ctx, &mut options).await.is_none());
    assert!(options.marker.is_empty());
    assert_eq!(options.base_dir, "shots/");
    assert_eq!(options.filter_prefix, "new");
    assert!(options.include_directories);
    assert!(!options.recursive);

    let cursor = ListPathOptions { id: "prior-scan".to_string(), pool: 2, set: 4, ..Default::default() };
    options.marker = cursor.encode_marker("shots/new-1");
    options.separator.clear();
    assert!(pools.settle_list_options(&ctx, &mut options).await.is_none());
    assert_eq!(options.marker, "shots/new-1");
    assert_eq!((options.id.as_str(), options.pool, options.set), ("prior-scan", 2, 4));
    assert_eq!(options.separator, "/");
    assert!(!options.include_directories);
    assert!(options.recursive);

    options.separator = "-".to_string();
    options.transient = true;
    options.create = true;
    assert!(pools.settle_list_options(&ctx, &mut options).await.is_none());
    assert_eq!(options.separator, "-");
    assert!(options.recursive);
    assert!(!options.create);
}

#[tokio::test]
async fn listing_shortcuts_preserve_bucket_errors_and_cancellation() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let mut options = ListPathOptions { bucket: "invalid bucket".to_string(), limit: 2, ..Default::default() };
    let (page, error) = pools.list_path(&ctx, &mut options).await;
    assert_eq!(page.len(), 0);
    assert!(s3lite_errkit::has(&error.unwrap(), &BucketNameInvalid { bucket: "invalid bucket".to_string(), ..Default::default() }));

    options.bucket = "missing-bucket".to_string();
    options.limit = 0;
    let (page, error) = pools.list_path(&ctx, &mut options).await;
    assert_eq!(page.len(), 0);
    assert!(s3lite_errkit::has(&error.unwrap(), &BucketNotFound { bucket: "missing-bucket".to_string(), ..Default::default() }));

    options.limit = 2;
    ctx.cancel();
    let (page, error) = pools.list_path(&ctx, &mut options).await;
    assert_eq!(page.len(), 0);
    assert!(s3lite_ctx::is_canceled(&error.unwrap()));
}

#[tokio::test]
async fn cache_restart_clears_stale_locations_and_respects_a_missing_cache() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let mut options = ListPathOptions {
        id: "previous-cache".to_string(), bucket: "photos".to_string(), limit: 2, pool: 3, set: 4, ..Default::default()
    };

    let missing = Metacache { file_not_found: true, ..Default::default() };
    let result = pools.follow_cache(&ctx, &mut options, missing, None).unwrap();
    assert!(s3lite_errkit::is_stream_end(&result));
    assert_eq!(options.id, "previous-cache");
    let canceled = pools.listing_without_cache(&ctx, &mut options, &s3lite_ctx::CtxError::Canceled.into()).unwrap();
    assert!(s3lite_errkit::is_stream_end(&canceled));
    assert_eq!(options.id, "previous-cache");

    let (page, error) = pools.run_cached_listing(&ctx, &mut options).await;
    assert_eq!(page.len(), 0);
    assert_eq!(error.unwrap().to_string(), "invalid pool/set");
    assert_eq!((options.pool, options.set), (0, 0));
    let ControlFlow::Continue(partial) = pools.continue_cached_listing(&ctx, &mut options).await else {
        panic!("a stale location must fall back to listing in place");
    };
    assert_eq!(partial.len(), 0);
    assert!(options.id.is_empty());

    for status in [SCAN_STATE_NONE, SCAN_STATE_ERROR] {
        options.id = "previous-cache".to_string();
        options.create = true;
        assert!(pools.follow_cache(&ctx, &mut options, Metacache { status, ..Default::default() }, None).is_none());
        assert!(options.id.is_empty());
        assert!(!options.create);
    }
}

#[tokio::test]
async fn cache_lookup_failures_allow_a_new_transient_listing() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let errors = [s3lite_ctx::CtxError::DeadlineExceeded.into(), StorageError::DiskAccessDenied.into()];
    for error in errors {
        let mut options = ListPathOptions {
            bucket: "photos".into(),
            id: "prior-listing".into(),
            create: true,
            ..Default::default()
        };

        assert!(pools.listing_without_cache(&ctx, &mut options, &error).is_none());
        assert!(options.transient);
        assert!(!options.create);
        assert_ne!(options.id, "prior-listing");
        assert!(!options.id.is_empty());
    }
}

#[tokio::test]
async fn a_cache_that_cannot_be_placed_falls_back_to_a_transient_listing() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let mut options = ListPathOptions { id: "cache-to-create".to_string(), bucket: "photos".to_string(), limit: 2, create: true, pool: -1, ..Default::default() };

    let (page, error) = pools.run_cached_listing(&ctx, &mut options).await;

    assert_eq!(page.len(), 0);
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::DiskFull));
    assert_eq!(options.pool, 0);
    assert!(options.transient);
    assert!(!options.create);
    assert!(options.id.is_empty());
}

#[tokio::test]
async fn empty_set_fan_out_finishes_and_closes_the_listing_stream() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let options = ListPathOptions { bucket: "photos".to_string(), limit: 2, transient: true, ..Default::default() };
    let (results, mut receiver) = mpsc::channel(1);

    let error = pools.list_merged(&ctx, options.clone(), results).await.unwrap_err();
    assert!(s3lite_errkit::is_stream_end(&error));
    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Disconnected)));
    assert!(!ctx.is_cancelled());

    let (page, error) = pools.list_in_place(&ctx, &options).await;
    assert_eq!(page.len(), 0);
    assert!(page.list_id.is_empty());
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert!(!ctx.is_cancelled());
}

#[tokio::test]
async fn listing_groups_require_an_erasure_set_and_reject_empty_groups() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let mut invalid = entry("photos/one");
    invalid.listing_set = Some(Arc::new("unrelated"));
    invalid.reusable = true;
    let groups = [vec![], vec![entry("photos/one")], vec![invalid]];
    for group in groups {
        let error = pools.resolve_listing_group(&ctx, "photos", group).await.err().expect("a listing source is required");
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    }

    let set = Arc::new(ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| panic!("listing handle lookup does not read drives")),
        get_lockers: Arc::new(|| panic!("listing handle lookup does not acquire locks")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: crate::new_ns_lock(false),
        deps: pools.deps.clone(),
    });
    let mut walk_entry = entry("photos/one");
    walk_entry.listing_set = Some(set.clone());
    assert!(Arc::ptr_eq(&entry_set(&walk_entry).unwrap(), &set));
}

#[tokio::test]
async fn forwarding_without_a_result_channel_still_saves_the_entry() {
    let (terminal, _) = listing_terminal(None, None);
    let terminal = Arc::new(terminal);
    let ctx = Ctx::background();
    let (input_tx, input) = mpsc::channel(1);
    let (saver, mut saved) = mpsc::channel(1);
    assert!(input_tx.try_send(entry("photos/item")).is_ok());
    drop(input_tx);
    assert_eq!(terminal.publish(Ok(()), &ctx).await, None);

    EntryForwarder {
        options: ListPathOptions { prefix: "photos/".to_string(), recursive: true, ..Default::default() }, ctx,
        caller_returned: Arc::new(AtomicBool::new(false)), terminal, input, results: None, saver,
    }.run().await;

    let saved_entry = saved.try_recv().unwrap();
    assert_eq!(saved_entry.name, "photos/item");
    assert!(!saved_entry.reusable);
    assert!(matches!(saved.try_recv(), Err(TryRecvError::Disconnected)));
}

// The keep-alive of a followed cache runs in a task of its own. Other tests reach its body only when the runtime
// schedules that task before they end; this one waits until the task has run and let go of the host it was given.
#[tokio::test]
async fn the_keep_alive_of_a_followed_cache_stops_with_the_request() {
    let pools = pools_without_sets();
    let ctx = Ctx::background();
    let host = pools.deps.metacache.host();
    let held = Arc::strong_count(&host);
    let mut options = ListPathOptions { bucket: "photos".into(), ..Default::default() };
    let cache = Metacache { id: "running".into(), status: SCAN_STATE_STARTED, ..Default::default() };

    assert!(pools.follow_cache(&ctx, &mut options, cache, None).is_none());
    assert_eq!(options.id, "running");
    assert_eq!(Arc::strong_count(&host), held + 1, "the keep-alive task holds the host until it ends");
    ctx.cancel();

    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while Arc::strong_count(&host) != held {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the keep-alive ends when its request is canceled");
}
