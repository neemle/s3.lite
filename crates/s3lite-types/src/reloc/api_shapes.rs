//! R4 (W3): the XML list shapes of the S3 listing responses (`Bucket`, `Object`, `Owner`, `Metadata`) and the response
//! MIME constants. They were part of `cmd::api_response` (Go `cmd/api-response.go`); that stem re-exports this module
//! (`pub use s3lite_types::reloc::api_shapes::*;`) so every `crate::cmd::Bucket` path keeps resolving.
//!
//! The serde attributes are unchanged: the element order and names are the S3 wire format (golden_xml pins them).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;

// Limit number of parts in a listPartsResponse.
pub const maxPartsList: i64 = 10000;

// mimeType represents various MIME type used API responses.
pub type mimeType = &'static str;

// Means no response type.
pub const mimeNone: mimeType = "";
// Means response type is JSON.
pub const mimeJSON: mimeType = "application/json";
// Means response type is XML.
pub const mimeXML: mimeType = "application/xml";

// Bucket container for bucket metadata
#[derive(Debug, Clone, Default, Serialize)]
pub struct Bucket {
    pub Name: String,
    pub CreationDate: String, // time string of format "2006-01-02T15:04:05.000Z"
}

// Owner - bucket owner/principal
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Owner {
    pub ID: String,
    pub DisplayName: String,
}

// Metadata metadata items implemented to ensure XML marshaling works.
#[derive(Debug, Clone, Default)]
pub struct Metadata {
    pub Items: Vec<MetadataItem>,
}

// anonymous struct element of Metadata.Items
#[derive(Debug, Clone, Default)]
pub struct MetadataItem {
    pub Key: String,
    pub Value: String,
}

impl Metadata {
    // Set add items, duplicate items get replaced.
    pub fn Set(&mut self, k: &str, v: &str) {
        for i in 0..self.Items.len() {
            let item = &self.Items[i];
            if item.Key == k {
                self.Items[i] = MetadataItem {
                    Key: k.to_string(),
                    Value: v.to_string(),
                };
                return;
            }
        }
        self.Items.push(MetadataItem {
            Key: k.to_string(),
            Value: v.to_string(),
        });
    }
}

// MarshalXML - StringMap marshals into XML.
impl Serialize for Metadata {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        // TODO(port): len(s.Items) == 0 -> emit nothing; each item is xmlKeyEntry{XMLName: {Local: item.Key}, Value}
        let mut m = serializer.serialize_map(Some(self.Items.len()))?;
        for item in self.Items.iter() {
            m.serialize_entry(&item.Key, &item.Value)?;
        }
        m.end()
    }
}

// Go: *Metadata with `omitempty` is skipped when nil, and Metadata.MarshalXML writes nothing when it has no items.
fn metadata_absent(m: &Option<Metadata>) -> bool {
    m.as_ref().map(|m| m.Items.is_empty()).unwrap_or(true)
}

// ObjectInternalInfo contains some internal information about a given
// object, it will printed in listing calls with enabled metadata.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ObjectInternalInfo {
    pub K: i64, // Data blocks
    pub M: i64, // Parity blocks
}

// Object container for object metadata
#[derive(Debug, Clone, Default, Serialize)]
pub struct Object {
    pub Key: String,
    pub LastModified: String, // time string of format "2006-01-02T15:04:05.000Z"
    pub ETag: String,
    pub Size: i64,

    // Owner of the object.
    #[serde(rename = "Owner", skip_serializing_if = "Option::is_none")]
    pub Owner: Option<Owner>,

    // The class of storage used to store the object.
    pub StorageClass: String,

    // UserMetadata user-defined metadata
    #[serde(rename = "UserMetadata", skip_serializing_if = "metadata_absent")]
    pub UserMetadata: Option<Metadata>,
    #[serde(rename = "UserTags", skip_serializing_if = "String::is_empty")]
    pub UserTags: String,

    #[serde(rename = "Internal", skip_serializing_if = "Option::is_none")]
    pub Internal: Option<ObjectInternalInfo>,
}
