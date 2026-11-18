//! PORT OF go-src/internal/bucket/replication/rule.go (256 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;


/// Status represents Enabled/Disabled status
pub type Status = String;

// Supported status types
pub const ENABLED: &str = "Enabled";
pub const DISABLED: &str = "Disabled";

/// DeleteMarkerReplication - whether delete markers are replicated:
/// https://docs.aws.amazon.com/AmazonS3/latest/dev/replication-add-config.html
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeleteMarkerReplication {
    #[serde(rename = "Status", default)]
    pub status: Status, // should be set to "Disabled" by default
}

impl DeleteMarkerReplication {
    /// IsEmpty returns true if DeleteMarkerReplication is not set
    pub fn is_blank(&self) -> bool {
        self.status.len() == 0
    }

    /// Validate validates whether the status is disabled.
    pub fn ensure_valid(&self) -> Result<()> {
        let delete_marker_replication = self;
        if delete_marker_replication.is_blank() {
            return Err(err_clone(&ReplicationRuleError::DeleteMarkerReplicationMissing));
        }
        if delete_marker_replication.status != DISABLED && delete_marker_replication.status != ENABLED {
            return Err(err_clone(&ReplicationRuleError::InvalidDeleteMarkerReplicationStatus));
        }
        Ok(())
    }
}

/// DeleteReplication - whether versioned deletes are replicated - this is a s3.lite only
/// extension.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeleteReplication {
    #[serde(rename = "Status")]
    pub status: Status, // should be set to "Disabled" by default
}

/// type deleteReplication DeleteReplication (sub-type without the custom UnmarshalXML)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "deleteReplication")]
pub(crate) struct PlainDeleteReplication {
    #[serde(rename = "Status", default)]
    pub status: Status,
}

impl DeleteReplication {
    /// IsEmpty returns true if DeleteReplication is not set
    pub fn is_blank(&self) -> bool {
        self.status.len() == 0
    }

    /// Validate validates whether the status is disabled.
    pub fn ensure_valid(&self) -> Result<()> {
        let delete_replication = self;
        if delete_replication.is_blank() {
            return Err(err_clone(&ReplicationRuleError::DeleteReplicationMissing));
        }
        if delete_replication.status != DISABLED && delete_replication.status != ENABLED {
            return Err(err_clone(&ReplicationRuleError::InvalidDeleteReplicationStatus));
        }
        Ok(())
    }

    /// UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, xml_str: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut drep: PlainDeleteReplication = quick_xml::de::from_str(xml_str)?;
        if drep.status.len() == 0 {
            drep.status = DISABLED.to_string();
        }
        self.status = drep.status;
        Ok(())
    }
}

impl<'de> Deserialize<'de> for DeleteReplication {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let mut drep = PlainDeleteReplication::deserialize(de)?;
        if drep.status.len() == 0 {
            drep.status = DISABLED.to_string();
        }
        Ok(DeleteReplication { status: drep.status })
    }
}

/// ExistingObjectReplication - whether existing object replication is enabled
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ExistingObjectReplication {
    #[serde(rename = "Status")]
    pub status: Status, // should be set to "Disabled" by default
}

/// type existingObjectReplication ExistingObjectReplication (sub-type without the custom UnmarshalXML)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "existingObjectReplication")]
pub(crate) struct PlainExistingObjectReplication {
    #[serde(rename = "Status", default)]
    pub status: Status,
}

impl ExistingObjectReplication {
    /// IsEmpty returns true if ExistingObjectReplication is not set
    pub fn is_blank(&self) -> bool {
        self.status.len() == 0
    }

    /// Validate validates whether the status is disabled.
    pub fn ensure_valid(&self) -> Result<()> {
        let existing_object_replication = self;
        if existing_object_replication.is_blank() {
            return Ok(());
        }
        if existing_object_replication.status != DISABLED && existing_object_replication.status != ENABLED {
            return Err(err_clone(&ReplicationRuleError::InvalidExistingObjectReplicationStatus));
        }
        Ok(())
    }

    /// UnmarshalXML - decodes XML data. Default to Disabled unless specified
    pub fn unmarshal_xml(&mut self, xml_str: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut erep: PlainExistingObjectReplication = quick_xml::de::from_str(xml_str)?;
        if erep.status.len() == 0 {
            erep.status = DISABLED.to_string();
        }
        self.status = erep.status;
        Ok(())
    }
}

impl<'de> Deserialize<'de> for ExistingObjectReplication {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let mut erep = PlainExistingObjectReplication::deserialize(de)?;
        if erep.status.len() == 0 {
            erep.status = DISABLED.to_string();
        }
        Ok(ExistingObjectReplication { status: erep.status })
    }
}

/// Rule - a rule for replication configuration.
// XMLName `xml:"Rule" json:"Rule"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Rule")]
pub struct Rule {
    #[serde(rename = "ID", default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(rename = "Status", default)]
    pub status: Status,
    #[serde(rename = "Priority", default)]
    pub priority: i32,
    #[serde(rename = "DeleteMarkerReplication", default)]
    pub delete_marker_replication: DeleteMarkerReplication,
    // s3.lite extension to replicate versioned deletes
    #[serde(rename = "DeleteReplication", default)]
    pub delete_replication: DeleteReplication,
    #[serde(rename = "Destination", default)]
    pub destination: Destination,
    #[serde(rename = "SourceSelectionCriteria", default)]
    pub source_selection_criteria: SourceSelectionCriteria,
    #[serde(rename = "Filter", default)]
    pub filter: Filter,
    #[serde(rename = "ExistingObjectReplication", default)]
    pub existing_object_replication: ExistingObjectReplication,
}

impl Rule {
    /// validateID - checks if ID is valid or not.
    pub(crate) fn validate_id(&self) -> Result<()> {
        // cannot be longer than 255 characters
        if self.id.len() > 255 {
            return Err(err_clone(&ReplicationRuleError::InvalidRuleID));
        }
        Ok(())
    }

    /// validateStatus - checks if status is valid or not.
    pub(crate) fn validate_status(&self) -> Result<()> {
        let rule = self;
        // Status can't be empty
        if rule.status.len() == 0 {
            return Err(err_clone(&ReplicationRuleError::EmptyRuleStatus));
        }

        // Status must be one of Enabled or Disabled
        if rule.status != ENABLED && rule.status != DISABLED {
            return Err(err_clone(&ReplicationRuleError::InvalidRuleStatus));
        }
        Ok(())
    }

    pub(crate) fn validate_filter(&self) -> Result<()> {
        self.filter.ensure_valid()
    }

    /// Prefix - a rule can either have prefix under <filter></filter> or under
    /// <filter><and></and></filter>. This method returns the prefix from the
    /// location where it is available
    pub fn prefix(&self) -> String {
        let rule = self;
        if rule.filter.prefix != "" {
            return rule.filter.prefix.clone();
        }
        rule.filter.and.prefix.clone()
    }

    /// Tags - a rule can either have tag under <filter></filter> or under
    /// <filter><and></and></filter>. This method returns all the tags from the
    /// rule in the format tag1=value1&tag2=value2
    pub fn tags(&self) -> String {
        let rule = self;
        if !rule.filter.tag.is_blank() {
            return rule.filter.tag.to_string();
        }
        if rule.filter.and.tags.len() != 0 {
            let tags: Vec<String> = rule.filter.and.tags.iter().map(std::string::ToString::to_string).collect();
            return tags.join("&");
        }
        String::new()
    }

    /// Validate - validates the rule element
    pub fn ensure_valid(&self, bucket: &str, same_target: bool) -> Result<()> {
        let rule = self;
        rule.validate_id()?;
        rule.validate_status()?;
        rule.validate_filter()?;
        rule.delete_marker_replication.ensure_valid()?;
        rule.delete_replication.ensure_valid()?;
        rule.source_selection_criteria.ensure_valid()?;

        if rule.priority < 0 {
            return Err(err_clone(&ReplicationRuleError::PriorityMissing));
        }
        if rule.destination.bucket == bucket && same_target {
            return Err(err_clone(&ReplicationRuleError::DestinationSourceIdentical));
        }
        if !rule.filter.tag.is_blank() && (rule.delete_marker_replication.status == ENABLED) {
            return Err(err_clone(&ReplicationRuleError::TagsDeleteMarkerReplicationDisallowed));
        }
        rule.existing_object_replication.ensure_valid()
    }

    /// MetadataReplicate  returns true if object is not a replica or in the case of replicas,
    /// replica modification sync is enabled.
    pub(crate) fn metadata_replicate(&self, object: &ObjectOpts) -> bool {
        let rule = self;
        if !object.replica {
            return true;
        }
        object.replica && rule.source_selection_criteria.replica_modifications.status == ENABLED
    }
}

// Failures of one replication rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum ReplicationRuleError {
    #[error("ID must be less than 255 characters")]
    InvalidRuleID,
    #[error("Status should not be empty")]
    EmptyRuleStatus,
    #[error("Status must be set to either Enabled or Disabled")]
    InvalidRuleStatus,
    #[error("DeleteMarkerReplication must be specified")]
    DeleteMarkerReplicationMissing,
    #[error("Priority must be specified")]
    PriorityMissing,
    #[error("Delete marker replication status is invalid")]
    InvalidDeleteMarkerReplicationStatus,
    #[error("Destination bucket cannot be the same as the source bucket.")]
    DestinationSourceIdentical,
    #[error("Delete replication must be specified")]
    DeleteReplicationMissing,
    #[error("Delete replication is either enable|disable")]
    InvalidDeleteReplicationStatus,
    #[error("Existing object replication status is invalid")]
    InvalidExistingObjectReplicationStatus,
    #[error("Delete marker replication is not supported if any Tag filter is specified")]
    TagsDeleteMarkerReplicationDisallowed,
}
