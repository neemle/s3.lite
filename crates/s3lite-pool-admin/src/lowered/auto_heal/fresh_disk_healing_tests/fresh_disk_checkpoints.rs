use super::*;

pub(super) fn drive(index: usize) -> TestDrive {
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

pub(super) const HEAL_ID: &str = "e68daa85-7664-49a1-a0d4-a367913382a2";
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
