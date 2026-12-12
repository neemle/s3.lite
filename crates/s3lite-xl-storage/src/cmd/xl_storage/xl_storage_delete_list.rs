use crate::internal::ioutil as xioutil;
use crate::cmd::os_instrumented::{
    check_access, lstat, mod_time, remove_entries,
};
use crate::cmd::os_reliable::remove_directory_tree;
use s3lite_types::cmd::{
    DeleteOptions,
    FileInfo, FileInfoVersions,
    VolInfo, XL_STORAGE_FORMAT_FILE_V1, XlMetaV2, is_sys_err_not_empty,
    meta_data_pool_put, os_is_not_exist,
};
use s3lite_types::cmd::storage_errors::StorageError;
use crate::prelude::{Error, Result};
use s3lite_ctx::Ctx;
use s3lite_types::reloc::xl_consts::{NULL_VERSION_ID, XL_STORAGE_FORMAT_FILE};
use crate::support::{context_canceled, internal_log_if};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use crate::cmd::xl_storage_disk_id_check::disk_health_check_ok;
use crate::cmd::os_unix::list_entries;
use s3lite_ports::ports::storage::StoragePath;
use crate::cmd::xl_storage::check_path_length;
use crate::cmd::xl_storage::error_glob::{convert_access_error, map_os_error, marshal_xl_meta};
use crate::cmd::xl_storage::XlStorage;

impl XlStorage {
// StatVol - get volume info.
    pub async fn stat_vol(&self, _ctx: &Ctx, volume: &str) -> Result<VolInfo> {
        // Verify if volume is valid and it exists.
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        let state = lstat(&*self.host, &volume_dir).map_err(|error| {
            if os_is_not_exist(&error) {
                StorageError::VolumeNotFound.into()
            } else {
                map_os_error(error, StorageError::DiskAccessDenied)
            }
        })?;
        // As os.Lstat() doesn't carry other than ModTime(), use ModTime()
        // as CreatedTime.
        let created_time = mod_time(&state);
        Ok(VolInfo {
            name: volume.to_string(),
            created: created_time, ..Default::default()
        })
    }

// DeleteVol - delete a volume.
    pub async fn delete_vol(&self, _ctx: &Ctx, volume: &str, force_delete: bool) -> Result<()> {
        // Verify if volume is valid and it exists.
        let volume_dir = self.get_vol_dir(volume)?;

        let result = if force_delete {
            self.move_to_trash(&volume_dir, true, true).await
        } else {
            remove_entries(&*self.host, &volume_dir)
        };

        result.map_err(|error| {
            if s3lite_errkit::has(&error, &StorageError::FileNotFound) || os_is_not_exist(&error) {
                StorageError::VolumeNotFound.into()
            } else if is_sys_err_not_empty(&error) {
                StorageError::VolumeNotEmpty.into()
            } else {
                map_os_error(error, StorageError::DiskAccessDenied)
            }
        })
    }

// ListDir - return all the entries at the given directory path.
    // If an entry is a directory it will be returned with a trailing SlashSeparator.
    pub async fn list_dir(&self, ctx: &Ctx, origvolume: &str, directory: &StoragePath, count: isize) -> Result<Vec<String>> {
        let StoragePath { volume, path: dir_path } = directory;
        if context_canceled(ctx) {
            return Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into());
        }

        self.check_orig_volume_access(origvolume)?;

        // Verify if volume is valid and it exists.
        let volume_dir = self.get_vol_dir(volume)?;

        let dir_path_abs = path_join(&[&volume_dir, dir_path]);
        let limit = usize::try_from(count).ok().filter(|limit| *limit > 0);
        let listing = list_entries(&*self.host, &dir_path_abs, limit);
        listing.map_err(|err| self.list_dir_err(volume, &volume_dir, err))
    }

// The original volume of a request, if there is one, must be accessible.
    pub(super) fn check_orig_volume_access(&self, origvolume: &str) -> Result<()> {
        if origvolume == "" || self.skip_access_checks(origvolume) {
            return Ok(());
        }
        let origvolume_dir = self.get_vol_dir(origvolume)?;
        check_access(&*self.host, &origvolume_dir).map_err(|error| convert_access_error(error, StorageError::VolumeAccessDenied))
    }

// The error of ListDir for an error of reading the directory: a missing directory in a missing volume is told by
    // the access error of the volume.
    pub(super) fn list_dir_err(&self, volume: &str, volume_dir: &str, err: Error) -> Error {
        if s3lite_errkit::has(&err, &StorageError::FileNotFound) && !self.skip_access_checks(volume)
            && let Err(ierr) = check_access(&*self.host, volume_dir) {
                return convert_access_error(ierr, StorageError::VolumeAccessDenied);
            }
        err
    }

// Reads xl.meta of an object for deleteVersions; `true` when it is the legacy xl.json of an older drive format
    // (which is looked at only when the drive has the legacy format).
    pub(super) fn read_meta_for_delete_versions(
        &self, ctx: &Ctx, volume: &str, volume_dir: &str, path: &str,
    ) -> Result<(Vec<u8>, bool)> {
        let legacy = self.r_lock().format_legacy;
        match self.read_all_data_with_dm_time(ctx, volume, volume_dir, &path_join(&[volume_dir, path, XL_STORAGE_FORMAT_FILE])) {
            Ok((buffer, _)) => Ok((buffer, false)),
            Err(error) if !s3lite_errkit::has(&error, &StorageError::FileNotFound) => Err(error),
            Err(_) if legacy => {
                let v1_path = path_join(&[volume_dir, path, XL_STORAGE_FORMAT_FILE_V1]);
                let (buffer, _) = self.read_all_data_with_dm_time(ctx, volume, volume_dir, &v1_path)?;
                Ok((buffer, true))
            }
            Err(_) if self.skip_access_checks(volume) => Ok((Vec::new(), false)),
            // (a missing volume is told by the read itself)
            Err(_) => Err(StorageError::FileNotFound.into()),
        }
    }

// Removes the version of fi from xlMeta; the data directory of the version, if it has one. A version that does not
    // exist is ignored (None).
    pub(super) fn remove_version_from_meta(xl_meta: &mut XlMetaV2, file_info: &FileInfo) -> Result<Option<String>> {
        match xl_meta.delete_version(file_info.clone()) {
            Ok(data_dir) => Ok(Some(data_dir)),
            Err(error) => {
                let missing = s3lite_errkit::has(&error, &StorageError::FileVersionNotFound);
                // Ignore these since they do not exist
                if !file_info.deleted & missing { Ok(None) } else { Err(error) }
            }
        }
    }

// Drops the inline data of a version that was removed from xlMeta.
    pub(super) fn drop_inline_data(xl_meta: &mut XlMetaV2, file_info: &FileInfo, data_dir: &str) {
        let mut version_id = file_info.version_id.clone();
        if version_id == "" {
            version_id = NULL_VERSION_ID.to_string();
        }

        // PR #11758 used DataDir, preserve it
        // for users who might have used master
        // branch
        xl_meta.data.remove(&[&version_id, data_dir]);
    }

// Deletes the data directory of a version that was removed from xlMeta.
    pub(super) async fn trash_version_data_dir(&self, file_path: &str) -> Result<()> {
        // We need to attempt delete "dataDir" on the disk
        // due to a CopyObject() bug where it might have
        // inlined the data incorrectly, to avoid a situation
        // where we potentially leave "DataDir"
        check_path_length(file_path)?;
        match self.move_to_trash(file_path, true, false).await {
            Err(error) if !s3lite_errkit::has(&error, &StorageError::FileNotFound) => Err(error),
            _ => Ok(()),
        }
    }

pub(crate) async fn delete_file_versions(&self, ctx: &Ctx, volume: &str, path: &str, fis: &[FileInfo]) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        let (buffer, legacy_json) = self.read_meta_for_delete_versions(ctx, volume, &volume_dir, path)?;

        if legacy_json {
            // Delete the meta file, if there are no more versions the
            // top level parent is automatically removed.
            return self.delete_file(&volume_dir, &path_join(&[&volume_dir, path]), true, false).await;
        }

        let mut xl_meta = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl_meta.load_or_convert(&buffer)?;

        let removed = Self::remove_versions_from_meta(&mut xl_meta, fis)?;

        let last_version = xl_meta.versions.is_empty();
        if last_version {
            self.delete_file(&volume_dir, &path_join(&[&volume_dir, path, XL_STORAGE_FORMAT_FILE]), true, false).await?;
        } else {
            let wbuf = marshal_xl_meta(&xl_meta);
            // defer metaDataPoolPut(buf)
            let result = self.replace_xl_meta(ctx, volume, path, &wbuf).await;
            meta_data_pool_put(wbuf);
            result?;
        }

        self.trash_removed_data_dirs(&volume_dir, path, &removed, last_version).await;
        Ok(())
    }

// Removes the versions of fis from xlMeta with their inline data; the data directories they leave behind.
    fn remove_versions_from_meta(xl_meta: &mut XlMetaV2, fis: &[FileInfo]) -> Result<Vec<String>> {
        let mut removed = Vec::new();
        for file_info in fis.iter() {
            let data_dir = Self::remove_version_from_meta(xl_meta, file_info)?.unwrap_or_default();
            if data_dir != "" {
                Self::drop_inline_data(xl_meta, file_info, &data_dir);
                removed.push(data_dir);
            }
        }
        Ok(removed)
    }

// Moves the data directories of removed versions to the trash. To be called only once the metadata on the drive no
    // longer names them: a crash in between leaves unused data, never a version without its data. The versions are
    // deleted by then, so a directory that cannot be moved is logged and left, not reported. An object whose metadata
    // is gone loses the directories that are left empty too.
    pub(super) async fn trash_removed_data_dirs(&self, volume_dir: &str, path: &str, data_dirs: &[String], object_removed: bool) {
        // The drive gives the whole delete one deadline, so moves that stall are waited for only half as long. The one
        // in progress goes on by itself.
        let grace = self.host.drive_max_timeout() / 2;
        if tokio::time::timeout(grace, self.move_data_dirs(volume_dir, path, data_dirs)).await.is_err() {
            let left = anyhow::anyhow!("data of deleted versions of {volume_dir}/{path} may be left: the drive stalls");
            internal_log_if(&GLOBAL_CONTEXT, Some(&left), &[]);
        }
        if object_removed && !data_dirs.is_empty() {
            // The trailing slash removes only an empty directory.
            let object_dir = path_join(&[volume_dir, path]) + SLASH_SEPARATOR;
            let _ = self.delete_file(volume_dir, &object_dir, false, false).await;
        }
    }

// Moves each data directory to the trash; one that cannot be moved is logged.
    async fn move_data_dirs(&self, volume_dir: &str, path: &str, data_dirs: &[String]) {
        for data_dir in data_dirs {
            let dir = path_join(&[volume_dir, path, data_dir]);
            if let Err(error) = self.trash_version_data_dir(&dir).await {
                let left = anyhow::anyhow!("the data of a deleted version is left in {dir}: {error}");
                internal_log_if(&GLOBAL_CONTEXT, Some(&left), &[]);
            }
        }
    }

// DeleteVersions deletes slice of versions, it can be same object
    // or multiple objects.
    pub async fn delete_versions(&self, ctx: &Ctx, volume: &str, versions: Vec<FileInfoVersions>, _opts: DeleteOptions) -> Vec<Option<Error>> {
        let mut errs: Vec<Option<Error>> = Vec::with_capacity(versions.len());
        for _ in 0..versions.len() {
            errs.push(None);
        }

        for (i, fiv) in versions.iter().enumerate() {
            if context_canceled(ctx) {
                errs[i] = Some(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into());
                continue;
            }
            errs[i] = self.delete_file_versions(ctx, volume, &fiv.name, &fiv.versions).await.err();
            disk_health_check_ok(ctx, errs[i].as_ref());
        }

        errs
    }

pub(crate) async fn cleanup_trash_immediate_callers(&self, ctx: &Ctx) {
        let Some(mut receiver) = self.immediate_purge_rx.lock().take() else { return };
        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                entry = receiver.recv() => {
                    let Some(entry) = entry else { return };
                    // Add deadlines such that immediate purge is not
                    // perpetually hung here.
                    let w = xioutil::new_deadline_worker(self.host.drive_max_timeout());
                    let host = self.host.clone();
                    let _ = w.run(move || {
                        remove_directory_tree(&*host, &entry)
                    }).await;
                }
            }
        }
    }

}
