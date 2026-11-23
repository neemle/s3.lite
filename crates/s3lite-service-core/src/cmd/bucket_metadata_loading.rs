#![warn(unused_must_use)]
use crate::cmd::app_state::buckets;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_types::bucket_meta_types::{
    BucketMetadata, BucketMetadataError, BucketMetadataLockedBucket, bucket_metadata_lock_held,
    read_bucket_metadata,
};
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::RWLocker;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::cmd::BucketsState;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use anyhow::Error;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::AppState;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::BucketOptions;
use s3lite_etcd::cmd::ConfigError;
use anyhow::Result;
use anyhow::anyhow;
use crate::cmd::internal_log_once_if;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;

pub async fn lock_bucket_metadata(app: &AppState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, bucket: &str) -> Result<(Ctx, Box<dyn FnOnce() + Send>)> {
    lock_bucket_metadata_with_timeout(&app.buckets, ctx, object_api, bucket, &app.infra.operation_timeout).await
}

pub async fn lock_bucket_metadata_with_timeout(buckets: &BucketsState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, bucket: &str, timeout: &DynamicTimeout) -> Result<(Ctx, Box<dyn FnOnce() + Send>)> {
    let lock = object_api.new_ns_lock(object_api.sys_dirs().meta(), &[&path_join(&[BUCKET_META_PREFIX, bucket, "metadata.lock"])]);
    if let Some(hook) = buckets.lock_bucket_metadata_acquire_hook.load_full() {
        (*hook)(bucket);
    }
    let lkctx = lock.get_lock(ctx, timeout).await?;
    let ctx = lkctx.context().with_value(BucketMetadataLockedBucket(bucket.to_string()));
    Ok((ctx, Box::new(move || lock.unlock_exclusive(lkctx))))
}

// TODO(port): Go returns (b, err) with both populated; Rust returns Result<BucketMetadata> (b dropped on error).
pub async fn load_bucket_metadata_parse(app: &AppState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, bucket: &str, parse: bool) -> Result<BucketMetadata> {
    BucketMetadataLoad { app, ctx, object_api, bucket, parse }.run().await
}

/// One load of the metadata of a bucket. It migrates the legacy configuration files and the unencrypted remote targets it meets.
struct BucketMetadataLoad<'load> {
    app: &'load AppState,
    ctx: &'load Ctx,
    object_api: &'load Arc<dyn ObjectLayer>,
    bucket: &'load str,
    parse: bool,
}

impl BucketMetadataLoad<'_> {
    async fn run(&self) -> Result<BucketMetadata> {
        let (mut metadata, error) = read_bucket_metadata(self.ctx, self.object_api, self.bucket).await;
        metadata.name = self.bucket.to_string(); // in-case parsing failed for some reason, make sure bucket name is not empty.
        match error {
            Some(error) if !s3lite_errkit::has(&error, &ConfigError::NotFound) => return Err(error),
            Some(_) => {}
            None => metadata.default_timestamps(),
        }

        // If bucket metadata is missing look for legacy files,
        // since we only ever had b.Created as non-zero when
        // migration was complete in 2020-May release. So this
        // a check to avoid migrating for buckets that already
        // have this field set.
        if metadata.created.is_zero()
            && let Some(migrated) = self.migrate_legacy_configs(&mut metadata).await?
        {
            return Ok(migrated);
        }

        if self.parse {
            // nothing to update, parse and proceed.
            metadata.parse_all_configs(self.app.host_ports()).await?;
        }
        if metadata.cors_config_err.is_some() {
            // Keep the rest of the bucket metadata available so an operator can
            // replace or delete a CORS document accepted by an older, more lenient
            // build. Defer unrelated metadata migration until CORS is repaired.
            return Ok(metadata);
        }

        // migrate unencrypted remote targets
        if metadata.targets_need_encryption(self.app.host_ports()) && !bucket_metadata_lock_held(self.ctx, self.bucket) {
            let note = format!("unable to persist encrypted bucket target metadata for {}, using the existing configuration in memory", self.bucket);
            return Ok(self.reload_under_lock(note).await?.unwrap_or(metadata));
        }
        metadata.migrate_target_config(self.app.host_ports(), self.ctx, self.object_api).await?;
        Ok(metadata)
    }

    // Brings the legacy configuration files into the metadata. The metadata of the load that migrated them under
    // the lock is returned when this load did not hold the lock itself.
    async fn migrate_legacy_configs(&self, metadata: &mut BucketMetadata) -> Result<Option<BucketMetadata>> {
        let configs = metadata.get_all_legacy_configs(self.ctx, self.object_api).await?;
        if configs.is_empty() {
            return Ok(None);
        }
        if bucket_metadata_lock_held(self.ctx, self.bucket) {
            metadata.convert_legacy_configs(self.app.host_ports(), self.ctx, self.object_api, &configs).await?;
            return Ok(None);
        }
        let note = format!("unable to persist bucket metadata migration for {}, using the legacy configuration in memory", self.bucket);
        let migrated = self.reload_under_lock(note).await?;
        if migrated.is_none() {
            metadata.apply_legacy_configs(&configs);
        }
        Ok(migrated)
    }

    // Loads the metadata again while holding the metadata lock, which persists what the load migrates.
    // None when the lock is unavailable: that is logged with the note and the caller goes on with what it has.
    async fn reload_under_lock(&self, unavailable_note: String) -> Result<Option<BucketMetadata>> {
        match self.load_under_lock().await {
            Ok(migrated) => Ok(Some(migrated)),
            Err(error) if s3lite_errkit::has(&error, &BucketMetadataError::BucketMetadataMigrationLockUnavailable) => {
                internal_log_once_if(self.ctx, anyhow!("{unavailable_note}: {error}"), &("bucket-metadata-migration-lock-".to_string() + self.bucket), &[]);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    async fn load_under_lock(&self) -> Result<BucketMetadata> {
        let timeout = &self.app.buckets.bucket_metadata_migration_timeout;
        let (ctx, unlock) = lock_bucket_metadata_with_timeout(&self.app.buckets, self.ctx, self.object_api, self.bucket, timeout)
            .await
            // The caller tells this failure by its type (`reload_under_lock`): any failure of the lock is the same one.
            .map_err(|_| Error::from(BucketMetadataError::BucketMetadataMigrationLockUnavailable))?;
        let _unlock = scopeguard::guard(unlock, |release| release());
        self.object_api.get_bucket_info(&ctx, self.bucket, BucketOptions { no_metadata: true, ..Default::default() }).await?;
        Box::pin(load_bucket_metadata_parse(self.app, &ctx, self.object_api, self.bucket, self.parse)).await
    }
}
