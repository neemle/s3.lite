use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};

/// ObjectPart container for particular part of an object.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ObjectPart {
    // Part number identifies the part.
    #[serde(rename = "PartNumber")]
    pub part_number: i32,
    // Date and time the part was uploaded.
    #[serde(rename = "LastModified")]
    pub last_modified: Timestamp,
    // Entity tag returned when the part was uploaded, usually md5sum
    // of the part.
    #[serde(rename = "ETag")]
    pub e_tag: String,
    // Size of the uploaded part data.
    #[serde(rename = "Size")]
    pub size: i64,
    // Checksum values of each part.
    #[serde(rename = "ChecksumCRC32")]
    pub checksum_crc32: String,
    #[serde(rename = "ChecksumCRC32C")]
    pub checksum_crc32_c: String,
    #[serde(rename = "ChecksumSHA1")]
    pub checksum_sha1: String,
    #[serde(rename = "ChecksumSHA256")]
    pub checksum_sha256: String,
    #[serde(rename = "ChecksumCRC64NVME")]
    pub checksum_crc64_nvme: String,
}
