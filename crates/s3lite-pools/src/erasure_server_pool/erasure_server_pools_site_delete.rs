//! The volumes of a deleted bucket. A delete that site replication carries out removes empty directories only: it may
//! remove the one bucket it names, and it keeps a bucket in which any drive still holds a file.
use crate::prelude::Result;
use crate::{read_bucket_metadata, save_config};
use anyhow::anyhow;
use std::sync::Arc;
use std::time::Duration;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_kernel::domain::kernel::objnames::DELETED_BUCKETS_PREFIX;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::cmd::{DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectLayer, SrBucketDelete};
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;

impl ErasureServerPools {
    /// The bucket-name and metadata locks are held by the caller.
    pub(super) async fn delete_volumes(&self, ctx: &Ctx, bucket: &str, options: &DeleteBucketOptions) -> Result<()> {
        let record = match &options.sr_delete {
            Some(wanted) => Some(self.commit_delete_record(ctx, bucket, wanted.clone(), options.force).await?),
            None => None,
        };
        // The peers answer a bucket that is not there as a bucket that is deleted (s3_peer_sys.rs), so an error here is
        // never BucketNotFound, which is the object layer's name for the volume that is not there.
        self.s3_peer.delete_bucket(ctx, bucket, options.clone()).await?;
        if options.sr_delete_op == MARK_DELETE && !options.force {
            self.restore_unless_gone(ctx, bucket).await?;
        }
        // Finish cleanup after a committed delete even if the client disconnects: the original cleans the metadata
        // before it queues the delete for the peers, so a failure of that queue leaves no metadata of a deleted bucket.
        self.delete_all(&Ctx::background(), self.sys().meta(), &path_join(&[BUCKET_META_PREFIX, bucket])).await;
        // If site replication is configured, hold on to deleted bucket state until sites sync
        if options.sr_delete_op == MARK_DELETE {
            self.mark_bucket_deleted(bucket, record).await?;
        }
        Ok(())
    }

    /// Writes down which bucket the delete removes, before anything of it is removed.
    async fn commit_delete_record(&self, ctx: &Ctx, bucket: &str, mut record: SrBucketDelete, force: bool) -> Result<SrBucketDelete> {
        let obj_api: Arc<dyn ObjectLayer> = self.arc();
        let (metadata, error) = read_bucket_metadata(ctx, &obj_api, bucket).await;
        if error.is_some() || metadata.name != bucket || metadata.created <= Timestamp::epoch() {
            return Err(anyhow!("site replication bucket identity is unknown or changed"));
        }
        let local = record.is_local();
        if local {
            record.target_created_at = metadata.created;
            record.deleted_at = Timestamp::now().max(metadata.created + Duration::from_nanos(1));
        } else if record.target_created_at != metadata.created {
            return Err(anyhow!("site replication bucket identity is unknown or changed"));
        }
        // A delete that a peer asks for, or that is forced, never removes a bucket with object lock.
        if (!local || force) && (metadata.lock_enabled || !metadata.object_lock_config_xml.is_empty()) {
            return Err(StorageError::VolumeNotEmpty.into());
        }
        self.save_delete_record(bucket, &record).await?;
        // Handed back with what this site owes its peers once the delete is done.
        record.retry = local;
        Ok(record)
    }

    async fn save_delete_record(&self, bucket: &str, record: &SrBucketDelete) -> Result<()> {
        let obj_api: Arc<dyn ObjectLayer> = self.arc();
        save_config(&Ctx::background(), &obj_api, &SrBucketDelete::path(bucket), &serde_json::to_vec(record).unwrap_or_default()).await
    }

    /// Makes the bucket again on the drives that removed it when some drive still has it.
    async fn restore_unless_gone(&self, ctx: &Ctx, bucket: &str) -> Result<()> {
        if !self.holds_volume(ctx, bucket).await {
            return Ok(());
        }
        let options = MakeBucketOptions { force_create: true, ..Default::default() };
        self.s3_peer.make_bucket(&Ctx::background(), bucket, options).await?;
        Err(StorageError::VolumeNotEmpty.into())
    }

    async fn holds_volume(&self, ctx: &Ctx, bucket: &str) -> bool {
        let sets = self.server_pools.iter().flat_map(|pool| pool.sets.iter());
        for disk in sets.flat_map(|set| set.get_disks().into_iter().flatten()) {
            if disk.stat_vol(ctx, bucket.to_string()).await.is_ok() {
                return true;
            }
        }
        false
    }

    /// Queues the marker of the deleted bucket; a delete of this site's own is from then on owed to its peers.
    async fn mark_bucket_deleted(&self, bucket: &str, record: Option<SrBucketDelete>) -> Result<()> {
        let marker = path_join(&[self.sys().meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, bucket]);
        let options = MakeBucketOptions { force_create: true, ..Default::default() };
        let made = self.s3_peer.make_bucket(&Ctx::background(), &marker, options).await;
        let Some(record) = record.filter(|record| record.retry) else { return Ok(()) };
        made?;
        self.save_delete_record(bucket, &record).await
    }
}
