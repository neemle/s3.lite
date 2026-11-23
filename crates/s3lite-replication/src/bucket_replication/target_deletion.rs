use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::bucket_replication::replication_replicate::{mark_offline_when_down, resync_timestamp, send_not_tracked, target_lacks_version};
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;

/// Replication of one delete (a delete marker or a version purge) to one remote target.
pub struct TargetDeletion<'a> {
    pub(super) app: &'static AppState,
    pub(super) ctx: &'a Ctx,
    pub(super) deletion: &'a DeletedObjectReplicationInfo,
    pub(super) target: &'a TargetClient,
    pub(super) is_purge: bool,
    pub(super) result: ReplicatedTargetInfo,
}

impl<'a> TargetDeletion<'a> {
    pub fn new(app: &'static AppState, ctx: &'a Ctx, deletion: &'a DeletedObjectReplicationInfo, target: &'a TargetClient) -> Self {
        let mut result = deletion.deleted_object.replication_state.target_state(&target.arn);
        result.op_type = deletion.op_type;
        result.endpoint = target.endpoint_url().host;
        result.secure = target.endpoint_url().scheme == "https";
        Self { app, ctx, deletion, target, is_purge: deletion.is_version_purge(), result }
    }

    /// A purge leaves ReplicationStatus empty: the metadata writer interprets
    /// that as preserving the entire creation-status block, including targets
    /// outside this fan-out. Only VersionPurgeStatus records the purge outcome.
    pub async fn run(mut self) -> ReplicatedTargetInfo {
        self.delete().await;
        self.stamp_resync();
        self.result
    }

    pub(super) async fn delete(&mut self) {
        if self.already_replicated() || self.target_is_offline() {
            return;
        }
        // early return if already replicated delete marker for existing object replication/ healing delete markers
        if !self.is_purge && !self.deletion.deleted_object.delete_marker_version_id.is_empty() && !self.marker_can_be_created().await {
            return;
        }
        self.remove().await;
    }

    fn already_replicated(&mut self) -> bool {
        if self.is_purge {
            return self.result.version_purge_status == *replication::VERSION_PURGE_COMPLETE;
        }
        let replicated = self.result.prev_replication_status == *replication::COMPLETED && self.deletion.op_type != replication::EXISTING_OBJECT_REPLICATION_TYPE;
        if replicated {
            self.result.replication_status = self.result.prev_replication_status.clone();
        }
        replicated
    }

    pub(super) fn target_is_offline(&mut self) -> bool {
        if !self.app.repl.bucket_target_sys.is_offline(&self.target.endpoint_url()) {
            return false;
        }
        let error = anyhow!("remote target is offline for bucket:{} arn:{}", self.deletion.bucket, self.target.arn);
        repl_log_once_if(self.ctx, &error, &format!("replication-target-offline-delete-{}", self.target.arn), &[]);
        self.result.err = Some(Arc::new(error));
        send_not_tracked(self.app, &self.deletion.bucket, self.deletion.marker_info());
        self.mark_failed();
        true
    }

    /// Asks the target about the version of a delete marker that is to be created there; false when nothing is left to do.
    async fn marker_can_be_created(&mut self) -> bool {
        let removed = &self.deletion.deleted_object;
        // StatObjectPartial hands back the partial object info (ReplicationReady, version id, ...)
        // of a failed HEAD together with the error, like S3 client's StatObject.
        let (partial, error) = self.target.stat_object_partial(self.ctx, &self.target.bucket, &removed.object_name, self.marker_probe()).await;
        let Some(error) = error else {
            return true;
        };
        let view = object_err_view(&error, &[&self.deletion.bucket, &removed.object_name, &removed.version_id]);
        if is_err_method_not_allowed(&view) {
            // delete marker already replicated
            self.result.replication_status = replication::COMPLETED.clone();
            return false;
        }
        // The marker still needs to be created on the target, or the destination has some quorum issues:
        // perform removeObject() anyways to complete the operation.
        if target_lacks_version(&view) {
            return true;
        }
        mark_offline_when_down(&self.app.repl, self.target, &error);
        // mark delete marker replication as failed if target cluster not ready to receive
        // this request yet (object version not replicated yet)
        if partial.replication_ready {
            return true;
        }
        self.result.replication_status = replication::FAILED.clone();
        self.result.err = Some(Arc::new(error));
        false
    }

    fn marker_probe(&self) -> s3c::StatObjectOptions {
        s3c::StatObjectOptions {
            version_id: self.deletion.version_id(),
            internal: s3c::AdvancedGetOptions {
                replication_proxy_request: "false".to_string(),
                is_replication_ready_for_delete_marker: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub(super) async fn remove(&mut self) {
        let removed = &self.deletion.deleted_object;
        let options = s3c::RemoveObjectOptions {
            version_id: self.deletion.version_id(),
            internal: s3c::AdvancedRemoveOptions {
                replication_delete_marker: !self.is_purge && !removed.delete_marker_version_id.is_empty(),
                replication_m_time: removed.delete_marker_m_time.time.unwrap_or_default(),
                replication_status: s3c::REPLICATION_STATUS_REPLICA,
                replication_request: true, // always set this to distinguish between a mirroring client replication and serverside
                ..Default::default()
            },
            ..Default::default()
        };
        match self.target.remove_object(self.ctx, &self.target.bucket, &removed.object_name, options).await {
            Ok(_) if self.is_purge => self.result.version_purge_status = replication::VERSION_PURGE_COMPLETE.clone(),
            Ok(_) => self.result.replication_status = replication::COMPLETED.clone(),
            Err(error) => self.removal_failed(error),
        }
    }

    fn removal_failed(&mut self, error: Error) {
        self.mark_failed();
        repl_log_if(self.ctx, anyhow!("unable to replicate delete marker to {}: {}/{}({}): {}", self.target.endpoint_url(), self.target.bucket, self.deletion.deleted_object.object_name, self.deletion.version_id(), error), &[]);
        mark_offline_when_down(&self.app.repl, self.target, &error);
        self.result.err = Some(Arc::new(error));
    }

    fn mark_failed(&mut self) {
        if self.is_purge {
            self.result.version_purge_status = replication::VERSION_PURGE_FAILED.clone();
        } else {
            self.result.replication_status = replication::FAILED.clone();
        }
    }

    fn stamp_resync(&mut self) {
        let completed = if self.is_purge { self.result.version_purge_status == *replication::VERSION_PURGE_COMPLETE } else { self.result.replication_status == *replication::COMPLETED };
        if completed && !self.target.reset_id.is_empty() && self.deletion.op_type == replication::EXISTING_OBJECT_REPLICATION_TYPE {
            self.result.resync_timestamp = resync_timestamp(&self.target.reset_id);
        }
    }
}
