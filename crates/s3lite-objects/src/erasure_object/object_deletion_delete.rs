use crate::prelude::*;
use crate::*;
use crate::internal::bucket::{lifecycle, replication};
use crate::erasure_object::delete_version::lifecycle_not_applicable;
use crate::erasure_object::delete_target::DeleteTarget;
use crate::erasure_object::delete_mode::DeleteMode;
use crate::erasure_object::object_deletion::ObjectDeletion;

impl<'a> ObjectDeletion<'a> {
// The lifecycle action must still be due on the object as it is now.
    pub(super) async fn check_expiry_still_due(&self, target: &DeleteTarget) -> Result<()> {
        let Some(rules) = &self.rules else {
            return Ok(());
        };
        if self.options.expiration.checked_all_pools {
            let refused = self.checked_expiry && rules.checked_expiry_refused(&target.info, &self.options);
            return if refused { Err(lifecycle_not_applicable()) } else { Ok(()) };
        }
        if target.error.is_some() {
            return Ok(());
        }
        let action = rules.evaluate(&target.info).await.action;
        if action == lifecycle::NONE_ACTION || action == lifecycle::TRANSITION_ACTION || action == lifecycle::TRANSITION_VERSION_ACTION {
            return Err(self.refused_expiry(&target.info.version_id));
        }
        Ok(())
    }

// Determine whether to mark object deleted for replication; the delete marker defaults to true if object is under versioning.
    pub(super) fn delete_mode(&self, target: &DeleteTarget) -> DeleteMode {
        let options = &self.options;
        let mut mode = DeleteMode { mark_delete: !target.info.version_id.is_empty(), delete_marker: options.versioned };
        if !options.version_id.is_empty() {
            // case where replica version needs to be deleted on target cluster
            let replica_delete = target.version_found && options.delete_marker_replication_status() == *replication::REPLICA;
            let nothing_pending = options.version_purge_status().empty() && options.delete_marker_replication_status().empty();
            let purge_complete = options.version_purge_status() == *replication::VERSION_PURGE_COMPLETE;
            if replica_delete || nothing_pending || purge_complete {
                mode.mark_delete = false;
            }
            // Since VersionPurgeStatus() is already set, we can let the lower layers decide
            // this: a version purge in progress must not end up creating a spurious new delete marker.
            if target.version_found && (!target.info.version_purge_status.empty() || !target.info.delete_marker) {
                mode.delete_marker = false;
            }
        }
        if options.data_movement && options.delete_marker {
            // Moving a null marker replaces any older null data/marker. Moving
            // a UUID marker preserves it on retries instead of purging it.
            mode = DeleteMode { mark_delete: options.version_id != NULL_VERSION_ID, delete_marker: true };
        }
        if options.is_version_purge() {
            // A delete marker describes the version being removed; it is not an
            // instruction to create that marker on disks which already lack it.
            mode = DeleteMode { mark_delete: false, delete_marker: false };
        }
        mode
    }

// The file info that describes the removal of the version.
    pub(super) fn removal_file_info(&self, mode: &DeleteMode, creates_marker: bool) -> FileInfo {
        let options = &self.options;
        let mut file_info = FileInfo {
            name: self.object.to_string(),
            version_id: options.version_id.clone(),
            mark_deleted: mode.mark_delete,
            deleted: mode.delete_marker,
            mod_time: if options.m_time.is_zero() { self.erasure_objects.deps.clock.now() } else { options.m_time },
            replication_state: options.delete_replication.clone(),
            transition_status: options.transition.status.clone(),
            expire_restored: options.transition.expire_restored,
            ..Default::default()
        };
        file_info.set_tier_free_version_id(&must_get_uuid());
        if options.skip_free_version {
            file_info.set_skip_tier_free_version();
        }
        if creates_marker && options.versioned && file_info.version_id.is_empty() {
            file_info.version_id = must_get_uuid();
        }
        file_info
    }

pub(super) async fn delete_version(&self, target: &DeleteTarget, mut mode: DeleteMode) -> Result<ObjectInfo> {
        let options = &self.options;
        let purge = options.is_version_purge();
        let creates_marker = mode.mark_delete && self.versioning();
        if creates_marker && !mode.delete_marker {
            // versioning suspended means we add `null` version as
            // delete marker, if its not decided already.
            mode.delete_marker = options.version_suspended && options.version_id.is_empty();
        }
        let file_info = self.removal_file_info(&mode, creates_marker);
        // Add a delete marker, or delete the object version on all disks.
        self.erasure_objects.delete_object_version(ObjectRef::new(self.bucket, self.object), &file_info, options.delete_marker, purge).await.map_err(|error| self.object_error(error))?;
        let mut info = file_info.to_object_info(&HostDecrypter(self.erasure_objects.deps.host), self.bucket, self.object, self.versioning());
        if creates_marker {
            info.replication_decision = target.info.replication_decision.clone();
        } else if purge || target.info.delete_marker {
            // Preserve the DELETE response's identity without reusing it as a disk
            // instruction to create a marker. The lookup also exposes a data
            // version pending purge as deleted for visibility; only a stored
            // marker, which carries no erasure layout, is reported as one. A named
            // null marker is never a version purge (is_version_purge rejects the
            // null version id), so the removed marker is taken from the lookup here.
            info.delete_marker = target.info.delete_marker && target.info.data_blocks == 0;
        }
        Ok(info)
    }
}
