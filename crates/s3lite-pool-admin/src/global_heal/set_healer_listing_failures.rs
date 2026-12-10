use super::*;

#[tokio::test]
async fn a_listing_failure_leaves_the_bucket_queued_for_retry() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut stored = init_healing_tracker(disk, HEAL_ID, pools.sys());
    stored.queued_buckets = vec![BUCKET.into()];
    let healer = test_healer(&pools, &ctx, stored);

    let result = healer
        .finish_bucket(BUCKET, Err(StorageError::DiskAccessDenied.into()))
        .await;
    assert!(matches!(result, ControlFlow::Continue(())));
    let failure = healer
        .heal_buckets(&[], &Arc::new(workers::sized(1)))
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&failure, &StorageError::DiskAccessDenied));
    assert_eq!(healer.tracker.queued_buckets(), [BUCKET]);
}

#[tokio::test]
async fn partial_listing_uses_a_readable_candidate_and_preserves_unreadable_entries_for_healing() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let healer = test_healer(&pools, &ctx, init_healing_tracker(disk, HEAL_ID, pools.sys()));
    let rules = BucketRules::load(healer.erasure_objects, &ctx, pools.sys().meta())
        .await
        .unwrap();
    let dispatcher = healer.dispatcher(BUCKET, Arc::new(rules), &Arc::new(workers::sized(1)));

    let directory = MetaCacheEntry {
        name: "archive/".into(),
        ..Default::default()
    };
    assert!(
        dispatcher
            .resolve_partial(&mut MetaCacheEntries(vec![MetaCacheEntry::default(), directory]))
            .is_dir()
    );
    let damaged = MetaCacheEntry {
        name: "photo.jpg".into(),
        metadata: vec![1, 2, 3],
        ..Default::default()
    };
    let chosen = dispatcher.resolve_partial(&mut MetaCacheEntries(vec![MetaCacheEntry::default(), damaged.clone()]));
    assert_eq!(chosen.name, damaged.name);
    assert_eq!(chosen.metadata, damaged.metadata);
}

#[tokio::test]
async fn failed_bucket_heals_remain_pending_and_use_the_configured_worker_limit() {
    let pools = in_memory_pools(1, &[]);
    pools.deps.heal.heal_config.write().drive_workers = 2;
    let ctx = Ctx::background();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut stored = init_healing_tracker(disk, HEAL_ID, pools.sys());
    stored.queued_buckets = vec![BUCKET.into()];
    let healer = test_healer(&pools, &ctx, stored);
    let routine = pools.deps.heal.background_heal_routine();
    let serve_failures = async {
        for _ in 0..2 {
            let task = routine.tasks_rx.lock().await.recv().await.unwrap();
            assert_eq!(task.bucket, BUCKET);
            let result = s3lite_heal::HealResult {
                result: Default::default(),
                err: Some(StorageError::VolumeAccessDenied.into()),
            };
            task.resp_ch.unwrap().send(result).await.unwrap();
        }
    };

    let heal = async {
        let buckets = [BUCKET.to_string()];
        let workers = healer.prepare(&buckets).await.unwrap();
        assert!(workers.try_take());
        assert!(workers.try_take());
        assert!(!workers.try_take());
        workers.give();
        workers.give();
        let error = healer.heal_buckets(&buckets, &workers).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &StorageError::VolumeAccessDenied));
        assert_eq!(healer.tracker.queued_buckets(), [BUCKET]);
    };
    tokio::time::timeout(Duration::from_secs(2), async { tokio::join!(serve_failures, heal) })
        .await
        .unwrap();
}

#[tokio::test]
async fn drive_listing_failures_are_recorded_only_when_a_majority_could_not_list() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let disks = pools.server_pools[0].sets[0].get_disks();
    let disk = disks[0].clone().unwrap();
    let healer = test_healer(&pools, &ctx, init_healing_tracker(disk, HEAL_ID, pools.sys()));
    let rules = BucketRules::load(healer.erasure_objects, &ctx, pools.sys().meta())
        .await
        .unwrap();
    let dispatcher = healer.dispatcher(BUCKET, Arc::new(rules), &Arc::new(workers::sized(2)));
    let options = healer.listing_options(dispatcher, "archive/checkpoint".into(), disks);
    assert_eq!(options.forward_to, "archive/checkpoint");

    let mut finished = options.finished.unwrap();
    finished(&[Some(StorageError::DiskAccessDenied.into()), None, None, None]);
    assert!(healer.retry_error.lock().is_none());
    finished(&[
        Some(StorageError::DiskAccessDenied.into()),
        Some(StorageError::FaultyDisk.into()),
        None,
        None,
    ]);
    let error = healer.retry_error.lock().take().unwrap();
    assert!(error.to_string().contains(&StorageError::DiskAccessDenied.to_string()));
    assert!(error.to_string().contains(&StorageError::FaultyDisk.to_string()));
}
