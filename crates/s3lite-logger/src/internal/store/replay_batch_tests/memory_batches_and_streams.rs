use super::*;

#[test]
fn memory_only_batch_keeps_accepted_items_when_it_reaches_the_limit() {
    let batch = new_batch(BatchConfig::<Item> {
        limit: 1,
        store: None,
        commit_timeout: Duration::ZERO,
        log: None,
    });
    batch.add_entry("accepted".into()).unwrap();

    let error = batch.add_entry("overflow".into()).unwrap_err();
    batch.close().unwrap();

    assert_eq!(error.to_string(), store::ERR_BATCH_FULL);
    assert_eq!(batch.length(), 1);
}

#[test]
fn periodic_commits_retry_transient_write_failures_with_or_without_a_logger() {
    for report_error in [true, false] {
        let memory = Arc::new(MemoryStore {
            refuse_next_put: AtomicBool::new(true),
            ..Default::default()
        });
        let (logged, errors) = std::sync::mpsc::channel();
        let logger: store::Logger = Arc::new(move |_, error, _, _| {
            logged.send(error.unwrap().to_string()).unwrap();
        });
        let batch = new_batch(BatchConfig::<Item> {
            limit: 1,
            store: Some(memory.clone()),
            commit_timeout: Duration::from_millis(10),
            log: report_error.then_some(logger),
        });
        batch.add_entry("accepted".into()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while memory.length() == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let keys = memory.list_all();
        batch.close().unwrap();

        assert!(!memory.refuse_next_put.load(Ordering::SeqCst));
        assert_eq!(keys.len(), 1);
        assert_eq!(memory.get_value(&keys[0]).unwrap(), "accepted");
        if report_error {
            assert_eq!(errors.try_recv().unwrap(), "not connected to target server/service");
        }
    }
}

#[tokio::test]
async fn an_idle_replayer_returns_when_cancelled_or_when_its_offers_end() {
    for close_channel in [true, false] {
        let (sender, receiver) = tokio::sync::mpsc::channel(1);
        let _sender = (!close_channel).then_some(sender);
        let cancel = tokio_util::sync::CancellationToken::new();
        if !close_channel {
            cancel.cancel();
        }
        let target = Arc::new(TestTarget {
            fail_first: 0,
            calls: AtomicUsize::new(0),
            sent: Default::default(),
        });
        let log: store::Logger = Arc::new(|_, error, _, _| panic!("unexpected replay error: {error:?}"));

        tokio::time::timeout(
            Duration::from_secs(5),
            store::send_items(target.clone(), receiver, cancel, log),
        ).await.unwrap();

        assert_eq!(target.calls.load(Ordering::SeqCst), 0);
        assert!(target.sent.lock().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn strict_unit_stream_items_sends_memory_keys_once_and_stops_after_cancel() {
    let memory = Arc::new(MemoryStore::default());
    memory.put("first".into()).unwrap();
    memory.put("second".into()).unwrap();
    let store: Arc<dyn Store<Item>> = memory;
    let target = Arc::new(TestTarget { fail_first: 0, calls: AtomicUsize::new(0), sent: Default::default() });
    let target_port: Arc<dyn StoreTarget> = target.clone();
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});

    store::stream_items(store, target_port, done.clone(), log);
    for _ in 0..8 {
        if target.sent.lock().len() == 2 {
            break;
        }
        tokio::task::yield_now().await;
    }
    let mut sent = target.sent.lock().clone();
    sent.sort();
    assert_eq!(sent, ["memory-0.test", "memory-1.test"]);
    assert_eq!(target.calls.load(Ordering::SeqCst), 2);

    done.cancel();
    tokio::task::yield_now().await;
    assert_eq!(target.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn strict_unit_stream_items_cancellation_stops_a_failed_key_before_the_next() {
    let memory = Arc::new(MemoryStore::default());
    memory.put("first".into()).unwrap();
    memory.put("second".into()).unwrap();
    let store: Arc<dyn Store<Item>> = memory;
    let target = Arc::new(TestTarget { fail_first: 10, calls: AtomicUsize::new(0), sent: Default::default() });
    let target_port: Arc<dyn StoreTarget> = target.clone();
    let done = tokio_util::sync::CancellationToken::new();
    let log: store::Logger = Arc::new(|_c, _e, _id, _| {});

    store::stream_items(store, target_port, done.clone(), log);
    for _ in 0..8 {
        if target.calls.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(target.calls.load(Ordering::SeqCst), 1);
    done.cancel();
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert_eq!(target.calls.load(Ordering::SeqCst), 1);
    assert!(target.sent.lock().is_empty());
}

#[tokio::test(start_paused = true)]
async fn strict_unit_replay_items_cancels_while_memory_output_is_full() {
    let memory = Arc::new(MemoryStore::default());
    let first = memory.put("first".into()).unwrap();
    memory.put("second".into()).unwrap();
    let done = tokio_util::sync::CancellationToken::new();
    let mut receiver = store::replay_items(memory, done.clone());
    for _ in 0..8 {
        if !receiver.is_empty() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(receiver.len(), 1);

    done.cancel();
    for _ in 0..8 {
        if receiver.is_closed() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(receiver.is_closed(), "the replay exits with the first key still buffered");
    assert_eq!(receiver.recv().await, Some(first));
    assert_eq!(receiver.recv().await, None);
}
