use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cached_listing_filters_across_blocks_until_the_prefix_changes() {
    let set = listing_set();
    let mut options = options();
    store_listing(
        &set,
        &options,
        &["archive/", "year/2024/", "year/2025/", "year/2026/", "zz/"],
        3,
    )
    .await;

    options.prefix = "year/".into();
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    let names: Vec<_> = entries.entries.0.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/2024/", "year/2025/", "year/2026/"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prefix_listing_includes_the_first_entry_after_a_production_block_cut() {
    const BLOCK_ENTRIES: usize = 5_000;
    let set = listing_set();
    let mut options = options();
    let mut names: Vec<String> = (0..BLOCK_ENTRIES - 2).map(|entry| format!("archive/{entry:04}/")).collect();
    names.extend(["year/2024/".into(), "year/2025/".into(), "zz/".into()]);
    let stored_names: Vec<_> = names.iter().map(String::as_str).collect();
    store_listing(&set, &options, &stored_names, BLOCK_ENTRIES).await;

    options.prefix = "year/".into();
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    let names: Vec<_> = entries.entries.0.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/2024/", "year/2025/"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resume_marker_beyond_the_last_cached_name_reports_end_of_stream() {
    let set = listing_set();
    let mut options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/"], 2).await;

    options.marker = "year/2026/".into();
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert_eq!(entries.len(), 0);
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cached_listing_respects_the_limit_and_resume_marker() {
    let set = listing_set();
    let mut options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/", "year/2026/"], 2).await;

    options.marker = "year/2025/".into();
    options.limit = 1;
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert!(error.is_none());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries.entries.0[0].name, "year/2025/");
}

#[tokio::test]
async fn missing_blocks_from_an_unknown_listing_return_a_cache_error() {
    let set = listing_set();
    let mut options = options();
    options.create = false;
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert_eq!(entries.len(), 0);
    assert!(error.unwrap().to_string().contains("remote listing canceled"));
}

#[tokio::test]
async fn a_block_that_cannot_be_written_to_quorum_fails_the_cached_listing() {
    let (set, drives) = listing_set_with_drives();
    drives[0].fail_next_write();
    drives[1].fail_next_write();
    let ctx = Ctx::background();
    let options = options();
    let peer = set.deps.metacache.local_peer();
    let cache = peer.get_metacache_listing(&ctx, options.clone()).await.unwrap();
    let listing = Arc::new(MetaCacheRPC::new(options, cache, peer, ctx.clone()));
    let (send, receive) = tokio::sync::mpsc::channel(1);
    send.send(MetaCacheEntry { name: "reports/summary/".into(), ..Default::default() }).await.unwrap();
    drop(send);

    let error = set.save_meta_cache_stream(&ctx, &listing, receive).await.unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");
    assert!(ctx.err().is_some());
    // The listing records the failure in a task of its own: it must reach the listing before this runtime goes away.
    for _ in 0..3 {
        tokio::task::yield_now().await;
    }
    assert_eq!(listing.get_err().await.unwrap().to_string(), error.to_string());
}

#[tokio::test(start_paused = true)]
async fn a_finished_cache_with_evicted_first_block_returns_to_the_caller() {
    let (set, drives) = listing_set_with_drives();
    let options = options();
    store_listing(&set, &options, &["year/2024/"], 2).await;
    for drive in &drives {
        drive.lose_object(set.sys().meta(), &options.object_path(0));
    }

    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert!(entries.entries.0.is_empty());
    assert_eq!(
        error.unwrap().to_string(),
        "listing cache reports-listing is finished but its blocks cannot be read",
    );
}

#[tokio::test(start_paused = true)]
async fn a_finished_cache_with_an_evicted_later_block_returns_earlier_entries_and_error() {
    let (set, drives) = listing_set_with_drives();
    let options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/", "year/2026/"], 2).await;
    for drive in &drives {
        drive.lose_object(set.sys().meta(), &options.object_path(1));
    }

    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    let names: Vec<_> = entries.entries.0.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/2024/"]);
    assert_eq!(
        error.unwrap().to_string(),
        "listing cache reports-listing is finished but its blocks cannot be read",
    );
}

#[tokio::test(start_paused = true)]
async fn a_cache_reader_observes_its_deadline_while_the_producer_is_still_running() {
    use std::time::Duration;

    let set = listing_set();
    let options = options();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(30));
    set.deps
        .metacache
        .local_peer()
        .get_metacache_listing(&ctx, options.clone())
        .await
        .unwrap();
    let (entries, error) = set.stream_metadata_parts(&ctx, options).await;
    assert!(entries.entries.0.is_empty());
    let error = error.unwrap();
    assert_eq!(
        error.downcast_ref::<s3lite_ctx::CtxError>(),
        Some(&s3lite_ctx::CtxError::DeadlineExceeded),
    );
}

#[tokio::test(start_paused = true)]
async fn a_cache_reader_resumes_after_the_producer_publishes_the_first_block() {
    use std::time::Duration;

    let set = listing_set();
    let options = options();
    let ctx = Ctx::background();
    set.deps
        .metacache
        .local_peer()
        .get_metacache_listing(&ctx, options.clone())
        .await
        .unwrap();
    let (listed, ()) = tokio::join!(set.stream_metadata_parts(&ctx, options.clone()), async {
        tokio::time::sleep(Duration::from_millis(25)).await;
        store_listing(&set, &options, &["year/2024/"], 2).await;
    },);
    let (entries, error) = listed;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries.entries.0[0].name, "year/2024/");
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
}

#[tokio::test(start_paused = true)]
async fn a_cache_reader_waits_when_the_resume_marker_is_ahead_of_published_blocks() {
    use std::time::Duration;

    let (set, drives) = listing_set_with_drives();
    let options = options();
    let writer_ctx = Ctx::background();
    let peer = set.deps.metacache.local_peer();
    let cache = peer.get_metacache_listing(&writer_ctx, options.clone()).await.unwrap();
    let listing = Arc::new(MetaCacheRPC::new(options.clone(), cache, peer, writer_ctx.clone()));
    let (send, receive) = tokio::sync::mpsc::channel(2);
    let send_entry = |name: &str| MetaCacheEntry { name: name.into(), ..Default::default() };
    let producer_and_client = async {
        send.send(send_entry("year/2024/")).await.unwrap();
        send.send(send_entry("year/2025/")).await.unwrap();
        let reader_ctx = Ctx::background();
        let first = options.object_path(0);
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if drives[0].read_xl(&reader_ctx, set.sys().meta().into(), first.clone(), false).await.is_ok() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }).await.unwrap();
        let options = ListPathOptions { marker: "year/2026/".into(), ..options };
        let client = set.stream_metadata_parts(&reader_ctx, options);
        let publish_rest = async {
            tokio::time::sleep(Duration::from_millis(25)).await;
            send.send(send_entry("year/2026/")).await.unwrap();
            drop(send);
        };
        let ((entries, error), ()) = tokio::join!(client, publish_rest);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries.entries.0[0].name, "year/2026/");
        assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    };
    let (published, ()) = tokio::join!(
        set.save_meta_cache_stream(&writer_ctx, &listing, receive),
        producer_and_client,
    );
    published.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_cache_reader_on_an_unavailable_set_waits_for_its_deadline() {
    use std::time::Duration;

    let set = erasure_set(vec![None, None, None, None]);
    set.deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let options = options();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(90));
    set.deps.metacache.local_peer().get_metacache_listing(&ctx, options.clone()).await.unwrap();
    let (entries, error) = set.stream_metadata_parts(&ctx, options).await;
    assert!(entries.entries.0.is_empty());
    let error = error.unwrap();
    assert_eq!(
        error.downcast_ref::<s3lite_ctx::CtxError>(),
        Some(&s3lite_ctx::CtxError::DeadlineExceeded),
    );
}

#[tokio::test(start_paused = true)]
async fn a_cache_reader_reports_a_permanent_metadata_access_error() {
    let disks = (0..4).map(|_| {
        let denied = drive::MetadataDrive::new(Err(StorageError::FileAccessDenied));
        Some(Arc::new(denied) as Arc<dyn StorageAPI>)
    }).collect();
    let set = erasure_set(disks);
    set.deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let options = options();
    let ctx = Ctx::background().with_timeout(std::time::Duration::from_secs(2));
    set.deps.metacache.local_peer().get_metacache_listing(&ctx, options.clone()).await.unwrap();

    let (entries, error) = set.stream_metadata_parts(&ctx, options).await;
    assert!(entries.entries.0.is_empty());
    let error = error.unwrap();
    assert!(error.to_string().starts_with("reading first part metadata:"), "{error:#}");
    assert!(ctx.err().is_none());
}
