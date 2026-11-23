use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::replication;
use s3lite_types::reloc::replication::{
    ReplicateDecision, replication_statuses_map, version_purge_statuses_map,
};
use chrono::{DateTime, Utc};
use crate::internal::crypto;

/// An object version whose replication is to be healed, with the metadata its replication decision is taken from.
pub(super) struct HealCandidate<'a> {
    pub(super) app: &'static AppState,
    pub(super) object: ObjectInfo,
    pub(super) user_defined: HashMap<String, String>,
    pub(super) rcfg: &'a ReplicationConfig,
}

impl<'a> HealCandidate<'a> {
    pub(super) fn new(app: &'static AppState, object: ObjectInfo, rcfg: &'a ReplicationConfig) -> Self {
        let user_defined = clone_mss(&object.user_defined);
        let mut candidate = Self { app, object, user_defined, rcfg };
        if let Some(config) = rcfg.config.as_ref()
            && !config.role_arn.is_empty()
        {
            candidate.adopt_role_arn(&config.role_arn);
        }
        candidate
    }

    /// For backward compatibility of objects pending/failed replication.
    /// Save replication related statuses in the new internal representation for
    /// compatible behavior.
    fn adopt_role_arn(&mut self, role_arn: &str) {
        let object = &mut self.object;
        if !object.replication_status.empty() {
            object.replication_status_internal = format!("{}={};", role_arn, object.replication_status);
        }
        if !object.version_purge_status.empty() {
            object.version_purge_status_internal = format!("{}={};", role_arn, object.version_purge_status);
        }
        let reset_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_RESET}");
        let keys: Vec<String> = self.user_defined.keys().filter(|key| key.eq_ignore_ascii_case(&reset_key)).cloned().collect();
        for key in keys {
            if let Some(value) = self.user_defined.remove(&key) {
                self.user_defined.insert(target_reset_header(role_arn), value);
            }
        }
    }

    pub(super) async fn decision(&self) -> ReplicateDecision {
        let object = &self.object;
        if !object.delete_marker && object.version_purge_status.empty() {
            let options = get_must_replicate_options(&self.user_defined, &object.user_tags, replication::StatusType::default(), replication::HEAL_REPLICATION_TYPE, &ObjectOptions::default());
            return must_replicate(self.app, &GLOBAL_CONTEXT, &object.bucket, &object.name, options).await;
        }
        let request = ObjectToDelete {
            object_v: ObjectV {
                object_name: object.name.clone(),
                version_id: object.version_id.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        let options = ObjectOptions {
            versioned: self.app.buckets.bucket_versioning_sys.prefix_enabled(&object.bucket, &object.name).await,
            version_suspended: self.app.buckets.bucket_versioning_sys.prefix_suspended(&object.bucket, &object.name).await,
            ..Default::default()
        };
        check_replicate_delete(self.app, &GLOBAL_CONTEXT, &DeleteCheck { bucket: &object.bucket, request: &request, version: object, options: &options, lookup_error: None }).await
    }

    pub(super) async fn info(self) -> ReplicateObjectInfo {
        let decision = self.decision().await;
        let object = &self.object;
        let target_statuses = replication_statuses_map(&object.replication_status_internal);
        let target_purge_statuses = version_purge_statuses_map(&object.version_purge_status_internal);
        let existing_obj_resync = self.rcfg.resync_with_state(self.app, object, &decision, &target_statuses).await;
        let replicated_at = DateTime::parse_from_rfc3339(self.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}")).map_or("", std::string::String::as_str))
            .map_or_default(|timestamp| timestamp.with_timezone(&Utc));
        let mut replication_state = object.replication_state();
        replication_state.replicate_decision_str = decision.string();
        let ssec = crypto::SSEC.is_encrypted(&object.user_defined);
        ReplicateObjectInfo {
            replication_state,
            op_type: replication::HEAL_REPLICATION_TYPE,
            dsc: decision,
            existing_obj_resync,
            target_statuses,
            target_purge_statuses,
            replication_timestamp: Timestamp(replicated_at),
            ssec,
            checksum: if ssec { object.checksum.clone() } else { Default::default() },
            ..self.object_info()
        }
    }

    /// The facts about the version itself, which the replication info repeats.
    fn object_info(&self) -> ReplicateObjectInfo {
        let object = &self.object;
        ReplicateObjectInfo {
            name: object.name.clone(),
            size: object.size,
            actual_size: object.get_actual_size().unwrap_or_default(),
            bucket: object.bucket.clone(),
            version_id: object.version_id.clone(),
            e_tag: object.e_tag.clone(),
            mod_time: object.mod_time,
            replication_status: object.replication_status.clone(),
            replication_status_internal: object.replication_status_internal.clone(),
            delete_marker: object.delete_marker,
            version_purge_status_internal: object.version_purge_status_internal.clone(),
            version_purge_status: object.version_purge_status.clone(),
            user_tags: object.user_tags.clone(),
            ..Default::default()
        }
    }
}
