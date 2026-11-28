use super::mark_cache::{ensure_lock_alive, entry_set};
use super::{EntryForwarder, ErasureServerPoolsMetacacheServerPool1, ErasureServerPoolsMetacacheServerPool2, ReturnedFlag, SetListingErrors, listing_set_of};
use crate::{
    ErasureObjects, ErasureServerPools, ListPathOptions, ListingSet, MetaCacheEntries, MetaCacheEntriesSorted,
    MetaCacheEntry, MetaCacheRPC, Metacache, NoPeers, ObjectLayerDeps, S3PeerSys, SCAN_STATE_ERROR, SCAN_STATE_NONE,
    SCAN_STATE_STARTED, StorageError,
};
use s3lite_ctx::Ctx;
use s3lite_metacache::peer::MetacachePeer;
use s3lite_types::cmd::{BucketNameInvalid, BucketNotFound};
use s3lite_types::domain::types::RequestError;
use s3lite_types::reloc::locking::LockContext;
use std::future::Future;
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use tokio::sync::{Semaphore, mpsc};
use tokio::sync::mpsc::error::TryRecvError;

struct RecordingMetacachePeer {
    cache: Mutex<Option<Metacache>>,
    updates: Mutex<Vec<Metacache>>,
    replacement_error: Option<String>,
    update_gate: Option<Arc<Semaphore>>,
}

impl MetacachePeer for RecordingMetacachePeer {
    fn update_metacache_listing<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 Ctx,
        mut cache: Metacache,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Metacache>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.updates.lock().unwrap().push(cache.clone());
            if let Some(gate) = &self.update_gate {
                let _permit = gate.acquire().await.expect("cache update gate remains open");
            }
            if let Some(error) = &self.replacement_error {
                cache.error = error.clone();
            }
            Ok(cache)
        })
    }

    fn get_metacache_listing<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 Ctx,
        options: ListPathOptions,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Metacache>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let cache = self.cache.lock().unwrap();
            cache.as_ref()
                .filter(|cache| cache.id == options.id && cache.bucket == options.bucket)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("cache unavailable"))
        })
    }
}

fn listing_terminal(
    replacement_error: Option<&str>,
    update_gate: Option<Arc<Semaphore>>,
) -> (super::ListingTerminal, Arc<RecordingMetacachePeer>) {
    let options = ListPathOptions::default();
    let peer = Arc::new(RecordingMetacachePeer {
        cache: Mutex::new(None),
        updates: Mutex::new(Vec::new()),
        replacement_error: replacement_error.map(str::to_string),
        update_gate,
    });
    let metadata = Arc::new(MetaCacheRPC::new(
        options.clone(),
        Metacache { status: SCAN_STATE_STARTED, ..Default::default() },
        peer.clone(),
        Ctx::background(),
    ));
    (super::ListingTerminal::new(metadata), peer)
}

#[tokio::test]
async fn retiring_a_peer_cache_marks_the_same_listing_failed() {
    let (_, peer) = listing_terminal(None, None);
    let options = ListPathOptions { bucket: "photos".into(), id: "expired-scan".into(), ..Default::default() };
    *peer.cache.lock().unwrap() = Some(Metacache {
        id: options.id.clone(), bucket: options.bucket.clone(), status: SCAN_STATE_STARTED, ..Default::default()
    });

    super::mark_cache::mark_cache_unused(peer.clone(), options).await;

    let writes = peer.updates.lock().unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!((writes[0].bucket.as_str(), writes[0].id.as_str()), ("photos", "expired-scan"));
    assert_eq!(writes[0].status, SCAN_STATE_ERROR);
    assert_eq!(writes[0].error, "no longer used");
}

#[test]
fn set_listing_errors_suppress_missing_and_preserve_shared_other_errors() {
    let errors = SetListingErrors::new();
    let missing = errors.add_set();
    let stream_end = errors.add_set();
    let failed = errors.add_set();

    errors.record(missing, Err(anyhow::Error::new(StorageError::FileNotFound)));
    errors.record(stream_end, Err(anyhow::Error::new(s3lite_errkit::StreamEnd)));
    errors.record(failed, Err(anyhow::anyhow!("drive is unavailable")));

    assert!(errors.terminal_error(missing).is_ok());
    assert!(errors.terminal_error(stream_end).is_ok());
    assert_eq!(errors.terminal_error(failed).unwrap_err().to_string(), "drive is unavailable");
    assert_eq!(errors.terminal_error(failed).unwrap_err().to_string(), "drive is unavailable", "the shared error remains available to another reader");
}

#[test]
fn conclude_distinguishes_missing_volumes_from_missing_files_and_cancellation() {
    let file_missing = SetListingErrors::new();
    let file = file_missing.add_set();
    file_missing.record(file, Err(anyhow::Error::new(StorageError::FileNotFound)));
    assert!(file_missing.conclude(&Ctx::background(), Ok(())).is_ok());

    let volume_missing = SetListingErrors::new();
    let volume = volume_missing.add_set();
    volume_missing.record(volume, Err(anyhow::Error::new(StorageError::VolumeNotFound)));
    let error = volume_missing.conclude(&Ctx::background(), Ok(())).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound));

    let canceled = SetListingErrors::new();
    let ctx = Ctx::background();
    ctx.cancel();
    let error = canceled.conclude(&ctx, Ok(())).unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
}

#[test]
fn conclude_reports_eof_only_when_every_set_reaches_it() {
    let outcomes = SetListingErrors::new();
    let first = outcomes.add_set();
    let second = outcomes.add_set();
    outcomes.record(first, Err(s3lite_errkit::StreamEnd.into()));
    outcomes.record(second, Err(s3lite_errkit::StreamEnd.into()));

    let ctx = Ctx::background();
    let error = outcomes.conclude(&ctx, Ok(())).unwrap_err();
    assert!(s3lite_errkit::is_stream_end(&error));

    outcomes.record(second, Ok(()));
    assert!(outcomes.terminal_error(second).is_ok());
    assert!(outcomes.conclude(&ctx, Ok(())).is_ok());
}

#[test]
fn conclude_preserves_merge_failure_and_a_failed_set_task() {
    let outcomes = SetListingErrors::new();
    let first = outcomes.add_set();
    let second = outcomes.add_set();
    outcomes.record(first, Err(s3lite_errkit::StreamEnd.into()));
    outcomes.mark_task_failed(second, &"driver task stopped");

    let terminal = outcomes.terminal_error(second).unwrap_err();
    assert_eq!(terminal.to_string(), "set listing task failed: driver task stopped");
    let ctx = Ctx::background();
    let merge_error = outcomes.conclude(&ctx, Err(anyhow::anyhow!("merge interrupted"))).unwrap_err();
    assert_eq!(merge_error.to_string(), "merge interrupted");
    let task_error = outcomes.conclude(&ctx, Ok(())).unwrap_err();
    assert_eq!(task_error.to_string(), terminal.to_string());
}

#[test]
fn conclude_ignores_cancellation_of_an_individual_set() {
    let outcomes = SetListingErrors::new();
    let canceled = outcomes.add_set();
    let complete = outcomes.add_set();
    outcomes.record(canceled, Err(s3lite_ctx::CtxError::Canceled.into()));
    outcomes.record(complete, Err(s3lite_errkit::StreamEnd.into()));
    assert!(outcomes.conclude(&Ctx::background(), Ok(())).is_ok());
}

#[test]
fn conclude_suppresses_a_drive_error_when_the_request_is_canceled_during_inspection() {
    #[derive(Debug)]
    struct DriveError(Ctx);

    impl std::fmt::Display for DriveError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            // Deliver the request cancellation while the merge is classifying this drive's error.
            self.0.cancel();
            f.write_str("drive is unavailable")
        }
    }

    impl std::error::Error for DriveError {}

    let outcomes = SetListingErrors::new();
    let complete = outcomes.add_set();
    let failed = outcomes.add_set();
    let ctx = Ctx::background();
    outcomes.record(complete, Ok(()));
    outcomes.record(failed, Err(DriveError(ctx.clone()).into()));

    assert!(outcomes.conclude(&ctx, Ok(())).is_ok());
    assert!(ctx.is_cancelled());
}

#[test]
fn returned_flag_is_set_on_drop_and_unrelated_listing_handles_are_ignored() {
    let returned = Arc::new(AtomicBool::new(false));
    let flag = ReturnedFlag(returned.clone());
    assert!(!returned.load(Ordering::SeqCst));
    drop(flag);
    assert!(returned.load(Ordering::SeqCst));

    let other: ListingSet = Arc::new("not an erasure set");
    assert!(listing_set_of(&other).is_none());
}

#[test]
fn a_listing_lock_requires_a_live_context() {
    let lock = LockContext::default();
    assert!(ensure_lock_alive(&lock).is_ok());
    lock.context().cancel();
    let lost = ensure_lock_alive(&lock).unwrap_err();
    assert!(s3lite_ctx::is_canceled(&lost));
}

#[tokio::test]
async fn listing_terminal_distinguishes_success_end_of_stream_and_scan_failure() {
    let (success, _) = listing_terminal(None, None);
    let request = Ctx::background();
    assert_eq!(success.publish(Ok(()), &request).await, None);
    assert!(success.done.is_cancelled());
    assert!(!request.is_cancelled());
    let (_, error) = success.final_page(Default::default(), None).await;
    assert!(error.is_none());

    let (ended, _) = listing_terminal(None, None);
    let request = Ctx::background();
    let stream_end = anyhow::Error::new(s3lite_errkit::StreamEnd);
    assert!(ended.publish(Err(stream_end), &request).await.is_some());
    assert!(!request.is_cancelled());
    let (_, error) = ended.final_page(Default::default(), None).await;
    assert!(error.is_none());

    let (failed, peer) = listing_terminal(Some("cache supplied a different error"), None);
    let request = Ctx::background();
    assert_eq!(failed.publish(Err(anyhow::anyhow!("scan failed")), &request).await.as_deref(), Some("scan failed"));
    assert!(request.is_cancelled());
    assert!(failed.cache_error_done.lock().unwrap().as_ref().unwrap().is_cancelled());
    let recorded = peer.updates.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].status, SCAN_STATE_ERROR);
    drop(recorded);
    let (_, error) = failed.final_page(Default::default(), Some(anyhow::Error::new(s3lite_errkit::StreamEnd))).await;
    assert_eq!(error.unwrap().to_string(), "scan failed");
}

fn entry(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), ..Default::default() }
}

#[tokio::test]
async fn entry_forwarder_filters_entries_and_keeps_saving_after_the_caller_returns() {
    let (terminal, peer) = listing_terminal(None, None);
    let terminal = Arc::new(terminal);
    let request = Ctx::background();
    let returned = Arc::new(AtomicBool::new(false));
    let (input_tx, input) = mpsc::channel(2);
    let (results, mut results_rx) = mpsc::channel(1);
    let (saver, mut saver_rx) = mpsc::channel(1);
    let forwarder = EntryForwarder {
        options: ListPathOptions { prefix: "photos/".to_string(), recursive: true, ..Default::default() },
        ctx: request.clone(),
        caller_returned: returned.clone(),
        terminal: terminal.clone(),
        input,
        results: Some(results),
        saver,
    };
    let run = forwarder.run();
    tokio::pin!(run);

    assert!(input_tx.try_send(entry("elsewhere/skipped")).is_ok());
    assert!(input_tx.try_send(entry("photos/first")).is_ok());
    assert!(futures::poll!(run.as_mut()).is_pending());
    assert_eq!(results_rx.try_recv().unwrap().name, "photos/first");
    let saved = saver_rx.try_recv().unwrap();
    assert_eq!(saved.name, "photos/first");
    assert!(!saved.reusable);
    assert!(matches!(results_rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(matches!(saver_rx.try_recv(), Err(TryRecvError::Empty)));

    drop(ReturnedFlag(returned));
    assert!(input_tx.try_send(entry("photos/second")).is_ok());
    assert!(futures::poll!(run.as_mut()).is_pending());
    assert_eq!(results_rx.try_recv().unwrap().name, "photos/second");
    assert!(matches!(results_rx.try_recv(), Err(TryRecvError::Disconnected)));
    let saved = saver_rx.try_recv().unwrap();
    assert_eq!(saved.name, "photos/second");
    assert!(saved.reusable);

    assert!(input_tx.try_send(entry("photos/third")).is_ok());
    drop(input_tx);
    assert!(futures::poll!(run.as_mut()).is_pending());
    let saved = saver_rx.try_recv().unwrap();
    assert_eq!(saved.name, "photos/third");
    assert!(saved.reusable);
    assert!(matches!(saver_rx.try_recv(), Err(TryRecvError::Empty)));

    assert_eq!(terminal.publish(Ok(()), &request).await, None);
    assert!(futures::poll!(run.as_mut()).is_ready());
    assert!(matches!(results_rx.try_recv(), Err(TryRecvError::Disconnected)));
    assert!(matches!(saver_rx.try_recv(), Err(TryRecvError::Disconnected)));
    assert!(peer.updates.lock().unwrap().is_empty());
}

#[tokio::test]
async fn entry_forwarder_closes_the_saver_only_after_a_scan_error_is_recorded() {
    let gate = Arc::new(Semaphore::new(0));
    let (terminal, peer) = listing_terminal(None, Some(gate.clone()));
    let terminal = Arc::new(terminal);
    let request = Ctx::background();
    let (input_tx, input) = mpsc::channel(1);
    let (results, mut results_rx) = mpsc::channel(1);
    let (saver, mut saver_rx) = mpsc::channel(1);
    let run = EntryForwarder {
        options: ListPathOptions::default(),
        ctx: request.clone(),
        caller_returned: Arc::new(AtomicBool::new(false)),
        terminal: terminal.clone(),
        input,
        results: Some(results),
        saver,
    }.run();
    tokio::pin!(run);
    drop(input_tx);
    assert!(futures::poll!(run.as_mut()).is_pending());
    assert!(matches!(results_rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(matches!(saver_rx.try_recv(), Err(TryRecvError::Empty)));

    let publish = terminal.publish(Err(anyhow::anyhow!("merge failed")), &request);
    tokio::pin!(publish);
    assert!(futures::poll!(publish.as_mut()).is_pending());
    assert!(futures::poll!(run.as_mut()).is_pending());
    assert!(matches!(results_rx.try_recv(), Err(TryRecvError::Disconnected)));
    assert!(matches!(saver_rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(!request.is_cancelled());

    gate.add_permits(1);
    assert!(matches!(futures::poll!(publish.as_mut()), Poll::Ready(Some(error)) if error == "merge failed"));
    assert!(futures::poll!(run.as_mut()).is_ready());
    assert!(matches!(saver_rx.try_recv(), Err(TryRecvError::Disconnected)));
    assert!(request.is_cancelled());
    let updates = peer.updates.lock().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].status, SCAN_STATE_ERROR);
    assert_eq!(updates[0].error, "merge failed");
}

#[tokio::test]
async fn final_page_preserves_a_page_failure_and_can_surface_a_cache_error_before_scan_end() {
    let (terminal, _) = listing_terminal(None, None);
    terminal.metadata.set_err("cache writer failed").await;
    let entries = MetaCacheEntriesSorted { entries: MetaCacheEntries(vec![entry("photos/first")]), ..Default::default() };

    let (page, failure) = terminal.final_page(entries.clone(), Some(StorageError::DiskNotFound.into())).await;
    assert_eq!(page.entries.0[0].name, "photos/first");
    assert!(s3lite_errkit::has(&failure.unwrap(), &StorageError::DiskNotFound));

    let (page, failure) = terminal.final_page(entries, None).await;
    assert_eq!(page.entries.0[0].name, "photos/first");
    assert_eq!(failure.unwrap().to_string(), "cache writer failed");
}

#[test]
fn list_page_keeps_the_continuation_id_for_truncated_cached_results() {
    let options = ListPathOptions { id: "existing-listing".to_string(), limit: 1, ..Default::default() };
    let entries = MetaCacheEntriesSorted {
        entries: MetaCacheEntries(vec![entry("photos/first"), entry("photos/second")]),
        ..Default::default()
    };
    let (page, error) = ErasureServerPools::list_page(&options, entries.clone(), Some(s3lite_errkit::StreamEnd.into()));
    assert!(error.is_none());
    assert!(page.reuse);
    assert_eq!(page.list_id, "existing-listing");
    assert_eq!(page.len(), 1);
    assert_eq!(page.entries.0[0].name, "photos/first");

    let transient = ListPathOptions { transient: true, ..options.clone() };
    let (page, error) = ErasureServerPools::list_page(&transient, entries.clone(), None);
    assert!(page.list_id.is_empty());
    assert_eq!(page.len(), 1);
    assert!(error.is_none());

    let completed = ListPathOptions { limit: 2, ..options };
    let (page, error) = ErasureServerPools::list_page(&completed, entries, Some(s3lite_errkit::StreamEnd.into()));
    assert!(page.list_id.is_empty());
    assert_eq!(page.len(), 2);
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
}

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
