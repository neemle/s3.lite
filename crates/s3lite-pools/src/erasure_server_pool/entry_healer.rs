use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::pkg::wildcard;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;

// EntryHealer heals the versions of the entries that a listing finds.
pub(super) struct EntryHealer {
    pub(super) pools: Arc<ErasureServerPools>,
    pub(super) ctx: Ctx,
    pub(super) options: admin_types::HealOpts,
    pub(super) heal_object_fn: HealObjectFn,
}

impl EntryHealer {
pub(super) async fn heal(&self, bucket: String, entry: MetaCacheEntry, scan_mode: admin_types::HealScanMode) -> Result<()> {
        let mut entry = entry;
        if entry.is_dir() {
            return Ok(());
        }
        // We might land at .metacache, .trash, .multipart
        // no need to heal them skip, only when bucket
        // is '.minio.sys'
        if bucket == self.pools.sys().meta() && ["buckets/*/.metacache/*", "tmp/*", "multipart/*", "tmp-old/*"].iter().any(|pattern| wildcard::match_(pattern, &entry.name)) {
            return Ok(());
        }
        let Ok(versions) = entry.all_file_info_versions(&bucket) else {
            return (self.heal_object_fn)(bucket.clone(), entry.name.clone(), String::new(), scan_mode).await;
        };
        if self.options.remove && !self.options.dry_run
            && let Err(err) = self.pools.check_abandoned_parts(&self.ctx, &bucket, &entry.name, self.options.clone()).await {
                healing_log_if(&self.ctx, Some(&anyhow!("unable to check object {}/{} for abandoned data: {}", bucket, entry.name, err)), &[]);
            }
        for version in versions.versions.iter() {
            let healed = (self.heal_object_fn)(bucket.clone(), version.name.clone(), version.version_id.clone(), scan_mode).await;
            if let Err(err) = healed
                && !is_err_object_not_found(&err) && !is_err_version_not_found(&err) {
                    return Err(err);
                }
        }

        Ok(())
    }
}
