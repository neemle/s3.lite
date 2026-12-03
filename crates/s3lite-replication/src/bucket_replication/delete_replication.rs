use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::internal::event;
use crate::bucket_replication::constants::{CREATION_STALE, CREATION_UNVERIFIED, REPLICATE_DELETE_API};
use crate::bucket_replication::replication_replicate::{send_not_tracked, send_replication_event};
use crate::bucket_replication::target_replication::{delete_marker_creation_state, purge_replication_status};
use crate::bucket_replication::target_deletion::TargetDeletion;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;

/// Replication of one delete (a delete marker or a version purge) to all the targets that are to hear about it.
pub(super) struct DeleteReplication {
    pub(super) app: &'static AppState,
    pub(super) ctx: Ctx,
    pub(super) object_api: Arc<dyn ObjectLayer>,
    pub(super) deletion: DeletedObjectReplicationInfo,
    pub(super) is_purge: bool,
    /// The status the audit log reports; stays empty while no target was tried.
    pub(super) status: replication::StatusType,
}

impl DeleteReplication {
    pub(super) fn new(app: &'static AppState, ctx: &Ctx, deletion: DeletedObjectReplicationInfo, object_api: Arc<dyn ObjectLayer>) -> Self {
        let is_purge = deletion.is_version_purge();
        Self { app, ctx: ctx.clone(), object_api, deletion, is_purge, status: replication::StatusType::default() }
    }

    pub(super) async fn run(mut self) -> ReplicatedInfos {
        let infos = self.replicate().await;
        self.audit();
        infos
    }

    pub(super) fn audit(&self) {
        audit_log_internal(self.app.host_ports(), &Ctx::background(), AuditLogOptions {
            event: self.deletion.event_type.clone(),
            api_name: REPLICATE_DELETE_API.to_string(),
            bucket: self.deletion.bucket.clone(),
            object: self.deletion.deleted_object.object_name.clone(),
            version_id: self.deletion.version_id(),
            status: self.status.0.clone(),
            ..Default::default()
        });
    }

    pub(super) async fn replicate(&mut self) -> ReplicatedInfos {
        let Some(decision) = self.decision().await else {
            return ReplicatedInfos::default();
        };
        // Lock the object name before starting replication operation.
        // Use separate lock that doesn't collide with regular objects.
        let lock = self.object_api.new_ns_lock(&self.deletion.bucket, &[&format!("/[replicate]/{}", self.deletion.deleted_object.object_name)]);
        let Ok(lock_context) = lock.get_lock(&self.ctx, &self.app.infra.operation_timeout).await else {
            self.retry_later().await;
            return ReplicatedInfos::default();
        };
        self.ctx = lock_context.context();
        let infos = self.replicate_locked(&decision).await;
        lock.unlock_exclusive(lock_context);
        infos
    }

    /// The replication decision queued with the delete; none when the bucket lost its config or the decision is garbled.
    pub(super) async fn decision(&self) -> Option<ReplicateDecision> {
        let bucket = &self.deletion.bucket;
        let config = get_replication_config(&self.app.buckets, &self.ctx, bucket).await;
        if !matches!(config, Ok(Some(_))) {
            let reason = config.err().map_or_else(|| "<nil>".to_string(), |error| error.to_string());
            repl_log_once_if(&self.ctx, anyhow!("unable to obtain replication config for bucket: {bucket}: err: {reason}"), bucket, &[]);
            self.report_not_tracked();
            return None;
        }
        let encoded = &self.deletion.deleted_object.replication_state.replicate_decision_str;
        let (decision, error) = parse_replicate_decision(&self.ctx, bucket, encoded);
        if let Some(error) = error {
            repl_log_once_if(&self.ctx, anyhow!("unable to parse replication decision parameters for bucket: {bucket}, err: {error}, decision: {encoded}"), encoded, &[]);
            self.report_not_tracked();
            return None;
        }
        Some(decision)
    }

    /// The part of the replication that runs under the object lock.
    pub(super) async fn replicate_locked(&mut self, decision: &ReplicateDecision) -> ReplicatedInfos {
        if !self.creation_is_current().await {
            return ReplicatedInfos::default();
        }
        let infos = ReplicatedInfos { targets: self.replicate_targets(decision).await, ..Default::default() };
        let (status, previous) = self.statuses(&infos);
        self.status = status;
        self.update_stats(&infos).await;
        let mut event_name = event::OBJECT_REPLICATION_COMPLETE;
        if self.status == *replication::FAILED {
            event_name = event::OBJECT_REPLICATION_FAILED;
            self.queue_retry().await;
        }
        let state = self.delete_state(&infos, self.status != previous);
        self.delete_from_source(state, event_name).await;
        infos
    }

    /// A creation task carries the marker as it looked when it was queued
    /// by the DELETE handler, a GET/HEAD/LIST heal, the scanner or MRF.
    /// While it waited for this lock, another frontend may have purged the
    /// marker and replicated that purge. The targets no longer hold the
    /// marker, so the queued creation would recreate it from the stale
    /// snapshot. Confirm the source version under the lock first.
    async fn creation_is_current(&mut self) -> bool {
        if self.is_purge || self.deletion.deleted_object.delete_marker_version_id.is_empty() {
            return true;
        }
        match delete_marker_creation_state(&self.app.buckets, &self.ctx, self.object_api.clone(), &self.deletion).await {
            CREATION_STALE => false,
            CREATION_UNVERIFIED => {
                self.retry_later().await;
                false
            }
            _ => true,
        }
    }

    pub(super) async fn replicate_targets(&self, decision: &ReplicateDecision) -> Vec<ReplicatedTargetInfo> {
        let mut futures = Vec::new();
        for entry in decision.targets_map.values().filter(|entry| entry.replicate && self.selects(&entry.arn)) {
            match self.app.repl.targets().get_remote_target_client(&self.deletion.bucket, &entry.arn) {
                Some(target) => futures.push(async move { TargetDeletion::new(self.app, &self.ctx, &self.deletion, &target).run().await }),
                None => self.report_missing_target(&entry.arn),
            }
        }
        futures::future::join_all(futures).await
    }

    /// if the delete names a target, this is a case of specific target being re-synced.
    fn selects(&self, arn: &str) -> bool {
        self.deletion.target_arn.is_empty() || self.deletion.target_arn == arn
    }

    /// The status the targets reached together with the one the source recorded before. A purge reports its
    /// own status, which spells a completed purge `COMPLETE` where the others say `COMPLETED`.
    fn statuses(&self, infos: &ReplicatedInfos) -> (replication::StatusType, replication::StatusType) {
        let removed = &self.deletion.deleted_object;
        if self.is_purge {
            return (purge_replication_status(infos.version_purge_status()), purge_replication_status(removed.version_purge_status()));
        }
        (infos.replication_status(), removed.delete_marker_replication_status())
    }

    /// to decrement pending count later.
    pub(super) async fn update_stats(&self, infos: &ReplicatedInfos) {
        for info in &infos.targets {
            let (status, previous) = if self.is_purge {
                let recorded = self.deletion.deleted_object.replication_state.purge_targets.get(&info.arn).cloned().unwrap_or_default();
                (purge_replication_status(info.version_purge_status.clone()), purge_replication_status(recorded))
            } else {
                (info.replication_status.clone(), info.prev_replication_status.clone())
            };
            if status != previous {
                concrete_replication_stats(&self.app.repl).update(&self.deletion.bucket, info, status, previous).await;
            }
        }
    }

    fn delete_state(&self, infos: &ReplicatedInfos, changed: bool) -> ReplicationState {
        let removed = &self.deletion.deleted_object;
        let mut state = get_replication_state(infos, &removed.replication_state, &removed.version_id);
        if self.is_purge {
            // A purge must not rewrite the marker's creation/replica metadata.
            // Multiple serialized empty target statuses can parse as nonempty,
            // so explicitly send an empty creation update to the metadata writer.
            state.replication_status_internal = String::new();
            state.targets = HashMap::new();
            state.replica_status = replication::StatusType(String::new());
        }
        if changed {
            state.replication_time_stamp = utc_now();
        }
        state
    }

    async fn delete_from_source(&self, state: ReplicationState, event_name: event::Name) {
        let bucket = &self.deletion.bucket;
        let removed = &self.deletion.deleted_object;
        let options = ObjectOptions {
            version_id: self.deletion.version_id(),
            m_time: removed.delete_marker_m_time.time.unwrap_or_default(),
            delete_replication: state,
            versioned: self.app.buckets.bucket_versioning_sys.prefix_enabled(bucket, &removed.object_name).await,
            // Objects matching prefixes should not leave delete markers,
            // dramatically reduces namespace pollution while keeping the
            // benefits of replication, make sure to apply version suspension
            // only at bucket level instead.
            version_suspended: self.app.buckets.bucket_versioning_sys.suspended(bucket).await,
            ..Default::default()
        };
        match ObjectLayer::delete_object(&self.object_api, &self.ctx, bucket, &removed.object_name, options).await {
            Ok(info) => send_replication_event(self.app, bucket, info, event_name),
            // A version this node no longer holds is reported by the pool of the failed objects; the
            // replica did take the delete, so the notification names the marker the delete itself carries.
            Err(_) => send_replication_event(self.app, bucket, self.deletion.marker_info(), event_name),
        }
    }

    /// Queues the delete for another round of the most recent failures.
    async fn queue_retry(&mut self) {
        self.deletion.retry_count += 1;
        self.app.repl.pool().await.unwrap().queue_mrf_save(self.deletion.to_mrf_entry());
    }

    async fn retry_later(&mut self) {
        self.queue_retry().await;
        self.report_not_tracked();
    }

    pub(super) fn report_not_tracked(&self) {
        send_not_tracked(self.app, &self.deletion.bucket, self.deletion.marker_info());
    }

    pub(super) fn report_missing_target(&self, arn: &str) {
        // Skip stale targets if any and log them to be missing at least once.
        repl_log_once_if(&self.ctx, anyhow!("failed to get target for bucket:{} arn:{arn}", self.deletion.bucket), arn, &[]);
        self.report_not_tracked();
    }
}
