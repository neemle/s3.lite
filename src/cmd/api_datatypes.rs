//! PORT OF go-src/cmd/api-datatypes.go (85 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc, SecondsFormat};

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
    pub Time: Option<crate::domain::kernel::gotime::Time>, // embedded time.Time; None == zero time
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

// createBucketLocationConfiguration container for bucket configuration request from client.
// Used for parsing the location from the request body for Makebucket.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "CreateBucketConfiguration")]
pub struct createBucketLocationConfiguration {
    // XMLName xml.Name `xml:"CreateBucketConfiguration" json:"-"` -> struct rename above
    #[serde(rename = "LocationConstraint", default)]
    pub Location: String,
}

// DeleteObjectsRequest - xml carrying the object key names which needs to be deleted.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeleteObjectsRequest {
    // Element to enable quiet mode for the request
    #[serde(rename = "Quiet", default)]
    pub Quiet: bool,
    // List of objects to be deleted
    #[serde(rename = "Object", default)]
    pub Objects: Vec<ObjectToDelete>,
}
