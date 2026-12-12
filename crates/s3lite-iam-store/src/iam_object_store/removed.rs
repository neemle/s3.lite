use crate::domain::kernel::pathx;
use crate::iam_object_store::iam_config::list_iam_config_items;
use crate::{ConfigError, ObjectInfo, ObjectOptions, decrypt_data_with, delete_config, read_config_with_metadata, save_config};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::IamRevision;
use crate::iam_object_store::iam_object_store::IAMObjectStore;
use crate::removed_records::{KeptRemoval, REMOVED_PREFIX, key_is_never_reused, record_path, removal_stands, removals_are_real, removed_path};

impl IAMObjectStore {
    // The names of the identities stored below `prefix`.
    pub(crate) async fn identity_names(&self, ctx: &Ctx, prefix: &str) -> Result<Vec<String>> {
        Ok(self.identity_paths(ctx, prefix).await?.iter().map(|item| pathx::dir(item)).collect())
    }

    // The paths of the records stored below `prefix`, relative to it.
    async fn identity_paths(&self, ctx: &Ctx, prefix: &str) -> Result<Vec<String>> {
        let ctx = ctx.child();
        let _cancel = scopeguard::guard((), |_| ctx.cancel());
        let mut items = list_iam_config_items(&ctx, self.obj_api.clone().unwrap(), prefix);
        let mut paths = Vec::new();
        while let Some(item) = items.recv().await {
            if let Some(error) = item.err {
                return Err(error);
            }
            paths.push(item.item);
        }
        Ok(paths)
    }

    // Every removal kept on the volume, one outcome each: one that cannot be read does not hide the others.
    pub(crate) async fn kept_removals(&self, ctx: &Ctx) -> Result<Vec<Result<KeptRemoval>>> {
        let names = self.identity_paths(ctx, REMOVED_PREFIX).await?;
        let mut removals = Vec::new();
        for name in names {
            removals.push(self.kept_removal_at(ctx, &format!("{REMOVED_PREFIX}{name}")).await);
        }
        Ok(removals)
    }

    async fn kept_removal_at(&self, ctx: &Ctx, removed: &str) -> Result<KeptRemoval> {
        let path = record_path(removed);
        let (data, _) = read_config_with_metadata(ctx, &self.api(), removed, ObjectOptions::default()).await?;
        let plain = decrypt_data_with(&self.auth, ctx, &data, &path).await?;
        let record_left = match read_config_with_metadata(ctx, &self.api(), &path, ObjectOptions::default()).await {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => false,
            live => live.map(|_| true)?,
        };
        Ok(KeptRemoval { removal: serde_json::from_slice(&plain).unwrap_or_default(), path, record_left })
    }

    // Where the removal of the record at `path` is kept: only on a volume shared with the original server.
    pub(super) fn kept_removal(&self, path: &str) -> Option<String> {
        removed_path(path).filter(|_| removals_are_real(self.api().sys_dirs()))
    }

    // A removal that is already recorded is carried out again: the record may still be there, after a stop or a failed
    // deletion between the two steps.
    pub(crate) async fn finish_kept_removal(&self, ctx: &Ctx, path: &str) -> Result<()> {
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
        if key_is_never_reused(path) {
            return Ok(removal);
        }
        let live = match live {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => return Ok(removal),
            live => live?,
        };
        let plain_live = decrypt_data_with(&self.auth, ctx, &live.0, path).await?;
        let plain_removal = decrypt_data_with(&self.auth, ctx, &removal.0, path).await?;
        Ok(if removal_stands(&plain_live, &live.1.mod_time, &plain_removal) { removal } else { live })
    }
}
