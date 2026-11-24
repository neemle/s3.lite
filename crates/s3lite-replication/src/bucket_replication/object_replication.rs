use crate::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::internal::event;
use s3lite_types::reloc::replication::{
    REPLICATION_STATUS,
    REPLICATION_TIMESTAMP,
    target_reset_header,
};
use crate::bucket_replication::constants::{REPLICATE_ALL, REPLICATE_MRF, REPLICATE_OBJECT_API};
use crate::bucket_replication::replication_replicate::{rfc3339_nano, send_not_tracked, send_replication_event};
use crate::bucket_replication::target_replication_task::TargetReplication;

const STATUS_RECORD_ATTEMPTS: u32 = 3;
const STATUS_RECORD_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// Replication of one object version to all the targets of its bucket config, and the record of the outcome at the source.
pub(super) struct ObjectReplication {
    pub(super) app: &'static AppState,
    pub(super) ctx: Ctx,
    pub(super) object_api: Arc<dyn ObjectLayer>,
    pub(super) info: ReplicateObjectInfo,
    /// The status the audit log reports; stays empty while no target was tried.
    pub(super) status: replication::StatusType,
}

impl ObjectReplication {
    pub(super) async fn run(mut self) -> ReplicatedInfos {
        let infos = self.replicate().await;
        self.audit();
        infos
    }

    pub(super) fn audit(&self) {
        // replication status is empty means replication was not attempted for some
        // reason, notify the state of the object on disk.
        let status = if self.status.empty() { &self.info.replication_status } else { &self.status };
        audit_log_internal(self.app.host_ports(), &self.ctx, AuditLogOptions {
            event: self.info.event_type.clone(),
            api_name: REPLICATE_OBJECT_API.to_string(),
            bucket: self.info.bucket.clone(),
            object: self.info.name.clone(),
            version_id: self.info.version_id.clone(),
            status: status.string(),
            ..Default::default()
        });
    }

    pub(super) async fn replicate(&mut self) -> ReplicatedInfos {
        let Some(target_arns) = self.target_arns().await else {
            return ReplicatedInfos::default();
        };
        // Lock the object name before starting replication.
        // Use separate lock that doesn't collide with regular objects.
        let lock = self.object_api.new_ns_lock(&self.info.bucket, &[&format!("/[replicate]/{}", self.info.name)]);
        let Ok(lock_context) = lock.get_lock(&self.ctx, &self.app.infra.operation_timeout).await else {
            self.report_not_tracked();
            self.queue_mrf().await;
            return ReplicatedInfos::default();
        };
        self.ctx = lock_context.context();
        let infos = self.replicate_locked(&target_arns).await;
        lock.unlock_exclusive(lock_context);
        infos
    }

    /// The targets the config of the bucket names for the object; none (reported) when the bucket has no config.
    pub(super) async fn target_arns(&self) -> Option<Vec<String>> {
        let config = match get_replication_config(&self.app.buckets, &self.ctx, &self.info.bucket).await {
            Ok(Some(config)) => config,
            outcome => {
                if let Err(error) = outcome {
                    repl_log_once_if(&self.ctx, error, &format!("get-replication-config-{}", self.info.bucket), &[]);
                }
                self.report_not_tracked();
                return None;
            }
        };
        Some(config.filter_target_arns(&replication::ObjectOpts {
            name: self.info.name.clone(),
            ssec: self.info.ssec,
            user_tags: self.info.user_tags.clone(),
            ..Default::default()
        }))
    }

    /// The part of the replication that runs under the object lock.
    pub(super) async fn replicate_locked(&mut self, target_arns: &[String]) -> ReplicatedInfos {
        let infos = self.replicate_targets(target_arns).await;
        self.status = infos.replication_status(); // used by the audit log
        // FIXME: add support for missing replication events
        // - event.ObjectReplicationMissedThreshold
        // - event.ObjectReplicationReplicatedAfterThreshold
        let event_name = if self.status == *replication::FAILED { event::OBJECT_REPLICATION_FAILED } else { event::OBJECT_REPLICATION_COMPLETE };
        let object = self.record_outcome(&infos).await;
        send_replication_event(self.app, &self.info.bucket, object, event_name);
        // re-queue failures once more - keep a retry count to avoid flooding the queue if
        // the target site is down. Leave it to scanner to catch up instead.
        if self.status != *replication::COMPLETED {
            self.queue_failure(&infos).await;
        }
        infos
    }

    pub(super) async fn replicate_targets(&self, target_arns: &[String]) -> ReplicatedInfos {
        let mut futures = Vec::with_capacity(target_arns.len());
        for arn in target_arns {
            match self.app.repl.targets().get_remote_target_client(&self.info.bucket, arn) {
                Some(target) => futures.push(async move { self.replicate_target(&target).await }),
                None => self.report_missing_target(arn),
            }
        }
        ReplicatedInfos { targets: futures::future::join_all(futures).await, ..Default::default() }
    }

    async fn replicate_target(&self, target: &TargetClient) -> ReplicatedTargetInfo {
        let transfer = TargetReplication::new(self.app, &self.ctx, self.object_api.clone(), &self.info, target);
        if self.info.op_type == replication::OBJECT_REPLICATION_TYPE {
            // all incoming calls go through optimized path.
            transfer.replicate_object().await
        } else {
            transfer.replicate_all().await
        }
    }

    /// Records the outcome in the metadata of the object and in the stats; returns the object as it is stored then.
    async fn record_outcome(&self, infos: &ReplicatedInfos) -> ObjectInfo {
        let status_internal = infos.replication_status_internal();
        // Note that internal replication status(es) may match for previously replicated objects - in such cases
        // metadata should be updated with last resync timestamp.
        if self.info.replication_status_internal == status_internal && !infos.replication_resynced() {
            return self.info.to_object_info();
        }
        let updated = self.store_status(infos, &status_internal).await;
        self.update_stats(infos).await;
        if updated.name.is_empty() { self.info.to_object_info() } else { updated }
    }

    /// Writes the status into the metadata of the object. A write that fails (the object is locked for a long time, or the drives
    /// are slow) is repeated a few times; when it keeps failing the object goes to the list of the failed objects, so that the
    /// retry does not wait for the scanner: the data is on the target, only the record of it is missing.
    async fn store_status(&self, infos: &ReplicatedInfos, status_internal: &str) -> ObjectInfo {
        for attempt in 0..STATUS_RECORD_ATTEMPTS {
            let options = self.status_options(infos, status_internal.to_string());
            match self.object_api.put_object_metadata(&self.ctx, &self.info.bucket, &self.info.name, options).await {
                Ok(updated) => return updated,
                Err(error) => {
                    repl_log_if(&self.ctx, anyhow!("unable to record the replication status of {}/{}({}): {error}", self.info.bucket, self.info.name, self.info.version_id), &[]);
                    tokio::time::sleep(STATUS_RECORD_PAUSE * (1 << attempt)).await;
                }
            }
        }
        self.queue_mrf().await;
        ObjectInfo::default()
    }

    fn status_options(&self, infos: &ReplicatedInfos, status_internal: String) -> ObjectOptions {
        let infos = infos.clone();
        ObjectOptions {
            m_time: self.info.mod_time,
            version_id: self.info.version_id.clone(),
            eval_metadata_fn: Some(eval_metadata_fn_sync(move |object: &mut ObjectInfo, _error: Option<Error>| -> (ReplicateDecision, Option<Error>) {
                Self::write_status(object, &status_internal, &infos);
                (ReplicateDecision::default(), None)
            })),
            ..Default::default()
        }
    }

    fn write_status(object: &mut ObjectInfo, status_internal: &str, infos: &ReplicatedInfos) {
        let metadata = &mut object.user_defined;
        metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}"), status_internal.to_string());
        metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}"), rfc3339_nano(&utc_now()));
        metadata.insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS.to_string(), infos.replication_status().0);
        for target in infos.targets.iter().filter(|target| !target.resync_timestamp.is_empty()) {
            metadata.insert(target_reset_header(&target.arn), target.resync_timestamp.clone());
        }
    }

    pub(super) async fn update_stats(&self, infos: &ReplicatedInfos) {
        let op_type = if infos.action() == REPLICATE_ALL { replication::OBJECT_REPLICATION_TYPE } else { replication::METADATA_REPLICATION_TYPE };
        for target in infos.targets.iter().filter(|target| target.replication_status != target.prev_replication_status) {
            // update optype to reflect correct operation.
            let target = ReplicatedTargetInfo { op_type, ..target.clone() };
            concrete_replication_stats(&self.app.repl).update(&self.info.bucket, &target, target.replication_status.clone(), target.prev_replication_status.clone()).await;
        }
    }

    async fn queue_failure(&mut self, infos: &ReplicatedInfos) {
        self.info.op_type = replication::HEAL_REPLICATION_TYPE;
        self.info.event_type = REPLICATE_MRF.to_string();
        self.info.replication_status_internal = infos.replication_status_internal();
        self.info.retry_count += 1;
        self.queue_mrf().await;
    }

    async fn queue_mrf(&self) {
        self.app.repl.pool().await.unwrap().queue_mrf_save(self.info.to_mrf_entry());
    }

    pub(super) fn report_not_tracked(&self) {
        send_not_tracked(self.app, &self.info.bucket, self.info.to_object_info());
    }

    pub(super) fn report_missing_target(&self, arn: &str) {
        repl_log_once_if(&self.ctx, anyhow!("failed to get target for bucket:{} arn:{arn}", self.info.bucket), arn, &[]);
        self.report_not_tracked();
    }
}

#[cfg(test)]
mod tests;
