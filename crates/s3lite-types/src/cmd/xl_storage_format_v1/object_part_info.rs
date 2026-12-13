use s3lite_time::Timestamp;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};

/// ObjectPartInfo Info of each part kept in the multipart metadata
/// file after CompleteMultipartUpload() is called.
// json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectPartInfo {
    // msg:"e"
    #[serde(rename = "etag", alias = "e", default, skip_serializing_if = "String::is_empty")]
    pub e_tag: String,
    // msg:"n"
    #[serde(rename = "number", alias = "n")]
    pub number: usize,
    // msg:"s"
    #[serde(rename = "size", alias = "s")]
    pub size: i64, // Size of the part on the disk.
    // msg:"as"
    #[serde(rename = "actualSize", alias = "as")]
    pub actual_size: i64, // Original size of the part without compression or encryption bytes.
    // msg:"mt"
    #[serde(rename = "modTime", alias = "mt")]
    pub mod_time: Timestamp, // Date and time at which the part was uploaded.
    // msg:"i,omitempty"
    #[serde(rename = "index", alias = "i", default, skip_serializing_if = "Vec::is_empty")]
    pub index: Vec<u8>,
    // msg:"crc,omitempty"
    #[serde(rename = "crc", default, skip_serializing_if = "Option::is_none")]
    pub checksums: Option<HashMap<String, String>>, // Content Checksums
    // msg:"err,omitempty"
    #[serde(rename = "error", alias = "err", default, skip_serializing_if = "String::is_empty")]
    pub error: String, // only set while reading part meta from drive.
}

impl ObjectPartInfo {
    /// The `error` of a drive that has no file for the part. A drive that could not look, or that has the file but not its
    /// metadata, reports something else.
    pub const FILE_ABSENT: &'static str = "part file not found";
}
