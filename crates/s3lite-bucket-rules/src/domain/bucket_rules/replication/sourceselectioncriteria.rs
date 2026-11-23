//! PORT OF go-src/internal/bucket/replication/sourceselectioncriteria.go (76 lines)
#![warn(unused_must_use)]
use crate::domain::bucket_rules::replication::error::err_clone;
use crate::domain::bucket_rules::replication::replication::ReplicationConfigError;
use crate::domain::bucket_rules::replication::rule::{DISABLED, ENABLED, Status};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

/// ReplicaModifications specifies if replica modification sync is enabled
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplicaModifications {
    #[serde(rename = "Status", default)]
    pub status: Status,
}

/// SourceSelectionCriteria - specifies additional source selection criteria in ReplicationConfiguration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceSelectionCriteria {
    pub replica_modifications: ReplicaModifications,
}

/// type sourceSelectionCriteria SourceSelectionCriteria (sub-type without the custom (de)serializers)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "sourceSelectionCriteria")]
pub(crate) struct PlainSourceSelectionCriteria {
    #[serde(rename = "ReplicaModifications", default)]
    pub replica_modifications: ReplicaModifications,
}

impl SourceSelectionCriteria {
    /// IsValid - checks whether SourceSelectionCriteria is valid or not.
    pub fn is_valid(&self) -> bool {
        let source_selection_criteria = self;
        source_selection_criteria.replica_modifications.status == ENABLED || source_selection_criteria.replica_modifications.status == DISABLED
    }

    /// Validate source selection criteria
    pub fn ensure_valid(&self) -> Result<()> {
        let source_selection_criteria = self;
        if *source_selection_criteria == SourceSelectionCriteria::default() {
            return Ok(());
        }
        if !source_selection_criteria.is_valid() {
            return Err(err_clone(&ReplicationConfigError::InvalidSourceSelectionCriteria));
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for SourceSelectionCriteria {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let mut ssc = PlainSourceSelectionCriteria::deserialize(deserializer)?;
        if ssc.replica_modifications.status.len() == 0 {
            ssc.replica_modifications.status = ENABLED.to_string();
        }
        Ok(SourceSelectionCriteria { replica_modifications: ssc.replica_modifications })
    }
}

/// The XML form of the criteria: the replica modification switch, when it is valid.
#[derive(Serialize)]
#[serde(rename = "SourceSelectionCriteria")]
struct SourceSelectionCriteriaXml<'a> {
    #[serde(rename = "ReplicaModifications", skip_serializing_if = "Option::is_none")]
    replica_modifications: Option<&'a ReplicaModifications>,
}

/// MarshalXML - encodes to XML data.
impl Serialize for SourceSelectionCriteria {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        SourceSelectionCriteriaXml { replica_modifications: self.is_valid().then_some(&self.replica_modifications) }.serialize(ser)
    }
}
