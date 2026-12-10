use super::*;

async fn run_transition_queue(state: &Arc<TransitionState>, storage: Arc<IlmObjects>) {
    let worker = tokio::spawn(state.clone().worker(storage));
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let completed = state.get_daily_all_tier_stats().0.get("COLD")
                .map(|stats| stats.bins.iter().map(|bin| bin.num_versions).sum::<i64>()).unwrap_or_default();
            if completed == 2 {
                return;
            }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    state.kill_ch.send(()).unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn a_transition_worker_counts_only_successful_bytes_and_latest_objects() {
    let (app, _) = app(versioning::ENABLED);
    let ctx = Ctx::background().child();
    let state = new_transition_state(ctx, app);
    let storage = Arc::new(IlmObjects::default());
    storage.transition_replies.lock().unwrap().extend([
        Err(VersionNotFound::default().into()), Err(ObjectNotFound::default().into()),
        Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "lost tier connection").into()),
        Err(anyhow::anyhow!("use of closed network connection")),
        Err(anyhow::anyhow!("tier rejected the credentials")), Ok(()), Ok(()),
    ]);
    for is_latest in [false, false, false, false, false, false, true] {
        let entry = ObjectInfo { is_latest, ..object() };
        state.queue_transition_task(entry, transition_event(), LC_EVENT_SRC_S3_PUT_OBJECT);
    }
    run_transition_queue(&state, storage.clone()).await;
    let report = state.get_daily_all_tier_stats();
    let counts = &report.0["COLD"].bins;
    assert_eq!(counts.iter().map(|bin| bin.total_size).sum::<u64>(), 46);
    assert_eq!(counts.iter().map(|bin| bin.num_objects).sum::<i64>(), 1);
    assert_eq!(state.active_tasks(), 0);
    let moves = storage.transitions.lock().unwrap();
    assert_eq!(moves.len(), 7);
    let (bucket, key, options) = &moves[0];
    assert_eq!((bucket.as_str(), key.as_str(), options.transition.tier.as_str()), ("archive", KEY, "COLD"));
    assert_eq!(options.version_id, REVISION);
    assert_eq!(options.transition.status, lifecycle::TRANSITION_PENDING);
    assert!(options.versioned);
}

#[tokio::test]
async fn a_cancelled_transition_worker_returns_without_opening_a_tier() {
    let (app, _) = app(versioning::SUSPENDED);
    let ctx = Ctx::background().child();
    let state = new_transition_state(ctx.clone(), app);
    let storage = Arc::new(IlmObjects::default());
    ctx.cancel();
    state.clone().worker(storage.clone()).await;
    assert_eq!(state.num_workers.load(Ordering::SeqCst), 0);
    assert!(storage.transitions.lock().unwrap().is_empty());
}

#[test]
fn transition_names_shard_remote_objects_beneath_the_deployment_and_bucket_hash() {
    let generated = gen_transition_obj_name("test-deployment", "archive");
    let fields: Vec<_> = generated.split('/').collect();
    let id = uuid::Uuid::parse_str(fields[3]).unwrap();
    assert_eq!(fields[1], &fields[3][..2]);
    assert_eq!(fields[2], &fields[3][2..4]);
    assert_eq!(format!("{:x}", xxhash_rust::xxh3::xxh3_64(b"test-deployment/archive")), fields[0]);
    assert_ne!(id, uuid::Uuid::nil());
}

#[tokio::test]
async fn configured_worker_limits_apply_on_start_and_can_then_be_reduced() {
    let (app, _) = app(versioning::ENABLED);
    let ctx = Ctx::background().child();
    let storage = Arc::new(IlmObjects::default());
    app.ilm.ilm_config.update(Config { transition_workers: 2, expiration_workers: 3 });
    init_background_expiry(app, ctx.clone(), storage.clone());
    assert_eq!(app.ilm.expiry_state_now().unwrap().stats.num_workers(), 3);
    let transition = new_transition_state(ctx.clone(), app);
    transition.initialize(storage.clone());
    assert_eq!(transition.num_workers.load(Ordering::SeqCst), 2);
    transition.update_workers(1);
    assert_eq!(transition.num_workers.load(Ordering::SeqCst), 1);
    transition.queue_transition_task(object(), transition_event(), LC_EVENT_SRC_SCANNER);
    tokio::time::timeout(Duration::from_secs(1), async {
        while storage.transitions.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    ctx.cancel();
}

#[tokio::test]
async fn tier_cleanup_checks_ownership_for_the_free_version_and_for_journal_entries() {
    let state = stopped_workers(Ctx::background(), Arc::new(IlmObjects::default()));
    let journal = Jentry {
        bucket: "archive".into(), object: KEY.into(), remote_object: "remote-key".into(),
        remote_version_id: "remote-revision".into(), tier_name: "COLD".into(),
    };
    let mut retired = tiered();
    retired.transitioned_object.free_version = true;
    let free = FreeVersionTask { object_info: retired };
    state.run_operation(&journal).await;
    state.run_operation(&free).await;
    let pools = Arc::new(OwnershipPools::default());
    state.app.infra.pools.svc_set(Some(pools.clone()));
    state.run_operation(&FreeVersionTask { object_info: tiered() }).await;
    assert!(pools.deleted.lock().unwrap().is_empty());
    state.run_operation(&journal).await;
    state.run_operation(&free).await;
    pools.replies.lock().unwrap().extend([
        Err(ObjectNotFound::default().into()), Err(VersionNotFound::default().into()),
        Err(anyhow::anyhow!("tier temporarily offline")),
    ]);
    for _ in 0..3 {
        state.run_operation(&free).await;
    }
    let calls = pools.deleted.lock().unwrap();
    assert_eq!(calls.len(), 5);
    assert_eq!((calls[0].0.as_str(), calls[0].1.as_str(), calls[0].2.object.as_str()), ("archive", KEY, "remote-key"));
    assert_eq!(calls[1].2.version_id, "remote-version");
}

#[tokio::test]
async fn a_worker_batch_carries_noncurrent_versions_to_the_bucket_delete_path() {
    use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
    let (app, events) = app(versioning::ENABLED);
    let ctx = Ctx::background().child();
    let storage = Arc::new(IlmObjects::default());
    let state = new_expiry_state(ctx.clone(), storage.clone(), 1, app);
    state.enqueue_noncurrent_versions("archive", Vec::new(), Vec::new());
    assert!(storage.batches.lock().unwrap().is_empty());
    let version = ObjectToDelete {
        object_v: ObjectV { object_name: KEY.into(), version_id: REVISION.into(), ..Default::default() },
        ..Default::default()
    };
    let event = lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() };
    state.enqueue_noncurrent_versions("archive", vec![version], vec![event]);
    tokio::time::timeout(Duration::from_secs(1), async {
        while events.0.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    let batches = storage.batches.lock().unwrap();
    assert_eq!((batches[0].0.as_str(), batches[0].1[0].version_id.as_str()), ("archive", REVISION));
    ctx.cancel();
}

#[tokio::test]
async fn a_zero_worker_limit_uses_the_defaults_for_expiry_and_transition() {
    let (app, _) = app(versioning::ENABLED);
    let ctx = Ctx::background().child();
    let storage = Arc::new(IlmObjects::default());
    let expiry = new_expiry_state(ctx.clone(), storage.clone(), 0, app);
    assert_eq!(expiry.stats.num_workers(), 100);
    let transitions = new_transition_state(ctx.clone(), app);
    transitions.initialize(storage);
    transitions.update_workers(0);
    assert_eq!(transitions.num_workers.load(Ordering::SeqCst), 100);
    ctx.cancel();
}

#[tokio::test]
async fn a_transitioned_expiry_task_rechecks_hot_metadata_before_remote_cleanup() {
    use crate::cmd::{ExpiryTask, LifecycleError};
    let (app, events) = app("");
    let storage = Arc::new(IlmObjects::default());
    let pools = Arc::new(OwnershipPools::default());
    app.infra.pools.svc_set(Some(pools.clone()));
    storage.delete_replies.lock().unwrap().push_back(Err(LifecycleError::LifecycleNotApplicable.into()));
    let state = new_expiry_state(Ctx::background(), storage.clone(), -1, app);
    let event = lifecycle::Event { action: lifecycle::DELETE_ACTION, ..Default::default() };
    state.run_operation(&ExpiryTask { obj_info: tiered(), event: event.clone(), src: LC_EVENT_SRC_SCANNER }).await;
    assert!(pools.deleted.lock().unwrap().is_empty());
    assert!(events.0.lock().unwrap().is_empty());
    assert_eq!(app.ilm.ilm_incomplete.snapshot()["not_applicable"], 1);

    state.run_operation(&ExpiryTask { obj_info: tiered(), event, src: LC_EVENT_SRC_SCANNER }).await;
    assert_eq!(pools.deleted.lock().unwrap().len(), 1);
    assert_eq!(events.0.lock().unwrap().len(), 1);
}
