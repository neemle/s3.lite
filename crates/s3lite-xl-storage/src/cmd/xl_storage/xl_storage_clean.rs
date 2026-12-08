use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::{
    XlMetaV2, is_xl2_v1_format, meta_data_pool_put,
};
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::xl_storage_disk_id_check::disk_health_check_ok;
use crate::cmd::os_unix::read_dir_fn;
use std::collections::HashSet;
use uuid::Uuid;
use crate::cmd::xl_storage::error_glob::{abandoned_base_dir, marshal_xl_meta, stale_inline_entries};
use crate::cmd::xl_storage::XlStorage;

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
        let mut xl = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl.load_or_convert(&buffer)?;
        let want_dirs = self.delete_stray_data_dirs(ctx, &volume_dir, path, &xl).await?;

        // Do the same for inline data
        // The list of the inline keys fails only for a section that is not valid, which a loaded xl.meta never has
        // (see marshal_xl_meta).
        let stale_inline = stale_inline_entries(&xl, &want_dirs).expect("the inline data of a loaded xl.meta is valid");

        // Nothing to delete
        if stale_inline.is_empty() {
            return Ok(());
        }

        // Delete excessive inline entries.
        let dir_refs: Vec<&str> = stale_inline.iter().map(std::string::String::as_str).collect();
        // The list names a key that is not UTF-8 by its lossy form, which no stored key matches. No writer produces such
        // a key, but the checksum of xl.meta does not cover the inline data: a damaged file is left as it is.
        if !xl.data.remove(&dir_refs) {
            meta_data_pool_put(buffer);
            return Ok(());
        }
        // The metadata that goes back to the drive is the cleaned one, not the bytes that were read.
        let wbuf = marshal_xl_meta(&xl);
        let result = self.write_all(ctx, volume, &path_join(&[path, XL_STORAGE_FORMAT_FILE]), wbuf.clone()).await;
        meta_data_pool_put(wbuf);
        meta_data_pool_put(buffer);
        result
    }

/// deleteStrayDataDirs deletes the UUID-named directories of an object that its metadata does not reference and
    /// returns the data directories the metadata does reference.
    pub(super) async fn delete_stray_data_dirs(&self, ctx: &Ctx, volume_dir: &str, path: &str, xl: &XlMetaV2) -> Result<Vec<String>> {
        let base_dir = abandoned_base_dir(volume_dir, path);
        let mut found_dirs: HashSet<String> = HashSet::with_capacity(xl.versions.len());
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
        let want_dirs = xl.get_data_dirs()?;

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
