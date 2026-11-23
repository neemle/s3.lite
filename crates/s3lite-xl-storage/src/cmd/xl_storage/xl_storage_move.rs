use crate::internal::ioutil as xioutil;
use crate::cmd::os_instrumented::{
    remove_entries,
    rename,
};
use crate::cmd::os_reliable::{remove_directory_tree, rename_all};
use s3lite_kernel::domain::kernel::objnames::{
    SLASH_SEPARATOR, encode_dir_object, has_suffix,
};
use s3lite_types::cmd::is_sys_err_no_space;
use s3lite_types::cmd::storage_errors::StorageError;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use s3lite_types::reloc::misc::must_get_uuid;
use crate::cmd::xl_storage::XlStorage;
use crate::cmd::xl_storage::SendPtr;

impl XlStorage {
pub(crate) fn move_to_trash_no_deadline(&self, file_path: &str, recursive: bool, immediate_purge: bool) -> Result<()> {
        let path_uuid = must_get_uuid();
        let target_path = pathx::join(&[self.drive_path.as_str(), self.sys.trash(), &path_uuid]);
        let meta_dir = pathx::join(&[self.drive_path.as_str(), self.sys.meta()]);

        let error: Result<()>;
        if recursive {
            error = rename_all(&*self.host, file_path, &target_path, &meta_dir);
        } else {
            error = rename(&*self.host, file_path, &target_path);
        }

        let mut target_path2 = String::new();
        if immediate_purge && has_suffix(file_path, SLASH_SEPARATOR) {
            // With immediate purge also attempt deleting for `__XL_DIR__` folder/directory objects.
            target_path2 = pathx::join(&[self.drive_path.as_str(), self.sys.trash(), &must_get_uuid()]);
            let _ = rename_all(&*self.host, &encode_dir_object(file_path), &target_path2, &meta_dir);
        }

        // ENOSPC is a valid error from rename(); remove instead of rename in that case
        if let Err(err) = &error
            && (s3lite_errkit::has(err, &StorageError::DiskFull) || is_sys_err_no_space(err)) {
                // Avoid the immediate purge since not needed
                return if recursive { remove_directory_tree(&*self.host, file_path) } else { remove_entries(&*self.host, file_path) };
            }

        error?;

        // immediately purge the target
        if immediate_purge || self.disk_almost_filled() {
            self.purge_trash_targets([target_path, target_path2]);
        }
        Ok(())
    }

// Hands the targets that were moved to the trash over to the immediate purge.
    pub(super) fn purge_trash_targets(&self, targets: [String; 2]) {
        for target in targets {
            if target == "" {
                continue;
            }
            if self.immediate_purge.try_send(target.clone()).is_err() {
                // Too much back pressure, we will perform the delete
                // blocking at this point we need to serialize operations.
                let _ = remove_directory_tree(&*self.host, &target);
            }
        }
    }

pub(crate) async fn read_all_data(&self, ctx: &Ctx, volume: &str, volume_dir: &str, file_path: &str) -> Result<Vec<u8>> {
        let (data, _) = self.read_all_data_with_dm_time(ctx, volume, volume_dir, file_path)?;
        Ok(data)
    }

pub(crate) async fn move_to_trash(&self, file_path: &str, recursive: bool, immediate_purge: bool) -> Result<()> {
        let w = xioutil::new_deadline_worker(self.host.drive_max_timeout());
        // TODO(port): DeadlineWorker.Run needs a 'static closure; s/filePath are passed by raw pointer (they outlive the awaited call).
        let sp = SendPtr(self as *const XlStorage);
        let file_path = file_path.to_string();
        w.run(move || -> Result<()> {
            let storage = sp.get();
            storage.move_to_trash_no_deadline(&file_path, recursive, immediate_purge)
        }).await
    }
}
