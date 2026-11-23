use parking_lot::RwLock as RWMutex;
use s3lite_service_core::cmd::HostPorts;
use crate::cmd::{
    AppState, BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_REPLICATION_CONFIG,
    BUCKET_TARGETS_FILE, BucketConfigChange, BucketMetadata, BucketMetadataUpdate, NotifyState,
    ReplState, ReplicationNote, apply_bucket_config, bg_context, bucket_config_update_only,
    bucket_targets_kms_context, encrypt_bucket_metadata, ensure_bucket_metadata_created,
    is_replicated_bucket_config, load_bucket_metadata_parse, local_bucket_config_updated_at,
    lock_bucket_metadata, log_bucket_config_replication,
};
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use s3lite_types::cmd::BucketOptions;
use anyhow::{Error, Result, anyhow};
use s3lite_types::domain::types::{PeerError, RequestError};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use s3lite_s3client::pkg::set;
use crate::lowered::cmd_bucket_metadata_sys_time_is_zero::bucket_metadata_sys_data::BucketMetadataSysData;
use crate::lowered::cmd_bucket_metadata_sys_time_is_zero::bucket_loads::BucketLoads;
use crate::lowered::cmd_bucket_metadata_sys_time_is_zero::lifecycle_delete::lifecycle_delete_config;

// BucketMetadataSys captures all bucket metadata for a given cluster.
pub struct BucketMetadataSys {
    // The state this system works on (config for the target encryption, runtime flags, locks).
    pub app: &'static AppState,
    pub host: HostPorts<'static>,
    pub obj_api: RWMutex<Option<Arc<dyn ObjectLayer>>>,

    pub rw_mutex: RWMutex<BucketMetadataSysData>,
    pub group: Arc<BucketLoads>,
    // The notification context: the peer fan-out and the event notifier this system reports bucket changes to.
    pub notify: &'static NotifyState,
    // The replication context: the bucket targets and the bandwidth monitor a bucket's metadata change updates.
    pub repl: &'static ReplState,
    // The system directory of the deployment (its volumes carry no bucket metadata).
    pub sys: SysDirs,
}

impl BucketMetadataSys {
// Count returns number of bucket metadata map entries.
    pub fn count(&self) -> usize {
        let sys = self.rw_mutex.read();

        sys.metadata_map.len()
    }

// Remove bucket metadata from memory.
    pub fn remove_entries(&self, buckets: &[String]) {
        let mut sys = self.rw_mutex.write();
        for bucket in buckets {
            self.group.forget(bucket);
            sys.metadata_map.remove(bucket);
            sys.clear_load_failure(bucket);
            self.repl.bucket_monitor.delete_bucket(bucket);
        }
        drop(sys);
    }

// RemoveStaleBuckets removes all stale buckets in memory that are not on disk.
    pub fn remove_stale_buckets(&self, disk_buckets: &set::StringSet) {
        let mut sys = self.rw_mutex.write();

        let keys: Vec<String> = sys.metadata_map.keys().cloned().collect();
        for bucket in keys {
            if disk_buckets.includes(&bucket) {
                continue;
            } // doesn't exist on disk remove from memory.
            sys.metadata_map.remove(&bucket);
            self.repl.bucket_monitor.delete_bucket(&bucket);
        }
        let failed: Vec<String> = sys.load_failed.keys().cloned().collect();
        for bucket in failed {
            if !disk_buckets.includes(&bucket) {
                sys.clear_load_failure(&bucket);
            }
        }
    }

// Set - sets a new metadata in-memory.
    // Only a shallow copy is saved and fields with references
    // cannot be modified without causing a race condition,
    // so they should be replaced atomically and not appended to, etc.
    // Data is not persisted to disk.
    pub fn set(&self, bucket: &str, metadata: BucketMetadata) {
        if !self.sys.is_meta_bucket(bucket) {
            let mut sys = self.rw_mutex.write();
            sys.metadata_map.insert(bucket.to_string(), metadata);
            sys.clear_load_failure(bucket);
            drop(sys);
        }
    }
}

impl BucketMetadataSys {
pub async fn update_and_parse(&self, ctx: &Ctx, change: BucketConfigChange<'_>) -> Result<Timestamp> {
        let (update, error) = self.update_and_parse_metadata(ctx, change).await;
        match error {
            Some(error) => Err(error),
            None => Ok(update.updated_at),
        }
    }

// TODO(port): Go returns (result, err) with both populated; Rust returns (result, Option<Error>).
    pub async fn update_and_parse_metadata(&self, ctx: &Ctx, change: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<Error>) {
        match self.commit_change(ctx, change).await {
            Ok(update) => (update, None),
            Err(error) => (BucketMetadataUpdate::default(), Some(error)),
        }
    }

// Persists the change and tells the peers about it once the metadata lock is released.
    pub async fn commit_change(&self, ctx: &Ctx, mut change: BucketConfigChange<'_>) -> Result<BucketMetadataUpdate> {
        let obj_api = self.object_layer_for(change.bucket)?;
        // Load deletions without parsed caches (notably quota), and compare the
        // six replicated fields against the raw document under the same lock.
        if is_replicated_bucket_config(change.file) {
            change.parse = false;
            if bucket_config_update_only(change.file) && change.data.is_empty() {
                return Ok(BucketMetadataUpdate::default());
            }
        }
        let bucket = change.bucket;
        let update = self.update_under_lock(ctx, &obj_api, change).await?;
        if update.changed {
            self.notify.notification_sys.load_bucket_metadata(&bg_context(ctx), bucket).await;
        }
        Ok(update)
    }

// The unchanged update when the change leaves the metadata as it is.
    pub async fn update_under_lock(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, mut change: BucketConfigChange<'_>) -> Result<BucketMetadataUpdate> {
        let (lock_ctx, unlock) = lock_bucket_metadata(self.app, ctx, obj_api, change.bucket).await?;
        let _unlock = scopeguard::guard(unlock, |release| release());
        let mut metadata = self.load_for_update(&lock_ctx, obj_api, change.bucket, change.parse).await?;
        if change.lifecycle_delete {
            change.data = lifecycle_delete_config(&metadata.lifecycle_config_xml)?;
        }
        let Some(updated_at) = self.apply_change(&lock_ctx, obj_api, &mut metadata, &change).await? else {
            return Ok(BucketMetadataUpdate::default());
        };
        self.save_metadata(&lock_ctx, obj_api, &mut metadata).await?;
        Ok(BucketMetadataUpdate { meta: metadata, updated_at, changed: true })
    }

// The metadata of a bucket to update it under the lock.
    pub async fn load_for_update(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, parse: bool) -> Result<BucketMetadata> {
        load_bucket_metadata_parse(self.app, ctx, obj_api, bucket, parse).await
    }

// The object layer, when the server is up and the bucket is not a system one.
    pub fn object_layer_for(&self, bucket: &str) -> Result<Arc<dyn ObjectLayer>> {
        let Some(obj_api) = self.app.infra.object_layer() else {
            return Err(PeerError::ServerNotInitialized.into());
        };
        if self.sys.is_meta_bucket(bucket) {
            return Err(RequestError::InvalidArgument.into());
        }
        Ok(obj_api)
    }

// Puts the change into the metadata; the time stamp the change is recorded with, or None when it leaves the metadata as it is.
    pub async fn apply_change(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, metadata: &mut BucketMetadata, change: &BucketConfigChange<'_>) -> Result<Option<Timestamp>> {
        if !is_replicated_bucket_config(change.file) {
            let updated_at = utc_now();
            self.apply_other_config(metadata, change, updated_at).await?;
            return Ok(Some(updated_at));
        }
        let Some(updated_at) = self.replicated_update_time(ctx, obj_api, metadata, change).await? else {
            return Ok(None);
        };
        Ok(apply_bucket_config(metadata, change.file, &change.data, updated_at)?.then_some(updated_at))
    }

// The files that are not under the site replication ordering contract.
    pub async fn apply_other_config(&self, metadata: &mut BucketMetadata, change: &BucketConfigChange<'_>, updated_at: Timestamp) -> Result<()> {
        match change.file {
            BUCKET_NOTIFICATION_CONFIG => {
                metadata.notification_config_xml = change.data.clone();
                metadata.notification_config_updated_at = updated_at;
            }
            BUCKET_LIFECYCLE_CONFIG => {
                metadata.lifecycle_config_xml = change.data.clone();
                metadata.lifecycle_config_updated_at = updated_at;
            }
            BUCKET_REPLICATION_CONFIG => {
                metadata.replication_config_xml = change.data.clone();
                metadata.replication_config_updated_at = updated_at;
            }
            BUCKET_TARGETS_FILE => self.encrypt_bucket_targets(metadata, &change.data, updated_at).await?,
            file => return Err(anyhow!("Unknown bucket {} metadata update requested {file}", change.bucket)),
        }
        Ok(())
    }

pub async fn encrypt_bucket_targets(&self, metadata: &mut BucketMetadata, data: &[u8], updated_at: Timestamp) -> Result<()> {
        let kms_context = bucket_targets_kms_context(&metadata.name);
        let (encrypted, encrypted_meta) = encrypt_bucket_metadata(self.app.host_ports(), self.app.host_ports(), &metadata.name, data, kms_context)
            .await
            .map_err(|error| anyhow!("Error encrypting bucket target metadata {error}"))?;
        metadata.bucket_targets_config_json = encrypted;
        metadata.bucket_targets_config_meta_json = encrypted_meta;
        metadata.bucket_targets_config_updated_at = updated_at;
        metadata.bucket_targets_config_meta_updated_at = updated_at;
        Ok(())
    }

// The time stamp a replicated change is recorded with: the source time of the event, or a local one when the
    // event has none. None when the change predates the creation of the bucket.
    pub async fn replicated_update_time(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, metadata: &mut BucketMetadata, change: &BucketConfigChange<'_>) -> Result<Option<Timestamp>> {
        let log_note = |reason: &str, source_time: Timestamp, created: Timestamp, detail: &str| {
            log_bucket_config_replication(ctx, ReplicationNote { bucket: change.bucket, file: change.file, reason, source_time, created, detail });
        };
        if let Err(error) = ensure_bucket_metadata_created(ctx, obj_api, metadata).await {
            log_note("indeterminate", change.source_time.unwrap_or_default(), metadata.created, &error.to_string());
            return Err(error);
        }
        let updated_at = match change.source_time {
            Some(source_time) if !source_time.is_zero() => source_time,
            legacy_zero => {
                if let Some(source_time) = legacy_zero {
                    log_note("legacy-zero", source_time, metadata.created, "assigned local source time");
                }
                local_bucket_config_updated_at(&*metadata, change.file, utc_now())
            }
        };
        if updated_at < metadata.created {
            log_note("before-created", updated_at, metadata.created, "peer event");
            return Ok(None);
        }
        Ok(Some(updated_at))
    }

pub async fn save(&self, ctx: &Ctx, mut metadata: BucketMetadata) -> Result<()> {
        let obj_api = self.object_layer_for(&metadata.name)?;

        self.save_metadata(ctx, &obj_api, &mut metadata).await?;

        self.notify.notification_sys.load_bucket_metadata(&bg_context(ctx), &metadata.name).await; // Do not use caller context here
        Ok(())
    }

// saveMetadata persists and publishes metadata locally. Callers performing a
    // read-modify-write must hold metadata.lock and release it before peer fan-out.
    pub async fn save_metadata(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, metadata: &mut BucketMetadata) -> Result<()> {
        // A writer may have queued for metadata.lock before DeleteBucket completed.
        // Recheck the physical bucket under that lock, before recreating metadata.
        obj_api.get_bucket_info(ctx, &metadata.name, BucketOptions { no_metadata: true, ..Default::default() }).await?;
        metadata.save(self.app.host_ports(), ctx, obj_api).await?;
        self.set(&metadata.name, metadata.clone());
        Ok(())
    }
}

impl BucketMetadataSys {
// Delete delete the bucket metadata for the specified bucket.
    // must be used by all callers instead of using Update() with nil configData.
    pub async fn delete(&self, ctx: &Ctx, bucket: &str, config_file: &str) -> Result<Timestamp> {
        let mut change = BucketConfigChange::new(bucket, config_file, Vec::new()).unparsed();
        change.lifecycle_delete = config_file == BUCKET_LIFECYCLE_CONFIG;
        self.update_and_parse(ctx, change).await
    }
}
