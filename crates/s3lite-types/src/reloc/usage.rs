//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use s3lite_time::Timestamp;
use crate::reloc::replication::{ReplicationState, VersionPurgeStatusType};
use s3lite_bucket_rules::internal::bucket::replication;
use crate::reloc::replication::{replication_statuses_map, version_purge_statuses_map};
use std::sync::LazyLock;

// AdminError - is a generic error for all admin APIs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdminError {
    pub code: String,
    pub message: String,
    pub status_code: i32,
}

impl AdminError {
    pub fn error(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}
impl std::error::Error for AdminError {}

pub static ERR_TIER_MISSING_CREDENTIALS: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierMissingCredentials"),
    message: "Specified remote credentials are empty".to_string(),
    status_code: 403, // http.StatusForbidden
});

pub static ERR_TIER_BACKEND_IN_USE: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierBackendInUse"),
    message: "Specified remote tier is already in use".to_string(),
    status_code: 409, // http.StatusConflict
});

pub static ERR_TIER_TYPE_UNSUPPORTED: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierTypeUnsupported"),
    message: "Specified tier type is unsupported".to_string(),
    status_code: 400, // http.StatusBadRequest
});

pub static ERR_TIER_BACKEND_NOT_EMPTY: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierBackendNotEmpty"),
    message: "Specified remote backend is not empty".to_string(),
    status_code: 400,
});

pub static ERR_TIER_INVALID_CONFIG: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: error_code("AdminTierInvalidConfig"),
    message: "Unable to setup remote tier, check tier configuration".to_string(),
    status_code: 400,
});

// DeletedObject objects deleted
#[derive(Debug, Clone, Default)]
pub struct DeletedObject {
    pub delete_marker: bool,
    pub delete_marker_version_id: String,
    pub object_name: String,
    pub version_id: String,
    // MTime of DeleteMarker on source that needs to be propagated to replica
    pub delete_marker_m_time: DeleteMarkerMTime,
    // s3.lite extensions to support delete marker replication
    pub replication_state: ReplicationState,
    pub found: bool, // the object was found during deletion
}

// DeleteMarkerMTime is an embedded type containing time.Time for XML marshal
#[derive(Debug, Clone, Default)]
pub struct DeleteMarkerMTime {
    pub time: Option<Timestamp>, // embedded time.Time; None == zero time
}

impl DeleteMarkerMTime {

}

// ObjectV object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ObjectV {
    pub object_name: String,
    pub version_id: String,
}

// The reference embedded-struct promotion: `ObjectToDelete.ObjectName` / `.VersionID` resolve through the
// embedded ObjectV.
impl std::ops::Deref for ObjectToDelete {
    type Target = ObjectV;
    fn deref(&self) -> &ObjectV {
        &self.object_v
    }
}
impl std::ops::DerefMut for ObjectToDelete {
    fn deref_mut(&mut self) -> &mut ObjectV {
        &mut self.object_v
    }
}

// ObjectToDelete carries key name for the object to delete.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ObjectToDelete {
    pub object_v: ObjectV,
    // Replication status of DeleteMarker
    pub delete_marker_replication_status: String,
    // Status of versioned delete (of object or DeleteMarker)
    pub version_purge_status: VersionPurgeStatusType,
    // VersionPurgeStatuses holds the internal
    pub version_purge_statuses: String,
    // ReplicateDecisionStr stringified representation of replication decision
    pub replicate_decision_str: String,
}

impl ObjectToDelete {
    /// ReplicationState returns replication state using other internal replication metadata in ObjectToDelete
    pub fn replication_state(&self) -> ReplicationState {
        let mut state = ReplicationState {
            replication_status_internal: self.delete_marker_replication_status.clone(),
            version_purge_status_internal: self.version_purge_statuses.clone(),
            replicate_decision_str: self.replicate_decision_str.clone(),
            ..Default::default()
        };

        state.targets = replication_statuses_map(&self.delete_marker_replication_status);
        state.purge_targets = version_purge_statuses_map(&self.version_purge_statuses);
        state
    }
}

impl DeletedObject {
    /// VersionPurgeStatus returns a composite version purge status across targets
    pub fn version_purge_status(&self) -> VersionPurgeStatusType {
        self.replication_state.composite_version_purge_status()
    }

    /// DeleteMarkerReplicationStatus return composite replication status of delete marker across targets
    pub fn delete_marker_replication_status(&self) -> replication::StatusType {
        self.replication_state.composite_replication_status()
    }
}
