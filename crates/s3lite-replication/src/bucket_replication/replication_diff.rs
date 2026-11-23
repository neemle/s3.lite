use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::admin_types;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use crate::bucket_replication::resync_replication::send_unless_canceled;

/// The un-replicated objects of a bucket.
pub(super) struct ReplicationDiff {
    pub(super) app: &'static AppState,
    pub(super) ctx: Ctx,
    pub(super) bucket: String,
    pub(super) options: admin_types::ReplDiffOpts,
    pub(super) config: ReplicationConfig,
}

impl ReplicationDiff {
    /// Sends the difference of every walked object, until the walk ends or an error of it comes.
    pub(super) async fn run(self, mut walked: tokio::sync::mpsc::Receiver<ItemOrErr<ObjectInfo>>, diff_ch: tokio::sync::mpsc::Sender<admin_types::DiffInfo>) {
        // defer xioutil.SafeClose(diffCh): diffCh is dropped when this task ends
        while let Some(result) = walked.recv().await {
            if let Some(error) = result.err {
                let _ = diff_ch.send(admin_types::DiffInfo { err: Some(error), ..Default::default() }).await;
                return;
            }
            if context_canceled(&self.ctx) {
                // Just consume input...
                continue;
            }
            if let Some(diff) = self.diff_of(result.item).await {
                send_unless_canceled(&diff_ch, diff, &self.ctx).await;
            }
        }
    }

    async fn diff_of(&self, object: ObjectInfo) -> Option<admin_types::DiffInfo> {
        // Ignore object prefixes which are excluded
        // from versioning via the s3.lite bucket versioning extension.
        if self.app.buckets.bucket_versioning_sys.prefix_suspended(&self.bucket, &object.name).await {
            return None;
        }
        let info = get_heal_replicate_object_info(self.app, object.clone(), &self.config).await;
        let replicated = info.replication_status == *replication::COMPLETED || info.replication_status == *replication::REPLICA;
        if replicated && !self.options.verbose {
            return None;
        }
        // ignore pre-existing objects that don't satisfy replication rule(s)
        if info.replication_status.empty() && !info.existing_obj_resync.must_resync() {
            return None;
        }
        Some(admin_types::DiffInfo {
            object: object.name.clone(),
            version_id: object.version_id.clone(),
            last_modified: object.mod_time,
            is_delete_marker: object.delete_marker,
            replication_status: info.replication_status.0.clone(),
            delete_replication_status: info.version_purge_status.0.clone(),
            replication_timestamp: info.replication_timestamp,
            targets: self.target_diffs(&info),
            ..Default::default()
        })
    }

    pub(super) fn is_wanted(&self, arn: &str) -> bool {
        self.options.arn.is_empty() || self.options.arn == arn
    }

    /// The replication and the purge status of the targets that are not done (or all of them when verbose).
    pub(super) fn target_diffs(&self, info: &ReplicateObjectInfo) -> HashMap<String, admin_types::TgtDiffInfo> {
        let verbose = self.options.verbose;
        let mut targets: HashMap<String, admin_types::TgtDiffInfo> = HashMap::new();
        for (arn, state) in info.target_statuses.iter().filter(|(arn, _)| self.is_wanted(arn)) {
            if !verbose && (*state == *replication::COMPLETED || *state == *replication::REPLICA) {
                continue;
            }
            targets.insert(arn.clone(), admin_types::TgtDiffInfo { replication_status: state.string(), ..Default::default() });
        }
        for (arn, state) in info.target_purge_statuses.iter().filter(|(arn, _)| self.is_wanted(arn)) {
            if !verbose && *state == *replication::VERSION_PURGE_COMPLETE {
                continue;
            }
            let mut target_status = targets.get(arn).cloned().unwrap_or_default();
            target_status.delete_replication_status = state.0.clone();
            targets.insert(arn.clone(), target_status);
        }
        targets
    }
}
