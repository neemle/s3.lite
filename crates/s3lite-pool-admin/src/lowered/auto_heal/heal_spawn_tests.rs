use super::*;
use crate::pool_admin_test_support::{drive::TestDrive, in_memory_pools, offline_pools};
use s3lite_heal::new_heal_state;
use s3lite_ports::cmd::HealingTracker;
use std::time::Duration;

fn test_drive(index: usize, failure: Option<StorageError>, finished: Option<bool>) -> Arc<dyn StorageAPI> {
    let mut drive = TestDrive::new(&format!("/data/pool-0/disk-{index}"));
    drive.endpoint.pool_idx = 0;
    drive.endpoint.set_idx = 0;
    drive.endpoint.disk_idx = index as i64;
    drive.failure = failure;
    drive.tracker = finished.map(|finished| HealingTracker {
        finished,
        ..Default::default()
    });
    Arc::new(drive)
}

fn register(pools: &ErasureServerPools, drives: &[Arc<dyn StorageAPI>]) {
    pools.deps.drives.replace_map(
        drives
            .iter()
            .map(|drive| (drive.endpoint().string(), drive.clone()))
            .collect(),
    );
}

#[tokio::test]
async fn healing_checks_distinguish_root_unformatted_and_faulty_drives() {
    let ctx = Ctx::background();
    assert!(check_drive_healable(&ctx, &test_drive(0, None, None)).await.unwrap());
    let root = test_drive(1, Some(StorageError::DriveIsRoot), None);
    assert!(!check_drive_healable(&ctx, &root).await.unwrap());
    let replacement = test_drive(2, Some(StorageError::UnformattedDisk), None);
    assert!(check_drive_healable(&ctx, &replacement).await.unwrap());
    let faulty = test_drive(3, Some(StorageError::FaultyDisk), None);
    let error = check_drive_healable(&ctx, &faulty).await.unwrap_err();
    assert_eq!(error.downcast_ref::<StorageError>(), Some(&StorageError::FaultyDisk));
}

#[tokio::test]
async fn healing_discovers_replacements_and_resumes_unfinished_trackers() {
    let pools = offline_pools(1);
    let unformatted = test_drive(0, Some(StorageError::UnformattedDisk), None);
    let unfinished = test_drive(1, None, Some(false));
    let finished = test_drive(2, None, Some(true));
    let root = test_drive(3, Some(StorageError::DriveIsRoot), None);
    register(&pools, &[unformatted.clone(), unfinished.clone(), finished, root]);
    let endpoints = get_local_disks_to_heal(&pools.deps.drives, pools.deps.host).await;
    let mut names: Vec<_> = endpoints.iter().map(Endpoint::string).collect();
    names.sort();
    assert_eq!(names, [unformatted.endpoint().string(), unfinished.endpoint().string()]);
}

#[tokio::test]
async fn a_brand_new_pool_does_not_queue_its_unformatted_drives_for_replacement_healing() {
    let pools = offline_pools(1);
    let drives: Vec<_> = (0..4)
        .map(|index| test_drive(index, Some(StorageError::UnformattedDisk), None))
        .collect();
    register(&pools, &drives);
    assert!(
        get_local_disks_to_heal(&pools.deps.drives, pools.deps.host)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_root_drive_is_skipped_but_a_missing_replacement_reports_where_it_was_expected() {
    let pools = offline_pools(1);
    let ctx = Ctx::background();
    let root = test_drive(0, Some(StorageError::DriveIsRoot), None);
    register(&pools, std::slice::from_ref(&root));
    heal_fresh_disk(&ctx, &pools, root.endpoint()).await.unwrap();
    let missing = pools.server_pools[0].endpoints.endpoints[1].clone();
    let failure = heal_fresh_disk(&ctx, &pools, missing.clone()).await.unwrap_err();
    assert!(failure.to_string().contains(&missing.string()));
    assert!(failure.to_string().contains("must be initialized"));
}

#[tokio::test(start_paused = true)]
async fn the_drive_monitor_remains_idle_without_replacements_and_exits_on_cancellation() {
    let pools = offline_pools(1);
    let ctx = Ctx::background().child();
    let heal = new_heal_state(ctx.clone(), false);
    pools.deps.heal.background_heal_state.svc_set(Some(heal.clone()));
    let monitor = tokio::spawn({
        let ctx = ctx.clone();
        async move { monitor_local_disks_and_heal(&ctx, &pools).await }
    });
    tokio::task::yield_now().await;
    tokio::time::advance(DEFAULT_MONITOR_NEW_DISK_INTERVAL).await;
    tokio::task::yield_now().await;
    assert!(!monitor.is_finished());
    assert!(heal.get_heal_local_disk_endpoints().is_empty());
    ctx.cancel();
    monitor.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn overlapping_replacements_in_the_same_erasure_set_cannot_take_the_heal_lock() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    let endpoint = pools.server_pools[0].endpoints.endpoints[0].clone();
    let lock = pools.new_ns_lock(pools.sys().meta(), &"new-drive-healing/0/0");
    let held = lock
        .get_lock(&ctx, &pools.deps.heal.new_disk_healing_timeout)
        .await
        .unwrap();

    let error = heal_fresh_disk(&ctx, &pools, endpoint.clone()).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(),
        "{error:#}"
    );
    assert!(error.to_string().contains("already in progress"));
    lock.unlock_exclusive(held);
    heal_fresh_disk(&ctx, &pools, endpoint).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_or_timed_out_replacement_is_released_for_the_next_heal_tick() {
    for canceled in [true, false] {
        let pools = in_memory_pools(1, &[]);
        let ctx = Ctx::background().child();
        let state = pools.deps.heal.background_heal_state();
        let endpoint = pools.server_pools[0].endpoints.endpoints[0].clone();
        let lock = pools.new_ns_lock(pools.sys().meta(), &"new-drive-healing/0/0");
        let timeout = &pools.deps.heal.new_disk_healing_timeout;
        let held = lock.get_lock(&ctx, timeout).await.unwrap();
        state.push_heal_local_disks(std::slice::from_ref(&endpoint));

        spawn_fresh_disk_healing(ctx.clone(), pools.clone(), endpoint.clone());

        tokio::task::yield_now().await;
        assert!(state.get_heal_local_disk_endpoints().is_empty());
        if canceled {
            ctx.cancel();
        } else {
            tokio::time::advance(timeout.timeout()).await;
        }
        tokio::time::timeout(Duration::from_secs(2), async {
            while state.get_heal_local_disk_endpoints().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(state.get_heal_local_disk_endpoints()[0].string(), endpoint.string());
        lock.unlock_exclusive(held);
        ctx.cancel();
    }
}

#[tokio::test(start_paused = true)]
async fn replacement_waits_for_the_next_tick_when_the_format_lock_is_held() {
    use s3lite_types::domain::types::format_meta::FORMAT_CONFIG_FILE;

    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background().child();
    let state = new_heal_state(ctx.clone(), false);
    pools.deps.heal.background_heal_state.svc_set(Some(state.clone()));
    let endpoint = pools.server_pools[0].endpoints.endpoints[0].clone();
    state.push_heal_local_disks(&Endpoints(vec![endpoint.clone()]));
    let lock = pools.new_ns_lock(pools.sys().meta(), &[FORMAT_CONFIG_FILE]);
    let locked = lock.get_lock(&ctx, &pools.deps.operation_timeout).await.unwrap();

    heal_replaced_disks(&ctx, &pools).await;

    assert_eq!(state.get_heal_local_disk_endpoints()[0].string(), endpoint.string());
    lock.unlock_exclusive(locked);
    ctx.cancel();
}

#[tokio::test]
async fn a_replacement_leaves_the_background_queue_after_healing_succeeds() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background().child();
    let heal = new_heal_state(ctx.clone(), false);
    pools.deps.heal.background_heal_state.svc_set(Some(heal.clone()));
    let endpoint = pools.server_pools[0].endpoints.endpoints[0].clone();
    heal.push_heal_local_disks(&Endpoints(vec![endpoint.clone()]));
    assert_eq!(heal.get_heal_local_disk_endpoints().len(), 1);

    spawn_fresh_disk_healing(ctx.clone(), pools, endpoint);

    tokio::task::yield_now().await;
    assert!(heal.get_heal_local_disk_endpoints().is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn a_faulty_replacement_stays_queued_after_a_background_attempt() {
    let pools = offline_pools(1);
    let ctx = Ctx::background().child();
    let heal = new_heal_state(ctx.clone(), false);
    pools.deps.heal.background_heal_state.svc_set(Some(heal.clone()));
    let drive = test_drive(0, Some(StorageError::FaultyDisk), None);
    register(&pools, std::slice::from_ref(&drive));
    let endpoint = drive.endpoint();
    heal.push_heal_local_disks(&Endpoints(vec![endpoint.clone()]));
    assert!(
        matches!(heal_fresh_disk(&ctx, &pools, endpoint.clone()).await, Err(error) if s3lite_errkit::has(&error, &StorageError::FaultyDisk))
    );

    spawn_fresh_disk_healing(ctx.clone(), pools, endpoint.clone());

    tokio::task::yield_now().await;
    assert_eq!(heal.get_heal_local_disk_endpoints()[0].string(), endpoint.string());
    ctx.cancel();
}

#[tokio::test]
async fn disabling_drive_healing_does_not_disable_the_background_sequence() {
    use s3lite_kernel::pkg::envname::{drop_override, override_var};

    let setting = "_S3LITE_AUTO_DRIVE_HEALING";
    let _restore = scopeguard::guard(setting, drop_override);
    for (enabled, value) in [(false, config::ENABLE_OFF), (true, config::ENABLE_ON)] {
        override_var(setting, Some(value));
        let ctx = Ctx::background().child();
        let pools = offline_pools(1);
        let replacement = test_drive(0, Some(StorageError::UnformattedDisk), None);
        register(&pools, std::slice::from_ref(&replacement));

        init_auto_heal(&ctx, pools.clone()).await;

        let state = pools.deps.heal.background_heal_state();
        assert!(state.get_heal_sequence_by_token(crate::BG_HEALING_UUID).0.is_some());
        assert_eq!(!state.get_heal_local_disk_endpoints().is_empty(), enabled);
        ctx.cancel();
        pools.deps.heal.mrf_state().shutdown(&LocalDrives::default(), pools.sys()).await;
        tokio::task::yield_now().await;
    }
}
