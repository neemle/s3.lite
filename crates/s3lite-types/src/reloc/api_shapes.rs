//! R4 (W3): the XML list shapes of the S3 listing responses (`Bucket`, `Object`, `Owner`, `Metadata`) and the response
//! MIME constants. They were part of `cmd::api_response` (Go `cmd/api-response.go`); that stem re-exports this module
//! (`pub use s3lite_types::reloc::api_shapes::*;`) so every `crate::cmd::Bucket` path keeps resolving.
//!
//! The serde attributes are unchanged: the element order and names are the S3 wire format (golden_xml pins them).
#![warn(unused_must_use)]
use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;

// Limit number of parts in a listPartsResponse.
pub const MAX_PARTS_LIST: i64 = 10000;

// mimeType represents various MIME type used API responses.
pub(crate) type MimeType = &'static str;

// Means response type is JSON.
pub const MIME_JSON: MimeType = "application/json";
// Means response type is XML.
pub const MIME_XML: MimeType = "application/xml";

// Bucket container for bucket metadata
#[derive(Debug, Clone, Default, Serialize)]
pub struct Bucket {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "CreationDate")]
    pub creation_date: String, // time string of format "2006-01-02T15:04:05.000Z"
}

// Owner - bucket owner/principal
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Owner {
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "DisplayName")]
    pub display_name: String,
}

// Metadata metadata items implemented to ensure XML marshaling works.
#[derive(Debug, Clone, Default)]
pub struct Metadata {
    pub items: Vec<MetadataItem>,
}

// anonymous struct element of Metadata.Items
#[derive(Debug, Clone, Default)]
pub struct MetadataItem {
    pub key: String,
    pub value: String,
}

impl Metadata {
    // Set add items, duplicate items get replaced.
    pub fn set(&mut self, k: &str, value: &str) {
        for i in 0..self.items.len() {
            let item = &self.items[i];
            if item.key == k {
                self.items[i] = MetadataItem {
                    key: k.to_string(),
                    value: value.to_string(),
                };
                return;
            }
        }
        self.items.push(MetadataItem {
            key: k.to_string(),
            value: value.to_string(),
        });
    }
}

// MarshalXML - StringMap marshals into XML.
impl Serialize for Metadata {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        // TODO(port): len(s.Items) == 0 -> emit nothing; each item is xmlKeyEntry{XMLName: {Local: item.Key}, Value}
        let mut map = serializer.serialize_map(Some(self.items.len()))?;
        for item in self.items.iter() {
            map.serialize_entry(&item.key, &item.value)?;
        }
        map.end()
    }
}

// Go: *Metadata with `omitempty` is skipped when nil, and Metadata.MarshalXML writes nothing when it has no items.
fn metadata_absent(metadata: &Option<Metadata>) -> bool {
    metadata.as_ref().map(|metadata| metadata.items.is_empty()).unwrap_or(true)
}

// ObjectInternalInfo contains some internal information about a given
// object, it will printed in listing calls with enabled metadata.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ObjectInternalInfo {
    #[serde(rename = "K")]
    pub k: i64, // Data blocks
    #[serde(rename = "M")]
    pub parity_blocks: i64, // Parity blocks
}

// Object container for object metadata
#[derive(Debug, Clone, Default, Serialize)]
pub struct Object {
    #[serde(rename = "Key")]
    pub key: String,
    #[serde(rename = "LastModified")]
    pub last_modified: String, // time string of format "2006-01-02T15:04:05.000Z"
    #[serde(rename = "ETag")]
    pub e_tag: String,
    #[serde(rename = "Size")]
    pub size: i64,

    // Owner of the object.
    #[serde(rename = "Owner", skip_serializing_if = "Option::is_none")]
    pub owner: Option<Owner>,

    // The class of storage used to store the object.
    #[serde(rename = "StorageClass")]
    pub storage_class: String,

    // UserMetadata user-defined metadata
    #[serde(rename = "UserMetadata", skip_serializing_if = "metadata_absent")]
    pub user_metadata: Option<Metadata>,
    #[serde(rename = "UserTags", skip_serializing_if = "String::is_empty")]
    pub user_tags: String,

    #[serde(rename = "Internal", skip_serializing_if = "Option::is_none")]
    pub internal: Option<ObjectInternalInfo>,
}
