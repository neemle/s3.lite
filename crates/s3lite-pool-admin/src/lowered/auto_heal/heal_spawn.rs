use s3lite_service_core::cmd::HostPorts;
use s3lite_heal::HealSlots;
use crate::cmd::{
    DEFAULT_MONITOR_NEW_DISK_INTERVAL, ErasureServerPools, get_storage_via_endpoint, healing_log_if,
    init_background_healing, print_endpoint_error,
};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;
use s3lite_types::cmd::{
    DiskInfoOptions, Endpoint, Endpoints, OperationTimedOut,
    StorageError,
};
use s3lite_types::domain::types::ErasureError;
use anyhow::{Error, Result, anyhow};
use s3lite_ports::cmd::LocalDrives;
use s3lite_ctx::Ctx;
use crate::internal::config;
use s3lite_kernel::pkg::env;
use s3lite_kernel::domain::kernel::units;
use s3lite_rt::supervisor::spawn_supervised;
use crate::lowered::auto_heal::fresh_disk_healing::FreshDiskHealing;
use crate::lowered::auto_heal::auto_heal_error::AutoHealError;

// Does the error chain hold an error with the message of `sentinel`?
pub fn error_chain_has(error: &Error, sentinel: impl std::fmt::Display) -> bool {
    let sentinel_message = sentinel.to_string();
    error.chain().any(|cause| cause.to_string() == sentinel_message)
}

pub async fn init_auto_heal(ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) {
    let Some(pools) = obj_api.as_any().downcast_ref::<ErasureServerPools>() else {
        return;
    };

    let heal = pools.deps.heal;
    init_background_healing(pools.deps.app, ctx, obj_api.clone()).await; // start quick background healing
    if env::get_value("_S3LITE_AUTO_DRIVE_HEALING", config::ENABLE_ON) == config::ENABLE_ON {
        heal.background_heal_state().push_heal_local_disks(&get_local_disks_to_heal(&pools.deps.drives, pools.deps.host).await);
        spawn_disk_monitor(ctx, obj_api.clone());
    }
    spawn_mrf_routines(ctx, obj_api.clone(), pools);
}

// Starts the routine that heals the disks that are replaced while the server runs.
pub fn spawn_disk_monitor(ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) {
    let monitor_ctx = ctx.clone();
    spawn_supervised("monitor local disks and heal", ctx.to_token(), move || {
        let (ctx, obj_api) = (monitor_ctx.clone(), obj_api.clone());
        async move { monitor_local_disks_and_heal(&ctx, obj_api.as_any().downcast_ref::<ErasureServerPools>().unwrap()).await }
    });
}

// Starts the routines of the most-recent-failure state: persisting it and healing what it lists.
pub fn spawn_mrf_routines(ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>, pools: &ErasureServerPools) {
    let heal = pools.deps.heal;
    let drives = pools.deps.drives.clone();
    let sys = pools.sys().clone();
    let meta_dir = sys.meta().to_string();
    spawn_supervised("MRF persistence", ctx.to_token(), move || {
        let (drives, sys) = (drives.clone(), sys.clone());
        async move { heal.mrf_state().start_mrf_persistence(&drives, &sys).await }
    });
    spawn_supervised("MRF heal routine", ctx.to_token(), move || {
        let (background_heal, meta_dir) = (heal.background_heal_state().clone(), meta_dir.clone());
        async move { heal.mrf_state().heal_routine(background_heal, &meta_dir).await }
    });
}

pub async fn get_local_disks_to_heal(drives: &LocalDrives, runtime: HostPorts<'_>) -> Endpoints {
    let mut disks_to_heal: Vec<Endpoint> = Vec::new();
    let local_drives = drives.snapshot();
    for disk in local_drives.iter().flatten() {
        let disk_info = disk.disk_info(&Ctx::default(), DiskInfoOptions::default()).await;
        if let Err(error) = disk_info
            && error_chain_has(&error, StorageError::UnformattedDisk) {
                disks_to_heal.push(disk.endpoint());
                continue;
            }
        if let Some(healing) = disk.healing()
            && !healing.finished {
                disks_to_heal.push(disk.endpoint());
            }
    }
    if disks_to_heal.len() == runtime.node.endpoints().n_endpoints() {
        // When all disks == all command line endpoints
        // this is a fresh setup, no need to trigger healing.
        return Endpoints::default();
    }
    Endpoints(disks_to_heal)
}

// Can the drive be healed? A root drive is skipped (false), an unformatted drive is healed (true), any other failure is an error.
pub async fn check_drive_healable(ctx: &Ctx, disk: &Arc<dyn StorageAPI>) -> Result<bool> {
    let Err(error) = disk.disk_info(ctx, DiskInfoOptions::default()).await else {
        return Ok(true);
    };
    if error_chain_has(&error, StorageError::DriveIsRoot) {
        // This is a root drive, ignore and move on
        return Ok(false);
    }
    if !error_chain_has(&error, StorageError::UnformattedDisk) {
        return Err(error);
    }
    Ok(true)
}

pub async fn heal_fresh_disk(ctx: &Ctx, erasure_server_pools: &ErasureServerPools, endpoint: Endpoint) -> Result<()> {
    let (pool_idx, set_idx) = (endpoint.pool_idx, endpoint.set_idx);
    let Some(disk) = get_storage_via_endpoint(&erasure_server_pools.deps.drives, &endpoint) else {
        return Err(anyhow!("Unexpected error disk must be initialized by now after formatting: {endpoint}"));
    };

    if !check_drive_healable(ctx, &disk).await? {
        return Ok(());
    }

    // Prevent parallel erasure set healing
    let locker = erasure_server_pools.new_ns_lock(erasure_server_pools.sys().meta(), &format!("new-drive-healing/{pool_idx}/{set_idx}"));
    let lock_context = match locker.get_lock(ctx, &erasure_server_pools.deps.heal.new_disk_healing_timeout).await {
        Ok(lock_context) => lock_context,
        Err(error) => {
            return Err(anyhow!("Healing of drive '{}' on {} pool, belonging to {} erasure set already in progress: {}",
                disk, units::ordinal(pool_idx + 1), units::ordinal(set_idx + 1), error));
        }
    };
    let locked_ctx = lock_context.context();
    scopeguard::defer! { locker.unlock_exclusive(lock_context.clone()); }

    FreshDiskHealing { ctx: &locked_ctx, pools: erasure_server_pools, endpoint, disk }.run().await
}

// One tick of the monitor: the replaced disks are formatted and a heal is started for each.
pub async fn heal_replaced_disks(ctx: &Ctx, erasure_server_pools: &ErasureServerPools) {
    let heal_disks = erasure_server_pools.deps.heal.background_heal_state().get_heal_local_disk_endpoints();
    if heal_disks.is_empty() {
        return;
    }

    // Reformat disks immediately
    if let Err(error) = erasure_server_pools.heal_format(&Ctx::default(), false).await
        && !error_chain_has(&error, ErasureError::NoHealRequired) {
            healing_log_if(ctx, error, &[]);
            return;
        }

    for disk in heal_disks.0 {
        spawn_fresh_disk_healing(ctx.clone(), erasure_server_pools.arc(), disk);
    }
}

// Heals one replaced disk in the background; the disk leaves the list of disks to heal only when the heal succeeded.
pub fn spawn_fresh_disk_healing(ctx: Ctx, erasure_server_pools: Arc<ErasureServerPools>, disk: Endpoint) {
    let heal = erasure_server_pools.deps.heal;
    tokio::spawn(async move {
        heal.background_heal_state().set_disk_healing_status(disk.clone(), true);
        match heal_fresh_disk(&ctx, &erasure_server_pools, disk.clone()).await {
            Ok(()) => heal.background_heal_state().pop_heal_local_disks(&[disk]),
            Err(error) => {
                heal.background_heal_state().set_disk_healing_status(disk.clone(), false);
                let timed_out = s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some();
                let canceled = error_chain_has(&error, "context canceled");
                if !canceled && !timed_out && !s3lite_errkit::has(&error, &AutoHealError::RetryHealing) {
                    print_endpoint_error(erasure_server_pools.deps.host, &disk, &error, false);
                }
            }
        }
    });
}

// monitorLocalDisksAndHeal - ensures that detected new disks are healed
//  1. Only the concerned erasure set will be listed and healed
//  2. Only the node hosting the disk is responsible to perform the heal
pub async fn monitor_local_disks_and_heal(ctx: &Ctx, erasure_server_pools: &ErasureServerPools) {
    // Perform automatic disk healing when a disk is replaced locally.
    // (Go timer Reset after each fire == sleep per loop iteration)
    loop {
        tokio::select! {
            _ = ctx.cancelled() => {
                return;
            }
            _ = tokio::time::sleep(DEFAULT_MONITOR_NEW_DISK_INTERVAL) => {
                heal_replaced_disks(ctx, erasure_server_pools).await;
            }
        }
    }
}
