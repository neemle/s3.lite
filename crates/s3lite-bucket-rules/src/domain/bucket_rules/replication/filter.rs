//! PORT OF go-src/internal/bucket/replication/filter.go (138 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;
// TODO(port): s3client/pkg/tags location in the crate
use crate::s3_client::pkg::tags;

/// Filter - a filter for a replication configuration Rule.
// XMLName `xml:"Filter" json:"Filter"` is expressed with serde rename.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename = "Filter")]
pub struct Filter {
    #[serde(rename = "Prefix", default)]
    pub Prefix: String,
    #[serde(rename = "And", default)]
    pub And: And,
    #[serde(rename = "Tag", default)]
    pub Tag: Tag,

    // Caching tags, only once
    #[serde(skip)]
    pub cachedTags: Option<HashMap<String, String>>,
}

impl Filter {
    /// IsEmpty returns true if filter is not set
    pub fn IsEmpty(&self) -> bool {
        self.And.isEmpty() && self.Tag.IsEmpty() && self.Prefix == ""
    }

    /// Validate - validates the filter element
    pub fn Validate(&self) -> Result<()> {
        let f = self;
        // A Filter must have exactly one of Prefix, Tag, or And specified.
        if !f.And.isEmpty() {
            if f.Prefix != "" {
                return Err(errClone(&ReplicationFilterError::InvalidFilter));
            }
            if !f.Tag.IsEmpty() {
                return Err(errClone(&ReplicationFilterError::InvalidFilter));
            }
            f.And.Validate()?;
        }
        if f.Prefix != "" {
            if !f.Tag.IsEmpty() {
                return Err(errClone(&ReplicationFilterError::InvalidFilter));
            }
        }
        if !f.Tag.IsEmpty() {
            f.Tag.Validate()?;
        }
        Ok(())
    }

    /// TestTags tests if the object tags satisfy the Filter tags requirement,
    /// it returns true if there is no tags in the underlying Filter.
    pub fn TestTags(&mut self, userTags: &str) -> bool {
        let f = self;
        let cachedTags = f.cachedTags.get_or_insert_with(|| tag_map(&f.And.Tags, &f.Tag));

        // This filter does not have any tags, always return true
        if cachedTags.len() == 0 {
            return true;
        }

        let parsedTags = match tags::ParseObjectTags(userTags) {
            Ok(t) => t,
            Err(_) => return false,
        };

        let tagsMap = parsedTags.ToMap();

        // This filter has tags configured but this object
        // does not have any tag, skip this object
        if tagsMap.len() == 0 {
            return false;
        }

        // Both filter and object have tags, find a match,
        // skip this object otherwise
        cachedTags.iter().any(|(k, cv)| tagsMap.get(k) == Some(cv))
    }
}

/// tag_map - key/value map of the non-empty tags of the filter (`And` tags plus the single `Tag`).
fn tag_map(andTags: &[Tag], tag: &Tag) -> HashMap<String, String> {
    andTags
        .iter()
        .chain(std::iter::once(tag))
        .filter(|t| !t.IsEmpty())
        .map(|t| (t.Key.clone(), t.Value.clone()))
        .collect()
}

/// MarshalXML - produces the xml representation of the Filter struct
/// only one of Prefix, And and Tag should be present in the output.
impl Serialize for Filter {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let f = self;
        let mut st = ser.serialize_struct("Filter", 1)?;
        if !f.And.isEmpty() {
            st.serialize_field("And", &f.And)?;
        } else if !f.Tag.IsEmpty() {
            st.serialize_field("Tag", &f.Tag)?;
        } else {
            // Always print Prefix field when both And & Tag are empty
            st.serialize_field("Prefix", &f.Prefix)?;
        }
        st.end()
    }
}

// Failures of the replication rule filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ReplicationFilterError {
    #[error("Filter must have exactly one of Prefix, Tag, or And specified")]
    InvalidFilter,
}
