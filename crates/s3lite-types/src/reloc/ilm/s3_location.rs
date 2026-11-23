use s3lite_xmlio as xml;
use s3lite_bucket_rules::internal::bucket::encryption as sse;
use s3lite_http::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_kernel::domain::kernel::amztime;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_s3client::pkg::tags;
use s3lite_s3select::internal::s3select;
use crate::reloc::ilm::encryption::Encryption;
use crate::reloc::ilm::metadata_entry::MetadataEntry;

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
