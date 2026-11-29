use super::*;
use crate::{
    ObjectLayerDeps,
    pool_admin_test_support::{configured_memory_pools, drive::TestDrive, in_memory_pools, pools_with_drives},
};
use s3lite_heal::{HealSlots, new_bg_heal_sequence};
use s3lite_ports::cmd::healing_tracker::HEALING_TRACKER_FILENAME;
use s3lite_time::Timestamp;
use s3lite_types::cmd::VolInfo;
use s3lite_types::reloc::usage_cache::DataUsageEntry;

fn drive(index: usize) -> TestDrive {
    let mut disk = TestDrive::new(&format!("/data/pool-0/disk-{index}"));
    disk.endpoint.pool_idx = 0;
    disk.endpoint.set_idx = 0;
    disk.endpoint.disk_idx = index as i64;
    disk
}

fn fresh_healing<'a>(ctx: &'a Ctx, pools: &'a ErasureServerPools, disk: Arc<TestDrive>) -> FreshDiskHealing<'a> {
    FreshDiskHealing {
        ctx,
        pools,
        endpoint: disk.endpoint(),
        disk,
    }
}

fn test_pools(drives: &[Arc<TestDrive>]) -> Arc<ErasureServerPools> {
    let mut members: Vec<Option<Arc<dyn StorageAPI>>> = drives
        .iter()
        .map(|drive| {
            let disk: Arc<dyn StorageAPI> = drive.clone();
            Some(disk)
        })
        .collect();
    members.resize(4, None);
    pools_with_drives(ObjectLayerDeps::standalone(), vec![members])
}

const HEAL_ID: &str = "e68daa85-7664-49a1-a0d4-a367913382a2";
const OTHER_HEAL: &str = "b32a92bf-46a1-4ccb-89fd-ae407d71bed7";

#[tokio::test]
async fn a_replacement_waits_for_its_resume_checkpoint_to_be_writable() {
    let mut disk = drive(0);
    disk.file_write_failure = Some(StorageError::DiskAccessDenied);
    let disk = Arc::new(disk);
    let pools = test_pools(std::slice::from_ref(&disk));
    let ctx = Ctx::background();
    let heal = fresh_healing(&ctx, &pools, disk.clone());
    let stored = init_healing_tracker(disk.clone(), HEAL_ID, pools.sys());
    let tracker_path = path_join(&[BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME]);
    disk.seed_file(pools.sys().meta(), &tracker_path, stored.encode_msg(Vec::new()));

    let error = heal.run().await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied), "{error:#}");
    let unchanged = heal.load_tracker().await.unwrap();
    assert_eq!(unchanged.heal_id, HEAL_ID);
    assert_eq!(unchanged.last_update, stored.last_update);
    assert!(!unchanged.finished);
}

#[tokio::test]
async fn a_replacement_retains_its_checkpoint_when_the_background_sequence_is_unavailable() {
    let disk = Arc::new(drive(0));
    let pools = test_pools(std::slice::from_ref(&disk));
    let ctx = Ctx::background();
    let heal = fresh_healing(&ctx, &pools, disk.clone());
    let mut stored = init_healing_tracker(disk, HEAL_ID, pools.sys());
    stored.save(pools.deps.app, &ctx).await.unwrap();

    let error = heal.run().await.unwrap_err();
    assert!(error.to_string().contains("no local healing sequence initialized"));
    let saved = heal.load_tracker().await.unwrap();
    assert_eq!(saved.heal_id, HEAL_ID);
    assert_eq!(saved.queued_buckets.len(), 2);
    assert!(!saved.finished);
}

#[tokio::test]
async fn a_tracker_removed_by_another_drive_stops_replacement_healing() {
    let disk = Arc::new(drive(0));
    let pools = test_pools(std::slice::from_ref(&disk));
    let ctx = Ctx::background();
    let heal = fresh_healing(&ctx, &pools, disk);
    assert!(heal.load_tracker().await.is_none());
    heal.run().await.unwrap();
    assert!(heal.load_tracker().await.is_none());
}

#[tokio::test]
async fn a_corrupt_tracker_is_reinitialized_for_the_current_drive() {
    let disk = Arc::new(drive(0));
    let pools = test_pools(std::slice::from_ref(&disk));
    let ctx = Ctx::background();
    let path = path_join(&[BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME]);
    disk.write_all(&ctx, pools.sys().meta().into(), path, vec![0xc1])
        .await
        .unwrap();

    let heal = fresh_healing(&ctx, &pools, disk.clone());
    let tracker = heal.load_tracker().await.unwrap();
    assert_eq!(tracker.id, disk.get_disk_id().unwrap());
    assert!(!tracker.heal_id.is_empty());
    assert!(!tracker.started.is_zero());
    assert!(!tracker.finished);
}

#[tokio::test]
async fn replacement_progress_prioritizes_system_buckets_and_then_newer_buckets() {
    let pools = in_memory_pools(
        1,
        &[
            VolInfo {
                name: "older-photos".into(),
                created: Timestamp::from_secs_nanos(1_700_000_000, 0),
                ..Default::default()
            },
            VolInfo {
                name: "recent-photos".into(),
                created: Timestamp::from_secs_nanos(1_700_086_400, 0),
                ..Default::default()
            },
        ],
    );
    let ctx = Ctx::background();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let heal = FreshDiskHealing {
        ctx: &ctx,
        pools: &pools,
        endpoint: disk.endpoint(),
        disk,
    };
    let buckets: Vec<_> = heal
        .buckets_to_heal()
        .await
        .into_iter()
        .map(|bucket| bucket.name)
        .collect();
    let meta = pools.sys().meta();
    assert_eq!(
        buckets,
        [
            path_join(&[meta, SYS_CONFIG_PREFIX]),
            path_join(&[meta, BUCKET_META_PREFIX]),
            "recent-photos".into(),
            "older-photos".into(),
        ]
    );
}

#[tokio::test]
async fn a_retry_is_persisted_and_stops_at_the_attempt_limit() {
    let disk = Arc::new(drive(0));
    let pools = test_pools(std::slice::from_ref(&disk));
    let ctx = Ctx::background();
    let heal = fresh_healing(&ctx, &pools, disk.clone());
    let mut tracker = init_healing_tracker(disk, HEAL_ID, pools.sys());
    assert!(!heal.retry_scheduled(&mut tracker).await);

    tracker.items_failed = 3;
    tracker.retry_attempts = 3;
    assert!(heal.retry_scheduled(&mut tracker).await);
    let saved = heal.load_tracker().await.unwrap();
    assert_eq!(saved.retry_attempts, 4);
    assert_eq!(saved.items_failed, 0);
    tracker.items_failed = 1;
    assert!(!heal.retry_scheduled(&mut tracker).await);
}

#[tokio::test]
async fn finishing_a_replacement_marks_only_trackers_from_the_same_heal() {
    let disks: Vec<_> = (0..4).map(|index| Arc::new(drive(index))).collect();
    let pools = test_pools(&disks);
    let ctx = Ctx::background();
    let heal = fresh_healing(&ctx, &pools, disks[0].clone());
    let mut tracker = init_healing_tracker(disks[0].clone(), HEAL_ID, pools.sys());
    tracker.save(pools.deps.app, &ctx).await.unwrap();
    let mut other = init_healing_tracker(disks[1].clone(), OTHER_HEAL, pools.sys());
    other.save(pools.deps.app, &ctx).await.unwrap();
    let corrupt_path = path_join(&[BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME]);
    disks[3]
        .write_all(&ctx, pools.sys().meta().into(), corrupt_path.clone(), vec![0xc1])
        .await
        .unwrap();

    heal.remove_trackers(&mut tracker).await;
    assert!(heal.load_tracker().await.unwrap().finished);
    assert!(
        !fresh_healing(&ctx, &pools, disks[1].clone())
            .load_tracker()
            .await
            .unwrap()
            .finished
    );
    assert!(
        fresh_healing(&ctx, &pools, disks[2].clone())
            .load_tracker()
            .await
            .is_none()
    );
    assert_eq!(
        disks[3]
            .read_all(&ctx, pools.sys().meta().into(), corrupt_path)
            .await
            .unwrap(),
        [0xc1],
    );
}

#[tokio::test]
async fn finishing_a_legacy_replacement_removes_its_unnamed_tracker() {
    let disk = Arc::new(drive(0));
    let pools = test_pools(std::slice::from_ref(&disk));
    let ctx = Ctx::background();
    let heal = fresh_healing(&ctx, &pools, disk.clone());
    let mut tracker = init_healing_tracker(disk, "", pools.sys());
    tracker.save(pools.deps.app, &ctx).await.unwrap();

    heal.remove_trackers(&mut tracker).await;
    assert!(heal.load_tracker().await.is_none());
    heal.remove_trackers(&mut tracker).await;
    assert!(heal.load_tracker().await.is_none());
}

#[tokio::test]
async fn a_temporary_tracker_write_failure_keeps_healing_eligible_for_retry() {
    let mut disk = drive(0);
    disk.file_write_failure = Some(StorageError::DiskAccessDenied);
    let disk = Arc::new(disk);
    let pools = test_pools(std::slice::from_ref(&disk));
    let ctx = Ctx::background();
    let heal = fresh_healing(&ctx, &pools, disk.clone());
    let mut tracker = init_healing_tracker(disk, HEAL_ID, pools.sys());
    tracker.items_failed = 1;

    assert!(heal.retry_scheduled(&mut tracker).await);
    assert_eq!(tracker.retry_attempts, 1);
    assert!(heal.load_tracker().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_usage_cache_read_timeout_keeps_the_totals_from_the_previous_heal_attempt() {
    let pools = configured_memory_pools(1, &[], |_, _, drive| {
        drive.raw_read_delay = Some((
            path_join(&[BUCKET_META_PREFIX, DATA_USAGE_CACHE_NAME]),
            std::time::Duration::from_secs(61),
        ));
    });
    let ctx = Ctx::background();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let heal = FreshDiskHealing {
        ctx: &ctx,
        pools: &pools,
        endpoint: disk.endpoint(),
        disk: disk.clone(),
    };
    let mut stored = init_healing_tracker(disk, HEAL_ID, pools.sys());
    stored.objects_total_count = 21;
    stored.objects_total_size = 2048;

    heal.load_usage_totals(&mut stored).await;

    assert_eq!((stored.objects_total_count, stored.objects_total_size), (21, 2048));
}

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
            let stored = load_healing_tracker(&ctx, Some(disk.clone()), pools.sys())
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
