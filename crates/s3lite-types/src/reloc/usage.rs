//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use crate::reloc::replication::{ReplicationState, VersionPurgeStatusType};
use chrono::SecondsFormat;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::reloc::replication::{replication_statuses_map, version_purge_statuses_map};
use serde::{Deserialize, Serialize};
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
    code: "XMinioAdminTierMissingCredentials".to_string(),
    message: "Specified remote credentials are empty".to_string(),
    status_code: 403, // http.StatusForbidden
});

pub static ERR_TIER_BACKEND_IN_USE: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierBackendInUse".to_string(),
    message: "Specified remote tier is already in use".to_string(),
    status_code: 409, // http.StatusConflict
});

pub static ERR_TIER_TYPE_UNSUPPORTED: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierTypeUnsupported".to_string(),
    message: "Specified tier type is unsupported".to_string(),
    status_code: 400, // http.StatusBadRequest
});

pub static ERR_TIER_BACKEND_NOT_EMPTY: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierBackendNotEmpty".to_string(),
    message: "Specified remote backend is not empty".to_string(),
    status_code: 400,
});

pub static ERR_TIER_INVALID_CONFIG: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierInvalidConfig".to_string(),
    message: "Unable to setup remote tier, check tier configuration".to_string(),
    status_code: 400,
});

// DeletedObject objects deleted
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeletedObject {
    #[serde(rename = "DeleteMarker", default, skip_serializing_if = "is_false_")]
    pub delete_marker: bool,
    #[serde(rename = "DeleteMarkerVersionId", default, skip_serializing_if = "String::is_empty")]
    pub delete_marker_version_id: String,
    #[serde(rename = "Key", default, skip_serializing_if = "String::is_empty")]
    pub object_name: String,
    #[serde(rename = "VersionId", default, skip_serializing_if = "String::is_empty")]
    pub version_id: String,
    // MTime of DeleteMarker on source that needs to be propagated to replica
    #[serde(skip)]
    pub delete_marker_m_time: DeleteMarkerMTime,
    // s3.lite extensions to support delete marker replication
    #[serde(skip)]
    pub replication_state: ReplicationState,

    #[serde(skip)]
    pub found: bool, // the object was found during deletion
}

fn is_false_(flag: &bool) -> bool {
    !*flag
}

// DeleteMarkerMTime is an embedded type containing time.Time for XML marshal
#[derive(Debug, Clone, Default)]
pub struct DeleteMarkerMTime {
    pub time: Option<Timestamp>, // embedded time.Time; None == zero time
}

impl DeleteMarkerMTime {
    pub fn is_zero(&self) -> bool {
        self.time.is_none()
    }

    // MarshalXML encodes expiration date if it is non-zero and encodes
    // empty string otherwise
    // TODO(port): xml.Encoder / xml.StartElement have no direct counterpart; returns the encoded text
    pub fn marshal_xml(&self, start_element: &str) -> Result<Option<String>> {
        if self.is_zero() {
            return Ok(None);
        }
        let time = self.time.unwrap();
        Ok(Some(format!(
            "<{0}>{1}</{0}>",
            start_element,
            time.to_rfc3339_opts(SecondsFormat::Secs, true)
        )))
    }
}

// ObjectV object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObjectV {
    #[serde(rename = "Key")]
    pub object_name: String,
    #[serde(rename = "VersionId")]
    pub version_id: String,
}

// Go embedded-struct promotion: `ObjectToDelete.ObjectName` / `.VersionID` resolve through the embedded ObjectV.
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
// Deserialize goes through ObjectToDeleteXml: serde `flatten` does not work with quick-xml
// (text elements inside a flattened struct fail with "invalid type: map, expected a string").
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "ObjectToDeleteXml")]
pub struct ObjectToDelete {
    #[serde(flatten)]
    pub object_v: ObjectV,
    // Replication status of DeleteMarker
    #[serde(rename = "DeleteMarkerReplicationStatus", default)]
    pub delete_marker_replication_status: String,
    // Status of versioned delete (of object or DeleteMarker)
    #[serde(rename = "VersionPurgeStatus", default)]
    pub version_purge_status: VersionPurgeStatusType,
    // VersionPurgeStatuses holds the internal
    #[serde(rename = "VersionPurgeStatuses", default)]
    pub version_purge_statuses: String,
    // ReplicateDecisionStr stringified representation of replication decision
    #[serde(skip)]
    pub replicate_decision_str: String,
}

#[derive(Deserialize)]
struct ObjectToDeleteXml {
    #[serde(rename = "Key", default)]
    object_name: String,
    #[serde(rename = "VersionId", default)]
    version_id: String,
    #[serde(rename = "DeleteMarkerReplicationStatus", default)]
    delete_marker_replication_status: String,
    #[serde(rename = "VersionPurgeStatus", default)]
    version_purge_status: VersionPurgeStatusType,
    #[serde(rename = "VersionPurgeStatuses", default)]
    version_purge_statuses: String,
}

impl From<ObjectToDeleteXml> for ObjectToDelete {
    fn from(x: ObjectToDeleteXml) -> Self {
        ObjectToDelete {
            object_v: ObjectV { object_name: x.object_name, version_id: x.version_id },
            delete_marker_replication_status: x.delete_marker_replication_status,
            version_purge_status: x.version_purge_status,
            version_purge_statuses: x.version_purge_statuses,
            replicate_decision_str: String::new(),
        }
    }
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
