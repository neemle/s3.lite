use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    RawFileInfo, XL_STORAGE_FORMAT_FILE_V1,
};
use s3lite_types::cmd::storage_errors::StorageError;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::xl_storage::check_path_length;
use crate::cmd::xl_storage::XlStorage;
use crate::cmd::xl_storage::VolumeFile;

impl XlStorage {
pub(crate) fn read_raw(&self, ctx: &Ctx, file: &VolumeFile<'_>, read_data: bool) -> Result<(Vec<u8>, Timestamp)> {
        let VolumeFile { volume, volume_dir, file_path } = *file;
        let xl_path = path_join(&[file_path, XL_STORAGE_FORMAT_FILE]);
        let mut result: Result<(Vec<u8>, Timestamp)>;
        if read_data {
            result = self.read_all_data_with_dm_time(ctx, volume, volume_dir, &xl_path);
        } else {
            result = self.read_metadata_with_dm_time(ctx, &xl_path).map_err(|error| self.raw_metadata_err(file, error));
        }

        let legacy = {
            let guard = self.r_lock();
            guard.format_legacy
        };

        if legacy && result.as_ref().is_err_and(|error| s3lite_errkit::has(error, &StorageError::FileNotFound)) {
            result = self.read_all_data_with_dm_time(ctx, volume, volume_dir, &path_join(&[file_path, XL_STORAGE_FORMAT_FILE_V1]));
        }

        let (buffer, dm_time) = result?;
        if buffer.is_empty() {
            return Err(StorageError::FileNotFound.into());
        }

        Ok((buffer, dm_time))
    }

// ReadXL reads from path/xl.meta, does not interpret the data it read. This
    // is a raw call equivalent of ReadVersion().
    pub async fn read_xl(&self, ctx: &Ctx, volume: &str, path: &str, read_data: bool) -> Result<RawFileInfo> {
        let volume_dir = self.get_vol_dir(volume)?;

        // Validate file path length, before reading.
        let file_path = path_join(&[&volume_dir, path]);
        check_path_length(&file_path)?;

        let (buffer, _) = self.read_raw(ctx, &VolumeFile { volume, volume_dir: &volume_dir, file_path: &file_path }, read_data)?;
        Ok(RawFileInfo {
            buf: Some(buffer),
        })
    }
}
