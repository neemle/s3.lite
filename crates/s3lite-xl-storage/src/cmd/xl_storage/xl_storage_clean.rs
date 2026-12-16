use crate::cmd::os_unix::read_dir_fn;
use crate::cmd::xl_storage::XlStorage;
use crate::cmd::xl_storage::error_glob::abandoned_base_dir;
use crate::cmd::xl_storage::metadata_format::metadata_format;
use crate::cmd::xl_storage_disk_id_check::disk_health_check_ok;
use crate::domain::kernel::pathx;
use crate::prelude::{Error, Result};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::MetadataError;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::{is_xl2_v1_format, meta_data_pool_put};
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use std::collections::HashSet;
use uuid::Uuid;

/// The error the server answers for a record the codec refuses.
fn refusal(error: MetadataError) -> Error {
    match error {
        MetadataError::Damaged => StorageError::FileCorrupt.into(),
        refused => anyhow!("{refused}"),
    }
}

impl XlStorage {
    // CleanAbandonedData will read metadata of the object on disk
    // and delete any data directories and inline data that isn't referenced in metadata.
    // Metadata itself is not modified, only inline data.
    pub(crate) async fn clean_abandoned_data(&self, ctx: &Ctx, volume: &str, path: &str) -> Result<()> {
        if volume == "" || path == "" {
            return Ok(()); // Ignore
        }

        let volume_dir = self.get_vol_dir(volume)?;
        let meta_path = pathx::join(&[abandoned_base_dir(&volume_dir, path).as_str(), XL_STORAGE_FORMAT_FILE]);
        let buffer = self.read_all_data(ctx, volume, &volume_dir, &meta_path).await?;
        // defer metaDataPoolPut(buf)

        if !is_xl2_v1_format(&buffer) {
            return Ok(());
        }
        let format = metadata_format(self.host.xl_meta_settings());
        let record = format.read_stored(&buffer).map_err(refusal)?;
        let referenced = || format.stored_names(&record).map_err(refusal);
        let names = self.delete_stray_data_dirs(ctx, &volume_dir, path, &referenced).await?;
        let Some(wbuf) = format.drop_unreferenced(&record, &names) else {
            meta_data_pool_put(buffer);
            return Ok(());
        };
        // The metadata that goes back to the drive is the cleaned one, not the bytes that were read.
        let result = self.replace_xl_meta(ctx, volume, path, &wbuf).await;
        meta_data_pool_put(wbuf);
        meta_data_pool_put(buffer);
        result
    }

    /// deleteStrayDataDirs deletes the UUID-named directories of an object that its metadata does not reference and
    /// returns the names the metadata does reference.
    pub(super) async fn delete_stray_data_dirs(
        &self,
        ctx: &Ctx,
        volume_dir: &str,
        path: &str,
        referenced: &(dyn Fn() -> Result<Vec<String>> + Sync),
    ) -> Result<Vec<String>> {
        let base_dir = abandoned_base_dir(volume_dir, path);
        let mut found_dirs: HashSet<String> = HashSet::new();
        read_dir_fn(&*self.host, &base_dir, |name: String, typ: FileMode| -> Result<()> {
            if !typ.is_dir() {
                return Ok(());
            }
            // See if directory has a UUID name.
            let base = pathx::base(&name);
            if Uuid::parse_str(&base).is_ok() {
                found_dirs.insert(base);
            }
            Ok(())
        })?;

        let want_dirs = referenced()?;

        // Delete all directories we expect to be there.
        for directory in want_dirs.iter() {
            found_dirs.remove(directory);
        }

        // Delete excessive directories.
        // Do not abort on context errors.
        for directory in found_dirs.iter() {
            let to_remove = path_join(&[volume_dir, path, &(directory.clone() + SLASH_SEPARATOR)]);
            let error = self.delete_file(volume_dir, &to_remove, true, true).await;
            disk_health_check_ok(ctx, error.as_ref().err());
            error?;
        }
        Ok(want_dirs)
    }
}
