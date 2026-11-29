use super::*;
use crate::pool_admin_test_support::{
    configured_memory_pools, drive::TestDrive, in_memory_pools, pools_with_bucket_metadata_loading, pools_with_drives,
};
use s3lite_heal::HealSlots;
use s3lite_heal::new_bg_heal_sequence;
use s3lite_ports::cmd::init_healing_tracker;

const BUCKET: &str = "photos";
const HEAL_ID: &str = "38775f63-ca26-4ae2-8a00-e77e68269fb0";

fn test_healer<'a>(pools: &'a ErasureServerPools, ctx: &'a Ctx, stored: HealingTracker) -> SetHealer<'a> {
    let sequence = new_bg_heal_sequence(pools.deps.app);
    assert!(pools.deps.heal.background_heal_state().register(&sequence).is_none());
    let (sender, _) = mpsc::channel(1);
    let tracker = Arc::new(SharedHealingTracker::new(stored, pools.deps.app));
    SetHealer::new(&pools.server_pools[0].sets[0], ctx, tracker, sender).unwrap()
}

fn member(index: usize, is_healing: bool) -> Arc<dyn StorageAPI> {
    let mut drive = TestDrive::new(&format!("/data/healing-{index}"));
    drive.endpoint.pool_idx = 0;
    drive.endpoint.set_idx = 0;
    drive.endpoint.disk_idx = index as i64;
    if is_healing {
        drive.tracker = Some(HealingTracker {
            heal_id: HEAL_ID.into(),
            ..Default::default()
        });
    }
    Arc::new(drive)
}

fn pools_of(disks: Vec<Option<Arc<dyn StorageAPI>>>) -> Arc<ErasureServerPools> {
    let pools = pools_with_drives(ObjectLayerDeps::standalone(), vec![disks]);
    pools.deps.infra.objects.svc_set(Some(pools.clone()));
    pools
}

#[tokio::test(start_paused = true)]
async fn a_direct_heal_skips_a_bucket_completed_in_the_checkpoint() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut stored = init_healing_tracker(disk, HEAL_ID, pools.sys());
    stored.bucket_done(BUCKET);
    let healer = test_healer(&pools, &ctx, stored);
    let workers = Arc::new(workers::sized(1));

    tokio::time::timeout(
        Duration::from_secs(1),
        healer.heal_buckets(&[BUCKET.into()], &workers),
    )
    .await
    .expect("a completed bucket needs no heal worker")
    .unwrap();

    let checkpoint = healer.tracker.snapshot();
    assert_eq!(checkpoint.healed_buckets, [BUCKET]);
    assert!(checkpoint.queued_buckets.is_empty());
    let routine = pools.deps.heal.background_heal_routine();
    assert!(routine.tasks_rx.lock().await.try_recv().is_err());
}

#[tokio::test]
async fn a_direct_heal_reports_buckets_left_out_of_its_pass() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut stored = init_healing_tracker(disk, HEAL_ID, pools.sys());
    stored.set_queued_buckets(&[BucketInfo { name: BUCKET.into(), ..Default::default() }]);
    let healer = test_healer(&pools, &ctx, stored);
    let workers = Arc::new(workers::sized(1));

    let error = healer.heal_buckets(&[], &workers).await.unwrap_err();

    assert!(error.to_string().contains("not all buckets were healed"), "{error:#}");
    assert!(error.to_string().contains(BUCKET), "{error:#}");
    assert_eq!(healer.tracker.queued_buckets(), [BUCKET]);
    assert!(healer.tracker.snapshot().healed_buckets.is_empty());
}

#[tokio::test]
async fn a_set_that_was_entirely_reformatted_can_stop_without_a_listing() {
    let first = member(0, true);
    let second = member(1, true);
    let pools = pools_of(vec![Some(first.clone()), Some(second), None, None]);
    let ctx = Ctx::background();
    let healer = test_healer(&pools, &ctx, init_healing_tracker(first, HEAL_ID, pools.sys()));
    assert!(matches!(healer.drives_to_list().await, ControlFlow::Break(Ok(()))));
}

#[tokio::test]
async fn a_replacement_requires_a_read_quorum_of_drives_that_are_not_healing() {
    let replacement = member(0, true);
    let healthy = member(1, false);
    let pools = pools_of(vec![Some(replacement.clone()), Some(healthy), None, None]);
    let ctx = Ctx::background();
    let healer = test_healer(&pools, &ctx, init_healing_tracker(replacement, HEAL_ID, pools.sys()));
    let ControlFlow::Break(Err(error)) = healer.drives_to_list().await else {
        panic!("one healthy drive cannot supply the set listing");
    };
    assert!(error.to_string().contains("found=1, healing=1, total=4"));
}

#[tokio::test]
async fn a_replacement_does_not_consume_its_bucket_queue_when_all_drives_are_healing() {
    let pools = configured_memory_pools(
        1,
        &[crate::VolInfo {
            name: BUCKET.into(),
            ..Default::default()
        }],
        |_, _, drive| drive.tracker = Some(HealingTracker::default()),
    );
    let ctx = Ctx::background();
    let replacement = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut stored = init_healing_tracker(replacement, HEAL_ID, pools.sys());
    stored.queued_buckets = vec![BUCKET.into()];
    let healer = test_healer(&pools, &ctx, stored);
    let workers = Arc::new(workers::sized(1));
    let bucket = [BUCKET.into()];
    let routine = pools.deps.heal.background_heal_routine();
    let respond = async {
        let request = routine.tasks_rx.lock().await.recv().await.unwrap();
        assert_eq!(request.bucket, BUCKET);
        request
            .resp_ch
            .unwrap()
            .send(s3lite_heal::HealResult {
                result: Default::default(),
                err: None,
            })
            .await
            .unwrap();
    };

    let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(healer.heal_buckets(&bucket, &workers), respond)
    })
    .await
    .unwrap();

    result.unwrap();
    assert_eq!(healer.tracker.queued_buckets(), [BUCKET]);
    assert!(healer.tracker.snapshot().healed_buckets.is_empty());
}

#[tokio::test]
async fn healing_refuses_to_assume_a_bucket_has_no_rules_while_lifecycle_metadata_is_loading() {
    let pools = in_memory_pools(
        1,
        &[crate::VolInfo {
            name: BUCKET.into(),
            ..Default::default()
        }],
    );
    let loading = pools_with_bucket_metadata_loading();
    let lifecycle = s3lite_ilm::new_lifecycle_sys_over(
        &loading.deps.buckets.bucket_metadata_sys,
        pools.deps.tele,
        pools.deps.host,
    );
    pools.deps.ilm.set_lifecycle_sys(lifecycle.into());

    let ctx = Ctx::background();
    let replacement = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut stored = init_healing_tracker(replacement, HEAL_ID, pools.sys());
    stored.queued_buckets = vec![BUCKET.into()];
    let healer = test_healer(&pools, &ctx, stored);
    let workers = Arc::new(workers::sized(1));
    let bucket = [BUCKET.into()];
    let routine = pools.deps.heal.background_heal_routine();
    let respond = async {
        let request = routine.tasks_rx.lock().await.recv().await.unwrap();
        assert_eq!(request.bucket, BUCKET);
        request
            .resp_ch
            .unwrap()
            .send(s3lite_heal::HealResult {
                result: Default::default(),
                err: None,
            })
            .await
            .unwrap();
    };

    let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(healer.heal_buckets(&bucket, &workers), respond)
    })
    .await
    .unwrap();
    let error = result.unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &BucketMetadataError::BucketMetadataNotInitialized),
        "{error:#}"
    );
    assert_eq!(healer.tracker.queued_buckets(), [BUCKET]);
}

#[tokio::test]
async fn healing_requires_versioning_retention_and_replication_metadata() {
    let ctx = Ctx::background();
    let volumes = [crate::VolInfo { name: BUCKET.into(), ..Default::default() }];
    let loading = pools_with_bucket_metadata_loading();
    let healthy = in_memory_pools(1, &volumes);
    let healthy_buckets = healthy.deps.buckets;

    let pools = in_memory_pools(1, &volumes);
    let buckets = pools.deps.buckets;
    let set = &pools.server_pools[0].sets[0];
    let error_is_loading = |error: Error| {
        assert!(s3lite_errkit::has(&error, &BucketMetadataError::BucketMetadataNotInitialized), "{error:#}");
    };
    buckets.bucket_versioning_sys.svc_set(Some(Arc::new(
        s3lite_bucket_meta::new_bucket_versioning_sys_over(&loading.deps.buckets.bucket_metadata_sys, loading.deps.host),
    )));
    error_is_loading(BucketRules::load(set, &ctx, BUCKET).await.err().unwrap());

    buckets.bucket_versioning_sys.svc_set(Some(healthy_buckets.bucket_versioning_sys.svc_arc().unwrap()));
    buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(
        s3lite_bucket_meta::new_bucket_object_lock_sys_over(&loading.deps.buckets.bucket_metadata_sys),
    )));
    error_is_loading(BucketRules::load(set, &ctx, BUCKET).await.err().unwrap());

    buckets.bucket_object_lock_sys.svc_set(Some(healthy_buckets.bucket_object_lock_sys.svc_arc().unwrap()));
    pools.deps.ilm.set_lifecycle_sys(
        s3lite_ilm::new_lifecycle_sys_over(&healthy_buckets.bucket_metadata_sys, pools.deps.tele, pools.deps.host).into(),
    );
    buckets.bucket_metadata_sys.svc_set(Some(loading.deps.buckets.bucket_metadata_sys.svc_arc().unwrap()));
    error_is_loading(BucketRules::load(set, &ctx, BUCKET).await.err().unwrap());
}

#[tokio::test]
async fn a_failed_drive_cannot_supply_the_parallelism_for_healing() {
    let mut disk = TestDrive::new("/data/failed-replacement");
    disk.failure = Some(StorageError::FaultyDisk);
    let disk: Arc<dyn StorageAPI> = Arc::new(disk);
    let pools = pools_of(vec![Some(disk.clone()), None, None, None]);
    let ctx = Ctx::background();
    let healer = test_healer(&pools, &ctx, init_healing_tracker(disk, HEAL_ID, pools.sys()));
    let error = healer.prepare(&[]).await.err().unwrap();
    assert!(
        error
            .to_string()
            .contains("unable to get disk information before healing")
    );
}

#[tokio::test]
async fn resuming_a_bucket_uses_the_last_key_and_cancellation_preserves_the_queue() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background().child();
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut stored = init_healing_tracker(disk, HEAL_ID, pools.sys());
    stored.bucket = BUCKET.into();
    stored.object = "archive/last.jpg".into();
    stored.queued_buckets = vec![BUCKET.into()];
    stored.items_healed = 12;
    stored.resume_items_healed = 10;
    let healer = test_healer(&pools, &ctx, stored);

    assert_eq!(healer.begin_bucket(BUCKET), "archive/last.jpg");
    assert_eq!(healer.tracker.snapshot().items_healed, 10);
    assert!(healer.tracker.get_object().is_empty());
    ctx.cancel();
    assert!(matches!(
        healer.finish_bucket(BUCKET, Ok(())).await,
        ControlFlow::Break(Err(_))
    ));
    assert_eq!(healer.tracker.queued_buckets(), [BUCKET]);
}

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
