//! PORT OF go-src/internal/bucket/replication/tag.go (57 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

/// Tag - a tag for a replication configuration Rule filter.
// XMLName `xml:"Tag" json:"Tag"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Tag")]
pub struct Tag {
    #[serde(rename = "Key", default, skip_serializing_if = "String::is_empty")]
    pub Key: String,
    #[serde(rename = "Value", default, skip_serializing_if = "String::is_empty")]
    pub Value: String,
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}={}", self.Key, self.Value)
    }
}

impl Tag {
    /// IsEmpty returns whether this tag is empty or not.
    pub fn IsEmpty(&self) -> bool {
        self.Key == ""
    }

    /// Validate checks this tag.
    pub fn Validate(&self) -> Result<()> {
        let tag = self;
        if tag.Key.len() == 0 || tag.Key.chars().count() > 128 {
            return Err(errClone(&ReplicationTagError::InvalidTagKey));
        }

        if tag.Value.chars().count() > 256 {
            return Err(errClone(&ReplicationTagError::InvalidTagValue));
        }

        Ok(())
    }
}

// Failures of a replication filter tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ReplicationTagError {
    #[error("The TagKey you have provided is invalid")]
    InvalidTagKey,
    #[error("The TagValue you have provided is invalid")]
    InvalidTagValue,
}
