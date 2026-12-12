use crate::{ConfigError, ObjectInfo, ObjectOptions, decrypt_data_with, delete_config, read_config_with_metadata, save_config};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::IamRevision;
use crate::iam_object_store::iam_object_store::IAMObjectStore;
use crate::removed_records::{removal_stands, removals_are_real, removed_path};

impl IAMObjectStore {
    // Where the removal of the record at `path` is kept: only on a volume shared with the original server.
    pub(super) fn kept_removal(&self, path: &str) -> Option<String> {
        removed_path(path).filter(|_| removals_are_real(self.api().sys_dirs()))
    }

    // A removal that is already recorded is carried out again: the record may still be there, after a stop or a failed
    // deletion between the two steps.
    pub(super) async fn finish_kept_removal(&self, ctx: &Ctx, path: &str) -> Result<()> {
        let Some(removed) = self.kept_removal(path) else {
            return Ok(());
        };
        let (data, _) = self.read_record(ctx, path).await?;
        let plain = decrypt_data_with(&self.auth, ctx, &data, path).await?;
        if serde_json::from_slice::<IamRevision>(&plain).unwrap_or_default().deleted {
            save_config(ctx, &self.api(), &removed, &data).await?;
            delete_config(ctx, &self.api(), path).await?;
        }
        Ok(())
    }

    // The stored record: on a shared volume the kept removal in its place, unless the record is newer than the removal.
    pub(super) async fn read_record(&self, ctx: &Ctx, path: &str) -> Result<(Vec<u8>, ObjectInfo)> {
        let live = read_config_with_metadata(ctx, &self.api(), path, ObjectOptions::default()).await;
        let Some(removed) = self.kept_removal(path) else {
            return live;
        };
        let removal = match read_config_with_metadata(ctx, &self.api(), &removed, ObjectOptions::default()).await {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => return live,
            removal => removal?,
        };
        let live = match live {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => return Ok(removal),
            live => live?,
        };
        let plain_live = decrypt_data_with(&self.auth, ctx, &live.0, path).await?;
        let plain_removal = decrypt_data_with(&self.auth, ctx, &removal.0, path).await?;
        if removal_stands(&plain_live, &live.1.mod_time, &plain_removal) {
            return Ok(removal);
        }
        // the record is newer, but the boundary of the removal still revokes what is older than it
        self.index.observe(path, &plain_removal);
        Ok(live)
    }
}
