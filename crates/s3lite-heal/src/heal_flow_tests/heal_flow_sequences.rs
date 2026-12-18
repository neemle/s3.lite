use super::*;

#[tokio::test]
async fn heal_installation_preserves_existing_services_and_the_background_view() {
    let app = app();
    install_heal(app);
    let state = app.heal.all_heal_state();
    let background = app.heal.background_heal_state();
    let routine = app.heal.background_heal_routine();
    let queue = app.heal.mrf_state();
    let view = app.heal.background_view.as_ref().unwrap();

    install_heal(app);

    assert!(Arc::ptr_eq(&state, &app.heal.all_heal_state()));
    assert!(Arc::ptr_eq(&background, &app.heal.background_heal_state()));
    assert!(Arc::ptr_eq(&routine, &app.heal.background_heal_routine()));
    assert!(Arc::ptr_eq(&queue, &app.heal.mrf_state()));
    assert!(Arc::ptr_eq(&view, &app.heal.background_view.as_ref().unwrap()));
}

#[tokio::test(start_paused = true)]
async fn sequence_cleanup_removes_only_finished_heals_past_the_retention_period() {
    let app = app();
    let ctx = Ctx::background();
    let state = new_heal_state(ctx.clone(), true);
    let old = sequence(app, "old", "");
    old.record_traversal_end(None);
    old.mutex.write().end_time = Some(Timestamp::now() - chrono::Duration::minutes(11));
    let recent = sequence(app, "recent", "");
    recent.record_traversal_end(None);
    let active = sequence(app, "active", "");
    for heal in [&old, &recent, &active] {
        assert!(state.register(heal).is_none());
    }
    tokio::time::sleep(Duration::from_secs(5 * 60 + 1)).await;

    assert!(!state.get_heal_sequence("old").1);
    assert!(state.get_heal_sequence("recent").1);
    assert!(state.get_heal_sequence("active").1);
    ctx.cancel();
    wait_until_task_releases(&state).await;
}

#[tokio::test]
async fn an_already_running_heal_is_refused_without_replacing_it() {
    let app = app();
    let ctx = Ctx::background();
    let state = new_heal_state(ctx, false);
    let running = sequence(app, "photos", "archive");
    assert!(state.register(&running).is_none());
    let new = sequence(app, "photos", "archive");
    let refused_token = new.client_token.clone();
    let backend = Arc::new(HealObjectLayer::default());

    let (body, error, reason) = state
        .launch_new_heal_sequence(app.host_ports(), new, backend.clone())
        .await;

    assert!(body.is_empty());
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_HEAL_ALREADY_RUNNING).code);
    assert!(reason.contains(&refused_token), "the refusal names the refused request: {reason}");
    assert!(backend.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_force_start_with_no_previous_heal_launches_the_requested_sequence() {
    let app = app();
    let state = new_heal_state(Ctx::background(), false);
    let heal = new_heal_sequence(
        app,
        Ctx::background(),
        HealSequenceRequest {
            force_start: true,
            bucket: "photos",
            obj_prefix: "archive",
            client_addr: "local",
            heal_options: admin_types::HealOpts::default(),
        },
    );
    let backend = Arc::new(HealObjectLayer::default());
    let (ctx, worker) = worker(app, backend.clone(), None);

    let (body, error, reason) = state
        .launch_new_heal_sequence(app.host_ports(), heal.clone(), backend.clone())
        .await;
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["clientToken"], heal.client_token);
    assert_eq!(error.code, NO_ERROR.code);
    assert!(reason.is_empty());
    backend.walked.notified().await;
    ctx.cancel();
    worker.await.unwrap();
}

#[tokio::test]
async fn the_background_worker_records_success_and_failure_for_unattended_tasks() {
    let app = app();
    let backend = Arc::new(HealObjectLayer {
        bad_object: Some("unreadable".into()),
        ..Default::default()
    });
    let bg = new_bg_heal_sequence(app);
    let (ctx, task) = worker(app, backend, Some(bg.clone()));
    for name in ["available", "unreadable"] {
        bg.queue_heal_task(
            HealSource {
                bucket: "photos".into(),
                object: name.into(),
                no_wait: true,
                ..Default::default()
            },
            admin_types::HEAL_ITEM_OBJECT,
        )
        .await
        .unwrap();
        bg.queue_heal_task(HealSource::default(), admin_types::HEAL_ITEM_OBJECT)
            .await
            .unwrap();
    }
    ctx.cancel();
    task.await.unwrap();

    assert_eq!(bg.get_healed_items_map()[&admin_types::HEAL_ITEM_OBJECT], 1);
    assert_eq!(bg.get_heal_failed_items_map()[&admin_types::HEAL_ITEM_OBJECT], 3);
}

#[tokio::test]
async fn a_closing_worker_drains_queued_repairs_without_a_metrics_sequence() {
    let routine = new_heal_routine();
    routine
        .tasks
        .try_send(HealTask {
            bucket: "photos".into(),
            ..Default::default()
        })
        .unwrap();
    routine.tasks_rx.lock().await.close();
    let backend = Arc::new(HealObjectLayer::default());

    routine.add_worker(&Ctx::background(), backend.clone(), None).await;

    assert_eq!(*backend.calls.lock().unwrap(), [HealCall::Bucket("photos".into())]);
}

#[tokio::test]
async fn a_background_bucket_only_request_skips_the_object_walk() {
    let app = app();
    let backend = Arc::new(HealObjectLayer::default());
    let (ctx, task) = worker(app, backend.clone(), None);
    let bg = new_bg_heal_sequence(app);
    bg.heal_bucket(backend.clone(), "photos", true).await.unwrap();
    ctx.cancel();
    task.await.unwrap();

    assert_eq!(*backend.calls.lock().unwrap(), [HealCall::Bucket("photos".into())]);
}

#[tokio::test]
async fn a_cancelled_sequence_can_leave_a_full_work_queue_and_a_pending_result() {
    let app = app();
    let routine = app.heal.background_heal_routine();
    routine
        .tasks
        .send(HealTask {
            bucket: "already-queued".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let heal = sequence(app, "new", "");
    heal.stop();

    heal.queue_heal_task(HealSource::default(), admin_types::HEAL_ITEM_BUCKET)
        .await
        .unwrap();
    let (_sender, result) = mpsc::channel(1);
    heal.report_heal_result(admin_types::HEAL_ITEM_OBJECT, result)
        .await
        .unwrap();

    let queued = routine.tasks_rx.lock().await.try_recv().unwrap();
    assert_eq!(queued.bucket, "already-queued");
    assert!(heal.mutex.read().current_status.items.is_empty());
}

#[tokio::test]
async fn the_worker_dispatches_format_tasks_and_preserves_the_error() {
    let ctx = Ctx::background();
    let task = HealTask {
        bucket: "/".into(),
        ..Default::default()
    };
    let normal = Arc::new(HealObjectLayer::default());
    let format: Arc<dyn ObjectLayer> = normal.clone();
    let (_, error) = HealRoutine::run_heal_task(&ctx, &format, &task).await;
    assert!(error.is_none());
    assert_eq!(*normal.calls.lock().unwrap(), [HealCall::Format(false)]);

    let offline: Arc<dyn ObjectLayer> = Arc::new(HealObjectLayer {
        format: FormatOutcome::Offline,
        ..Default::default()
    });
    let (_, error) = HealRoutine::run_heal_task(&ctx, &offline, &task).await;
    assert_eq!(
        error.unwrap().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskNotFound)
    );
}

#[tokio::test(start_paused = true)]
async fn the_mrf_waits_for_recent_operations_and_then_heals_the_remaining_queue() {
    let app = app();
    let backend = Arc::new(HealObjectLayer::default());
    let ctx = Ctx::background();
    init_background_healing(app, &ctx, backend.clone()).await;
    let queue = new_mrf_state();
    let now = Timestamp::now();
    for (object, queued) in [("recent", now), ("older", now - chrono::Duration::seconds(5))] {
        queue.add_partial_op(PartialOperation {
            bucket: "photos".into(),
            object: object.into(),
            queued,
            ..Default::default()
        });
    }
    queue.op_ch_rx.lock().await.close();

    let started = tokio::time::Instant::now();
    queue
        .heal_routine(app.heal.background_heal_state(), ".s3lite.sys")
        .await;
    ctx.cancel();

    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(
        *backend.calls.lock().unwrap(),
        [
            HealCall::Object("photos".into(), "recent".into(), "".into()),
            HealCall::Object("photos".into(), "older".into(), "".into()),
        ]
    );
}
