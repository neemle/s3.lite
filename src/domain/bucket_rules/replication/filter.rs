//! PORT OF go-src/internal/bucket/replication/filter.go (138 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;
// TODO(port): github.com/minio/minio-go/v7/pkg/tags location in the crate
use crate::minio_go::pkg::tags;

pub static errInvalidFilter: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Filter must have exactly one of Prefix, Tag, or And specified");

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
                return Err(errClone(&errInvalidFilter));
            }
            if !f.Tag.IsEmpty() {
                return Err(errClone(&errInvalidFilter));
            }
            f.And.Validate()?;
        }
        if f.Prefix != "" {
            if !f.Tag.IsEmpty() {
                return Err(errClone(&errInvalidFilter));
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
        if f.cachedTags.is_none() {
            let mut cached: HashMap<String, String> = HashMap::new();
            let mut all = f.And.Tags.clone();
            all.push(f.Tag.clone());
            for t in all.iter() {
                if !t.IsEmpty() {
                    cached.insert(t.Key.clone(), t.Value.clone());
                }
            }
            f.cachedTags = Some(cached);
        }
        let cachedTags = f.cachedTags.as_ref().unwrap();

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
        for (k, cv) in cachedTags.iter() {
            if let Some(v) = tagsMap.get(k) {
                if v == cv {
                    return true;
                }
            }
        }

        false
    }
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
