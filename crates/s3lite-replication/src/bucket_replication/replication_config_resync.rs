use crate::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::bucket::replication;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use crate::bucket_replication::replication_replicate::{get_must_replicate_options, must_replicate};
use crate::bucket_replication::target_resync::resync_target;

/// Resync decisions of a bucket replication config (the pure part of the impl lives with the type in s3lite-types).
pub trait ReplicationConfigResync {
    fn resync_with_state(&self, app: &'static AppState, oi: &ObjectInfo, dsc: &ReplicateDecision, tgt_statuses: &HashMap<String, replication::StatusType>) -> impl Future<Output = ResyncDecision> + Send;
    fn resync(&self, oi: &ObjectInfo, dsc: &ReplicateDecision, tgt_statuses: &HashMap<String, replication::StatusType>) -> ResyncDecision;
}

impl ReplicationConfigResync for ReplicationConfig {
    /// Resync returns true if replication reset is requested
    async fn resync_with_state(&self, app: &'static AppState, oi: &ObjectInfo, dsc: &ReplicateDecision, tgt_statuses: &HashMap<String, replication::StatusType>) -> ResyncDecision {
        let mut dsc = dsc.clone();
        let decision = ResyncDecision::default();
        if self.empty() {
            return decision;
        }

        // Now overlay existing object replication choices for target
        if oi.delete_marker {
            let mut options = replication::ObjectOpts {
                name: oi.name.clone(),
                delete_marker: oi.delete_marker,
                version_id: oi.version_id.clone(),
                op_type: replication::DELETE_REPLICATION_TYPE,
                existing_object: true,
                ..Default::default()
            };

            let tgt_arns = self.config.as_ref().unwrap().filter_target_arns(&options);
            // indicates no matching target with Existing object replication enabled.
            if tgt_arns.is_empty() {
                return decision;
            }
            for target_arn in tgt_arns.iter() {
                options.target_arn = target_arn.clone();
                // Update replication decision for target based on existing object replciation rule.
                dsc.set(new_replicate_target_decision(target_arn, self.replicate(&options), false));
            }
            return self.resync(oi, &dsc, tgt_statuses);
        }

        // Ignore previous replication status when deciding if object can be re-replicated
        let mut user_defined = clone_mss(&oi.user_defined);
        user_defined.remove(xhttp::AMZ_BUCKET_REPLICATION_STATUS);

        let rdsc = must_replicate(app, &GLOBAL_CONTEXT, &oi.bucket, &oi.name, get_must_replicate_options(&user_defined, &oi.user_tags, replication::StatusType::default(), replication::EXISTING_OBJECT_REPLICATION_TYPE, &ObjectOptions::default())).await;
        self.resync(oi, &rdsc, tgt_statuses)
    }

    /// wrapper function for testability. Returns true if a new reset is requested on
    /// already replicated objects OR object qualifies for existing object replication
    /// and no reset requested.
    fn resync(&self, oi: &ObjectInfo, dsc: &ReplicateDecision, tgt_statuses: &HashMap<String, replication::StatusType>) -> ResyncDecision {
        let mut decision = ResyncDecision {
            targets: Some(HashMap::with_capacity(dsc.targets_map.len())),
        };
        let Some(remotes) = &self.remotes else { return decision };
        for tgt in remotes.targets.iter() {
            let Some(decision_for_target) = dsc.targets_map.get(&tgt.arn) else {
                continue;
            };
            if !decision_for_target.replicate {
                continue;
            }
            decision.targets.as_mut().unwrap().insert(decision_for_target.arn.clone(), resync_target(oi, &tgt.arn, &tgt.reset_id, tgt.reset_before_date, &tgt_statuses.get(&tgt.arn).cloned().unwrap_or_default()));
        }
        decision
    }
}
