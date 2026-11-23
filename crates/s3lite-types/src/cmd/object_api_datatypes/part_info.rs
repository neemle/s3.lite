use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// PartInfo - represents individual part metadata.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PartInfo {
    // Part number that identifies the part. This is a positive integer between
    // 1 and 10,000.
    #[serde(rename = "PartNumber")]
    pub part_number: i32,

    // Date and time at which the part was uploaded.
    #[serde(rename = "LastModified")]
    pub last_modified: Timestamp,

    // Entity tag returned when the part was initially uploaded.
    #[serde(rename = "ETag")]
    pub e_tag: String,

    // Size in bytes of the part.
    #[serde(rename = "Size")]
    pub size: i64,

    // Real size of the object uploaded by client.
    #[serde(rename = "ActualSize")]
    pub actual_size: i64,

    // Checksum values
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
