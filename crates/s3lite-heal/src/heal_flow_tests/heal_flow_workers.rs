use super::*;

#[tokio::test(start_paused = true)]
async fn healing_waits_for_requests_above_the_limit_with_trace_listeners_discounted() {
    let app = AppState::new();
    assert_eq!(current_httpio(&app), 0);

    let server = Arc::new(s3lite_http::internal::http::new_server(Vec::new()));
    set_http_server(&app.infra, &app.life, Some(server.clone()));
    let (trace, _events) = mpsc::channel(1);
    let leave = tokio_util::sync::CancellationToken::new();
    app.tele
        .trace
        .subscribe(admin_types::TRACE_HEALING, trace, leave.clone(), None)
        .unwrap();
    server.request_count.store(4, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(current_httpio(&app), 3);
    {
        let mut config = app.heal.heal_config.write();
        config.io_count = 3;
        config.sleep = Duration::from_secs(1);
    }

    let started = tokio::time::Instant::now();
    let wait = wait_for_low_http_req(&app);
    tokio::pin!(wait);
    assert!(futures::poll!(wait.as_mut()).is_pending());
    server.request_count.store(3, std::sync::atomic::Ordering::SeqCst);
    wait.await;
    assert_eq!(started.elapsed(), Duration::from_millis(100));
    leave.cancel();
}

#[tokio::test]
async fn a_site_heal_cannot_list_buckets_if_configuration_metadata_cannot_be_walked() {
    let app = app();
    let backend = Arc::new(HealObjectLayer {
        walk_fails: true,
        ..Default::default()
    });
    let heal = sequence(app, "", "");

    let error = heal.heal_items(backend.clone()).await.unwrap_err();

    assert!(error.is::<StorageError>());
    assert!(matches!(backend.calls.lock().unwrap().as_slice(),
        [HealCall::Walk(bucket, prefix, true)] if bucket == backend.dirs.meta() && prefix == "config"));
}

#[tokio::test]
async fn a_site_heal_stops_on_the_first_unreadable_bucket() {
    let app = app();
    let backend = Arc::new(HealObjectLayer {
        buckets: Some(vec![bucket("older", 1_700_000_000), bucket("newer", 1_700_000_010)]),
        walk_fails: true,
        ..Default::default()
    });
    let (ctx, worker) = worker(app, backend.clone(), None);
    let heal = sequence(app, "", "");

    let error = heal.heal_buckets(backend.clone()).await.unwrap_err();
    ctx.cancel();
    worker.await.unwrap();

    assert!(error.to_string().contains("Heal internal error"));
    assert_eq!(
        *backend.calls.lock().unwrap(),
        [
            HealCall::ListBuckets,
            HealCall::Bucket("newer".into()),
            HealCall::Walk("newer".into(), "".into(), false),
        ]
    );
}

#[tokio::test]
async fn background_healing_visits_only_objects_dispatched_to_its_worker() {
    let app = app();
    let background = new_bg_heal_sequence(app);
    let backend = Arc::new(HealObjectLayer::default());

    background.heal_items(backend.clone()).await.unwrap();

    assert!(backend.calls.lock().unwrap().is_empty());
    assert!(background.get_scanned_items_map().is_empty());
}

#[tokio::test]
async fn an_active_parent_path_prevents_launching_a_child_heal() {
    let app = app();
    let state = new_heal_state(Ctx::background(), false);
    let running = sequence(app, "photos", "archive");
    assert!(state.register(&running).is_none());
    let child = sequence(app, "photos", "archive/2024");
    let backend = Arc::new(HealObjectLayer::default());

    let (body, error, detail) = state
        .launch_new_heal_sequence(app.host_ports(), child, backend.clone())
        .await;

    assert!(body.is_empty());
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_HEAL_OVERLAPPING_PATHS).code);
    assert!(detail.ends_with("photos/archive"));
    assert!(!state.get_heal_sequence("photos/archive/2024").1);
    assert!(backend.calls.lock().unwrap().is_empty());
}

#[test]
fn a_wider_heal_cannot_replace_a_running_heal_on_a_descendant_path() {
    let app = app();
    let state = new_heal_state(Ctx::background(), false);
    let running = sequence(app, "photos", "archive/2024");
    let parent = sequence(app, "photos", "archive");
    assert!(state.register(&running).is_none());

    let (_, error, detail) = state.register(&parent).unwrap();

    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_HEAL_OVERLAPPING_PATHS).code);
    assert!(detail.ends_with("photos/archive/2024"));
    assert!(Arc::ptr_eq(
        &state.get_heal_sequence("photos/archive/2024").0.unwrap(),
        &running
    ));
}

#[tokio::test]
async fn a_background_bucket_repair_returns_the_storage_error_before_walking_objects() {
    let app = app();
    let background = new_bg_heal_sequence(app);
    let backend = Arc::new(HealObjectLayer {
        bad_bucket: Some("photos".into()),
        ..Default::default()
    });
    let (ctx, task) = worker(app, backend.clone(), Some(background.clone()));

    let error = background
        .heal_bucket(backend.clone(), "photos", false)
        .await
        .unwrap_err();
    ctx.cancel();
    task.await.unwrap();

    assert_eq!(
        error.downcast_ref::<StorageError>(),
        Some(&StorageError::DiskAccessDenied)
    );
    assert_eq!(*backend.calls.lock().unwrap(), [HealCall::Bucket("photos".into())]);
    assert!(background.mutex.read().current_status.items.is_empty());
}

#[tokio::test]
async fn stopping_a_traversal_delivers_one_failure_and_closes_its_completion_channel() {
    let app = app();
    let backend = Arc::new(HealObjectLayer::default());
    let heal = sequence(app, "photos", "archive");
    heal.stop();

    heal.traverse_and_heal(backend.clone()).await;
    let mut completion = heal.traverse_and_heal_done_ch.rx.lock().await;
    let error = completion.recv().await.unwrap().unwrap();
    assert_eq!(
        error.downcast_ref::<HealOpsError>(),
        Some(&HealOpsError::HealStopSignalled)
    );

    heal.traverse_and_heal(backend.clone()).await;
    assert!(completion.recv().await.is_none());
    assert!(backend.calls.lock().unwrap().is_empty());
}
