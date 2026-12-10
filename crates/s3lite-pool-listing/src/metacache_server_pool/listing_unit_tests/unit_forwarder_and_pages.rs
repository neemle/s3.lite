use super::*;

pub(super) fn entry(name: &str) -> MetaCacheEntry {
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
