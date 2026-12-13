use crate::cmd::os_instrumented::{fdatasync, open};
use crate::cmd::xl_storage::{WriteSpec, XlStorage};
use crate::prelude::Result;
use crate::support::file_err;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;

impl XlStorage {
    /// Stores the changed xl.meta of the object at `path`: the new one is flushed aside and renamed over the old one,
    /// which stays whole on the drive until then. The directory is flushed before the call answers, so that the change
    /// is as durable as one written into the file.
    pub(crate) async fn replace_xl_meta(&self, ctx: &Ctx, volume: &str, path: &str, data: &[u8]) -> Result<()> {
        let volume_dir = self.get_vol_dir(volume)?;
        let meta_path = path_join(&[path, XL_STORAGE_FORMAT_FILE]);
        self.write_all_meta(ctx, volume, &meta_path, WriteSpec { data, sync: true, skip_parent: "" }).await?;
        self.sync_directory(&path_join(&[&volume_dir, path]))
    }

    // Flushes the names a directory holds.
    fn sync_directory(&self, dir_path: &str) -> Result<()> {
        let directory = open(&*self.host, dir_path).map_err(file_err)?;
        fdatasync(&*self.host, &directory, dir_path).map_err(file_err)
    }
}
