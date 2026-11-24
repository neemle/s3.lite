use crate::internal::ioutil as xioutil;
use s3lite_time::Timestamp;
use crate::cmd::os_instrumented::{
    check_access, lstat,
};
use crate::cmd::os_reliable::make_all_directories;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::{
    VolInfo, os_is_not_exist, os_is_permission,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::domain::kernel::units;
use crate::format_identity::disk_format_index_of;
use crate::support::storage_log_once_if;
use anyhow::anyhow;
use std::time::Duration;
use crate::cmd::xl_storage_disk_id_check::disk_health_check_ok;
use crate::cmd::xl_storage::is_valid_volname;
use crate::cmd::xl_storage::err_error::{list_vols, parse_format_file};
use crate::cmd::xl_storage::map_os_error;
use crate::cmd::xl_storage::XlStorage;

impl XlStorage {
// The storage error of an error of reading format.json of the drive.
    pub(super) fn format_file_err(&self, err: Error) -> Error {
        // If the disk is still not initialized.
        let err = if os_is_not_exist(&err) {
            match check_access(&*self.host, &self.drive_path) {
                // Disk is present but missing `format.json`
                Ok(()) => return StorageError::UnformattedDisk.into(),
                Err(error) => error,
            }
        } else {
            err
        };
        if os_is_not_exist(&err) {
            return StorageError::DiskNotFound.into();
        }
        if os_is_permission(&err) {
            return StorageError::DiskAccessDenied.into();
        }
        storage_log_once_if(&GLOBAL_CONTEXT, Some(&err), "check-format-json", &[]); // log unexpected errors
        StorageError::CorruptedBackend.into()
    }

pub(crate) fn check_format_json(&self) -> Result<std::fs::Metadata> {
        lstat(&*self.host, &self.format_file).map_err(|error| self.format_file_err(error))
    }

// The drive found at (m, n) of the format must be at the place the endpoint says.
    pub(super) fn check_drive_ordering(&self, set_index: i32, n: i32) -> Result<()> {
        let ep = &self.endpoint;
        if ((set_index as i64) == ep.set_idx) & ((n as i64) == ep.disk_idx) {
            return Ok(());
        }
        let cached_disk_id = self.r_lock().disk_id.clone();
        storage_log_once_if(&GLOBAL_CONTEXT,
            Some(&anyhow!("unexpected drive ordering on pool: {}: found drive at (set={}, drive={}), expected at (set={}, drive={}): {}({}): {}",
                units::ordinal(ep.pool_idx + 1), units::ordinal(set_index + 1), units::ordinal(n + 1), units::ordinal(ep.set_idx + 1), units::ordinal(ep.disk_idx + 1),
                self.string(), cached_disk_id, StorageError::InconsistentDisk)), "drive-order-format-json", &[]);
        Err(StorageError::InconsistentDisk.into())
    }

// GetDiskID - returns the cached disk uuid
    pub fn get_disk_id(&self) -> Result<String> {
        let (disk_id, file_info) = {
            let guard = self.r_lock();
            // check if we have a valid disk ID that is less than 1 seconds old.
            if guard.format_file_info.is_some() & (guard.disk_id != "") & (guard.format_last_check.elapsed() <= Duration::from_secs(1)) {
                return Ok(guard.disk_id.clone());
            }
            (guard.disk_id.clone(), guard.format_file_info.clone())
        };

        let fi = self.check_format_json()?;

        if file_info.as_ref().is_some_and(|f| xioutil::same_file(&fi, f)) && disk_id != "" {
            let mut guard = self.lock_exclusive();
            // If the file has not changed, just return the cached diskID information.
            guard.format_last_check = Timestamp::now();
            return Ok(disk_id);
        }

        let bytes = std::fs::read(&self.format_file).map_err(|error| self.format_file_err(error.into()))?;

        let format = parse_format_file(&bytes)?;

        let (set_index, n) = disk_format_index_of(&format, &format.erasure.this)?;

        let disk_id = format.erasure.this.clone();
        self.check_drive_ordering(set_index, n)?;
        {
            let mut sm = self.lock_exclusive();
            sm.disk_id = disk_id.clone();
            sm.format_legacy = format.legacy();
            sm.format_file_info = Some(Arc::new(fi));
            sm.format_data = bytes;
            sm.format_last_check = Timestamp::now();
        }
        Ok(disk_id)
    }

pub async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        for volume in volumes.iter() {
            let result = self.make_vol(ctx, volume).await;
            if let Err(error) = &result
                && !s3lite_errkit::has(error, &StorageError::VolumeExists) {
                    return result;
                }
            disk_health_check_ok(ctx, result.as_ref().err());
        }
        Ok(())
    }

// Make a volume entry.
    pub async fn make_vol(&self, _ctx: &Ctx, volume: &str) -> Result<()> {
        if !is_valid_volname(volume) {
            return Err(RequestError::InvalidArgument.into());
        }

        let volume_dir = self.get_vol_dir(volume)?;

        if let Err(error) = check_access(&*self.host, &volume_dir) {
            // Volume does not exist we proceed to create.
            let res: Result<()> = if os_is_not_exist(&error) {
                // Make a volume entry, with mode 0777 mkdir honors system umask.
                make_all_directories(&*self.host, &volume_dir, FileMode(0o777), &self.drive_path)
            } else {
                Err(error)
            };
            return res.map_err(|error| map_os_error(error, StorageError::DiskAccessDenied));
        }

        // Stat succeeds we return StorageError::VolumeExists.
        Err(StorageError::VolumeExists.into())
    }

// ListVols - list volumes.
    pub async fn list_vols(&self, ctx: &Ctx) -> Result<Vec<VolInfo>> {
        list_vols(&*self.host, ctx, &self.drive_path)
    }
}
