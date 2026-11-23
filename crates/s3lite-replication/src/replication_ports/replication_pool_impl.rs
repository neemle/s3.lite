//! The narrow ports of the replication pool forward to its inherent methods.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::bucket_replication::{
    ReplicationPool, enqueue_replication_heal_in, schedule_ilm_expiry_replication_task,
    with_ilm_expiry_replication_in,
};
use crate::replication_ports::slots::ReplicationSchedulingService;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::buckets;
use s3lite_service_core::cmd::hub_ports::{
    ReplicationBacklog, ReplicationResync, ReplicationScheduling, ReplicationWorkers,
    enqueue_replication_heal, schedule_ilm_expiry_replication, with_ilm_expiry_replication,
};
use s3lite_service_core::cmd::replication_types::ResyncOpts;
use s3lite_types::cmd::{ObjectInfo, ReplicateObjectInfo};
use s3lite_types::reloc::usage_cache::{LegacyUsageCache, ReplicationConfig};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::admin_types;
use s3lite_ctx::Ctx;
use std::sync::Arc;

#[async_trait::async_trait]
impl ReplicationScheduling for ReplicationSchedulingService {
    async fn enqueue_replication_heal(&self, ctx: &Ctx, oi: ObjectInfo, rcfg: ReplicationConfig, retry_count: i32) -> ReplicateObjectInfo {
        enqueue_replication_heal_in(self.0, ctx, oi, rcfg, retry_count).await
    }
    fn with_ilm_expiry_replication(&self, ctx: &Ctx, options: &mut ObjectOptions, bucket: &str, object: &str) {
        with_ilm_expiry_replication_in(self.0, ctx, options, bucket, object)
    }
    fn schedule_ilm_expiry_replication(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, source: &ObjectInfo, dobj: &ObjectInfo) {
        schedule_ilm_expiry_replication_task(self.0, ctx, obj_api, source, dobj)
    }
}

#[async_trait::async_trait]
impl ReplicationResync for ReplicationPool {
    async fn start_resync(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, options: ResyncOpts) -> Result<()> {
        self.resyncer.start(ctx, obj_api, options).await
    }
    async fn cancel_resync_id(&self, resync_id: &str) {
        self.resyncer.cancel_resync_id(resync_id).await
    }
    fn init_resync(&self, ctx: &Ctx, buckets: Vec<String>, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        let me = self.me.upgrade().expect("the pool is alive while it is called");
        ReplicationPool::init_resync(&me, ctx, buckets, obj_api)
    }
    async fn delete_resync_metadata(&self, ctx: &Ctx, bucket: &str) {
        ReplicationPool::delete_resync_metadata(self, ctx, bucket).await
    }
}

#[async_trait::async_trait]
impl ReplicationBacklog for ReplicationPool {
    async fn get_mrf(&self, ctx: &Ctx, bucket: &str) -> Result<tokio::sync::mpsc::Receiver<admin_types::ReplicationMRF>> {
        ReplicationPool::get_mrf(self, ctx, bucket).await
    }
}

impl ReplicationWorkers for ReplicationPool {
    fn resize_worker_priority(&self, priority: &str, max_workers: usize, max_l_workers: usize) {
        let me = self.me.upgrade().expect("the pool is alive while it is called");
        ReplicationPool::resize_worker_priority(&me, priority, max_workers, max_l_workers)
    }
    fn active_workers(&self) -> usize {
        ReplicationPool::active_workers(self)
    }
}
