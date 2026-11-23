//! Narrow ports of the replication pool (DOS-102): what the object layer, the lifecycle and scanner loops, the admin and peer
//! APIs, site replication and the notification fan-out ask of it. The pool itself is the crate `s3lite-replication`.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::cmd::app_state::AppState;
use crate::cmd::replication_types::ResyncOpts;
use s3lite_host_ports::hub_any::HubAny;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::cmd::{ObjectInfo, ReplicateObjectInfo};
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use s3lite_ctx::Ctx;
use std::sync::Arc;

/// Queueing of replication work that other loops discover (the scanner heal, the lifecycle expiry paths).
#[async_trait::async_trait]
pub trait ReplicationScheduling: Send + Sync {
    /// Queue an object version whose replication failed or is due; answers the replication info of the version.
    async fn enqueue_replication_heal(&self, ctx: &Ctx, oi: ObjectInfo, rcfg: ReplicationConfig, retry_count: i32) -> ReplicateObjectInfo;
    /// Let `DeleteObject` decide under the object lock whether the expiry delete of `object` replicates.
    fn with_ilm_expiry_replication(&self, ctx: &Ctx, options: &mut ObjectOptions, bucket: &str, object: &str);
    /// Queue the replicated delete of an expiry that `DeleteObject` marked pending.
    fn schedule_ilm_expiry_replication(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, source: &ObjectInfo, dobj: &ObjectInfo);
}

/// The bucket resync of the existing objects to a remote target (started by an admin call or by site replication).
#[async_trait::async_trait]
pub trait ReplicationResync: Send + Sync {
    async fn start_resync(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, options: ResyncOpts) -> Result<()>;
    async fn cancel_resync_id(&self, resync_id: &str);
    fn init_resync(&self, ctx: &Ctx, buckets: Vec<String>, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()>;
    async fn delete_resync_metadata(&self, ctx: &Ctx, bucket: &str);
}

/// The backlog of failed replications (MRF) of this node.
#[async_trait::async_trait]
pub trait ReplicationBacklog: Send + Sync {
    async fn get_mrf(&self, ctx: &Ctx, bucket: &str) -> Result<tokio::sync::mpsc::Receiver<admin_types::ReplicationMRF>>;
}

/// The size of the worker pools (follows the API configuration).
pub trait ReplicationWorkers: Send + Sync {
    fn resize_worker_priority(&self, priority: &str, max_workers: usize, max_l_workers: usize);
    fn active_workers(&self) -> usize;
}

/// Everything the pool offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait ReplicationPoolHandle: HubAny + ReplicationResync + ReplicationBacklog + ReplicationWorkers + Send + Sync {}

impl<T: HubAny + ReplicationResync + ReplicationBacklog + ReplicationWorkers + Send + Sync> ReplicationPoolHandle for T {}

/// queueReplicationHeal through the pool of the process state; a process without replication background answers the empty info.
pub async fn enqueue_replication_heal(app: &'static AppState, ctx: &Ctx, oi: ObjectInfo, rcfg: ReplicationConfig, retry_count: i32) -> ReplicateObjectInfo {
    match app.repl.scheduling.clone() {
        Some(scheduling) => scheduling.enqueue_replication_heal(ctx, oi, rcfg, retry_count).await,
        None => ReplicateObjectInfo::default(),
    }
}

/// withILMExpiryReplication through the pool of the process state (nothing to decide without replication background).
pub fn with_ilm_expiry_replication(app: &'static AppState, ctx: &Ctx, options: &mut ObjectOptions, bucket: &str, object: &str) {
    if let Some(scheduling) = app.repl.scheduling.clone() {
        scheduling.with_ilm_expiry_replication(ctx, options, bucket, object);
    }
}

/// scheduleILMExpiryReplication through the pool of the process state (nothing to queue without replication background).
pub fn schedule_ilm_expiry_replication(app: &'static AppState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, source: &ObjectInfo, dobj: &ObjectInfo) {
    if let Some(scheduling) = app.repl.scheduling.clone() {
        scheduling.schedule_ilm_expiry_replication(ctx, obj_api, source, dobj);
    }
}
