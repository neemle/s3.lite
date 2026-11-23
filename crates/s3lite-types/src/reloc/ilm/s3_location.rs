use serde::Deserialize;
use s3lite_s3client::pkg::tags;
use crate::reloc::ilm::Encryption;
use crate::reloc::ilm::MetadataEntry;

// S3Location specifies s3 location that receives result of a restore object request
#[derive(Debug, Clone, Default, Deserialize)]
pub struct S3Location {
    #[serde(rename = "BucketName", default)]
    pub bucket_name: String,
    #[serde(rename = "Encryption", default)]
    pub encryption: Encryption,
    #[serde(rename = "Prefix", default)]
    pub prefix: String,
    #[serde(rename = "StorageClass", default)]
    pub storage_class: String,
    #[serde(rename = "Tagging", default)]
    pub tagging: Option<tags::Tags>,
    #[serde(rename = "UserMetadata", default)]
    pub user_metadata: Vec<MetadataEntry>,
}
