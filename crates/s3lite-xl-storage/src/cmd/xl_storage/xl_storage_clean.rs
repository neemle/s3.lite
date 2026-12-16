use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::{is_xl2_v1_format, meta_data_pool_put, XlMetaV2};
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::Journal;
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
use crate::cmd::xl_storage::metadata_format::metadata_format;
use crate::cmd::xl_storage::XlStorage;

/// Drops the inline entries whose name no version refers to and tells whether it dropped any.
pub(super) fn forget_unreferenced_inline(journal: &mut Journal, referenced: &[Vec<u8>]) -> bool {
    let kept: HashSet<&[u8]> = referenced.iter().map(Vec::as_slice).collect();
    let before = journal.inline.len();
    journal.inline.retain(|item| kept.contains(item.key.as_slice()));
    let dropped = journal.inline.len() < before;
    if dropped {
        journal.inline_tail.clear();
    }
    dropped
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
        // A record the codec reproduces byte for byte is cleaned through it. Any other one (an older form, a version it
        // does not accept, anything it would write differently) is read and written as before.
        let format = metadata_format(self.host.xl_meta_settings());
        let cleaned = match format.decode_written(&buffer) {
            Some((mut journal, referenced)) => {
                let names = referenced.iter().map(|name| String::from_utf8_lossy(name).into_owned()).collect();
                self.delete_stray_data_dirs(ctx, &volume_dir, path, || Ok(names)).await?;
                forget_unreferenced_inline(&mut journal, &referenced)
                    .then(|| format.encode(&journal).expect("a decoded journal encodes"))
            }
            None => self.clean_as_stored(ctx, &volume_dir, path, &buffer).await?,
        };
        let Some(wbuf) = cleaned else {
            meta_data_pool_put(buffer);
            return Ok(());
        };
        // The metadata that goes back to the drive is the cleaned one, not the bytes that were read.
        let result = self.replace_xl_meta(ctx, volume, path, &wbuf).await;
        meta_data_pool_put(wbuf);
        meta_data_pool_put(buffer);
        result
    }

    /// Cleans with the server's own reading of the record and returns the metadata to write, when it changed.
    pub(super) async fn clean_as_stored(&self, ctx: &Ctx, volume_dir: &str, path: &str, buffer: &[u8]) -> Result<Option<Vec<u8>>> {
        let mut xl = XlMetaV2::with_settings(self.host.xl_meta_settings());
        xl.load_or_convert(buffer)?;
        let want_dirs = self.delete_stray_data_dirs(ctx, volume_dir, path, || xl.get_data_dirs()).await?;

        // Do the same for inline data
        // The list of the inline keys fails only for a section that is not valid, which a loaded xl.meta never has
        // (see marshal_xl_meta).
        let stale_inline = stale_inline_entries(&xl, &want_dirs).expect("the inline data of a loaded xl.meta is valid");

        // Delete excessive inline entries.
        let dir_refs: Vec<&str> = stale_inline.iter().map(String::as_str).collect();
        // The list names a key that is not UTF-8 by its lossy form, which only a removal of many names matches. No writer
        // produces such a key, but the checksum of xl.meta does not cover the inline data.
        let removed = !dir_refs.is_empty() && xl.data.remove(&dir_refs);
        Ok(removed.then(|| marshal_xl_meta(&xl)))
    }

/// deleteStrayDataDirs deletes the UUID-named directories of an object that its metadata does not reference and
    /// returns the names the metadata does reference.
    pub(super) async fn delete_stray_data_dirs(&self, ctx: &Ctx, volume_dir: &str, path: &str, referenced: impl FnOnce() -> Result<Vec<String>> + Send) -> Result<Vec<String>> {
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
