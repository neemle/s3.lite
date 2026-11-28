use crate::heal_object_layer_tests::{FormatOutcome, HealCall, HealObjectLayer};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn sequence(app: &'static AppState, bucket: &str, prefix: &str) -> Arc<HealSequence> {
    new_heal_sequence(
        app,
        Ctx::background(),
        HealSequenceRequest {
            bucket,
            obj_prefix: prefix,
            client_addr: "192.0.2.10:9100",
            force_start: false,
            heal_options: admin_types::HealOpts::default(),
        },
    )
}

fn worker(
    app: &'static AppState,
    storage: Arc<HealObjectLayer>,
    metrics: Option<Arc<HealSequence>>,
) -> (Ctx, tokio::task::JoinHandle<()>) {
    let routine = app.heal.background_heal_routine();
    let ctx = Ctx::background();
    let run_ctx = ctx.clone();
    let task = tokio::spawn(async move { routine.add_worker(&run_ctx, storage, metrics).await });
    (ctx, task)
}

fn bucket(name: &str, created: i64) -> BucketInfo {
    BucketInfo {
        name: name.into(),
        created: Timestamp::from_secs_nanos(created, 0),
        ..Default::default()
    }
}

async fn wait_until_task_releases<T>(state: &Arc<T>) {
    tokio::time::timeout(Duration::from_secs(1), async {
        while Arc::strong_count(state) > 1 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("cancelled tasks released their state");
}

#[test]
fn disk_status_is_ordered_by_pool_then_set_then_disk() {
    let mut disks: Vec<_> = [(1, 0, 0), (0, 2, 0), (0, 0, 3), (0, 0, 1)]
        .into_iter()
        .map(|(pool_index, set_index, disk_index)| admin_types::Disk {
            pool_index,
            set_index,
            disk_index,
            ..Default::default()
        })
        .collect();

    sort_disks(&mut disks);

    let positions: Vec<_> = disks
        .iter()
        .map(|disk| (disk.pool_index, disk.set_index, disk.disk_index))
        .collect();
    assert_eq!(positions, [(0, 0, 1), (0, 0, 3), (0, 2, 0), (1, 0, 0)]);
}

#[tokio::test]
async fn a_site_heal_visits_internal_metadata_and_the_newest_bucket_first() {
    let app = app();
    let backend = Arc::new(HealObjectLayer {
        buckets: Some(vec![bucket("older", 1_700_000_000), bucket("newer", 1_700_000_010)]),
        ..Default::default()
    });
    let (ctx, task) = worker(app, backend.clone(), None);
    let heal = sequence(app, "", "");

    heal.clone().heal_sequence_start(backend.clone()).await;
    ctx.cancel();
    task.await.unwrap();

    let status = &heal.mutex.read().current_status;
    assert_eq!(status.summary, HEAL_FINISHED_STATUS);
    let indexes: Vec<_> = status.items.iter().map(|item| item.result_index).collect();
    assert_eq!(
        indexes,
        [1, 2, 3, 4, 5],
        "configuration object, two buckets and their objects"
    );
    let calls = backend.calls.lock().unwrap();
    assert!(matches!(&calls[0], HealCall::Walk(bucket, _, true) if bucket == backend.dirs.meta()));
    let buckets: Vec<_> = calls
        .iter()
        .filter_map(|call| match call {
            HealCall::Bucket(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(buckets, ["newer", "older"]);
}

#[tokio::test]
async fn a_prefix_heal_reports_a_walk_failure_and_does_not_scan_other_buckets() {
    let app = app();
    let backend = Arc::new(HealObjectLayer {
        walk_fails: true,
        ..Default::default()
    });
    let (ctx, task) = worker(app, backend.clone(), None);
    let heal = sequence(app, "photos", "archive");

    heal.clone().heal_sequence_start(backend.clone()).await;
    ctx.cancel();
    task.await.unwrap();

    let calls = backend.calls.lock().unwrap();
    assert_eq!(
        *calls,
        [
            HealCall::Bucket("photos".into()),
            HealCall::Walk("photos".into(), "archive".into(), false)
        ]
    );
    let status = &heal.mutex.read().current_status;
    assert_eq!(status.summary, HEAL_STOPPED_STATUS);
    assert!(!status.failure_detail.is_empty());
}

#[tokio::test]
async fn a_stop_while_a_walk_is_in_progress_finishes_the_sequence() {
    let app = app();
    let release = Arc::new(Notify::new());
    let backend = Arc::new(HealObjectLayer {
        walk_gate: Some(release.clone()),
        ..Default::default()
    });
    let heal = sequence(app, "", "");
    let task = tokio::spawn(heal.clone().heal_sequence_start(backend.clone()));
    backend.walked.notified().await;
    assert_eq!(heal.mutex.read().current_status.summary, HEAL_RUNNING_STATUS);

    heal.stop();
    task.await.unwrap();
    release.notify_one();

    let completion = &heal.traverse_and_heal_done_ch;
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let drained = completion.rx.try_lock().is_ok_and(|rx| rx.is_closed() && rx.is_empty());
            if drained {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the stopped sequence drains the traversal completion");
    assert!(heal.has_ended());
    assert_eq!(heal.mutex.read().current_status.summary, HEAL_FINISHED_STATUS);
}

#[tokio::test]
async fn a_bucket_list_failure_is_visible_to_the_heal_request() {
    let app = app();
    let backend = Arc::new(HealObjectLayer {
        buckets: None,
        ..Default::default()
    });
    let heal = sequence(app, "", "");

    assert!(heal.heal_buckets(backend.clone()).await.is_err());
    assert_eq!(*backend.calls.lock().unwrap(), [HealCall::ListBuckets]);
    heal.stop();
    let error = heal.heal_buckets(backend).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<HealOpsError>(),
        Some(&HealOpsError::HealStopSignalled)
    );
}

#[tokio::test]
async fn format_heals_preserve_dry_run_and_distinguish_an_offline_backend() {
    let ctx = Ctx::background();
    let options = admin_types::HealOpts {
        dry_run: true,
        ..Default::default()
    };
    for format in [FormatOutcome::Healthy, FormatOutcome::AlreadyHealed] {
        let backend = Arc::new(HealObjectLayer {
            format,
            ..Default::default()
        });
        heal_disk_format(&ctx, backend.clone(), options.clone()).await.unwrap();
        assert_eq!(*backend.calls.lock().unwrap(), [HealCall::Format(true)]);
    }
    let backend = Arc::new(HealObjectLayer {
        format: FormatOutcome::Offline,
        ..Default::default()
    });
    let error = heal_disk_format(&ctx, backend, options).await.unwrap_err();
    assert_eq!(error.downcast_ref::<StorageError>(), Some(&StorageError::DiskNotFound));
}

#[tokio::test]
async fn the_worker_keeps_the_object_identity_when_an_object_heal_fails() {
    let app = app();
    let backend = Arc::new(HealObjectLayer {
        bad_object: Some("unreadable".into()),
        ..Default::default()
    });
    let (ctx, task) = worker(app, backend, None);
    let heal = sequence(app, "photos", "");
    let source = HealSource {
        bucket: "photos".into(),
        object: "unreadable".into(),
        ..Default::default()
    };

    heal.queue_heal_task(source, admin_types::HEAL_ITEM_OBJECT)
        .await
        .unwrap();
    ctx.cancel();
    task.await.unwrap();

    let status = &heal.mutex.read().current_status;
    assert_eq!(status.items[0].object, "unreadable");
    assert!(
        status.items[0]
            .detail
            .contains(&StorageError::FileAccessDenied.to_string())
    );
    assert_eq!(heal.get_heal_failed_items_map()[&admin_types::HEAL_ITEM_OBJECT], 1);
}

#[tokio::test]
async fn the_mrf_dispatches_bucket_and_version_heals_to_the_background_sequence() {
    let app = app();
    let backend = Arc::new(HealObjectLayer::default());
    let ctx = Ctx::background();
    init_background_healing(app, &ctx, backend.clone()).await;
    let bg = app.heal.background_heal_state();
    let (heal, _) = bg.get_heal_sequence_by_token(BG_HEALING_UUID);
    let operation = |object: &str| PartialOperation {
        bucket: "photos".into(),
        object: object.into(),
        ..Default::default()
    };
    crate::heal_operation(&bg, &operation("")).await;
    let version = uuid::Uuid::from_u128(4);
    let mut request = operation("object");
    request.bitrot_scan = true;
    request.versions = version.as_bytes().to_vec();
    crate::heal_operation(&bg, &request).await;
    ctx.cancel();
    wait_until_task_releases(&backend).await;

    assert_eq!(
        *backend.calls.lock().unwrap(),
        [
            HealCall::Bucket("photos".into()),
            HealCall::Object("photos".into(), "object".into(), version.to_string()),
        ]
    );
    assert!(!heal.unwrap().has_ended(), "the background sequence remains registered");
}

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
    let backend = Arc::new(HealObjectLayer::default());

    let (body, error, reason) = state
        .launch_new_heal_sequence(app.host_ports(), new, backend.clone())
        .await;

    assert!(body.is_empty());
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_HEAL_ALREADY_RUNNING).code);
    assert!(reason.contains(&running.client_token));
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

const HEAL_PROCESS_CASE: &str = "S3LITE_UNIT_HEAL_PROCESS_CASE";

#[test]
fn worker_settings_and_global_shutdown_are_isolated_from_other_unit_tests() {
    let executable = std::env::current_exe().unwrap();
    for (setting, expectation) in [("3", "3"), ("0", "4"), ("invalid", "default")] {
        let output = std::process::Command::new(&executable)
            .args(["--exact", "heal_flow_tests::check_worker_settings_and_shutdown"])
            .env("_S3LITE_HEAL_WORKERS", setting)
            .env(HEAL_PROCESS_CASE, expectation)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "worker setting {setting}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[tokio::test]
async fn check_worker_settings_and_shutdown() {
    let Ok(expectation) = std::env::var(HEAL_PROCESS_CASE) else {
        return;
    };
    let expected = if expectation == "default" {
        let available = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        if available < 2 { 4 } else { available / 2 }
    } else {
        expectation.parse().unwrap()
    };
    assert_eq!(new_heal_routine().workers, expected);

    let queue = new_mrf_state();
    let pending = queue.next_operation();
    tokio::pin!(pending);
    assert!(futures::poll!(&mut pending).is_pending());
    s3lite_kernel::domain::kernel::global_context::cancel_global_context();
    assert!(pending.await.is_none(), "shutdown wakes an empty MRF queue");
}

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
