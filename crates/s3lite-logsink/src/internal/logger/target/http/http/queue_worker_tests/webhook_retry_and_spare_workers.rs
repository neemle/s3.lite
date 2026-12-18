use super::*;

#[tokio::test]
async fn webhook_retry_respects_the_configured_limit_and_recovers_without_a_limit() {
    for (max_retry, fail_through, expected_attempts, expected_failures) in [(1, 3, 2, 2), (0, 2, 3, 2)] {
        let transport = Arc::new(RetryDelivery { fail_through, ..Default::default() });
        let errors = Arc::new(Mutex::new(Vec::new()));
        let callback_errors = errors.clone();
        let target = new(Config {
            enabled: true,
            name: "retry-webhook".into(),
            endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
            transport: Some(transport.clone()),
            queue_size: 8,
            max_retry,
            retry_intvl: Duration::from_millis(1),
            http_timeout: Duration::from_secs(5),
            log_once_if: Some(Arc::new(move |_, error, _| callback_errors.lock().push(error.to_string()))),
            ..Default::default()
        }).unwrap();
        let (_, queue) = target.log_ch.read().clone().unwrap();
        let mut worker = QueueWorker::new(&target, CancellationToken::new(), true, queue);
        worker.accept(json!({"event": "DeleteObject"}));

        assert!(worker.send_with_retries());

        assert_eq!(transport.attempts.load(Ordering::SeqCst), expected_attempts);
        assert_eq!(errors.lock().len(), expected_failures);
        assert!(errors.lock().iter().all(|error| error.contains("503 Service Unavailable")));
        assert_eq!(target.stats().failed_messages, expected_failures as i64);
    }
}

#[tokio::test]
async fn shutdown_reports_a_failed_final_attempt_without_reentering_the_live_retry_loop() {
    let transport = Arc::new(RetryDelivery { fail_through: usize::MAX, ..Default::default() });
    let context = CancellationToken::new();
    let target = new(Config {
        enabled: true,
        name: "unreachable-shutdown-webhook".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        transport: Some(transport.clone()),
        queue_size: 8,
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }).unwrap();
    let (_, queue) = target.log_ch.read().clone().unwrap();
    let mut worker = QueueWorker::new(&target, context.clone(), false, queue);
    worker.accept(json!({"event": "DeleteObject"}));
    context.cancel();
    target.cancel();

    worker.hand_over_pending();

    assert_eq!(transport.attempts.load(Ordering::SeqCst), 1);
    assert_eq!(target.stats().failed_messages, 1);
}

#[tokio::test]
async fn a_busy_main_worker_starts_a_spare_that_retires_once_the_queue_is_drained() {
    let (delivered, mut deliveries) = mpsc::unbounded_channel();
    let target = new(Config {
        enabled: true,
        name: "busy-webhook".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        batch_size: 1,
        idle_worker_lifetime: Duration::from_nanos(1),
        transport: Some(Arc::new(DeliverySignal(delivered))),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }).unwrap();
    let context = CancellationToken::new();
    let _cancel_on_exit = context.clone().drop_guard();
    let (_, queue) = target.log_ch.read().clone().unwrap();
    let worker = QueueWorker::new(&target, context.clone(), true, queue);
    for index in 0..2 {
        target.deliver_entry(context.clone(), json!({"sequence": index})).unwrap();
    }
    *target.last_started.lock() = Instant::now() - Duration::from_millis(50);

    worker.maybe_spawn_worker();

    let processed = tokio::time::timeout(Duration::from_secs(5), async {
        for _ in 0..2 {
            assert_eq!(deliveries.recv().await, Some(()));
        }
        while !target.tracker.is_empty() {
            tokio::task::yield_now().await;
        }
    }).await;
    context.cancel();
    target.cancel();
    processed.unwrap();
    assert_eq!(target.stats().total_messages, 2);
}

#[test]
fn a_spare_worker_hands_over_its_batch_and_leaves_the_queue_for_the_main_worker() {
    let config = Config {
        enabled: true,
        name: "spare-webhook-replacement".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        ..Default::default()
    };
    let old = new(config.clone()).unwrap();
    let replacement = new(config).unwrap();
    old.assign_migrate_target(replacement.clone());
    create_or_adjust_global_buffer(&old, &replacement);
    let existing = json!({"event": "GetObject"});
    {
        let _guard = LOG_CH_LOCK.lock();
        LOG_CH_BUFFERS.lock()[&replacement.name()].0.try_send(existing.clone()).unwrap();
    }
    let (_, local_queue) = old.log_ch.read().clone().unwrap();
    let context = CancellationToken::new();
    let mut spare = QueueWorker::new(&old, context.clone(), false, local_queue.clone());
    let found_migration_work = spare.must_keep_collecting();
    let interrupted = json!({"event": "DeleteObject"});
    spare.accept(interrupted.clone());
    let queued = json!({"event": "PutObject"});
    old.deliver_entry(context.clone(), queued.clone()).unwrap();
    context.cancel();

    spare.hand_over_pending();

    let (_, migrated) = {
        let _guard = LOG_CH_LOCK.lock();
        LOG_CH_BUFFERS.lock().remove(&replacement.name()).unwrap()
    };
    assert!(found_migration_work);
    assert_eq!(migrated.try_iter().collect::<Vec<_>>(), [existing], "the batch the worker holds in memory is not handed over");
    assert_eq!(local_queue.try_iter().collect::<Vec<_>>(), [queued]);
}

#[test]
fn a_spare_worker_of_a_directory_queue_hands_over_the_batch_it_has_not_stored() {
    let config = Config {
        enabled: true,
        name: "spare-webhook-with-directory-queue".into(),
        endpoint: Some(parse_httpurl("https://logs.example/archive").unwrap()),
        queue_size: 2,
        queue_dir: "never-opened".into(),
        ..Default::default()
    };
    let old = new(config.clone()).unwrap();
    let replacement = new(config).unwrap();
    old.assign_migrate_target(replacement.clone());
    create_or_adjust_global_buffer(&old, &replacement);
    let (_, local_queue) = old.log_ch.read().clone().unwrap();
    let mut spare = QueueWorker::new(&old, CancellationToken::new(), false, local_queue);
    let held = json!({"event": "DeleteObject"});
    spare.accept(held.clone());

    spare.hand_over_pending();

    let (_, migrated) = {
        let _guard = LOG_CH_LOCK.lock();
        LOG_CH_BUFFERS.lock().remove(&replacement.name()).unwrap()
    };
    assert_eq!(migrated.try_iter().collect::<Vec<_>>(), [held]);
}
