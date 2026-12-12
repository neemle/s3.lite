use crate::decrypt_data_with;
use crate::domain::kernel::pathx;
use crate::iam_etcd_store::etcd_kvs::extract_path_prefix_and_suffix;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_etcd::KeyValue;
use s3lite_etcd::cmd::{ConfigError, delete_key_etcd, read_key_etcd, save_key_etcd};
use s3lite_types::reloc::iam::IamRevision;
use s3lite_time::Timestamp;
use crate::iam_etcd_store::iam_etcd_store::IAMEtcdStore;
use crate::removed_records::{KeptRemoval, REMOVED_PREFIX, key_is_never_reused, record_path, removal_stands, removals_are_real, removed_path};

impl IAMEtcdStore {
    // Where the removal of the record at `path` is kept: only in a store shared with the original server.
    pub(super) fn kept_removal(&self, path: &str) -> Option<String> {
        removed_path(path).filter(|_| removals_are_real(&self.auth.host.node.sys_dirs()))
    }

    // Whether the stored removal is the last word about the stored record of `path` (both as they are stored).
    async fn removal_wins(&self, ctx: &Ctx, path: &str, live: &[u8], removal: &[u8]) -> Result<bool> {
        if key_is_never_reused(path) {
            return Ok(true);
        }
        let live = decrypt_data_with(&self.auth, ctx, live, path).await?;
        let removal = decrypt_data_with(&self.auth, ctx, removal, path).await?;
        Ok(removal_stands(&live, &Timestamp::default(), &removal))
    }

    // A removal that is already recorded is carried out again: the record may still be there, after a stop or a failed
    // deletion between the two steps.
    pub(crate) async fn finish_kept_removal(&self, ctx: &Ctx, path: &str) -> Result<()> {
        let Some(removed) = self.kept_removal(path) else {
            return Ok(());
        };
        let data = self.read_record(ctx, path).await?;
        let plain = decrypt_data_with(&self.auth, ctx, &data, path).await?;
        if serde_json::from_slice::<IamRevision>(&plain).unwrap_or_default().deleted {
            // one that is kept already is not written again: a rewrite would drop the lease it expires by
            if read_key_etcd(ctx, &self.client, &removed).await.ok().as_ref() != Some(&data) {
                save_key_etcd(ctx, &self.client, &removed, &data, &[]).await?;
            }
            delete_key_etcd(ctx, &self.client, path).await?;
        }
        Ok(())
    }

    // Every removal kept in the store, one outcome each: one that cannot be read does not hide the others.
    pub(crate) async fn kept_removals(&self, ctx: &Ctx) -> Result<Vec<Result<KeptRemoval>>> {
        let entries = self.client.get_prefix(REMOVED_PREFIX, false).await?;
        let mut removals = Vec::new();
        for entry in entries {
            removals.push(self.kept_removal_of(ctx, record_path(&entry.key), &entry.value).await);
        }
        Ok(removals)
    }

    async fn kept_removal_of(&self, ctx: &Ctx, path: String, data: &[u8]) -> Result<KeptRemoval> {
        let plain = decrypt_data_with(&self.auth, ctx, data, &path).await?;
        let record_left = match read_key_etcd(ctx, &self.client, &path).await {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => false,
            live => live.map(|_| true)?,
        };
        Ok(KeptRemoval { removal: serde_json::from_slice(&plain).unwrap_or_default(), path, record_left })
    }

    // The names of the identities stored below `prefix`.
    pub(crate) async fn identity_names(&self, ctx: &Ctx, prefix: &str) -> Result<Vec<String>> {
        let entries = self.records_below(ctx, prefix, true).await?;
        Ok(entries.iter().map(|entry| extract_path_prefix_and_suffix(&entry.key, prefix, &pathx::base(&entry.key))).collect())
    }

    // The stored record: on a shared store the kept removal in its place, unless the record is newer than the removal.
    pub(super) async fn read_record(&self, ctx: &Ctx, path: &str) -> Result<Vec<u8>> {
        let live = read_key_etcd(ctx, &self.client, path).await;
        let Some(removed) = self.kept_removal(path) else {
            return live;
        };
        let removal = match read_key_etcd(ctx, &self.client, &removed).await {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => return live,
            removal => removal?,
        };
        let live = match live {
            Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => return Ok(removal),
            live => live?,
        };
        Ok(if self.removal_wins(ctx, path, &live, &removal).await? { removal } else { live })
    }

    // The entries below `prefix`, and in a shared store the removals kept for it, each under the key of its record.
    pub(super) async fn records_below(&self, ctx: &Ctx, prefix: &str, keys_only: bool) -> Result<Vec<KeyValue>> {
        let mut entries = self.client.get_prefix(prefix, keys_only).await?;
        let Some(removed) = self.kept_removal(prefix) else {
            return Ok(entries);
        };
        for mut removal in self.client.get_prefix(&removed, keys_only).await? {
            removal.key = record_path(&removal.key);
            let Some(live) = entries.iter_mut().find(|entry| entry.key == removal.key) else {
                entries.push(removal);
                continue;
            };
            if !keys_only && self.removal_wins(ctx, &removal.key, &live.value, &removal.value).await? {
                live.value = removal.value;
            }
        }
        Ok(entries)
    }
}
