//! The replication pool of a process, as far as the resync of a site asks of it: the resyncs started and the resync ids
//! cancelled are recorded, a start can be refused.
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ReplicationBacklog, ReplicationResync, ReplicationWorkers, ResyncOpts};
use std::collections::HashSet;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct RecordingReplicationPool {
    /// The resyncs started (bucket, ARN, resync id), in order.
    pub(crate) started: Mutex<Vec<(String, String, String)>>,
    /// The resync ids cancelled, in order.
    pub(crate) cancelled: Mutex<Vec<String>>,
    /// The buckets whose resync is refused.
    refusing: Mutex<HashSet<String>>,
}

s3lite_service_core::impl_hub_any!(RecordingReplicationPool);

impl RecordingReplicationPool {
    /// The resync of this bucket fails from now on.
    pub(crate) fn refuse(&self, bucket: &str) {
        self.refusing.lock().insert(bucket.to_string());
    }
}

#[async_trait]
impl ReplicationResync for RecordingReplicationPool {
    async fn start_resync(&self, _: &Ctx, _: Arc<dyn ObjectLayer>, options: ResyncOpts) -> Result<()> {
        if self.refusing.lock().contains(&options.bucket) {
            return Err(anyhow!("the resync of {} is refused", options.bucket));
        }
        self.started.lock().push((options.bucket, options.arn, options.resync_id));
        Ok(())
    }

    async fn cancel_resync_id(&self, resync_id: &str) {
        self.cancelled.lock().push(resync_id.to_string());
    }

    fn init_resync(&self, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        unreachable!("site replication initialises no bucket resync")
    }

    async fn delete_resync_metadata(&self, _: &Ctx, _: &str) {
        unreachable!("site replication deletes no resync metadata")
    }
}

#[async_trait]
impl ReplicationBacklog for RecordingReplicationPool {
    async fn get_mrf(&self, _: &Ctx, _: &str) -> tokio::sync::mpsc::Receiver<crate::admin_types::ReplicationMRF> {
        unreachable!("site replication reads no backlog")
    }
}

impl ReplicationWorkers for RecordingReplicationPool {
    fn resize_worker_priority(&self, _: &str, _: usize, _: usize) {
        unreachable!("site replication resizes no worker pool")
    }

    fn active_workers(&self) -> usize {
        unreachable!("site replication counts no worker")
    }
}
