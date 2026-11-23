use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// CompletePart sub container lists individual part numbers and their md5sum, part of
/// completeMultipartUpload.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompletePart {
    #[serde(rename = "PartNumber", default)]
    pub part_number: i32,
    #[serde(rename = "ETag", default)]
    pub e_tag: String,
    #[serde(rename = "ChecksumCRC32", default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc32: String,
    #[serde(rename = "ChecksumCRC32C", default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc32_c: String,
    #[serde(rename = "ChecksumSHA1", default, skip_serializing_if = "String::is_empty")]
    pub checksum_sha1: String,
    #[serde(rename = "ChecksumSHA256", default, skip_serializing_if = "String::is_empty")]
    pub checksum_sha256: String,
    #[serde(rename = "ChecksumCRC64NVME", default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc64_nvme: String,
}
