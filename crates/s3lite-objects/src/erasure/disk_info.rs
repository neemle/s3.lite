use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;
use crate::internal::ioutil as xioutil;
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure::disk_reporter::DiskReporter;

pub fn disk_err_to_drive_state(err: Option<&Error>) -> String {
    let state = match err {
        None => admin_types::DRIVE_STATE_OK,
        Some(error) if s3lite_errkit::has(error, &StorageError::DiskNotFound) || s3lite_ctx::is_deadline_exceeded(error) => admin_types::DRIVE_STATE_OFFLINE,
        Some(error) if s3lite_errkit::has(error, &StorageError::CorruptedFormat) || s3lite_errkit::has(error, &StorageError::CorruptedBackend) => {
            admin_types::DRIVE_STATE_CORRUPT
        }
        Some(error) if s3lite_errkit::has(error, &StorageError::UnformattedDisk) => admin_types::DRIVE_STATE_UNFORMATTED,
        Some(error) if s3lite_errkit::has(error, &StorageError::DiskAccessDenied) => admin_types::DRIVE_STATE_PERMISSION,
        Some(error) if s3lite_errkit::has(error, &StorageError::FaultyDisk) => admin_types::DRIVE_STATE_FAULTY,
        Some(error) if s3lite_errkit::has(error, &StorageError::DriveIsRoot) => admin_types::DRIVE_STATE_ROOT_MOUNT,
        Some(error) => return format!("{} (cause: {})", admin_types::DRIVE_STATE_UNKNOWN, error),
    };
    state.to_string()
}

// getDisksInfo - fetch disks info across all other storage API.
pub async fn get_disks_info(disks: &[Option<Arc<dyn StorageAPI>>], endpoints: &[Endpoint], metrics: bool) -> Vec<admin_types::Disk> {
    let reporter = DiskReporter { include_metrics: metrics };
    let reporter = &reporter;
    let reports = disks.iter().zip(endpoints).map(|(disk, endpoint)| reporter.report(disk.clone(), endpoint));
    futures::future::join_all(reports).await
}

// Get an aggregated storage info across all disks.
pub async fn get_storage_info(disks: &[Option<Arc<dyn StorageAPI>>], endpoints: &[Endpoint], metrics: bool) -> StorageInfo {
    let mut disks_info = get_disks_info(disks, endpoints, metrics).await;

    // Sort so that the first element is the smallest.
    disks_info.sort_by(|left, right| left.total_space.cmp(&right.total_space));

    let mut storage_info = StorageInfo {
        disks: disks_info,
        ..Default::default()
    };

    storage_info.backend.type_ = admin_types::ERASURE;
    storage_info
}

// cleanupDeletedOnDisk removes what the trash of one local drive holds, one entry at a time under the drive's deadline.
pub(super) async fn cleanup_deleted_on_disk(ctx: Ctx, xl: Arc<dyn XlStorageHost>, sleeper: Arc<DynamicSleeper>, disk: Arc<dyn StorageAPI>, sys_dirs: SysDirs) {
    let drive_path = disk.endpoint().path.clone();
    // readDirFn's filter is synchronous: collect the entries, then run the (async) deadline workers.
    let mut ddirs: Vec<String> = Vec::new();
    let _ = read_dir_fn(&*xl, &path_join(&[&drive_path, sys_dirs.trash()]), |ddir: String, _typ: FileMode| -> Result<()> {
        ddirs.push(ddir);
        Ok(())
    });
    for ddir in ddirs {
        let worker = xioutil::new_deadline_worker(xl.drive_max_timeout());
        let (ctx, drive_path, xl, sleeper, sys_dirs) = (ctx.clone(), drive_path.clone(), xl.clone(), sleeper.clone(), sys_dirs.clone());
        let _ = worker.run(move || -> Result<()> {
            let wait = sleeper.timer(&ctx);
            let _ = remove_directory_tree(&*xl, &path_join(&[&drive_path, sys_dirs.trash(), &ddir]));
            s3lite_rt::block_on(wait);
            Ok(())
        }).await;
    }
}
