//! PORT OF go-src/internal/bucket/replication/filter.go (138 lines)
#![warn(unused_must_use)]
use crate::domain::bucket_rules::replication::{error, tag};
use crate::domain::bucket_rules::replication::and::And;
use crate::domain::bucket_rules::replication::error::err_clone;
use crate::domain::bucket_rules::replication::tag::Tag;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// TODO(port): s3client/pkg/tags location in the crate
use crate::s3_client::pkg::tags;

/// Filter - a filter for a replication configuration Rule.
// XMLName `xml:"Filter" json:"Filter"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename = "Filter")]
pub struct Filter {
    #[serde(rename = "Prefix", default)]
    pub prefix: String,
    #[serde(rename = "And", default)]
    pub and: And,
    #[serde(rename = "Tag", default)]
    pub tag: Tag,

    // Caching tags, only once
    #[serde(skip)]
    pub cached_tags: Option<HashMap<String, String>>,
}

impl Filter {
    /// IsEmpty returns true if filter is not set
    pub fn is_blank(&self) -> bool {
        self.and.is_empty() && self.tag.is_blank() && self.prefix == ""
    }

    /// Validate - validates the filter element
    pub fn ensure_valid(&self) -> Result<()> {
        let f = self;
        // A Filter must have exactly one of Prefix, Tag, or And specified.
        if !f.and.is_empty() {
            if f.prefix != "" {
                return Err(err_clone(&ReplicationFilterError::InvalidFilter));
            }
            if !f.tag.is_blank() {
                return Err(err_clone(&ReplicationFilterError::InvalidFilter));
            }
            f.and.ensure_valid()?;
        }
        if f.prefix != ""
            && !f.tag.is_blank() {
                return Err(err_clone(&ReplicationFilterError::InvalidFilter));
            }
        if !f.tag.is_blank() {
            f.tag.ensure_valid()?;
        }
        Ok(())
    }

    /// TestTags tests if the object tags satisfy the Filter tags requirement,
    /// it returns true if there is no tags in the underlying Filter.
    pub(crate) fn test_tags(&mut self, user_tags: &str) -> bool {
        let f = self;
        let cached_tags = f.cached_tags.get_or_insert_with(|| tag_map(&f.and.tags, &f.tag));

        // This filter does not have any tags, always return true
        if cached_tags.len() == 0 {
            return true;
        }

        let Ok(parsed_tags) = tags::parse_object_tags(user_tags) else {
            return false;
        };

        let tags_map = parsed_tags.to_map();

        // This filter has tags configured but this object
        // does not have any tag, skip this object
        if tags_map.len() == 0 {
            return false;
        }

        // Both filter and object have tags, find a match,
        // skip this object otherwise
        cached_tags.iter().any(|(k, cv)| tags_map.get(k) == Some(cv))
    }
}

/// tag_map - key/value map of the non-empty tags of the filter (`And` tags plus the single `Tag`).
fn tag_map(and_tags: &[Tag], tag: &Tag) -> HashMap<String, String> {
    and_tags
        .iter()
        .chain(std::iter::once(tag))
        .filter(|candidate_tag| !candidate_tag.is_blank())
        .map(|candidate_tag| (candidate_tag.key.clone(), candidate_tag.value.clone()))
        .collect()
}

/// The XML form of a filter: exactly one of And, Tag and Prefix.
#[derive(Serialize)]
#[serde(rename = "Filter")]
struct FilterXml<'a> {
    #[serde(rename = "And", skip_serializing_if = "Option::is_none")]
    and: Option<&'a And>,
    #[serde(rename = "Tag", skip_serializing_if = "Option::is_none")]
    tag: Option<&'a Tag>,
    #[serde(rename = "Prefix", skip_serializing_if = "Option::is_none")]
    prefix: Option<&'a str>,
}

/// MarshalXML - produces the xml representation of the Filter struct
/// only one of Prefix, And and Tag should be present in the output.
impl Serialize for Filter {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        let has_and = !self.and.is_empty();
        let has_tag = !has_and && !self.tag.is_blank();
        // Always print Prefix field when both And & Tag are empty
        FilterXml {
            and: has_and.then_some(&self.and),
            tag: has_tag.then_some(&self.tag),
            prefix: (!has_and && !has_tag).then_some(self.prefix.as_str()),
        }
        .serialize(ser)
    }
}

// Failures of the replication rule filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum ReplicationFilterError {
    #[error("Filter must have exactly one of Prefix, Tag, or And specified")]
    InvalidFilter,
}
