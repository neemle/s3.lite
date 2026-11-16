//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use crate::reloc::replication::{ReplicationState, VersionPurgeStatusType};
use chrono::SecondsFormat;
use s3lite_bucket_rules::internal::bucket::replication;
use crate::reloc::replication::{replicationStatusesMap, versionPurgeStatusesMap};
use serde::{Deserialize, Serialize};
use s3lite_gostd::vendor::errors;
use std::sync::LazyLock;

// AdminError - is a generic error for all admin APIs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdminError {
    pub Code: String,
    pub Message: String,
    pub StatusCode: i32,
}

impl AdminError {
    pub fn Error(&self) -> String {
        self.Message.clone()
    }
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for AdminError {}

// OwnedErr - type-preserving copy of an error value we only hold by reference (Go passes `error` values around freely;
// anyhow::Error is not Clone). Replaces the lossy `anyhow!("{}", err)` / `anyhow!(err.to_string())` idiom: typed errors
// registered with errors::RegisterCloneable (see registerErrorCloners) keep their concrete type, io errors their kind.
pub fn OwnedErr<T: errors::ErrCopy + ?Sized>(e: &T) -> Error {
    errors::OwnedErr(e)
}

pub static errTierMissingCredentials: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierMissingCredentials".to_string(),
    Message: "Specified remote credentials are empty".to_string(),
    StatusCode: 403, // http.StatusForbidden
});

pub static errTierBackendInUse: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierBackendInUse".to_string(),
    Message: "Specified remote tier is already in use".to_string(),
    StatusCode: 409, // http.StatusConflict
});

pub static errTierTypeUnsupported: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierTypeUnsupported".to_string(),
    Message: "Specified tier type is unsupported".to_string(),
    StatusCode: 400, // http.StatusBadRequest
});

pub static errTierBackendNotEmpty: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierBackendNotEmpty".to_string(),
    Message: "Specified remote backend is not empty".to_string(),
    StatusCode: 400,
});

pub static errTierInvalidConfig: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierInvalidConfig".to_string(),
    Message: "Unable to setup remote tier, check tier configuration".to_string(),
    StatusCode: 400,
});

// DeletedObject objects deleted
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeletedObject {
    #[serde(rename = "DeleteMarker", default, skip_serializing_if = "is_false_")]
    pub DeleteMarker: bool,
    #[serde(rename = "DeleteMarkerVersionId", default, skip_serializing_if = "String::is_empty")]
    pub DeleteMarkerVersionID: String,
    #[serde(rename = "Key", default, skip_serializing_if = "String::is_empty")]
    pub ObjectName: String,
    #[serde(rename = "VersionId", default, skip_serializing_if = "String::is_empty")]
    pub VersionID: String,
    // MTime of DeleteMarker on source that needs to be propagated to replica
    #[serde(skip)]
    pub DeleteMarkerMTime: DeleteMarkerMTime,
    // s3.lite extensions to support delete marker replication
    #[serde(skip)]
    pub ReplicationState: ReplicationState,

    #[serde(skip)]
    pub found: bool, // the object was found during deletion
}

fn is_false_(b: &bool) -> bool {
    !*b
}

// DeleteMarkerMTime is an embedded type containing time.Time for XML marshal
#[derive(Debug, Clone, Default)]
pub struct DeleteMarkerMTime {
    pub Time: Option<Timestamp>, // embedded time.Time; None == zero time
}

impl DeleteMarkerMTime {
    pub fn IsZero(&self) -> bool {
        self.Time.is_none()
    }

    // MarshalXML encodes expiration date if it is non-zero and encodes
    // empty string otherwise
    // TODO(port): xml.Encoder / xml.StartElement have no direct counterpart; returns the encoded text
    pub fn MarshalXML(&self, startElement: &str) -> Result<Option<String>> {
        if self.IsZero() {
            return Ok(None);
        }
        let t = self.Time.unwrap();
        Ok(Some(format!(
            "<{0}>{1}</{0}>",
            startElement,
            t.to_rfc3339_opts(SecondsFormat::Secs, true)
        )))
    }
}

// ObjectV object version key/versionId
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObjectV {
    #[serde(rename = "Key")]
    pub ObjectName: String,
    #[serde(rename = "VersionId")]
    pub VersionID: String,
}

// Go embedded-struct promotion: `ObjectToDelete.ObjectName` / `.VersionID` resolve through the embedded ObjectV.
impl std::ops::Deref for ObjectToDelete {
    type Target = ObjectV;
    fn deref(&self) -> &ObjectV {
        &self.ObjectV
    }
}
impl std::ops::DerefMut for ObjectToDelete {
    fn deref_mut(&mut self) -> &mut ObjectV {
        &mut self.ObjectV
    }
}

// ObjectToDelete carries key name for the object to delete.
// Deserialize goes through ObjectToDeleteXml: serde `flatten` does not work with quick-xml
// (text elements inside a flattened struct fail with "invalid type: map, expected a string").
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "ObjectToDeleteXml")]
pub struct ObjectToDelete {
    #[serde(flatten)]
    pub ObjectV: ObjectV,
    // Replication status of DeleteMarker
    #[serde(rename = "DeleteMarkerReplicationStatus", default)]
    pub DeleteMarkerReplicationStatus: String,
    // Status of versioned delete (of object or DeleteMarker)
    #[serde(rename = "VersionPurgeStatus", default)]
    pub VersionPurgeStatus: VersionPurgeStatusType,
    // VersionPurgeStatuses holds the internal
    #[serde(rename = "VersionPurgeStatuses", default)]
    pub VersionPurgeStatuses: String,
    // ReplicateDecisionStr stringified representation of replication decision
    #[serde(skip)]
    pub ReplicateDecisionStr: String,
}

#[derive(Deserialize)]
struct ObjectToDeleteXml {
    #[serde(rename = "Key", default)]
    ObjectName: String,
    #[serde(rename = "VersionId", default)]
    VersionID: String,
    #[serde(rename = "DeleteMarkerReplicationStatus", default)]
    DeleteMarkerReplicationStatus: String,
    #[serde(rename = "VersionPurgeStatus", default)]
    VersionPurgeStatus: VersionPurgeStatusType,
    #[serde(rename = "VersionPurgeStatuses", default)]
    VersionPurgeStatuses: String,
}

impl From<ObjectToDeleteXml> for ObjectToDelete {
    fn from(x: ObjectToDeleteXml) -> Self {
        ObjectToDelete {
            ObjectV: ObjectV { ObjectName: x.ObjectName, VersionID: x.VersionID },
            DeleteMarkerReplicationStatus: x.DeleteMarkerReplicationStatus,
            VersionPurgeStatus: x.VersionPurgeStatus,
            VersionPurgeStatuses: x.VersionPurgeStatuses,
            ReplicateDecisionStr: String::new(),
        }
    }
}

impl ObjectToDelete {
    /// ReplicationState returns replication state using other internal replication metadata in ObjectToDelete
    pub fn ReplicationState(&self) -> ReplicationState {
        let mut r = ReplicationState {
            ReplicationStatusInternal: self.DeleteMarkerReplicationStatus.clone(),
            VersionPurgeStatusInternal: self.VersionPurgeStatuses.clone(),
            ReplicateDecisionStr: self.ReplicateDecisionStr.clone(),
            ..Default::default()
        };

        r.Targets = replicationStatusesMap(&self.DeleteMarkerReplicationStatus);
        r.PurgeTargets = versionPurgeStatusesMap(&self.VersionPurgeStatuses);
        r
    }
}

impl DeletedObject {
    /// VersionPurgeStatus returns a composite version purge status across targets
    pub fn VersionPurgeStatus(&self) -> VersionPurgeStatusType {
        self.ReplicationState.CompositeVersionPurgeStatus()
    }

    /// DeleteMarkerReplicationStatus return composite replication status of delete marker across targets
    pub fn DeleteMarkerReplicationStatus(&self) -> replication::StatusType {
        self.ReplicationState.CompositeReplicationStatus()
    }
}
