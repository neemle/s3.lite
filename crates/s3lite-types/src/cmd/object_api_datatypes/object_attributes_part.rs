use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "objectAttributesPart")]
pub struct ObjectAttributesPart {
    #[serde(rename = "PartNumber")]
    pub part_number: i32,
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "ChecksumCRC32")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc32: String,
    #[serde(rename = "ChecksumCRC32C")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc32_c: String,
    #[serde(rename = "ChecksumSHA1")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_sha1: String,
    #[serde(rename = "ChecksumSHA256")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_sha256: String,
    #[serde(rename = "ChecksumCRC64NVME")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc64_nvme: String,
}
