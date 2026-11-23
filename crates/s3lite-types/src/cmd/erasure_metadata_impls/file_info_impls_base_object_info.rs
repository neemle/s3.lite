use crate::internal::http as xhttp;
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::storage_datatypes::FileInfo;
use crate::reloc::erasure::{
    TIER_FVID, TIER_FV_MARKER, TIER_SKIP_FVID, X_SRV_DATA_MOV,
    X_SRV_HEALING,
};
use crate::reloc::ilm::parse_restore_obj_status;
use crate::reloc::misc::GLOBAL_SRV_DEFAULT_STORAGE_CLASS;
use crate::reloc::replication::VersionPurgeStatusType;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, has_suffix};
use crate::internal::bucket::replication;

impl FileInfo {
    pub(super) fn base_object_info(&self, bucket: &str, object: &str, versioned: bool) -> ObjectInfo {
        let file_info = self;
        let mut version_id = file_info.version_id.clone();
        if versioned && version_id == "" {
            version_id = NULL_VERSION_ID.to_string();
        }

        ObjectInfo {
            is_dir: has_suffix(object, SLASH_SEPARATOR),
            bucket: bucket.to_string(),
            name: object.to_string(),
            parity_blocks: file_info.erasure.parity_blocks as i32,
            data_blocks: file_info.erasure.data_blocks as i32,
            version_id: version_id,
            is_latest: file_info.is_latest,
            delete_marker: file_info.deleted,
            size: file_info.size,
            mod_time: file_info.mod_time.clone(),
            legacy: file_info.xlv1,
            content_type: file_info.metadata_value("content-type"),
            content_encoding: file_info.metadata_value("content-encoding"),
            num_versions: file_info.num_versions as i32,
            successor_mod_time: file_info.successor_mod_time.clone(),
            cache_control: file_info.metadata_value("cache-control"),
            ..Default::default()
        }
    }

    // fillReplicationInfo - adds the replication and version purge status to the object info.
    pub(super) fn fill_replication_info(&self, obj_info: &mut ObjectInfo) {
        let file_info = self;
        obj_info.replication_status_internal = file_info.replication_state.replication_status_internal.clone();
        obj_info.version_purge_status_internal = file_info.replication_state.version_purge_status_internal.clone();
        obj_info.replication_status = file_info.replication_status();
        // overlay x-amx-replication-status if present for replicas
        if obj_info.replication_status.empty()
            && let Some(state) = file_info.metadata.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS)
            && *state == replication::REPLICA.to_string() {
                obj_info.replication_status = replication::StatusType(state.clone());
            }
        obj_info.version_purge_status = file_info.version_purge_status();
    }

    // fillRestoreStatus - set restore status for transitioned object
    pub(super) fn fill_restore_status(&self, obj_info: &mut ObjectInfo) {
        if let Some(restore_hdr) = self.metadata.get(xhttp::AMZ_RESTORE)
            && let Ok(restore_status) = parse_restore_obj_status(restore_hdr) {
                obj_info.restore_ongoing = restore_status.ongoing();
                obj_info.restore_expires = restore_status.expiry().0;
            }
    }

    // objectStorageClass - the storage class: the transition tier, else the stored one, else the default.
    pub(super) fn object_storage_class(&self) -> String {
        if self.transition_tier != "" {
            self.transition_tier.clone()
        } else if let Some(sc) = self.metadata.get(xhttp::AMZ_STORAGE_CLASS) {
            sc.clone()
        } else {
            GLOBAL_SRV_DEFAULT_STORAGE_CLASS.to_string()
        }
    }

    // TransitionInfoEquals returns true if transition related information are equal, false otherwise.
    pub(crate) fn transition_info_equals(&self, ofi: &FileInfo) -> bool {
        if self.transition_status != ofi.transition_status ||
            self.transition_tier != ofi.transition_tier ||
            self.transitioned_obj_name != ofi.transitioned_obj_name ||
            self.transition_version_id != ofi.transition_version_id {
            return false;
        }
        true
    }
}

impl FileInfo {
    // SetTierFreeVersionID sets free-version's versionID. This method is used by
    // object layer to pass down a versionID to set for a free-version that may be
    // created.
    pub fn set_tier_free_version_id(&mut self, version_id: &str) {
        self.metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID), version_id.to_string());
    }

    // TierFreeVersionID returns the free-version's version id.
    pub fn tier_free_version_id(&self) -> String {
        self.metadata.get(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID)).cloned().unwrap_or_default()
    }

    // SetTierFreeVersion sets fi as a free-version. This method is used by
    // lower layers to indicate a free-version.
    pub fn set_tier_free_version(&mut self) {
        self.metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FV_MARKER), String::new());
    }

    // SetSkipTierFreeVersion indicates to skip adding a tier free version id.
    // Note: Used only when expiring tiered objects and the remote content has
    // already been scheduled for deletion
    pub fn set_skip_tier_free_version(&mut self) {
        self.metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_SKIP_FVID), String::new());
    }

    // SkipTierFreeVersion returns true if set, false otherwise.
    // See SetSkipTierVersion for its purpose.
    pub(crate) fn skip_tier_free_version(&self) -> bool {
        self.metadata.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_SKIP_FVID))
    }

    // TierFreeVersion returns true if version is a free-version.
    pub fn tier_free_version(&self) -> bool {
        self.metadata.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FV_MARKER))
    }

    // IsRestoreObjReq returns true if fi corresponds to a RestoreObject request.
    pub fn is_restore_obj_req(&self) -> bool {
        if let Some(restore_hdr) = self.metadata.get(xhttp::AMZ_RESTORE)
            && let Ok(restore_status) = parse_restore_obj_status(restore_hdr)
                && !restore_status.ongoing() {
                    return true;
                }
        false
    }

    // VersionPurgeStatus returns overall version purge status for this object version across targets
    pub fn version_purge_status(&self) -> VersionPurgeStatusType {
        self.replication_state.composite_version_purge_status()
    }

    // ReplicationStatus returns overall version replication status for this object version across targets
    pub(crate) fn replication_status(&self) -> replication::StatusType {
        self.replication_state.composite_replication_status()
    }

    // DeleteMarkerReplicationStatus returns overall replication status for this delete marker version across targets
    pub fn delete_marker_replication_status(&self) -> replication::StatusType {
        if self.deleted {
            return self.replication_state.composite_replication_status();
        }
        replication::StatusType(String::new())
    }
}

impl FileInfo {
    // SetHealing marks object (version) as being healed.
    // Note: this is to be used only from healObject
    pub fn set_healing(&mut self) {
        self.metadata.insert(X_SRV_HEALING.clone(), "true".to_string());
    }

    // Healing returns true if object is being healed (i.e fi is being passed down
    // from healObject)
    pub fn healing(&self) -> bool {
        self.metadata.contains_key(&*X_SRV_HEALING)
    }

    // SetDataMov marks object (version) as being currently
    // in movement, such as decommissioning or rebalance.
    pub fn set_data_mov(&mut self) {
        self.metadata.insert(X_SRV_DATA_MOV.clone(), "true".to_string());
    }

    // DataMov returns true if object is being in movement
    pub(crate) fn data_mov(&self) -> bool {
        self.metadata.contains_key(&*X_SRV_DATA_MOV)
    }
}
