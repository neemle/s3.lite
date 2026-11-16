//! PORT OF go-src/internal/bucket/replication/and.go (63 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;

/// And - a tag to combine a prefix and multiple tags for replication configuration rule.
// XMLName `xml:"And" json:"And"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "And")]
pub struct And {
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub Prefix: String,
    #[serde(rename = "Tag", default, skip_serializing_if = "Vec::is_empty")]
    pub Tags: Vec<Tag>,
}

impl And {
    /// isEmpty returns true if Tags field is null
    pub fn isEmpty(&self) -> bool {
        self.Tags.len() == 0 && self.Prefix == ""
    }

    /// Validate - validates the And field
    pub fn Validate(&self) -> Result<()> {
        let a = self;
        if a.ContainsDuplicateTag() {
            return Err(errClone(&ReplicationAndError::DuplicateTagKey));
        }
        for t in a.Tags.iter() {
            t.Validate()?;
        }
        Ok(())
    }

    /// ContainsDuplicateTag - returns true if duplicate keys are present in And
    pub fn ContainsDuplicateTag(&self) -> bool {
        let mut x: HashSet<String> = HashSet::with_capacity(self.Tags.len());

        for t in self.Tags.iter() {
            if x.contains(&t.Key) {
                return true;
            }
            x.insert(t.Key.clone());
        }

        false
    }
}

// Failures of the replication filter `And` element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ReplicationAndError {
    #[error("Duplicate Tag Keys are not allowed")]
    DuplicateTagKey,
}
