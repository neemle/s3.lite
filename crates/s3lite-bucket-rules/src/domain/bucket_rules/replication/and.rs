//! PORT OF go-src/internal/bucket/replication/and.go (63 lines)
#![warn(unused_must_use)]
use crate::domain::bucket_rules::replication::{error, tag};
use crate::domain::bucket_rules::replication::error::err_clone;
use crate::domain::bucket_rules::replication::tag::Tag;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;


/// And - a tag to combine a prefix and multiple tags for replication configuration rule.
// XMLName `xml:"And" json:"And"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "And")]
pub struct And {
    #[serde(rename = "Prefix", default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Tag", default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
}

impl And {
    /// isEmpty returns true if Tags field is null
    pub fn is_empty(&self) -> bool {
        self.tags.len() == 0 && self.prefix == ""
    }

    /// Validate - validates the And field
    pub fn ensure_valid(&self) -> Result<()> {
        let and_filter = self;
        if and_filter.contains_duplicate_tag() {
            return Err(err_clone(&ReplicationAndError::DuplicateTagKey));
        }
        for tag in and_filter.tags.iter() {
            tag.ensure_valid()?;
        }
        Ok(())
    }

    /// ContainsDuplicateTag - returns true if duplicate keys are present in And
    pub(crate) fn contains_duplicate_tag(&self) -> bool {
        let mut x: HashSet<String> = HashSet::with_capacity(self.tags.len());

        for tag in self.tags.iter() {
            if x.contains(&tag.key) {
                return true;
            }
            x.insert(tag.key.clone());
        }

        false
    }
}

// Failures of the replication filter `And` element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum ReplicationAndError {
    #[error("Duplicate Tag Keys are not allowed")]
    DuplicateTagKey,
}
