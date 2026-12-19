use crate::cmd::os_instrumented::{
    check_access, remove_entries,
};
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_types::cmd::{
    CHECK_PART_FILE_NOT_FOUND, CHECK_PART_UNKNOWN,
    CHECK_PART_VOLUME_NOT_FOUND, CheckPartsResp, DeleteOptions,
    FileInfo, os_is_not_exist,
};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use crate::prelude::{Error, Result};
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::xl_storage::check_path_length;
use crate::cmd::xl_storage::err_error::delete_file_error;
use crate::cmd::xl_storage::XlStorage;
use crate::cmd::xl_storage::PartCheck;
use crate::cmd::xl_storage::shard_lengths::data_length;

impl XlStorage {
/// checkPartLstatError classifies why the part file could not be stat'ed.
    pub(super) fn check_part_lstat_error(&self, check: &PartCheck<'_>, err: Error) -> i32 {
        // Stat a volume entry.
        if os_is_not_exist(&err) && !check.skip_access_check && check_access(&*self.host, check.volume_dir).is_err() {
            return CHECK_PART_VOLUME_NOT_FOUND;
        }
        match os_err_to_file_err(Some(err)) {
            Some(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => CHECK_PART_FILE_NOT_FOUND,
            _ => CHECK_PART_UNKNOWN,
        }
    }
}

impl XlStorage {
// CheckParts check if path has necessary parts available.
    pub(crate) async fn check_parts(&self, _ctx: &Ctx, volume: &str, path: &str, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let volume_dir = self.get_vol_dir(volume)?;

        check_path_length(&path_join(&[&volume_dir, path]))?;

        // Already-persisted metadata can carry this even though the boundary now
        // refuses it, so the check belongs here too, not only at the wire edge.
        if file_info.has_negative_part_size() {
            return Err(StorageError::FileCorrupt.into());
        }

        let mut response = CheckPartsResp {
            // By default, all results have an unknown status
            results: vec![0; file_info.parts.len()],
        };

        for (i, part) in file_info.parts.iter().enumerate() {
            response.results[i] = self.check_part(&PartCheck {
                volume_dir: &volume_dir,
                path,
                data_dir: &file_info.data_dir,
                part_num: part.number as isize,
                // Metadata of an older object may carry no usable layout: the part is then checked for its presence only.
                expected_size: data_length(&file_info.erasure, part.size).unwrap_or(0),
                skip_access_check: self.skip_access_checks(volume),
            });
        }

        Ok(Box::new(response))
    }

// deleteFile deletes a file or a directory if its empty unless recursive
    // is set to true. If the target is successfully deleted, it will recursively
    // move up the tree, deleting empty parent directories until it finds one
    // with files in it. Returns nil for a non-empty directory even when
    // recursive is set to false.
    pub(crate) async fn delete_file(&self, base_path: &str, delete_path: &str, recursive: bool, immediate: bool) -> Result<()> {
        let bp = pathx::clean(base_path); // do not override basepath / or deletePath /
        let dp = pathx::clean(delete_path);
        if !dp.starts_with(&bp) || dp == bp {
            return Ok(());
        }

        let result = if recursive { self.move_to_trash(delete_path, true, immediate).await } else { remove_entries(&*self.host, delete_path) };
        if let Err(error) = result {
            return delete_file_error(error, delete_path);
        }

        // Delete parent directory obviously not recursively. Errors for
        // parent directories shouldn't trickle down. The trailing slash
        // removes only an empty directory: a concurrent writer can have
        // replaced the parent with a file, for example the xl.meta of an
        // object whose name is that parent path, and it must stay.
        let _ = Box::pin(self.delete_file(base_path, &(pathx::dir(&pathx::clean(delete_path)) + SLASH_SEPARATOR), false, false)).await;

        Ok(())
    }

// DeleteBulk - delete many files in bulk to trash.
    // this delete does not recursively delete empty
    // parents, if you need empty parent delete support
    // please use Delete() instead. This API is meant as
    // an optimization for Multipart operations.
    pub(crate) async fn delete_bulk(&self, _ctx: &Ctx, volume: &str, paths: Vec<String>) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        self.check_volume_access(volume, &volume_dir, StorageError::VolumeAccessDenied)?;

        for fp in paths.iter() {
            // Following code is needed so that we retain SlashSeparator suffix if any in
            // path argument.
            let file_path = path_join(&[&volume_dir, fp]);
            check_path_length(&file_path)?;

            self.move_to_trash(&file_path, false, false).await?;
        }

        Ok(())
    }

// Delete - delete a file at path.
    pub async fn delete(&self, _ctx: &Ctx, volume: &str, path: &str, delete_opts: DeleteOptions) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;

        // Stat a volume entry.
        self.check_volume_access(volume, &volume_dir, StorageError::VolumeAccessDenied)?;

        // Following code is needed so that we retain SlashSeparator suffix if any in
        // path argument.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        // Delete file and delete parent directory as well if it's empty.
        self.delete_file(&volume_dir, &file_path, delete_opts.recursive, delete_opts.immediate).await
    }
}

impl XlStorage {
/// Volumes below the system directory skip the access checks.
    pub fn skip_access_checks(&self, volume: &str) -> bool {
        self.sys.is_meta_bucket(volume)
    }
}
