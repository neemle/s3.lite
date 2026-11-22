//! Items lowered out of `cmd/data_scanner/part_05_eval_action_from_lifecycle` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::AppState;
use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage_cache::ReplTargetSizeSummary;
use crate::ScannerItem;
use s3lite_types::reloc::usage_cache::SizeSummary;
use s3lite_service_core::cmd::enqueue_replication_heal;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::internal::event;

pub fn apply_transition_rule(ilm: &IlmState, event: lifecycle::Event, source: LcEventSrc, object: ObjectInfo) -> bool {
    if object.delete_marker || object.is_dir {
        return false;
    }
    if let Some(ts) = ilm.transition_state.read().as_ref() {
        ts.queue_transition_task(object, event, source);
    }
    true
}

// Apply object, object version, restored object or restored object version action on the given object
pub fn apply_expiry_rule(ilm: &IlmState, event: lifecycle::Event, source: LcEventSrc, object: ObjectInfo) {
    if let Some(es) = ilm.expiry_state.read().as_ref() {
        es.enqueue_by_days(object, event, source);
    }
}

impl ScannerItem {
    // objectPath returns the prefix and object name.
    pub fn object_path(&self) -> String {
        path_join(&[&self.prefix, &self.object_name])
    }

    // healReplication will heal a scanned item that has failed replication.
    pub async fn heal_replication(&self, app: &'static AppState, ctx: &Ctx, object_info: ObjectInfo, summary: &mut SizeSummary) {
        if object_info.version_id.is_empty() || self.replication.config.is_none() {
            return;
        }
        let healed = enqueue_replication_heal(app, ctx, object_info.clone(), self.replication.clone(), 0).await;
        if object_info.delete_marker || !object_info.version_purge_status.empty() {
            return;
        }

        for (arn, status) in healed.target_statuses.iter() {
            let mut target_summary = summary.repl_target_stats.get(arn).cloned().unwrap_or_default();
            count_replication_status(status, object_info.size, &mut target_summary, summary);
            summary.repl_target_stats.insert(arn.clone(), target_summary);
        }

        if object_info.replication_status == *replication::REPLICA {
            summary.replica_size += object_info.size;
            summary.replica_count += 1;
        }
    }
}

/// Counts an object of the given size in the replication status of a target, both for the target and for the total.
pub fn count_replication_status(status: &replication::StatusType, size: i64, target_summary: &mut ReplTargetSizeSummary, summary: &mut SizeSummary) {
    if *status == *replication::PENDING {
        target_summary.pending_count += 1;
        target_summary.pending_size += size;
        summary.pending_count += 1;
        summary.pending_size += size;
    } else if *status == *replication::FAILED {
        target_summary.failed_size += size;
        target_summary.failed_count += 1;
        summary.failed_size += size;
        summary.failed_count += 1;
    } else if *status == *replication::COMPLETED || *status == *replication::COMPLETED_LEGACY {
        target_summary.replicated_size += size;
        target_summary.replicated_count += 1;
        summary.replicated_size += size;
        summary.replicated_count += 1;
    }
}
