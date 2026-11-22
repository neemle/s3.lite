//! Items lowered out of `cmd/admin_heal_ops/part_05_impl_heal_sequence` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::BucketPrefix;
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use s3lite_types::cmd::BucketOptions;
use s3lite_types::reloc::erasure::HealObjectFn;
use crate::cmd::HealOpsError;
use crate::cmd::HealSequence;
use crate::cmd::HealSource;
use anyhow::Result;
use crate::cmd::err_fn_heal_from_api_err;
use crate::cmd::heal_bucket;
use crate::cmd::perform_heal_object;
use crate::cmd::wait_for_low_http_req;
use s3lite_admin_types as admin_types;

impl HealSequence {

    // healSrvSysMeta - heals all files under a given meta prefix, returns a function
    // which in-turn heals the respective meta directory path and any files in int.
    pub fn heal_srv_sys_meta(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>, meta_prefix: &str) -> Box<dyn Fn() -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync> {
        let sequence = self.clone();
        let meta_prefix = meta_prefix.to_string();
        Box::new(move || {
            let sequence = sequence.clone();
            let obj_api = obj_api.clone();
            let meta_prefix = meta_prefix.clone();
            Box::pin(async move {
                // NOTE: Healing on meta is run regardless
                // of any bucket being selected, this is to ensure that
                // meta are always upto date and correct.
                sequence.mutex.write().settings.recursive = true;
                obj_api.heal_objects(&sequence.ctx, BucketPrefix::new(obj_api.sys_dirs().meta(), &meta_prefix), sequence.settings(), sequence.queue_meta_heal_callback()).await
            })
        })
    }

    // The callback that queues a heal task for every meta entry the traversal finds.
    pub fn queue_meta_heal_callback(self: &Arc<Self>) -> HealObjectFn {
        let sequence = self.clone();
        Arc::new(move |bucket: String, object: String, version_id: String, _scan_mode: admin_types::HealScanMode| {
            let sequence = sequence.clone();
            Box::pin(async move { sequence.queue_meta_heal_task(bucket, object, version_id).await })
        })
    }

    // Queues the heal of one meta entry, unless the sequence is being stopped.
    pub async fn queue_meta_heal_task(&self, bucket: String, object: String, version_id: String) -> Result<()> {
        if self.is_quitting() {
            return Err(anyhow::Error::new(HealOpsError::HealStopSignalled));
        }
        self.queue_heal_task(HealSource { bucket, object, version_id, ..Default::default() }, admin_types::HEAL_ITEM_BUCKET_METADATA).await
    }

    // healBuckets - check for all buckets heal or just particular bucket.
    pub async fn heal_buckets(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        if self.is_quitting() {
            return Err(anyhow::Error::new(HealOpsError::HealStopSignalled));
        }

        // 1. If a bucket was specified, heal only the bucket.
        if !self.bucket.is_empty() {
            return self.heal_bucket(obj_api, &self.bucket, false).await;
        }

        let mut buckets = match obj_api.list_buckets(&self.ctx, BucketOptions::default()).await {
            Ok(listed) => listed,
            Err(err) => return Err(err_fn_heal_from_api_err(&self.ctx, err)),
        };

        // Heal latest buckets first.
        buckets.sort_by(|left, right| right.created.cmp(&left.created));

        for bucket in buckets.iter() {
            self.heal_bucket(obj_api.clone(), &bucket.name, false).await?;
        }

        Ok(())
    }

    // healBucket - traverses and heals given bucket
    pub async fn heal_bucket(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>, bucket: &str, buckets_only: bool) -> Result<()> {
        self.queue_heal_task(HealSource { bucket: bucket.to_string(), ..Default::default() }, admin_types::HEAL_ITEM_BUCKET).await?;

        if buckets_only {
            return Ok(());
        }

        let sequence = self.clone();
        let heal_object: HealObjectFn = Arc::new(move |bucket: String, object: String, version_id: String, scan_mode: admin_types::HealScanMode| {
            let sequence = sequence.clone();
            Box::pin(async move { sequence.perform_heal_object(&bucket, &object, &version_id, scan_mode).await })
        });
        if let Err(error) = obj_api.heal_objects(&self.ctx, BucketPrefix::new(bucket, &self.object), self.settings(), heal_object).await {
            return Err(err_fn_heal_from_api_err(&self.ctx, error));
        }
        Ok(())
    }

    // healObject - heal the given object and record result
    pub async fn perform_heal_object(&self, bucket: &str, object: &str, version_id: &str, _scan_mode: admin_types::HealScanMode) -> Result<()> {
        if self.is_quitting() {
            return Err(anyhow::Error::new(HealOpsError::HealStopSignalled));
        }

        let err = self.queue_heal_task(HealSource {
            bucket: bucket.to_string(),
            object: object.to_string(),
            version_id: version_id.to_string(),
            opts: Some(self.settings()),
            ..Default::default()
        }, admin_types::HEAL_ITEM_OBJECT).await;

        // Wait and proceed if there are active requests
        wait_for_low_http_req(self.app).await;

        err
    }
}
