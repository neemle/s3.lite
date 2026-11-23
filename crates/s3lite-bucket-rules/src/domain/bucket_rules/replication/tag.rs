//! PORT OF go-src/internal/bucket/replication/tag.go (57 lines)
#![warn(unused_must_use)]
use crate::domain::bucket_rules::replication::{error, tag};
use crate::domain::bucket_rules::replication::error::err_clone;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;


/// Tag - a tag for a replication configuration Rule filter.
// XMLName `xml:"Tag" json:"Tag"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Tag")]
pub struct Tag {
    #[serde(rename = "Key", default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(rename = "Value", default, skip_serializing_if = "String::is_empty")]
    pub value: String,
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}={}", self.key, self.value)
    }
}

impl Tag {
    /// IsEmpty returns whether this tag is empty or not.
    pub fn is_blank(&self) -> bool {
        self.key == ""
    }

    /// Validate checks this tag.
    pub fn ensure_valid(&self) -> Result<()> {
        let tag = self;
        if tag.key.len() == 0 || tag.key.chars().count() > 128 {
            return Err(err_clone(&ReplicationTagError::InvalidTagKey));
        }

        if tag.value.chars().count() > 256 {
            return Err(err_clone(&ReplicationTagError::InvalidTagValue));
        }

        Ok(())
    }
}

// Failures of a replication filter tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum ReplicationTagError {
    #[error("The TagKey you have provided is invalid")]
    InvalidTagKey,
    #[error("The TagValue you have provided is invalid")]
    InvalidTagValue,
}
