use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replacement_run_resumes_and_marks_its_tracker_finished() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background().child();
    let meta = pools.sys().meta();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let system_volumes = vec![
        path_join(&[meta, SYS_CONFIG_PREFIX]),
        path_join(&[meta, BUCKET_META_PREFIX]),
    ];
    for member in pools.server_pools[0].sets[0].get_disks().iter().flatten() {
        member.make_vol_bulk(&ctx, system_volumes.clone()).await.unwrap();
    }
    let mut persisted = init_healing_tracker(disk.clone(), HEAL_ID, pools.sys());
    persisted.save(pools.deps.app, &ctx).await.unwrap();
    let mut usage = DataUsageCache::default();
    usage.cache.insert(
        DATA_USAGE_ROOT.into(),
        DataUsageEntry {
            objects: 3,
            size: 1230,
            ..Default::default()
        },
    );
    usage
        .save(
            &tokio::sync::Semaphore::new(1),
            &ctx.to_token(),
            pools.server_pools[0].sets[0].clone(),
            DATA_USAGE_CACHE_NAME,
        )
        .await
        .unwrap();

    let sequence = new_bg_heal_sequence(pools.deps.app);
    assert!(pools.deps.heal.background_heal_state().register(&sequence).is_none());
    let routine = pools.deps.heal.background_heal_routine();
    let worker = tokio::spawn({
        let ctx = ctx.clone();
        let pools = pools.clone();
        async move { routine.add_worker(&ctx, pools, None).await }
    });
    let heal = FreshDiskHealing {
        ctx: &ctx,
        pools: &pools,
        endpoint: disk.endpoint(),
        disk,
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(3), heal.run()).await;
    ctx.cancel();
    worker.await.unwrap();
    result.unwrap().unwrap();
    let completed = heal.load_tracker().await.unwrap();
    assert_eq!(completed.heal_id, HEAL_ID);
    assert!(completed.finished);
    assert!(completed.queued_buckets.is_empty());
    assert_eq!((completed.objects_total_count, completed.objects_total_size), (3, 1230));
}

#[tokio::test]
async fn replacement_resumption_retries_failed_objects_until_its_persisted_limit() {
    for (failed, attempts, retry) in [(2, 0, true), (2, 4, false), (0, 1, false)] {
        let pools = in_memory_pools(1, &[]);
        let ctx = Ctx::background();
        let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
        let mut tracker = init_healing_tracker(disk.clone(), HEAL_ID, pools.sys());
        tracker.items_failed = failed;
        tracker.retry_attempts = attempts;
        tracker.healed_buckets = [SYS_CONFIG_PREFIX, BUCKET_META_PREFIX]
            .map(|name| path_join(&[pools.sys().meta(), name]))
            .to_vec();
        tracker.save(pools.deps.app, &ctx).await.unwrap();
        let sequence = new_bg_heal_sequence(pools.deps.app);
        assert!(pools.deps.heal.background_heal_state().register(&sequence).is_none());
        let healing = FreshDiskHealing {
            ctx: &ctx,
            pools: &pools,
            endpoint: disk.endpoint(),
            disk,
        };

        let result = tokio::time::timeout(std::time::Duration::from_secs(2), healing.run())
            .await
            .unwrap();
        let stored = healing.load_tracker().await.unwrap();
        if retry {
            assert!(s3lite_errkit::has(&result.unwrap_err(), &AutoHealError::RetryHealing));
            assert_eq!(stored.retry_attempts, attempts + 1);
            assert_eq!(stored.items_failed, 0);
            assert!(!stored.finished);
        } else {
            result.unwrap();
            assert_eq!(stored.retry_attempts, attempts);
            assert_eq!(stored.items_failed, failed);
            assert!(stored.finished);
        }
    }
}

#[tokio::test]
async fn the_background_worker_returns_an_incomplete_heal_to_the_queue() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background().child();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let endpoint = disk.endpoint();
    let mut tracker = init_healing_tracker(disk.clone(), HEAL_ID, pools.sys());
    tracker.items_failed = 2;
    tracker.healed_buckets = [SYS_CONFIG_PREFIX, BUCKET_META_PREFIX]
        .map(|name| path_join(&[pools.sys().meta(), name]))
        .to_vec();
    tracker.save(pools.deps.app, &ctx).await.unwrap();
    let state = pools.deps.heal.background_heal_state();
    let sequence = new_bg_heal_sequence(pools.deps.app);
    assert!(state.register(&sequence).is_none());
    state.push_heal_local_disks(std::slice::from_ref(&endpoint));

    crate::spawn_fresh_disk_healing(ctx.clone(), pools.clone(), endpoint.clone());

    let stored = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let stored = load_healing_tracker(&ctx, Some(disk.clone()), pools.sys(), &s3lite_v1_heal::V1HealRecords)
                .await
                .unwrap();
            if stored.retry_attempts == 1 && state.get_heal_local_disk_endpoints().contains(&endpoint) {
                break stored;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the background worker should persist and release the retry");
    assert!(!stored.finished);
    assert_eq!(stored.items_failed, 0);
    ctx.cancel();
}
