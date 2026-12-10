use super::*;

pub(super) fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

pub(super) fn sequence(app: &'static AppState, bucket: &str, prefix: &str) -> Arc<HealSequence> {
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

pub(super) fn worker(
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

pub(super) fn bucket(name: &str, created: i64) -> BucketInfo {
    BucketInfo {
        name: name.into(),
        created: Timestamp::from_secs_nanos(created, 0),
        ..Default::default()
    }
}

pub(super) async fn wait_until_task_releases<T>(state: &Arc<T>) {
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
