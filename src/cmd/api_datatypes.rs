//! PORT OF go-src/cmd/api-datatypes.go (85 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc, SecondsFormat};

pub use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};

// createBucketLocationConfiguration container for bucket configuration request from client.
// Used for parsing the location from the request body for Makebucket.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "CreateBucketConfiguration")]
pub struct createBucketLocationConfiguration {
    // XMLName xml.Name `xml:"CreateBucketConfiguration" json:"-"` -> struct rename above
    #[serde(rename = "LocationConstraint", default)]
    pub Location: String,
}

// DeleteObjectsRequest - xml carrying the object key names which needs to be deleted.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeleteObjectsRequest {
    // Element to enable quiet mode for the request
    #[serde(rename = "Quiet", default)]
    pub Quiet: bool,
    // List of objects to be deleted
    #[serde(rename = "Object", default)]
    pub Objects: Vec<ObjectToDelete>,
}
