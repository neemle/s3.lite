//! PORT OF go-src/internal/bucket/replication/rule.go (256 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

/// Status represents Enabled/Disabled status
pub type Status = String;

// Supported status types
pub const Enabled: &str = "Enabled";
pub const Disabled: &str = "Disabled";

/// DeleteMarkerReplication - whether delete markers are replicated - https://docs.aws.amazon.com/AmazonS3/latest/dev/replication-add-config.html
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeleteMarkerReplication {
    #[serde(rename = "Status", default)]
    pub Status: Status, // should be set to "Disabled" by default
}

impl DeleteMarkerReplication {
    /// IsEmpty returns true if DeleteMarkerReplication is not set
    pub fn IsEmpty(&self) -> bool {
        self.Status.len() == 0
    }

    /// Validate validates whether the status is disabled.
    pub fn Validate(&self) -> Result<()> {
        let d = self;
        if d.IsEmpty() {
            return Err(errClone(&errDeleteMarkerReplicationMissing));
        }
        if d.Status != Disabled && d.Status != Enabled {
            return Err(errClone(&errInvalidDeleteMarkerReplicationStatus));
        }
        Ok(())
    }
}

/// DeleteReplication - whether versioned deletes are replicated - this is a MinIO only
/// extension.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeleteReplication {
    #[serde(rename = "Status")]
    pub Status: Status, // should be set to "Disabled" by default
}

/// type deleteReplication DeleteReplication (sub-type without the custom UnmarshalXML)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct deleteReplication {
    #[serde(rename = "Status", default)]
    pub Status: Status,
}

impl DeleteReplication {
    /// IsEmpty returns true if DeleteReplication is not set
    pub fn IsEmpty(&self) -> bool {
        self.Status.len() == 0
    }

    /// Validate validates whether the status is disabled.
    pub fn Validate(&self) -> Result<()> {
        let d = self;
        if d.IsEmpty() {
            return Err(errClone(&errDeleteReplicationMissing));
        }
        if d.Status != Disabled && d.Status != Enabled {
            return Err(errClone(&errInvalidDeleteReplicationStatus));
        }
        Ok(())
    }

    /// UnmarshalXML - decodes XML data.
    pub fn UnmarshalXML(&mut self, xmlStr: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut drep: deleteReplication = quick_xml::de::from_str(xmlStr)?;
        if drep.Status.len() == 0 {
            drep.Status = Disabled.to_string();
        }
        self.Status = drep.Status;
        Ok(())
    }
}

impl<'de> Deserialize<'de> for DeleteReplication {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let mut drep = deleteReplication::deserialize(de)?;
        if drep.Status.len() == 0 {
            drep.Status = Disabled.to_string();
        }
        Ok(DeleteReplication { Status: drep.Status })
    }
}

/// ExistingObjectReplication - whether existing object replication is enabled
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ExistingObjectReplication {
    #[serde(rename = "Status")]
    pub Status: Status, // should be set to "Disabled" by default
}

/// type existingObjectReplication ExistingObjectReplication (sub-type without the custom UnmarshalXML)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct existingObjectReplication {
    #[serde(rename = "Status", default)]
    pub Status: Status,
}

impl ExistingObjectReplication {
    /// IsEmpty returns true if ExistingObjectReplication is not set
    pub fn IsEmpty(&self) -> bool {
        self.Status.len() == 0
    }

    /// Validate validates whether the status is disabled.
    pub fn Validate(&self) -> Result<()> {
        let e = self;
        if e.IsEmpty() {
            return Ok(());
        }
        if e.Status != Disabled && e.Status != Enabled {
            return Err(errClone(&errInvalidExistingObjectReplicationStatus));
        }
        Ok(())
    }

    /// UnmarshalXML - decodes XML data. Default to Disabled unless specified
    pub fn UnmarshalXML(&mut self, xmlStr: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut erep: existingObjectReplication = quick_xml::de::from_str(xmlStr)?;
        if erep.Status.len() == 0 {
            erep.Status = Disabled.to_string();
        }
        self.Status = erep.Status;
        Ok(())
    }
}

impl<'de> Deserialize<'de> for ExistingObjectReplication {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let mut erep = existingObjectReplication::deserialize(de)?;
        if erep.Status.len() == 0 {
            erep.Status = Disabled.to_string();
        }
        Ok(ExistingObjectReplication { Status: erep.Status })
    }
}

/// Rule - a rule for replication configuration.
// XMLName `xml:"Rule" json:"Rule"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Rule")]
pub struct Rule {
    #[serde(rename = "ID", default, skip_serializing_if = "String::is_empty")]
    pub ID: String,
    #[serde(rename = "Status", default)]
    pub Status: Status,
    #[serde(rename = "Priority", default)]
    pub Priority: i32,
    #[serde(rename = "DeleteMarkerReplication", default)]
    pub DeleteMarkerReplication: DeleteMarkerReplication,
    // MinIO extension to replicate versioned deletes
    #[serde(rename = "DeleteReplication", default)]
    pub DeleteReplication: DeleteReplication,
    #[serde(rename = "Destination", default)]
    pub Destination: Destination,
    #[serde(rename = "SourceSelectionCriteria", default)]
    pub SourceSelectionCriteria: SourceSelectionCriteria,
    #[serde(rename = "Filter", default)]
    pub Filter: Filter,
    #[serde(rename = "ExistingObjectReplication", default)]
    pub ExistingObjectReplication: ExistingObjectReplication,
}

pub static errInvalidRuleID: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("ID must be less than 255 characters");
pub static errEmptyRuleStatus: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Status should not be empty");
pub static errInvalidRuleStatus: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Status must be set to either Enabled or Disabled");
pub static errDeleteMarkerReplicationMissing: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("DeleteMarkerReplication must be specified");
pub static errPriorityMissing: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Priority must be specified");
pub static errInvalidDeleteMarkerReplicationStatus: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Delete marker replication status is invalid");
pub static errDestinationSourceIdentical: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Destination bucket cannot be the same as the source bucket.");
pub static errDeleteReplicationMissing: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Delete replication must be specified");
pub static errInvalidDeleteReplicationStatus: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Delete replication is either enable|disable");
pub static errInvalidExistingObjectReplicationStatus: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Existing object replication status is invalid");
pub static errTagsDeleteMarkerReplicationDisallowed: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Delete marker replication is not supported if any Tag filter is specified");

impl Rule {
    /// validateID - checks if ID is valid or not.
    pub fn validateID(&self) -> Result<()> {
        // cannot be longer than 255 characters
        if self.ID.len() > 255 {
            return Err(errClone(&errInvalidRuleID));
        }
        Ok(())
    }

    /// validateStatus - checks if status is valid or not.
    pub fn validateStatus(&self) -> Result<()> {
        let r = self;
        // Status can't be empty
        if r.Status.len() == 0 {
            return Err(errClone(&errEmptyRuleStatus));
        }

        // Status must be one of Enabled or Disabled
        if r.Status != Enabled && r.Status != Disabled {
            return Err(errClone(&errInvalidRuleStatus));
        }
        Ok(())
    }

    pub fn validateFilter(&self) -> Result<()> {
        self.Filter.Validate()
    }

    /// Prefix - a rule can either have prefix under <filter></filter> or under
    /// <filter><and></and></filter>. This method returns the prefix from the
    /// location where it is available
    pub fn Prefix(&self) -> String {
        let r = self;
        if r.Filter.Prefix != "" {
            return r.Filter.Prefix.clone();
        }
        r.Filter.And.Prefix.clone()
    }

    /// Tags - a rule can either have tag under <filter></filter> or under
    /// <filter><and></and></filter>. This method returns all the tags from the
    /// rule in the format tag1=value1&tag2=value2
    pub fn Tags(&self) -> String {
        let r = self;
        if !r.Filter.Tag.IsEmpty() {
            return r.Filter.Tag.to_string();
        }
        if r.Filter.And.Tags.len() != 0 {
            let mut buf = String::new();
            for t in r.Filter.And.Tags.iter() {
                if buf.len() > 0 {
                    buf.push_str("&");
                }
                buf.push_str(&t.to_string());
            }
            return buf;
        }
        String::new()
    }

    /// Validate - validates the rule element
    pub fn Validate(&self, bucket: &str, sameTarget: bool) -> Result<()> {
        let r = self;
        r.validateID()?;
        r.validateStatus()?;
        r.validateFilter()?;
        r.DeleteMarkerReplication.Validate()?;
        r.DeleteReplication.Validate()?;
        r.SourceSelectionCriteria.Validate()?;

        if r.Priority < 0 {
            return Err(errClone(&errPriorityMissing));
        }
        if r.Destination.Bucket == bucket && sameTarget {
            return Err(errClone(&errDestinationSourceIdentical));
        }
        if !r.Filter.Tag.IsEmpty() && (r.DeleteMarkerReplication.Status == Enabled) {
            return Err(errClone(&errTagsDeleteMarkerReplicationDisallowed));
        }
        r.ExistingObjectReplication.Validate()
    }

    /// MetadataReplicate  returns true if object is not a replica or in the case of replicas,
    /// replica modification sync is enabled.
    pub fn MetadataReplicate(&self, obj: &ObjectOpts) -> bool {
        let r = self;
        if !obj.Replica {
            return true;
        }
        obj.Replica && r.SourceSelectionCriteria.ReplicaModifications.Status == Enabled
    }
}
