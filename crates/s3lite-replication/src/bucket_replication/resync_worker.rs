use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::bucket_replication::constants::{REPLICATE_EXISTING, REPLICATE_EXISTING_DELETE};
use crate::bucket_replication::replication_replicate::replicate_delete;
use crate::bucket_replication::target_replication::replicate_object;
use crate::bucket_replication::target_resync::resync_result_for;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;
use crate::bucket_replication::replication_heal::is_delete;

/// A worker of a resync: replicates the objects it receives to the target and reports the outcome.
pub(super) struct ResyncWorker {
    pub(super) resyncer: Arc<ReplicationResyncer>,
    pub(super) ctx: Ctx,
    pub(super) client: Arc<TargetClient>,
    pub(super) options: ResyncOpts,
    pub(super) object_api: Arc<dyn ObjectLayer>,
    pub(super) results_ch: tokio::sync::mpsc::Sender<TargetReplicationResyncStatus>,
}

impl ResyncWorker {
    pub(super) async fn run(self, mut inbox: tokio::sync::mpsc::Receiver<ReplicateObjectInfo>) {
        while let Some(info) = inbox.recv().await {
            if self.ctx.err().is_some() || !self.resync(info).await {
                return;
            }
        }
    }

    /// Replicates one object. Returns false when the result could not be sent.
    pub(super) async fn resync(&self, mut info: ReplicateObjectInfo) -> bool {
        let trace_fn = self.resyncer.trace(&self.client.reset_id, &format!("{}/{} ({})", self.options.bucket, info.name, info.version_id));
        let replicated = self.replicate(&mut info).await;

        // Classify success/failure from the actual replication outcome
        // for this target, not from whether the target version merely
        // exists (a rejected update leaves the old version in place).
        let state = resync_result_for(&replicated, &self.options.arn, &info);
        let (trace_size, trace_err) = replicated.targets.iter().find(|target| target.arn == self.options.arn).map_or((0, None), |target| (target.size, target.err.clone()));
        trace_fn(trace_size, trace_err.as_deref());
        self.resyncer.send_resync_result(&self.ctx, &self.results_ch, state).await
    }

    pub(super) async fn replicate(&self, info: &mut ReplicateObjectInfo) -> ReplicatedInfos {
        let app = self.resyncer.app;
        if is_delete(info) {
            return replicate_delete(app, &self.ctx, Self::delete_info(info), self.object_api.clone()).await;
        }
        info.op_type = replication::EXISTING_OBJECT_REPLICATION_TYPE;
        info.event_type = REPLICATE_EXISTING.to_string();
        replicate_object(app, &self.ctx, info.clone(), self.object_api.clone()).await
    }

    fn delete_info(info: &ReplicateObjectInfo) -> DeletedObjectReplicationInfo {
        let (version_id, delete_marker_version_id) = if info.version_purge_status.empty() { (String::new(), info.version_id.clone()) } else { (info.version_id.clone(), String::new()) };
        DeletedObjectReplicationInfo {
            deleted_object: DeletedObject {
                object_name: info.name.clone(),
                delete_marker_version_id,
                version_id,
                replication_state: info.replication_state.clone(),
                delete_marker_m_time: DeleteMarkerMTime { time: Some(info.mod_time) },
                delete_marker: info.delete_marker,
                ..Default::default()
            },
            bucket: info.bucket.clone(),
            op_type: replication::EXISTING_OBJECT_REPLICATION_TYPE,
            event_type: REPLICATE_EXISTING_DELETE.to_string(),
            ..Default::default()
        }
    }
}
