use crate::*;
use crate::prelude::*;
use crate::internal::bucket::replication;
use crate::internal::crypto;

/// A delete request and the version it hits: what `check_replicate_delete` decides about.
pub struct DeleteCheck<'a> {
    pub bucket: &'a str,
    pub request: &'a ObjectToDelete,
    pub version: &'a ObjectInfo,
    pub options: &'a ObjectOptions,
    /// The error of the version lookup. Removing a delete marker (a versioned delete) reports the marker found even though the lookup fails.
    pub lookup_error: Option<&'a Error>,
}

impl DeleteCheck<'_> {
    pub(super) fn object_options(&self) -> replication::ObjectOpts {
        replication::ObjectOpts {
            name: self.request.object_v.object_name.clone(),
            ssec: crypto::SSEC.is_encrypted(&self.version.user_defined),
            user_tags: self.version.user_tags.clone(),
            delete_marker: self.version.delete_marker,
            version_id: self.request.object_v.version_id.clone(),
            op_type: replication::DELETE_REPLICATION_TYPE,
            ..Default::default()
        }
    }

    /// The decision for a delete whose version lookup failed: it rests on what the lookup knows about the version.
    pub(super) fn known_version_decision(&self, arn: &str, replicate: bool) -> Option<ReplicateTargetDecision> {
        let version = self.version;
        let state = version.target_replication_status(arn);
        let tracked = state == *replication::PENDING || state == *replication::COMPLETED || state == *replication::FAILED;
        if version.delete_marker && (tracked || replicate) {
            return Some(new_replicate_target_decision(arn, replicate, false));
        }
        // can be the case that other cluster is down and duplicate a version delete
        // is issued - this still needs to be replicated back to the other target
        if version.version_purge_status.empty() {
            return None;
        }
        let retry = version.version_purge_status == *replication::VERSION_PURGE_PENDING || version.version_purge_status == *replication::VERSION_PURGE_FAILED;
        Some(new_replicate_target_decision(arn, retry, false))
    }

    pub(super) fn live_decision(&self, app: &AppState, arn: &str, replicate: bool) -> ReplicateTargetDecision {
        // the target online status should not be used here while deciding
        // whether to replicate deletes as the target could be temporarily down
        match app.repl.targets().get_remote_target_client(self.bucket, arn) {
            Some(target) => new_replicate_target_decision(arn, replicate, target.replicate_sync),
            None => new_replicate_target_decision(arn, false, false),
        }
    }
}

#[cfg(test)]
mod tests;
