use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::HealSubject;
use crate::HealTrace;
use crate::prelude::Arc;
use crate::admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::locking::RWLocker;
use crate::erasure_healing::constants::HEALING_METRIC_CHECK_ABANDONED_PARTS;
use crate::erasure_healing::object_dangling::{error_equals, is_all_not_found, is_object_dir_dangling, object_err_to_drive_state, stat_all_dirs};

#[cfg(test)]
mod directory_heal_tests;

impl ErasureObjects {
// checkAbandonedParts will check if an object has abandoned parts,
    // meaning data-dirs or inlined data that are no longer referenced by the xl.meta
    // Errors are generally ignored by this function.
    pub async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: &admin_types::HealOpts) -> Result<()> {
        if !options.remove || options.dry_run {
            return Ok(());
        }

        let trace = if self.deps.tele.trace.num_subscribers(admin_types::TRACE_HEALING) > 0 {
            Some(HealTrace::new(HEALING_METRIC_CHECK_ABANDONED_PARTS, self.deps.clock.now(), ObjectRef::new(bucket, object), None))
        } else {
            None
        };
        let res = self.clean_abandoned_data(ctx, ObjectRef::new(bucket, object), options).await;
        if let Some(trace) = trace {
            trace.publish(&self.deps, res.as_ref().err(), None);
        }
        res
    }

async fn clean_abandoned_data(&self, ctx: &Ctx, object: ObjectRef<'_>, options: &admin_types::HealOpts) -> Result<()> {
        let mut locked_ctx = ctx.clone();
        let mut locked: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            let namespace_lock = self.new_ns_lock(object.bucket, object.object);
            let lock_context = namespace_lock.get_lock(&locked_ctx, &self.deps.operation_timeout).await?;
            locked_ctx = lock_context.context();
            locked = Some((namespace_lock, lock_context));
        }
        let locked_ctx = &locked_ctx;
        let cleanups = (self.get_disks)().into_iter().flatten().map(|disk| async move {
            let _ = disk.clean_abandoned_data(locked_ctx, object.bucket.to_string(), object.object.to_string()).await;
        });
        futures::future::join_all(cleanups).await;
        if let Some((namespace_lock, lock_context)) = locked {
            namespace_lock.unlock_exclusive(lock_context); // defer lk.Unlock(lkctx)
        }
        Ok(())
    }

// healObjectDir - heals object directory specifically, this special call
    // is needed since we do not have a special backend format for directories.
    pub async fn heal_object_dir(&self, ctx: &Ctx, object: ObjectRef<'_>, options: &admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        let storage_disks = (self.get_disks)();
        let storage_endpoints = (self.get_endpoints)();

        let mut result = self.new_dir_heal_result(object, storage_disks.len());

        let errs = stat_all_dirs(ctx, &storage_disks, object.bucket, object.object).await;
        let dangling_object = is_object_dir_dangling(&errs);
        if dangling_object && !options.dry_run && options.remove {
            Self::remove_dir_from_disks(ctx, &storage_disks, object).await;
        }

        // Prepare object creation in all disks
        for (index, err) in errs.iter().enumerate() {
            let drive = Self::dir_drive_info(err, storage_endpoints[index].string());
            result.before.drives[index] = drive.clone();
            result.after.drives[index] = drive;
        }
        if dangling_object || is_all_not_found(&errs) {
            // Nothing to do, file is already gone.
            return (result, Some(StorageError::FileNotFound.into()));
        }

        if options.dry_run {
            // Quit without try to heal the object dir
            return (result, None);
        }

        Self::make_missing_dirs(ctx, &storage_disks, &errs, object, &mut result).await;
        (result, None)
    }

/// Initialize heal result object
    fn new_dir_heal_result(&self, object: ObjectRef<'_>, disk_count: usize) -> admin_types::HealResultItem {
        let mut result = admin_types::HealResultItem {
            type_: admin_types::HEAL_ITEM_OBJECT,
            bucket: object.bucket.to_string(),
            object: object.object.to_string(),
            disk_count,
            parity_blocks: self.default_parity_count,
            data_blocks: disk_count - self.default_parity_count,
            object_size: 0,
            ..Default::default()
        };
        result.before.drives = vec![admin_types::HealDriveInfo::default(); disk_count];
        result.after.drives = vec![admin_types::HealDriveInfo::default(); disk_count];
        result
    }

/// Creates the directory on the drives where the bucket or the prefix is missing.
    async fn make_missing_dirs(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], errs: &[Option<Error>], object: ObjectRef<'_>, result: &mut admin_types::HealResultItem) {
        for (index, err) in errs.iter().enumerate() {
            if error_equals(err, &StorageError::VolumeNotFound) || error_equals(err, &StorageError::FileNotFound) {
                let made = storage_disks[index].as_ref().unwrap().make_vol(ctx, (path_join(&[object.bucket, object.object])).to_string()).await.err();
                result.after.drives[index].state = Self::drive_state_after_make_vol(&made).to_string();
            }
        }
    }

/// Removes the directory in bulk from each disk.
    async fn remove_dir_from_disks(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], object: ObjectRef<'_>) {
        let removals = storage_disks.iter().flatten().map(|disk| async move {
            let _ = disk.delete(ctx, object.bucket.to_string(), object.object.to_string(), DeleteOptions { recursive: false, immediate: false, ..Default::default() }).await;
        });
        futures::future::join_all(removals).await;
    }

/// The drive info of a drive after stat-ing the directory on it.
    fn dir_drive_info(err: &Option<Error>, endpoint: String) -> admin_types::HealDriveInfo {
        if err.is_none() {
            return admin_types::HealDriveInfo { endpoint, state: admin_types::DRIVE_STATE_OK.to_string(), ..Default::default() };
        }
        if error_equals(err, &StorageError::DiskNotFound) {
            return admin_types::HealDriveInfo { state: admin_types::DRIVE_STATE_OFFLINE.to_string(), ..Default::default() };
        }
        // Bucket or prefix/directory not found, or any other state of the directory.
        let is_missing = error_equals(err, &StorageError::VolumeNotFound) || error_equals(err, &StorageError::FileNotFound);
        let state = if is_missing { admin_types::DRIVE_STATE_MISSING } else { admin_types::DRIVE_STATE_CORRUPT };
        admin_types::HealDriveInfo { endpoint, state: state.to_string(), ..Default::default() }
    }

fn drive_state_after_make_vol(made: &Option<Error>) -> &'static str {
        if made.is_none() || error_equals(made, &StorageError::VolumeExists) {
            admin_types::DRIVE_STATE_OK
        } else if error_equals(made, &StorageError::DiskNotFound) {
            admin_types::DRIVE_STATE_OFFLINE
        } else {
            admin_types::DRIVE_STATE_CORRUPT
        }
    }

// Populates default heal result item entries with possible values when we are returning prematurely.
    // This is to ensure that in any circumstance we are not returning empty arrays with wrong values.
    pub fn default_heal_result(&self, subject: &HealSubject<'_>, lfi: &FileInfo, errs: &[Option<Error>]) -> admin_types::HealResultItem {
        // Initialize heal result object
        let mut result = admin_types::HealResultItem {
            type_: admin_types::HEAL_ITEM_OBJECT,
            bucket: subject.object.bucket.to_string(),
            object: subject.object.object.to_string(),
            object_size: lfi.size,
            version_id: subject.version_id.to_string(),
            disk_count: subject.disks.len(),
            ..Default::default()
        };

        // Default to most common configuration for erasure blocks when the file info is not valid.
        result.parity_blocks = if lfi.is_valid() { lfi.erasure.parity_blocks } else { self.default_parity_count };
        result.data_blocks = subject.disks.len() - result.parity_blocks;

        for (index, disk) in subject.disks.iter().enumerate() {
            let state = if disk.is_none() { admin_types::DRIVE_STATE_OFFLINE.to_string() } else { object_err_to_drive_state(errs[index].as_ref()) };
            let drive = admin_types::HealDriveInfo { uuid: String::new(), endpoint: subject.endpoints[index].string(), state };
            result.before.drives.push(drive.clone());
            result.after.drives.push(drive);
        }

        result
    }
}
