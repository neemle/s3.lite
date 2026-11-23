//! Items lowered out of `cmd/data_scanner/part_05_eval_action_from_lifecycle` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::IlmState;
use crate::cmd::APPLY_ACTIONS_LOG_PREFIX;
use crate::cmd::AppState;
use std::sync::Arc;
use crate::cmd::AuditLogOptions;
use crate::cmd::DeleteAllError;
use s3lite_ports::cmd::DeleteAllResult;
use std::time::Duration;
use anyhow::Error;
use crate::cmd::EventArgs;
use s3lite_ports::cmd::ExpirationOptions;
use std::collections::HashMap;
use crate::cmd::ILM_EXPIRY;
use crate::cmd::IlmExpiryReport;
use s3lite_types::reloc::ilm::LcAuditEvent;
use s3lite_types::reloc::ilm::LcEventSrc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::usage_cache::ReplTargetSizeSummary;
use crate::cmd::SERVER_DEBUG_LOG;
use crate::cmd::ScannerItem;
use s3lite_types::reloc::usage_cache::SizeSummary;
use anyhow::anyhow;
use crate::cmd::audit_log_internal;
use crate::cmd::audit_log_lifecycle;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use crate::cmd::enforce_retention_for_deletion;
use crate::cmd::enqueue_replication_heal;
use crate::cmd::expire_transitioned_object;
use crate::cmd::ilm_expiry_event_name;
use crate::cmd::ilm_expiry_not_done;
use crate::cmd::ilm_log_once_if;
use s3lite_types::reloc::ilm::new_lifecycle_audit_event;
use crate::cmd::schedule_ilm_expiry_replication;
use crate::cmd::send_event_to;
use crate::cmd::with_ilm_expiry_replication;
use s3lite_ctx::Ctx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::internal::event;
use s3lite_config::pkg::console;

impl ScannerItem {
    // objectPath returns the prefix and object name.
    pub fn object_path(&self) -> String {
        path_join(&[&self.prefix, &self.object_name])
    }

    // healReplication will heal a scanned item that has failed replication.
    pub(crate) async fn heal_replication(&self, app: &'static AppState, ctx: &Ctx, object_info: ObjectInfo, summary: &mut SizeSummary) {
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
pub(crate) fn count_replication_status(status: &replication::StatusType, size: i64, target_summary: &mut ReplTargetSizeSummary, summary: &mut SizeSummary) {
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

