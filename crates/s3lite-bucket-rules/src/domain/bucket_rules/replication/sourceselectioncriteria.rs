//! PORT OF go-src/internal/bucket/replication/sourceselectioncriteria.go (76 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// ReplicaModifications specifies if replica modification sync is enabled
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplicaModifications {
    #[serde(rename = "Status", default)]
    pub Status: Status,
}

/// SourceSelectionCriteria - specifies additional source selection criteria in ReplicationConfiguration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceSelectionCriteria {
    pub ReplicaModifications: ReplicaModifications,
}

/// type sourceSelectionCriteria SourceSelectionCriteria (sub-type without the custom (de)serializers)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct sourceSelectionCriteria {
    #[serde(rename = "ReplicaModifications", default)]
    pub ReplicaModifications: ReplicaModifications,
}

impl SourceSelectionCriteria {
    /// IsValid - checks whether SourceSelectionCriteria is valid or not.
    pub fn IsValid(&self) -> bool {
        let s = self;
        s.ReplicaModifications.Status == Enabled || s.ReplicaModifications.Status == Disabled
    }

    /// Validate source selection criteria
    pub fn Validate(&self) -> Result<()> {
        let s = self;
        if *s == SourceSelectionCriteria::default() {
            return Ok(());
        }
        if !s.IsValid() {
            return Err(errClone(&ReplicationConfigError::InvalidSourceSelectionCriteria));
        }
        Ok(())
    }

    /// UnmarshalXML - decodes XML data.
    pub fn UnmarshalXML(&mut self, xmlStr: &str) -> Result<()> {
        let s = self;
        // Make subtype to avoid recursive UnmarshalXML().
        let mut ssc: sourceSelectionCriteria = quick_xml::de::from_str(xmlStr)?;
        if ssc.ReplicaModifications.Status.len() == 0 {
            ssc.ReplicaModifications.Status = Enabled.to_string();
        }
        *s = SourceSelectionCriteria { ReplicaModifications: ssc.ReplicaModifications };
        Ok(())
    }
}

impl<'de> Deserialize<'de> for SourceSelectionCriteria {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let mut ssc = sourceSelectionCriteria::deserialize(d)?;
        if ssc.ReplicaModifications.Status.len() == 0 {
            ssc.ReplicaModifications.Status = Enabled.to_string();
        }
        Ok(SourceSelectionCriteria { ReplicaModifications: ssc.ReplicaModifications })
    }
}

/// MarshalXML - encodes to XML data.
impl Serialize for SourceSelectionCriteria {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let s = self;
        let n = if s.IsValid() { 1 } else { 0 };
        let mut st = ser.serialize_struct("SourceSelectionCriteria", n)?;
        if s.IsValid() {
            st.serialize_field("ReplicaModifications", &s.ReplicaModifications)?;
        }
        st.end()
    }
}
