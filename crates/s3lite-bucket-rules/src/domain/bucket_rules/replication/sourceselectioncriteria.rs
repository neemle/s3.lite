//! PORT OF go-src/internal/bucket/replication/sourceselectioncriteria.go (76 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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

    /// UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, xml_str: &str) -> Result<()> {
        let source_selection_criteria = self;
        // Make subtype to avoid recursive UnmarshalXML().
        let mut ssc: PlainSourceSelectionCriteria = quick_xml::de::from_str(xml_str)?;
        if ssc.replica_modifications.status.len() == 0 {
            ssc.replica_modifications.status = ENABLED.to_string();
        }
        *source_selection_criteria = SourceSelectionCriteria { replica_modifications: ssc.replica_modifications };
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

/// MarshalXML - encodes to XML data.
impl Serialize for SourceSelectionCriteria {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let source_selection_criteria = self;
        let n = usize::from(source_selection_criteria.is_valid());
        let mut state = ser.serialize_struct("SourceSelectionCriteria", n)?;
        if source_selection_criteria.is_valid() {
            state.serialize_field("ReplicaModifications", &source_selection_criteria.replica_modifications)?;
        }
        state.end()
    }
}
