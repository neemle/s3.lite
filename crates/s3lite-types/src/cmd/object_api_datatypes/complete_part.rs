use serde::{Deserialize, Serialize};

// CompletePart - represents the part that was completed, this is sent by the client
// during CompleteMultipartUpload request.
// encoding/xml leaves absent elements at their zero value (Size is never sent by clients): `default` does the same.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CompletePart {
    // Part number identifying the part. This is a positive integer between 1 and
    // 10,000
    #[serde(rename = "PartNumber")]
    pub part_number: i32,

    // Entity tag returned when the part was uploaded.
    #[serde(rename = "ETag")]
    pub e_tag: String,

    #[serde(rename = "Size")]
    pub size: i64,

    // Checksum values. Optional.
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
