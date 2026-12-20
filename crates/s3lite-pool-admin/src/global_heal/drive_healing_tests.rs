use super::*;
use crate::{
    ErasureServerPools, SharedHealingTracker,
    pool_admin_test_support::{
        MOVING_BUCKET, configured_memory_pools, in_memory_pools, offline_pools, write_moving_object,
    },
};
use s3lite_ctx::Ctx;
use s3lite_heal::{HealSlots, new_bg_heal_sequence};
use s3lite_ports::{
    cmd::{init_healing_tracker, load_healing_tracker},
    ports::object::ObjectLayer,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::VolInfo;
use std::{sync::Arc, time::Duration};

fn tracker(pools: &ErasureServerPools) -> Arc<SharedHealingTracker> {
    tracker_from_start(pools, None)
}

fn tracker_from_start(pools: &ErasureServerPools, started: Option<Timestamp>) -> Arc<SharedHealingTracker> {
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut tracker = init_healing_tracker(disk, "f04b53d5-32ea-4195-955a-2a1c9e31adba", pools.sys());
    if let Some(started) = started {
        tracker.started = started;
    }
    tracker.set_queued_buckets(&[crate::BucketInfo {
        name: MOVING_BUCKET.into(),
        ..Default::default()
    }]);
    Arc::new(SharedHealingTracker::new(tracker, pools.deps.app))
}

#[tokio::test]
async fn a_drive_cannot_resume_healing_until_the_sequence_and_object_layer_exist() {
    let pools = offline_pools(1);
    let ctx = Ctx::background();
    let set = &pools.server_pools[0].sets[0];
    let tracker = Arc::new(SharedHealingTracker::new(Default::default(), pools.deps.app));
    let failure = set.heal_erasure_set(&ctx, &[], tracker.clone()).await.unwrap_err();
    assert!(failure.to_string().contains("no local healing sequence initialized"));

    let sequence = new_bg_heal_sequence(pools.deps.app);
    assert!(pools.deps.heal.background_heal_state().register(&sequence).is_none());
    let failure = set.heal_erasure_set(&ctx, &[], tracker).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &crate::PeerError::ServerNotInitialized));
}

#[tokio::test]
async fn failed_replacement_disk_info_stops_healing_and_saves_the_resume_queue() {
    let ctx = Ctx::background();
    let pools = configured_memory_pools(1, &[], |_, index, disk| {
        if index == 0 {
            disk.failure = Some(crate::StorageError::FaultyDisk);
        }
    });
    let progress = tracker(&pools);
    let disk = progress.disk().unwrap();
    let sequence = new_bg_heal_sequence(pools.deps.app);
    assert!(pools.deps.heal.background_heal_state().register(&sequence).is_none());

    let error = pools.server_pools[0].sets[0]
        .heal_erasure_set(&ctx, &[], progress)
        .await
        .unwrap_err();

    assert!(error.to_string().contains("unable to get disk information"));
    let saved = load_healing_tracker(&ctx, Some(disk), pools.sys(), &s3lite_v1_heal::V1HealRecords).await.unwrap();
    assert_eq!(saved.queued_buckets, [MOVING_BUCKET]);
    assert_eq!(saved.items_healed, 0);
}

#[tokio::test]
async fn a_long_running_heal_saves_its_checkpoint_while_the_worker_is_still_active() {
    let ctx = Ctx::background();
    let pools = in_memory_pools(1, &[]);
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut old = init_healing_tracker(disk.clone(), "f04b53d5-32ea-4195-955a-2a1c9e31adba", pools.sys());
    old.last_update = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    let progress = Arc::new(SharedHealingTracker::new(old, pools.deps.app));
    let (sender, receiver) = tokio::sync::mpsc::channel(2);
    let collect = tokio::spawn(super::heal_status::collect_results(progress, ctx.clone(), receiver));
    sender.send(crate::HealEntryResult::success(128)).await.unwrap();
    sender
        .send(crate::HealEntryResult::done("album/photo.jpg".into()))
        .await
        .unwrap();

    let saved = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(saved) = load_healing_tracker(&ctx, Some(disk.clone()), pools.sys(), &s3lite_v1_heal::V1HealRecords).await {
                break saved;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("a long running heal should save progress before its results channel closes");
    assert_eq!(saved.object, "album/photo.jpg");
    assert_eq!((saved.items_healed, saved.bytes_done), (1, 128));
    drop(sender);
    collect.await.unwrap();
}

#[tokio::test]
async fn a_recent_heal_checkpoint_is_saved_again_only_after_its_worker_finishes() {
    let ctx = Ctx::background();
    let pools = in_memory_pools(1, &[]);
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let mut recent = init_healing_tracker(disk.clone(), "f04b53d5-32ea-4195-955a-2a1c9e31adba", pools.sys());
    recent.last_update = Timestamp::now();
    let progress = Arc::new(SharedHealingTracker::new(recent, pools.deps.app));
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let collect = tokio::spawn(super::heal_status::collect_results(
        progress.clone(),
        ctx.clone(),
        receiver,
    ));
    sender
        .send(crate::HealEntryResult::done("album/next.jpg".into()))
        .await
        .unwrap();

    tokio::time::timeout(Duration::from_secs(2), async {
        while progress.get_object() != "album/next.jpg" {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let before = load_healing_tracker(&ctx, Some(disk.clone()), pools.sys(), &s3lite_v1_heal::V1HealRecords).await;
    assert!(matches!(before, Err(error) if s3lite_errkit::has(&error, &crate::StorageError::FileNotFound)));

    drop(sender);
    collect.await.unwrap();
    let saved = load_healing_tracker(&ctx, Some(disk), pools.sys(), &s3lite_v1_heal::V1HealRecords).await.unwrap();
    assert_eq!(saved.object, "album/next.jpg");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_erasure_set_heals_the_listed_object_and_persists_bucket_completion() {
    assert_erasure_set_heals(None, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incomplete_walks_and_old_tracker_timestamps_do_not_skip_the_listed_object() {
    for old_start in [Timestamp::default(), *crate::TIME_SENTINEL] {
        assert_erasure_set_heals(Some(old_start), true).await;
    }
}

async fn assert_erasure_set_heals(started: Option<Timestamp>, partial_listing: bool) {
    let ctx = Ctx::background().child();
    let pools = configured_memory_pools(
        1,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |_, disk, drive| {
            if partial_listing && disk == 0 {
                drive
                    .walk_failures
                    .get_mut()
                    .push_back(crate::StorageError::VolumeNotFound);
            }
        },
    );
    let original = write_moving_object(&pools, &ctx).await;
    let tracker = tracker_from_start(&pools, started);
    let sequence = new_bg_heal_sequence(pools.deps.app);
    assert!(pools.deps.heal.background_heal_state().register(&sequence).is_none());
    let routine = pools.deps.heal.background_heal_routine();
    let object_layer: Arc<dyn ObjectLayer> = pools.clone();
    let worker = tokio::spawn({
        let ctx = ctx.clone();
        async move { routine.add_worker(&ctx, object_layer, None).await }
    });
    let set = &pools.server_pools[0].sets[0];
    let bucket = [MOVING_BUCKET.to_string()];
    let result = tokio::time::timeout(
        Duration::from_secs(3),
        set.heal_erasure_set(&ctx, &bucket, tracker.clone()),
    )
    .await;
    ctx.cancel();
    worker.await.unwrap();
    result.unwrap().unwrap();

    let progress = tracker.snapshot();
    assert_eq!(progress.items_healed, 1);
    assert_eq!(progress.bytes_done, original.size as u64);
    assert!(progress.queued_buckets.is_empty());
    assert!(progress.bucket.is_empty());
    assert!(progress.object.is_empty());
}

#[test]
fn drive_healing_accepts_debug_logging_enabled_at_process_start() {
    // The debug setting is cached on its first read. Use the same unit-test
    // binary with an isolated startup environment for the enabled case.
    const CHILD: &str = "S3LITE_POOL_ADMIN_DEBUG_UNIT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        assert!(*crate::SERVER_DEBUG_LOG);
        an_erasure_set_heals_the_listed_object_and_persists_bucket_completion();
        return;
    }

    let (_, module) = module_path!().split_once("::").unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("{module}::drive_healing_accepts_debug_logging_enabled_at_process_start"),
        ])
        .env(CHILD, "1")
        .env("_S3LITE_SERVER_DEBUG", "on")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "the debug-enabled healing test failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_two_pool_background_heal_reports_the_layout_and_missing_versions() {
    let ctx = Ctx::background();
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, disk, drive| {
            if pool == 1 && disk == 0 {
                drive.tracker = Some(Default::default());
            }
        },
    );
    let sequence = new_bg_heal_sequence(pools.deps.app);
    assert!(pools.deps.heal.background_heal_state().register(&sequence).is_none());
    let layer: Arc<dyn ObjectLayer> = pools.clone();
    let (status, ready) = get_local_background_heal_status(pools.deps.heal, &ctx, Some(layer.clone())).await;
    assert!(ready);
    assert_eq!(
        status.sets.iter().map(|set| set.id.as_str()).collect::<Vec<_>>(),
        ["0-0", "1-0"]
    );
    assert_eq!(status.sc_parity.get("STANDARD"), Some(&2));
    assert_eq!(status.heal_disks, ["/data/pool-1/disk-0"]);
    assert_eq!(status.sets[1].heal_status, "Healing");

    let set = &pools.server_pools[0].sets[0];
    let heal = super::heal_status::heal_in_pool(set, &layer);
    let original = write_moving_object(&pools, &ctx).await;
    let healed = heal(
        ctx.clone(),
        MOVING_BUCKET.into(),
        crate::pool_admin_test_support::MOVING_OBJECT.into(),
        original.version_id,
        Default::default(),
    )
    .await
    .unwrap();
    assert_eq!(healed.object_size, original.size);
    let failure = heal(
        ctx,
        MOVING_BUCKET.into(),
        "removed.jpg".into(),
        String::new(),
        Default::default(),
    )
    .await
    .unwrap_err();
    assert!(crate::is_err_version_not_found(&failure), "{failure:#}");
}
