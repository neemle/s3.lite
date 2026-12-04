use super::*;
use crate::metacache_set::MetaCacheRPC;
use s3lite_service_core::cmd::NoPeers;

fn listing_set() -> Arc<ErasureObjects> {
    listing_set_with_drives().0
}

fn listing_set_with_drives() -> (Arc<ErasureObjects>, Vec<Arc<drive::MetadataDrive>>) {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect());
    set.deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    (Arc::new(set), drives)
}

fn options() -> ListPathOptions {
    ListPathOptions {
        bucket: "reports".into(),
        id: "reports-listing".into(),
        recursive: true,
        include_directories: true,
        create: true,
        limit: -1,
        ..Default::default()
    }
}

async fn store_listing(set: &Arc<ErasureObjects>, options: &ListPathOptions, names: &[&str], block_size: usize) {
    let ctx = Ctx::background();
    let peer = set.deps.metacache.local_peer();
    let cache = peer.get_metacache_listing(&ctx, options.clone()).await.unwrap();
    let listing = Arc::new(MetaCacheRPC::new(options.clone(), cache, peer, ctx.clone()));
    let (send, receive) = tokio::sync::mpsc::channel(block_size);
    let feed = async {
        for name in names {
            send.send(MetaCacheEntry {
                name: (*name).into(),
                ..Default::default()
            })
            .await
            .unwrap();
        }
        drop(send);
    };
    let (saved, ()) = tokio::join!(set.save_meta_cache_stream(&ctx, &listing, receive), feed);
    saved.unwrap();
    assert!(ctx.err().is_some());
    assert!(listing.get_err().await.is_none());
}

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

#[tokio::test]
async fn cache_listing_ends_when_the_first_name_of_the_next_block_passes_the_prefix() {
    let set = listing_set();
    let options = options();
    store_listing(&set, &options, &["year/2024/", "zipped/report.csv"], 2).await;
    let prefix = ListPathOptions { prefix: "year/".into(), ..options };
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), prefix).await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries.entries.0[0].name, "year/2024/");
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
}

#[tokio::test(start_paused = true)]
async fn a_cache_reader_retries_after_losing_the_first_blocks_data_quorum() {
    use s3lite_ports::ports::storage::StoragePath;
    use std::time::Duration;

    let (set, drives) = listing_set_with_drives();
    let options = options();
    store_listing(&set, &options, &["year/2024/"], 2).await;
    let path = StoragePath::new(set.sys().meta(), options.object_path(0));
    for drive in drives.iter().take(3) {
        drive.corrupt_inline_shard(path.clone());
    }
    let ctx = Ctx::background().with_timeout(Duration::from_millis(140));

    let (entries, error) = set.stream_metadata_parts(&ctx, options).await;
    assert!(entries.entries.0.is_empty());
    let error = error.unwrap();
    assert_eq!(
        error.downcast_ref::<s3lite_ctx::CtxError>(),
        Some(&s3lite_ctx::CtxError::DeadlineExceeded),
    );
}

#[tokio::test(start_paused = true)]
async fn publishing_a_later_cache_block_retries_an_update_of_the_first_blocks_index() {
    use s3lite_ports::ports::storage::{StoragePath, VersionLoc};

    let (set, drives) = listing_set_with_drives();
    for drive in &drives {
        drive.fail_next_metadata_update();
    }
    let options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/", "year/2026/"], 2).await;
    let ctx = Ctx::background();
    let location = VersionLoc {
        path: StoragePath::new(set.sys().meta(), options.object_path(0)),
        ..Default::default()
    };
    for drive in &drives {
        let version = drive.read_version(&ctx, location.clone(), ReadOptions::default()).await.unwrap();
        let second_block = get_metacache_block_info(&version, 1).unwrap();
        assert_eq!(second_block.first, "year/2025/");
        assert!(!second_block.eos);
        let final_block = get_metacache_block_info(&version, 2).unwrap();
        assert_eq!(final_block.first, "year/2026/");
        assert!(final_block.eos);
    }
}

#[tokio::test]
async fn a_cache_reader_canceled_before_it_begins_answers_the_cancellation() {
    let set = listing_set();
    let ctx = Ctx::background();
    ctx.cancel();

    let (entries, error) = set.stream_metadata_parts(&ctx, options()).await;
    assert!(entries.entries.0.is_empty(), "a canceled reader reads no block");
    assert_eq!(
        error.unwrap().downcast_ref::<s3lite_ctx::CtxError>(),
        Some(&s3lite_ctx::CtxError::Canceled),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cache_reader_canceled_while_a_block_is_read_gives_up_instead_of_waiting_to_retry() {
    let (set, drives) = listing_set_with_drives();
    let blocked_read = drives[0].pause_next_read();
    let ctx = Ctx::background();

    let (listed, ()) = tokio::join!(
        set.stream_metadata_parts(&ctx, options()),
        async {
            tokio::task::yield_now().await;
            ctx.cancel();
            blocked_read.notify_one();
        },
    );
    let (entries, error) = listed;
    assert!(entries.entries.0.is_empty());
    assert_eq!(
        error.unwrap().downcast_ref::<s3lite_ctx::CtxError>(),
        Some(&s3lite_ctx::CtxError::Canceled),
        "the reader was already reading a block, so the cancellation is found in the retry wait",
    );
}

#[tokio::test(start_paused = true)]
async fn a_drive_that_refuses_the_probe_of_a_missing_block_keeps_the_reader_in_its_wait() {
    use std::time::Duration;

    let drives: Vec<Arc<drive::MetadataDrive>> = std::iter::once(drive::MetadataDrive::new(Err(StorageError::FileAccessDenied)))
        .chain((0..3).map(|_| drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .map(Arc::new)
        .collect();
    let set = Arc::new(erasure_set(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect()));
    set.deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let options = options();
    let ctx = Ctx::background().with_timeout(Duration::from_millis(150));
    set.deps.metacache.local_peer().get_metacache_listing(&ctx, options.clone()).await.unwrap();

    let (entries, error) = set.stream_metadata_parts(&ctx, options).await;
    assert!(entries.entries.0.is_empty());
    assert_eq!(
        error.unwrap().downcast_ref::<s3lite_ctx::CtxError>(),
        Some(&s3lite_ctx::CtxError::DeadlineExceeded),
        "a drive refusing the probe neither proves the block missing nor ends the wait: only the deadline does",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cached_listing_cut_by_the_limit_stops_in_the_middle_of_a_block() {
    let set = listing_set();
    let mut options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/", "year/2026/", "year/2027/"], 2).await;

    options.limit = 3;
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert!(error.is_none(), "the limit ends the listing without an error");
    let names: Vec<_> = entries.entries.0.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/2024/", "year/2025/", "year/2026/"], "the limit cuts the cached listing inside the second block and keeps the first three names");
}

// A cached block whose xl.meta names an erasure layout no coder can be built from (a peer or a damaged
// drive wrote it): the read of the block fails where the coder would be built, and the listing reports it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cached_block_that_names_an_impossible_erasure_layout_reports_the_read_failure() {
    use s3lite_ports::ports::storage::StoragePath;

    let (set, drives) = listing_set_with_drives();
    let options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/"], 2).await;

    let block = StoragePath::new(set.sys().meta(), options.object_path(0));
    for drive in &drives {
        drive.rewrite_stored_file_info(block.clone(), |info| info.erasure.block_size = 0).unwrap();
    }

    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert!(entries.entries.0.is_empty(), "a block whose coder cannot be built lists no entry");
    let error = error.unwrap();
    assert!(
        s3lite_errkit::has(&error, &RequestError::InvalidArgument),
        "the cached block is refused where its coder would be built: {error:#}",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cached_listing_that_cached_no_name_at_all_is_read_as_one_empty_block() {
    let set = listing_set();
    let mut options = options();
    store_listing(&set, &options, &[], 2).await;

    options.prefix = "year/".into();
    let (entries, error) = set.stream_metadata_parts(&Ctx::background(), options).await;
    assert_eq!(entries.len(), 0);
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
}
// The metadata read of a block is a read like any other: a drive answering it with a fault leaves the
// part unread (metadata_part_stream.rs:196), and the reader goes around again. The refusal is armed
// while the first block is still being read, so it lands on the second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cached_block_whose_metadata_read_is_refused_is_read_again() {
    let (set, drives) = listing_set_with_drives();
    let options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/", "year/2026/"], 2).await;

    let blocked_read = drives[0].pause_next_read();
    let ctx = Ctx::background();
    let (listed, ()) = tokio::join!(
        set.stream_metadata_parts(&ctx, options.clone()),
        async {
            tokio::task::yield_now().await;
            for drive in &drives {
                drive.fail_next_metadata_read();
            }
            blocked_read.notify_one();
        },
    );
    let (entries, error) = listed;
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()), "the refused read is retried and the listing completes");
    let names: Vec<_> = entries.entries.0.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/2024/", "year/2025/", "year/2026/"], "the retry reads the block that was refused the first time");
}

// The blocks of a cached listing are objects of the set like any other, so a later one can be gone
// while the reader works: the cache cleaned away, its drives replaced (metadata_part_stream.rs:96).
// The reader keeps waiting to read that block again, and the deadline of the caller ends the stream
// inside the wait rather than after another round.
#[tokio::test(start_paused = true)]
async fn a_cache_reader_that_loses_a_later_block_waits_for_it_until_the_caller_deadline() {
    use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
    use std::time::Duration;

    let (set, drives) = listing_set_with_drives();
    let options = options();
    store_listing(&set, &options, &["year/2024/", "year/2025/", "year/2026/", "year/2027/"], 2).await;

    let ctx = Ctx::background();
    let first_block = VersionLoc { path: StoragePath::new(set.sys().meta(), options.object_path(0)), ..Default::default() };
    let version = drives[0].read_version(&ctx, first_block, ReadOptions::default()).await.unwrap();
    assert!(!get_metacache_block_info(&version, 0).unwrap().eos, "the cached listing holds more than one block");

    for drive in &drives {
        drive.lose_object(set.sys().meta(), &options.object_path(1));
    }

    let ctx = Ctx::background().with_timeout(Duration::from_millis(40));
    let (entries, error) = set.stream_metadata_parts(&ctx, options).await;
    let names: Vec<_> = entries.entries.0.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/2024/"], "the block still on the drives is listed; every block of this cache holds one name");
    assert_eq!(
        error.unwrap().downcast_ref::<s3lite_ctx::CtxError>(),
        Some(&s3lite_ctx::CtxError::DeadlineExceeded),
        "the reader waits to read the lost block again and the deadline of the caller ends that wait",
    );
}
