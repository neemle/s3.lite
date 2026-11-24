use crate::*;
use crate::internal::bucket::replication;
use crate::bucket_replication::constants::{REPLICATE_EXISTING, REPLICATE_HEAL, REPLICATE_HEAL_DELETE};
use crate::bucket_replication::target_replication::queue_replicate_deletes_wrapper;
use crate::bucket_replication::deleted_object_replication_info::DeletedObjectReplicationInfo;

/// The healing of one object version whose replication failed or is due: queues the task for the replication pool.
pub(super) struct ReplicationHeal {
    pub(super) app: &'static AppState,
    pub(super) info: ReplicateObjectInfo,
    pub(super) retry_count: i32,
}

/// Whether the version is a delete: a delete marker, or a version that is purged.
pub(super) fn is_delete(info: &ReplicateObjectInfo) -> bool {
    info.delete_marker || !info.version_purge_status.empty()
}

impl ReplicationHeal {
    pub(super) async fn queue(&mut self) {
        if is_delete(&self.info) {
            self.queue_delete().await;
        } else {
            self.queue_object().await;
        }
    }

    async fn queue_delete(&self) {
        let info = &self.info;
        let (version_id, delete_marker_version_id) = if info.version_purge_status.empty() { (String::new(), info.version_id.clone()) } else { (info.version_id.clone(), String::new()) };
        let deletion = DeletedObjectReplicationInfo {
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
            op_type: replication::HEAL_REPLICATION_TYPE,
            event_type: REPLICATE_HEAL_DELETE.to_string(),
            retry_count: self.retry_count,
            ..Default::default()
        };
        // heal delete marker replication failure or versioned delete replication failure
        let failed = info.replication_status == *replication::PENDING || info.replication_status == *replication::FAILED ||
            info.version_purge_status == *replication::VERSION_PURGE_FAILED || info.version_purge_status == *replication::VERSION_PURGE_PENDING;
        if failed {
            self.app.repl.pool().await.unwrap().queue_replica_delete_task(deletion);
        } else if info.existing_obj_resync.must_resync() && (info.replication_status == *replication::COMPLETED || info.replication_status.empty()) {
            // if replication status is Complete on DeleteMarker and existing object resync required
            queue_replicate_deletes_wrapper(&self.app.repl, deletion, info.existing_obj_resync.clone());
        }
    }

    async fn queue_object(&mut self) {
        let info = &mut self.info;
        if info.existing_obj_resync.must_resync() {
            info.op_type = replication::EXISTING_OBJECT_REPLICATION_TYPE;
        }
        if info.replication_status == *replication::PENDING || info.replication_status == *replication::FAILED {
            info.event_type = REPLICATE_HEAL.to_string();
        } else if info.existing_obj_resync.must_resync() {
            info.event_type = REPLICATE_EXISTING.to_string();
        } else {
            return;
        }
        self.app.repl.pool().await.unwrap().queue_replica_task(info.clone());
    }
}
