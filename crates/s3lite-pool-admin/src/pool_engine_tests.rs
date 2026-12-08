use crate::{
    EndpointServerPools, ObjectLayerDeps, PoolAdministration, PoolDecommissionControl, PoolDecommissionInfo,
    PoolOpError, PoolRebalanceControl, PoolRebalanceRunner, REBAL_STARTED, RebalanceMeta, RebalanceStats, RequestError,
    new_erasure_server_pools,
    pool_admin_test_support::{drive::TestDrive, offline_pools, pool_endpoints},
};
use s3lite_ctx::Ctx;
use s3lite_erasure::{
    cmd::new_format_erasure_v3,
    env::{EngineHost, StorageOpts},
};
use s3lite_kernel::domain::kernel::wire_json;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::{
    cmd::{Endpoint, StorageError},
    domain::types::format_meta::FORMAT_CONFIG_FILE,
};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};

struct PoolDrives(HashMap<String, Arc<dyn StorageAPI>>);

impl EngineHost for PoolDrives {
    fn new_storage_api(&self, endpoint: Endpoint, _: StorageOpts) -> anyhow::Result<Arc<dyn StorageAPI>> {
        self.0
            .get(&endpoint.string())
            .cloned()
            .ok_or_else(|| StorageError::DiskNotFound.into())
    }
}

async fn formatted_topology(ctx: &Ctx, invalid_backend: bool) -> (EndpointServerPools, Arc<ObjectLayerDeps>) {
    let mut deps = ObjectLayerDeps::standalone();
    let mut format = new_format_erasure_v3(1, 4);
    if invalid_backend {
        format.format_meta_v1.format = "fs".into();
    }
    let mut disks = Vec::new();
    for index in 0..4 {
        let mut disk = TestDrive::new(&format!("/data/pool-0/disk-{index}"));
        disk.endpoint.pool_idx = 0;
        disk.endpoint.set_idx = 0;
        disk.endpoint.disk_idx = index as i64;
        format.erasure.this = format.erasure.sets[0][index].clone();
        disk.set_disk_id(&format.erasure.this);
        let bytes = wire_json::to_vec(&format).unwrap();
        disk.write_all(ctx, deps.sys.meta().into(), FORMAT_CONFIG_FILE.into(), bytes)
            .await
            .unwrap();
        disks.push(Some(Arc::new(disk) as Arc<dyn StorageAPI>));
    }
    let topology = EndpointServerPools(vec![pool_endpoints(0, &disks)]);
    let factory = disks
        .into_iter()
        .flatten()
        .map(|disk| (disk.endpoint().string(), disk))
        .collect();
    Arc::get_mut(&mut deps).unwrap().engine = Arc::new(PoolDrives(factory));
    deps.app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    *deps.app.cells.rt.endpoints.write() = topology.clone();
    (topology, deps)
}

#[tokio::test]
async fn pool_construction_rejects_the_unsupported_filesystem_disk_format() {
    let ctx = Ctx::background();
    let (endpoints, deps) = formatted_topology(&ctx, true).await;
    let error = new_erasure_server_pools(&ctx, endpoints, deps).await.err().unwrap();
    assert!(
        error.to_string().contains("Unsupported backend format [fs]"),
        "{error:#}"
    );
}

#[tokio::test]
async fn pool_construction_opens_formatted_disks_and_installs_administration() {
    let ctx = Ctx::background().child();
    let (endpoints, deps) = formatted_topology(&ctx, false).await;
    let parts = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        new_erasure_server_pools(&ctx, endpoints, deps.clone()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(parts.objects.server_pools.len(), 1);
    assert_eq!(deps.drives.snapshot().iter().flatten().count(), 4);
    assert_eq!(parts.objects.pool_meta.read().pools[0].id, 0);
    assert!(!parts.objects.engine().is_decommission_running());
    parts.install(deps.app);
    assert!(deps.app.infra.object_layer().is_some());
    ctx.cancel();
}

#[tokio::test]
async fn replacement_healing_resumes_after_confirming_that_format_needs_no_repair() {
    use crate::heal_replaced_disks;
    use s3lite_types::cmd::Endpoints;

    let ctx = Ctx::background().child();
    let (endpoints, deps) = formatted_topology(&ctx, false).await;
    let parts = new_erasure_server_pools(&ctx, endpoints, deps.clone()).await.unwrap();
    let pools = parts.objects.clone();
    let state = s3lite_heal::new_heal_state(ctx.clone(), false);
    deps.heal.background_heal_state.svc_set(Some(state.clone()));
    parts.install(deps.app);
    let endpoint = pools.server_pools[0].endpoints.endpoints[0].clone();
    state.push_heal_local_disks(&Endpoints(vec![endpoint]));

    let format_result = pools.heal_format(&ctx, false).await.unwrap_err();
    assert!(s3lite_errkit::has(&format_result, &crate::ErasureError::NoHealRequired));
    heal_replaced_disks(&ctx, &pools).await;

    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while !state.get_heal_local_disk_endpoints().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the completed replacement should leave the heal queue");
    ctx.cancel();
}

#[tokio::test]
async fn the_replacement_monitor_rewrites_a_missing_drive_format_before_healing() {
    use s3lite_types::cmd::{DeleteOptions, Endpoints};

    let ctx = Ctx::background().child();
    let (endpoints, deps) = formatted_topology(&ctx, false).await;
    let parts = new_erasure_server_pools(&ctx, endpoints, deps.clone()).await.unwrap();
    let pools = parts.objects.clone();
    let state = s3lite_heal::new_heal_state(ctx.clone(), false);
    deps.heal.background_heal_state.svc_set(Some(state.clone()));
    parts.install(deps.app);
    let disk = pools.server_pools[0].sets[0].get_disks()[0].clone().unwrap();
    let endpoint = disk.endpoint();
    let system_volume = pools.sys().meta();
    disk.delete(
        &ctx,
        system_volume.into(),
        FORMAT_CONFIG_FILE.into(),
        DeleteOptions::default(),
    )
    .await
    .unwrap();
    state.push_heal_local_disks(&Endpoints(vec![endpoint]));

    let lock = pools.new_ns_lock(system_volume, &"new-drive-healing/0/0");
    let held = lock.get_lock(&ctx, &deps.heal.new_disk_healing_timeout).await.unwrap();
    crate::heal_replaced_disks(&ctx, &pools).await;

    let bytes = disk
        .read_all(&ctx, system_volume.into(), FORMAT_CONFIG_FILE.into())
        .await
        .unwrap();
    let format: crate::FormatErasureV3 = wire_json::from_slice(&bytes).unwrap();
    assert_eq!(format.erasure.this, disk.get_disk_id().unwrap());
    assert_eq!(format.erasure.this, format.erasure.sets[0][0]);
    ctx.cancel();
    lock.unlock_exclusive(held);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pool_movement_uses_the_set_count_when_its_worker_setting_is_invalid() {
    use crate::pool_admin_test_support::in_memory_pools;
    use crate::{DecomBucketInfo, ErasureServerPoolsPoolDecommission3, ErasureServerPoolsPoolRebalance2};
    use s3lite_kernel::pkg::envname::{drop_override, override_var};

    let names = ["_S3LITE_DECOMMISSION_WORKERS", "_S3LITE_REBALANCE_WORKERS"];
    let _restore = scopeguard::guard(names, |names| names.iter().for_each(|name| drop_override(name)));
    for name in names {
        override_var(name, Some("four"));
    }
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let bucket = pools.sys().meta();
    let work = DecomBucketInfo {
        name: bucket.into(),
        prefix: "buckets/".into(),
    };

    assert_eq!(
        pools
            .decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &work)
            .await
            .unwrap(),
        0
    );
    pools.rebalance_bucket(&ctx, bucket, 0).await.unwrap();
}

#[tokio::test]
async fn the_installed_pool_engine_resolves_a_listing_from_its_own_set() {
    use crate::pool_admin_test_support::{MOVING_BUCKET, MOVING_OBJECT, in_memory_pools, write_moving_object};
    use crate::{ListPathOptions, MetaCacheEntry};

    let volumes = [crate::VolInfo {
        name: MOVING_BUCKET.into(),
        ..Default::default()
    }];
    let pools = in_memory_pools(1, &volumes);
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    let mut options = ListPathOptions {
        bucket: MOVING_BUCKET.into(),
        limit: 0,
        ..Default::default()
    };
    let (entries, end) = pools.engine().list_path(&ctx, &mut options).await;
    assert!(entries.entries.is_empty());
    assert!(s3lite_errkit::find::<_, s3lite_errkit::StreamEnd>(&end.unwrap()).is_some());

    let set = pools.server_pools[0].get_hashed_set(MOVING_OBJECT);
    let entry = MetaCacheEntry {
        name: MOVING_OBJECT.into(),
        listing_set: Some(set),
        ..Default::default()
    };
    let mut resolved = pools
        .engine()
        .resolve_listing_group(&ctx, MOVING_BUCKET, vec![entry])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resolved.name, MOVING_OBJECT);
    let history = resolved.file_info_versions(MOVING_BUCKET).unwrap();
    assert_eq!(history.versions[0].mod_time, original.mod_time);
    assert_eq!(history.versions[0].size, original.size);
}

#[tokio::test]
async fn decommission_rejects_an_empty_request_and_the_only_pool() {
    let pools = offline_pools(1);
    let admin = PoolAdministration::new(&pools);
    let ctx = Ctx::background();
    for indices in [&[][..], &[0][..]] {
        let failure = admin.decommission(&ctx, indices).await.unwrap_err();
        assert!(matches!(
            failure.downcast_ref::<RequestError>(),
            Some(RequestError::InvalidArgument)
        ));
    }
    for index in [-1, 0] {
        let failure = admin.decommission_cancel(&ctx, index).await.unwrap_err();
        assert!(matches!(
            failure.downcast_ref::<RequestError>(),
            Some(RequestError::InvalidArgument)
        ));
    }
}

#[tokio::test]
async fn idle_pools_have_no_decommission_to_cancel() {
    let pools = offline_pools(2);
    let admin = PoolAdministration::new(&pools);
    let error = admin.decommission_cancel(&Ctx::background(), 0).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<PoolOpError>(),
        Some(PoolOpError::DecommissionNotStarted)
    ));
    assert!(!admin.is_decommission_running());
    pools.pool_meta.write().pools[1].decommission = Some(PoolDecommissionInfo {
        start_time: Timestamp::now(),
        ..Default::default()
    });
    assert!(admin.is_decommission_running());
    pools.pool_meta.write().pools[1].decommission.as_mut().unwrap().complete = true;
    assert!(!admin.is_decommission_running());
}

#[tokio::test]
async fn offline_pool_status_reports_zero_available_capacity() {
    let pools = offline_pools(2);
    let admin = PoolAdministration::new(&pools);
    let ctx = Ctx::background();
    for invalid in [-1, 2] {
        let error = admin.status(&ctx, invalid).await.unwrap_err();
        assert!(matches!(
            error.downcast_ref::<RequestError>(),
            Some(RequestError::InvalidArgument)
        ));
    }
    let first = admin.status(&ctx, 0).await.unwrap();
    let decommission = first.decommission.unwrap();
    assert_eq!((decommission.total_size, decommission.current_size), (0, 0));
    assert!(pools.pool_meta.read().pools[0].decommission.is_none());

    pools.pool_meta.write().pools[1].decommission = Some(PoolDecommissionInfo {
        start_time: Timestamp::now(),
        total_size: 100,
        current_size: 50,
        ..Default::default()
    });
    let second = admin.status(&ctx, 1).await.unwrap().decommission.unwrap();
    assert_eq!((second.total_size, second.current_size), (0, 0));
    assert!(!second.start_time.is_zero());
}

#[tokio::test]
async fn stopping_a_rebalance_without_a_worker_is_idempotent() {
    let pools = offline_pools(2);
    let admin = PoolAdministration::new(&pools);
    let ctx = Ctx::background();
    assert!(!admin.is_rebalance_started(&ctx).await);
    admin.start_rebalance();
    admin.stop_rebalance().unwrap();
    assert!(pools.rebal_cancel.lock().is_none());

    *pools.rebal_meta.write() = Some(RebalanceMeta {
        stopped_at: Timestamp::now(),
        ..Default::default()
    });
    assert!(!admin.is_rebalance_started(&ctx).await);
    admin.start_rebalance();
    admin.stop_rebalance().unwrap();
    assert!(pools.rebal_cancel.lock().is_none());
}

#[tokio::test]
async fn stopping_an_active_rebalance_cancels_the_saved_context() {
    let pools = offline_pools(2);
    let admin = PoolAdministration::new(&pools);
    let ctx = Ctx::background().child();
    let mut participating = RebalanceStats {
        participating: true,
        ..Default::default()
    };
    participating.info.status = REBAL_STARTED;
    *pools.rebal_meta.write() = Some(RebalanceMeta {
        pool_stats: vec![Some(participating), Some(RebalanceStats::default())],
        ..Default::default()
    });
    *pools.rebal_cancel.lock() = Some(ctx.clone());
    assert!(admin.is_rebalance_started(&ctx).await);
    admin.stop_rebalance().unwrap();
    assert!(ctx.is_cancelled());
    assert!(pools.rebal_cancel.lock().is_none());
}
