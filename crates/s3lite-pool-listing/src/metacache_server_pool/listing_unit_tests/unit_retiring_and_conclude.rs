use super::*;

pub(super) struct RecordingMetacachePeer {
    cache: Mutex<Option<Metacache>>,
    pub(super) updates: Mutex<Vec<Metacache>>,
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

pub(super) fn listing_terminal(
    replacement_error: Option<&str>,
    update_gate: Option<Arc<Semaphore>>,
) -> (super::super::ListingTerminal, Arc<RecordingMetacachePeer>) {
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
    (super::super::ListingTerminal::new(metadata), peer)
}

#[tokio::test]
async fn retiring_a_peer_cache_marks_the_same_listing_failed() {
    let (_, peer) = listing_terminal(None, None);
    let options = ListPathOptions { bucket: "photos".into(), id: "expired-scan".into(), ..Default::default() };
    *peer.cache.lock().unwrap() = Some(Metacache {
        id: options.id.clone(), bucket: options.bucket.clone(), status: SCAN_STATE_STARTED, ..Default::default()
    });

    super::super::mark_cache::mark_cache_unused(peer.clone(), options).await;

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
